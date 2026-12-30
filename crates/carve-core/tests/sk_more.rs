//! More of the ways Skript scripts write lines: several targets, effects on
//! lists of players, `format slot`, trigger lines and conditions.

use carve_core::compile::{EventKind, compile_file};
use carve_core::inventories::InvClick;
use carve_core::*;

#[derive(Default)]
struct Mock {
    sent: Vec<(String, String)>,
    errors: Vec<String>,
    closed: usize,
    ran: Vec<String>,
    /// Title and rows of the chest Steve has open.
    menu: Option<(u64, String, u8)>,
    slots: Vec<u32>,
    removed: Vec<(String, u32)>,
    given: Vec<String>,
}

fn player(uuid: &str, name: &str) -> PlayerRef {
    PlayerRef {
        uuid: uuid.into(),
        name: name.into(),
    }
}

fn steve() -> PlayerRef {
    player("u1", "Steve")
}

impl Host for Mock {
    fn send_message(&mut self, to: &Recipient, text: &str) {
        let to = match to {
            Recipient::Player(p) => p.name.clone(),
            _ => "console".into(),
        };
        self.sent.push((to, text.to_string()));
    }
    fn broadcast(&mut self, text: &str) {
        self.sent.push(("all".into(), text.to_string()));
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, p: &PlayerRef, t: &str) {
        self.sent.push((format!("bar:{}", p.name), t.to_string()));
    }
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, c: &str) {
        self.ran.push(c.to_string());
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        match uuid {
            "u1" => Some("Steve".into()),
            "u2" => Some("Alex".into()),
            _ => None,
        }
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        [steve(), player("u2", "Alex")]
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve(), player("u2", "Alex")]
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        if level == LogLevel::Error {
            self.errors.push(msg.to_string());
        }
    }
    fn open_menu_info(&mut self, _: &PlayerRef) -> Option<(u64, String, u8)> {
        self.menu.clone()
    }
    fn menu_set(&mut self, _: &PlayerRef, slot: u32, _: &Value) {
        self.slots.push(slot);
    }
    fn close_inventory(&mut self, _: &PlayerRef) {
        self.closed += 1;
        self.menu = None;
    }
    fn give_item(&mut self, _: &PlayerRef, id: &str, _: u32) {
        self.given.push(id.to_string());
    }
    fn inv_remove(&mut self, _: &PlayerRef, id: &str, count: u32) -> u32 {
        self.removed.push((id.to_string(), count));
        count
    }
}

fn load(src: &str) -> Engine {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), src.into())]);
    let errs: Vec<String> = errs
        .iter()
        .filter(|e| !e.warning)
        .map(ToString::to_string)
        .collect();
    assert!(errs.is_empty(), "{}", errs.join("\n"));
    e
}

fn join(body: &str, h: &mut Mock) -> Engine {
    let body: String = body.lines().map(|l| format!("    {l}\n")).collect();
    let mut e = load(&format!("on join:\n{body}"));
    e.fire(EventKind::Join, EventCtx::player(steve()), h);
    assert!(h.errors.is_empty(), "runtime errors: {:?}", h.errors);
    e
}

fn texts(body: &str) -> Vec<String> {
    let mut h = Mock::default();
    join(body, &mut h);
    h.sent.into_iter().map(|s| s.1).collect()
}

fn bad(line: &str) -> bool {
    compile_file("b.carve", &format!("on join:\n    {line}\n")).is_err()
}

#[test]
fn several_variables_at_once() {
    let out = texts(
        "set {_a}, {_b} and {_c} to 5\nremove 1 from {_a} and {_b}\nsend \"%{_a}% %{_b}% %{_c}%\" to player",
    );
    assert_eq!(out, ["4 4 5"]);
    assert!(bad("set {_a} and banana to 5"));
}

#[test]
fn effects_on_every_value_of_a_list() {
    let mut h = Mock::default();
    let mut e = load("command /kit <items>:\n    trigger:\n        give argument to player\n");
    e.run_command("kit", Recipient::Player(steve()), "stone and dirt", &mut h);
    assert_eq!(h.given, ["stone", "dirt"]);
    load("on join:\n    hide player from all players\n    reveal the player to all players\n");
    assert!(bad("hide banana from all players"));
}

#[test]
fn other_words_for_effects() {
    assert_eq!(texts("send message \"a\""), ["a"]);
    assert_eq!(texts("set action bar of player to \"b\""), ["b"]);
    assert_eq!(texts("broadcast \"a \" + name of player"), ["a Steve"]);
    load("on join:\n    wait for 2 ticks\n    wait a tick\n    make server execute command \"say x\"\n");
    load(
        "command /x <player>:\n    trigger:\n        make arg 1 invincible\n        damage player's tool by 3\n",
    );
    assert!(bad("wait for banana"));
    assert!(bad("damage banana by 3"));
}

