//! skript-gui style GUIs: the syntax, the layout, clicks, pages and what a
//! player can't take out.

use carve_core::compile::EventKind;
use carve_core::gaps::InvVal;
use carve_core::inventories::InvClick;
use carve_core::*;

#[derive(Default)]
struct Mock {
    sent: Vec<String>,
    errors: Vec<String>,
    /// The windows that were opened: player uuid and contents.
    opened: Vec<(String, InvVal)>,
    updates: Vec<(u64, u32, Value)>,
    closed: Vec<String>,
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, m: &str) {
        self.sent.push(m.to_string());
    }
    fn broadcast(&mut self, m: &str) {
        self.sent.push(m.to_string());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        match uuid {
            "u1" => Some("Steve".into()),
            "u2" => Some("Alex".into()),
            _ => None,
        }
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        [steve(), alex()]
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        if !matches!(level, LogLevel::Info) {
            self.errors.push(msg.to_string());
        }
    }
    fn open_inventory(&mut self, p: &PlayerRef, inv: &InvVal) {
        self.opened.push((p.uuid.clone(), inv.clone()));
    }
    fn menu_update(&mut self, id: u64, slot: u32, item: &Value) {
        self.updates.push((id, slot, item.clone()));
    }
    fn close_inventory(&mut self, p: &PlayerRef) {
        self.closed.push(p.uuid.clone());
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn alex() -> PlayerRef {
    PlayerRef {
        uuid: "u2".into(),
        name: "Alex".into(),
    }
}

fn load(src: &str) -> (Engine, Mock) {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("test.carve".into(), src.into())]);
    assert!(errs.is_empty(), "{errs:?}");
    (e, Mock::default())
}

fn errors_of(src: &str) -> Vec<String> {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("test.carve".into(), src.into())]);
    errs.iter().map(|e| format!("{}: {}", e.line, e.msg)).collect()
}

fn run(e: &mut Engine, h: &mut Mock, name: &str) {
    e.run_command(name, Recipient::Player(steve()), "", h);
    assert!(h.errors.is_empty(), "{:?}", h.errors);
}

/// A click by Steve in the window that was opened last.
fn click_with(e: &mut Engine, h: &mut Mock, slot: i32, click: &str, cursor: bool) -> bool {
    let inv = h.opened.last().expect("a window").1.clone();
    let mut ctx = EventCtx::player(steve());
    ctx.inv = Some(Box::new(InvClick {
        slot,
        click: click.into(),
        menu: Some((inv.id, inv.title.clone(), inv.rows)),
        cursor: cursor.then(|| ("stone".into(), 1)),
        ..Default::default()
    }));
    let cancelled = e.fire(EventKind::InventoryClick, ctx, h).cancelled;
    assert!(h.errors.is_empty(), "{:?}", h.errors);
    cancelled
}

fn click(e: &mut Engine, h: &mut Mock, slot: i32) -> bool {
    click_with(e, h, slot, "left", false)
}

fn close(e: &mut Engine, h: &mut Mock, id: u64) {
    let mut ctx = EventCtx::player(steve());
    ctx.inv = Some(Box::new(InvClick {
        slot: -1,
        menu: Some((id, "x".into(), 1)),
        ..Default::default()
    }));
    e.fire(EventKind::InventoryClose, ctx, h);
}

fn item(v: &Value) -> String {
    match v {
        Value::Item { id, count, .. } if *count == 1 => id.clone(),
        Value::Item { id, count, .. } => format!("{count} {id}"),
        _ => ".".into(),
    }
}

fn row(inv: &InvVal) -> Vec<String> {
    inv.slots.iter().take(9).map(item).collect()
}

/// The example a user wrote, with a `set_gui_page` of the kind it needs.
const PAGES: &str = r#"function set_gui_page(g: gui, items: objects, page: number):
    edit gui {_g}:
        set {_first} to ({_page} - 1) * 2
        make gui slot "a" with air
        make gui slot "b" with air
        set {_n} to 0
        loop {_items::*}:
            add 1 to {_n}
            if {_n} is {_first} + 1:
                make gui slot "a" with loop-value
            if {_n} is {_first} + 2:
                make gui slot "b" with loop-value
        send "page %{_page}%"

command /shop:
    trigger:
        set {-page::%player%} to 1
        set {_items::1} to diamond
        set {_items::2} to emerald
        set {_items::3} to apple
        set {_last_page} to 2
        create a gui with virtual chest inventory with 1 row named "Shop" with layout "p--abc--n":
            make gui slot "p" with arrow named "Previous Page":
                if {-page::%player%} is greater than 1:
                    subtract 1 from {-page::%player%}
                    set_gui_page(gui, {_items::*}, {-page::%player%})
            make gui slot "n" with arrow named "Next Page":
                if {-page::%player%} is less than {_last_page}:
                    add 1 to {-page::%player%}
                    set_gui_page(gui, {_items::*}, {-page::%player%})
            set_gui_page(gui, {_items::*}, {-page::%player%})
        open the last created gui for the player