#[test]
fn radians_become_degrees() {
    let out = texts("set {_v} to round(sin((1 * PI radians) / 2) * 100)\nsend \"%{_v}%\" to player");
    assert_eq!(out, ["100"]);
}

#[test]
fn conditions_in_other_words() {
    let out = texts(
        "set {_l::*} to \"a\" and \"b\"\nif \"a\" is in {_l::*}:\n    send \"in\"\nif \"c\" isn't in {_l::*}:\n    send \"out\"",
    );
    assert_eq!(out, ["in", "out"]);
    assert!(bad("if \"a\" is in banana:\n        send \"x\""));
}

#[test]
fn an_empty_if_keeps_its_else() {
    assert_eq!(texts("if 1 is 2:\nelse:\n    send \"else\""), ["else"]);
    assert!(texts("if 1 is 1:\nelse:\n    send \"else\"").is_empty());
}

#[test]
fn trigger_lines() {
    let e = load(
        "every second in \"world\":\n    stop\nat 6:00 and 21:00 in real time:\n    stop\non player eat:\n    stop\n",
    );
    assert!(e.table().has_event(EventKind::Consume));
    assert!(compile_file("b.carve", "every second in \"nether\":\n    stop\n").is_err());
}

fn click(e: &mut Engine, h: &mut Mock, slot: i32, click: &str) -> bool {
    let mut ctx = EventCtx::player(steve());
    ctx.inv = Some(Box::new(InvClick {
        slot,
        click: click.into(),
        menu: h.menu.clone(),
        ..Default::default()
    }));
    let cancelled = e.fire(EventKind::InventoryClick, ctx, h).cancelled;
    assert!(h.errors.is_empty(), "{:?}", h.errors);
    cancelled
}

#[test]
fn format_slot_makes_buttons_in_the_open_chest() {
    let mut h = Mock {
        menu: Some((0, "Kits".into(), 1)),
        ..Mock::default()
    };
    let mut e = join(
        "set {_n} to \"x\"\nformat slot 1 of player with stone named \"a\" to close then run [send \"%{_n}%\" to player]\nformat slot 2 of player with dirt to be stealable\nloop 2 times:\n    format a gui slot (loop-number + 2) of player with glass to run [send loop-number to player] with \"right\" click",
        &mut h,
    );
    assert_eq!(h.slots, [1, 2, 3, 4]);
    // A button with `"right" click`: a left click does nothing but takes nothing.
    assert!(click(&mut e, &mut h, 4, "left"));
    assert!(h.sent.is_empty());
    assert!(click(&mut e, &mut h, 4, "right"));
    assert_eq!(h.sent.pop().unwrap().1, "2");
    assert!(!click(&mut e, &mut h, 2, "left"), "stealable");
    assert!(!click(&mut e, &mut h, 7, "left"), "not formatted");
    assert!(click(&mut e, &mut h, 1, "left"));
    assert_eq!(h.sent.pop().unwrap().1, "x");
    assert_eq!(h.closed, 1);
    assert!(bad("format slot 1 of player with stone to dance"));
}

#[test]
fn format_slot_without_a_chest_is_a_runtime_error() {
    let mut h = Mock::default();
    let mut e = load("on join:\n    format slot 1 of player with stone\n");
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    assert!(
        h.errors.iter().any(|e| e.contains("no chest open")),
        "{:?}",
        h.errors
    );
}

#[test]
fn items_leave_the_player_a_variable_holds() {
    let mut h = Mock::default();
    join(
        "set {_p} to player\nremove 3 wheat from {_p}\nset {_i} to player's inventory\nremove 2 sugar from {_i}",
        &mut h,
    );
    assert_eq!(h.removed, [("wheat".to_string(), 3), ("sugar".to_string(), 2)]);
}

#[test]
fn a_players_potion_particles_stay_hidden() {
    let warnings = |line: &str| {
        let mut e = Engine::default();
        let (_, errs) = e.load(&[("t.carve".into(), format!("on join:\n    {line}\n"))]);
        errs.len()
    };
    assert_eq!(
        warnings("apply potion of speed 2 without particles to player for 60 seconds"),
        0
    );
    assert_eq!(warnings("apply speed 2 without any particles to player"), 0);
    assert_eq!(
        warnings("apply speed 2 without particles to the last spawned zombie"),
        0
    );
    assert_eq!(warnings("apply instant damage 1 to player without particles"), 0);
    assert_eq!(warnings("apply banana without particles to player"), 1);
}