"#;

#[test]
fn the_users_example_pages_through_items() {
    let (mut e, mut h) = load(PAGES);
    run(&mut e, &mut h, "shop");
    let inv = h.opened[0].1.clone();
    assert_eq!((inv.rows, inv.title.as_str()), (1, "Shop"));
    assert!(inv.locked, "nothing in it can be taken");
    assert_eq!(
        row(&inv),
        ["arrow", ".", ".", "diamond", "emerald", ".", ".", ".", "arrow"]
    );
    h.updates.clear();
    // Next page: the third item, and the slot after it empties.
    assert!(click(&mut e, &mut h, 8));
    assert_eq!(h.sent.last().unwrap(), "page 2");
    let last = |h: &Mock, slot| item(&h.updates.iter().rev().find(|u| u.1 == slot).unwrap().2);
    assert_eq!((last(&h, 3).as_str(), last(&h, 4).as_str()), ("apple", "."));
    // No page 3.
    let n = h.sent.len();
    assert!(click(&mut e, &mut h, 8));
    assert_eq!(h.sent.len(), n);
    assert!(click(&mut e, &mut h, 0));
    assert_eq!(h.sent.last().unwrap(), "page 1");
    assert_eq!(
        (last(&h, 3).as_str(), last(&h, 4).as_str()),
        ("diamond", "emerald")
    );
}

#[test]
fn layout_letters_fill_every_slot_and_take_numbers_or_names() {
    let (mut e, mut h) = load(
        r##"command /g:
    trigger:
        create a gui with virtual chest inventory with 2 rows named "L" with shape "xx- x    ", "yyyyyyyyy":
            make gui slot "x" with stone
            make gui slot 9 with dirt
            make gui slot "-" with glass
        open last gui to player
        create a gui with virtual chest inventory with size 9:
            make next gui slot with stone
            make next gui slot with dirt
            make gui slots 4 and 5 with apple
            remove the last gui slot
        open the last created gui to player
"##,
    );
    run(&mut e, &mut h, "g");
    let a = &h.opened[0].1;
    assert_eq!(
        row(a),
        ["stone", "stone", "glass", ".", "stone", ".", ".", ".", "."]
    );
    assert!(a.slots[9..].iter().all(|v| item(v) == "dirt"));
    let b = &h.opened[1].1;
    assert_eq!(b.rows, 1);
    assert_eq!(row(b), ["stone", "dirt", ".", ".", "apple", ".", ".", ".", "."]);
}

const BUTTONS: &str = r#"command /g:
    trigger:
        set {_who} to "shop"
        create a gui with id "main" with virtual chest inventory with 1 row named "B":
            make gui slot 0 with stone:
                send "%{_who}% %gui-player% %gui-click-type% %gui-clicked-slot% %gui slot id% %gui-item%"
                cancel event
                set {_who} to "changed"
            make gui slot 1 with removable apple
            make gui slot 2 with air
            run on gui open:
                send "opened by %player%"
            run on gui close:
                send "closed by %player%"
        open gui with id "main" to player

command /lock:
    trigger:
        unlock gui with id "main"
        if gui with id "main" is unlocked:
            send "unlocked %id of gui with id "main"%"

command /info:
    trigger:
        if player has a gui open:
            send "open %name of gui of player%"
        set name of gui with id "main" to "Renamed"
        set slot 4 of gui with id "main" to diamond
        send "%slot 4 of gui with id "main"%"
        close gui of player
"#;

#[test]
fn slot_code_runs_with_the_clicker_and_a_copy_of_the_locals() {
    let (mut e, mut h) = load(BUTTONS);
    run(&mut e, &mut h, "g");
    assert_eq!(h.sent, ["opened by Steve"]);
    assert!(click(&mut e, &mut h, 0));
    assert!(click_with(&mut e, &mut h, 0, "shift left", false));
    // Changes in the slot code don't stay.
    assert_eq!(h.sent[1], "shop Steve left 0 A <none>");
    assert_eq!(h.sent[2], "shop Steve shift left 0 A <none>");
}

#[test]
fn only_removable_slots_let_items_move() {
    let (mut e, mut h) = load(BUTTONS);
    run(&mut e, &mut h, "g");
    assert!(!h.opened[0].1.locked, "slot 1 is removable");
    for c in ["left", "right", "shift left", "number key", "drop", "middle"] {
        assert!(click_with(&mut e, &mut h, 0, c, false), "{c} on a button");
        assert!(click_with(&mut e, &mut h, 2, c, false), "{c} on a made slot");
        assert!(click_with(&mut e, &mut h, 5, c, false), "{c} on an empty slot");
        assert!(
            !click_with(&mut e, &mut h, 1, c, false),
            "{c} on the removable slot"
        );
    }
    // A double click collects from every slot.
    assert!(click_with(&mut e, &mut h, 1, "double click", true));
    // The player's own inventory stays usable, but nothing goes in from it.
    assert!(!click_with(&mut e, &mut h, 20, "left", false));
    assert!(!click_with(&mut e, &mut h, 20, "number key", false));
    assert!(click_with(&mut e, &mut h, 20, "shift left", false));
    assert!(click_with(&mut e, &mut h, 20, "double click", true));
}

#[test]
fn dragging_over_locked_slots_does_nothing() {
    let (mut e, mut h) = load(BUTTONS);
    run(&mut e, &mut h, "g");
    let n = h.sent.len();
    // Start outside with an item on the cursor, cross a button, stop outside.
    click_with(&mut e, &mut h, -999, "left", true);
    assert!(click_with(&mut e, &mut h, 0, "right", true));
    assert_eq!(h.sent.len(), n, "a drag runs no slot code");
    click_with(&mut e, &mut h, -999, "middle", true);
    // A real right click afterwards runs it.
    assert!(click_with(&mut e, &mut h, 0, "right", true));
    assert_eq!(h.sent.len(), n + 1);
}

#[test]
fn close_lock_rename_and_slot_values() {
    let (mut e, mut h) = load(BUTTONS);
    run(&mut e, &mut h, "g");
    let id = h.opened[0].1.id;
    run(&mut e, &mut h, "lock");
    assert_eq!(h.sent.last().unwrap(), "unlocked main");
    assert_eq!(h.opened.len(), 2, "shown again after the lock changed");
    // The close that reopening causes runs nothing.
    close(&mut e, &mut h, id);
    assert!(!h.sent.iter().any(|m| m.starts_with("closed")));
    assert!(!click(&mut e, &mut h, 5), "unlocked: empty slots are free");
    assert!(click(&mut e, &mut h, 0), "a button stays");
    h.sent.clear();
    run(&mut e, &mut h, "info");
    assert_eq!(h.sent, ["open B", "diamond"]);
    assert_eq!(h.opened.last().unwrap().1.title, "Renamed");
    assert!(h.updates.iter().any(|u| u.1 == 4 && item(&u.2) == "diamond"));
    assert_eq!(h.closed, ["u1"]);
    close(&mut e, &mut h, id); // the reopen after the rename
    close(&mut e, &mut h, id);
    assert_eq!(h.sent.last().unwrap(), "closed by Steve");
}

#[test]
fn cancel_gui_close_opens_it_again() {
    let (mut e, mut h) = load(
        r#"command /g:
    trigger:
        create a gui with virtual chest inventory with 1 row:
            run when the gui closes:
                cancel gui close
        open the last created gui to player
"#,
    );
    run(&mut e, &mut h, "g");
    let id = h.opened[0].1.id;
    close(&mut e, &mut h, id);
    assert_eq!(h.opened.len(), 2);
    // `gui` means nothing outside a section.
    assert!(!errors_of("command /g:\n    trigger:\n        open gui to player\n").is_empty());
}

#[test]
fn a_reload_forgets_the_guis_and_closes_their_windows() {
    let (mut e, mut h) = load(BUTTONS);
    run(&mut e, &mut h, "g");
    assert_eq!(e.gui_count(), 1);
    e.load(&[("test.carve".into(), BUTTONS.into())]);
    assert_eq!(e.gui_count(), 0);
    assert_eq!(e.take_gui_orphans(), ["u1"]);
}

#[test]
fn the_old_chest_syntax_still_works_and_can_become_a_gui() {
    let (mut e, mut h) = load(
        r#"command /g:
    trigger:
        set {_c} to chest inventory with 1 row named "Old"
        set slot 2 of {_c} to emerald
        open {_c} to player
        create a gui with {_c}
        open the last created gui to all players
"#,
    );
    run(&mut e, &mut h, "g");
    assert_eq!(item(&h.opened[0].1.slots[2]), "emerald");
}

#[test]
fn wrong_lines_are_load_errors() {
    for (line, want) in [
        ("make gui slot 1 with stone", "only works inside"),
        ("create a gui with virtual anvil inventory", "chest"),
        (
            "create a gui with virtual chest inventory with 9 rows",
            "1 to 6 rows",
        ),
        ("set {_x} to gui-click-type", "gui"),
    ] {
        let errs = errors_of(&format!("command /g:\n    trigger:\n        {line}\n"));
        assert!(errs.iter().any(|e| e.contains(want)), "{line}: {errs:?}");
    }
}
