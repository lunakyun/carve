//! `event-inventory` for windows Carve did not open.

use carve_core::events_game::Ev;
use carve_core::inventories::InvClick;
use carve_core::windows::Window;
use carve_core::*;

#[derive(Default)]
struct H {
    msgs: Vec<String>,
    calls: Vec<String>,
    /// What the chest block holds, and what the player holds.
    chest: Vec<(u32, &'static str, u32)>,
    own: Vec<(i64, &'static str, u32)>,
    open: Option<Window>,
}

impl Host for H {
    fn send_message(&mut self, _: &Recipient, text: &str) {
        self.msgs.push(text.into());
    }
    fn broadcast(&mut self, text: &str) {
        self.msgs.push(text.into());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, _: &str) -> Option<String> {
        Some("Steve".into())
    }
    fn find_player(&mut self, _: &str) -> Option<PlayerRef> {
        Some(steve())
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve()]
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        if level == LogLevel::Error {
            self.msgs.push(format!("ERROR {msg}"));
        }
    }
    fn open_window(&mut self, _: &PlayerRef) -> Option<Window> {
        self.open.clone()
    }
    fn window_get(&mut self, _: &PlayerRef, w: &Window, slot: u32) -> Option<Value> {
        let found = if w.is_player() {
            self.own
                .iter()
                .find(|s| s.0 == i64::from(slot))
                .map(|s| (s.1, s.2))
        } else {
            self.chest.iter().find(|s| s.0 == slot).map(|s| (s.1, s.2))
        };
        found.map(|(id, count)| Value::Item {
            id: id.into(),
            count,
            meta: None,
        })
    }
    fn window_set(&mut self, _: &PlayerRef, w: &Window, slot: u32, item: &Value) {
        self.calls.push(format!("set {} {slot} {item}", w.kind));
    }
    fn inv_get(&mut self, _: &PlayerRef, current: bool, slot: i64) -> Option<(String, u32)> {
        let found = if current {
            self.chest
                .iter()
                .find(|s| i64::from(s.0) == slot)
                .map(|s| (s.1, s.2))
        } else {
            self.own.iter().find(|s| s.0 == slot).map(|s| (s.1, s.2))
        };
        found.map(|(id, n)| (id.to_string(), n))
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn engine(event: &str, body: &str) -> Engine {
    let mut e = Engine::default();
    let body: String = body.lines().map(|l| format!("    {l}\n")).collect();
    let (_, errs) = e.load(&[("t.carve".into(), format!("on {event}:\n{body}"))]);
    assert!(errs.is_empty(), "{errs:?}");
    e
}

fn ctx(window: Option<Window>, slot: i32) -> EventCtx {
    let mut c = EventCtx::player(steve());
    c.inv = Some(Box::new(InvClick {
        slot,
        ..InvClick::default()
    }));
    c.window = window.map(Box::new);
    c
}

fn chest() -> Window {
    Window::of("chest", Some((1, 2, 3, Some("world".into()))))
}

fn click(body: &str, window: Window, slot: i32) -> (Vec<String>, H) {
    let mut e = engine("inventory click", body);
    let mut h = H {
        chest: vec![(2, "diamond", 3)],
        own: vec![(0, "stone", 5)],
        ..H::default()
    };
    e.fire(EventKind::InventoryClick, ctx(Some(window), slot), &mut h);
    (std::mem::take(&mut h.msgs), h)
}

#[test]
fn name_type_holder_and_slots() {
    let body = "send name of event-inventory to player\nsend type of event-inventory to player\nif type of event-inventory is a chest inventory:\n    send \"is chest\" to player\nif type of event-inventory is not furnace:\n    send \"not furnace\" to player\nsend \"%location of holder of event-inventory%\" to player\nsend \"%slot 2 of event-inventory%\" to player\nif event-inventory contains 3 diamonds:\n    send \"has\" to player\nset slot 4 of event-inventory to stone\nif event-inventory is player's inventory:\n    send \"own\" to player";
    let (msgs, h) = click(body, chest(), 2);
    assert_eq!(
        msgs,
        [
            "Chest",
            "chest",
            "is chest",
            "not furnace",
            "x: 1, y: 2, z: 3 in 'world'",
            "3 diamond",
            "has"
        ]
    );
    assert_eq!(h.calls, ["set chest 4 stone"]);
}

#[test]
fn the_clicked_slot_is_in_the_window_or_in_the_player_inventory() {
    let body = "send type of clicked inventory to player\nif clicked inventory is player's inventory:\n    send \"bottom\" to player\nif clicked inventory is event-inventory:\n    send \"top\" to player";
    assert_eq!(click(body, chest(), 26).0, ["chest", "top"]);
    assert_eq!(click(body, chest(), 27).0, ["player", "bottom"]);
    let hopper = Window::of("hopper", None);
    assert_eq!(click(body, hopper, 5).0, ["player", "bottom"]);
    assert_eq!(click(body, chest(), -999).0, ["<none>"]);
}

#[test]
fn the_players_own_inventory() {
    let body = "if event-inventory is player's inventory:\n    send \"own\" to player\nsend \"%slot 0 of event-inventory% %holder of event-inventory%\" to player\nloop items in event-inventory:\n    send \"%loop-value%\" to player";
    let (msgs, _) = click(body, Window::of("player", None), 40);
    assert_eq!(msgs, ["own", "5 stone Steve", "5 stone"]);
}

#[test]
fn an_unknown_window_is_none() {
    let mut e = engine("inventory click", "send \"%event-inventory%\" to player");
    let mut h = H::default();
    e.fire(EventKind::InventoryClick, ctx(None, 1), &mut h);
    assert_eq!(h.msgs, ["<none>"]);
}

#[test]
fn open_and_close_have_it_too_and_open_can_be_cancelled() {
    let mut e = engine(
        "inventory open",
        "if type of event-inventory is chest:\n    cancel event",
    );
    let mut h = H::default();
    let out = e.fire(EventKind::Game(Ev::InvOpen), ctx(Some(chest()), -1), &mut h);
    assert!(out.cancelled);
    let out = e.fire(
        EventKind::Game(Ev::InvOpen),
        ctx(Some(Window::of("furnace", None)), -1),
        &mut h,
    );
    assert!(!out.cancelled);
    let mut e = engine("inventory close", "send name of event-inventory to player");
    e.fire(
        EventKind::InventoryClose,
        ctx(Some(Window::of("furnace", None)), -1),
        &mut h,
    );
    assert_eq!(h.msgs, ["Furnace"]);
}

#[test]
fn the_current_inventory_of_a_player() {
    let mut e = engine(
        "join",
        "send type of {_none} to player\nset {_i} to player's current inventory\nsend \"%{_i}%\" to player\nsend \"%slot 2 of {_i}%\" to player\nset {_o} to inventory of player\nif {_o} is player's inventory:\n    send \"own\" to player",
    );
    let mut h = H {
        open: Some(chest()),
        chest: vec![(2, "diamond", 1)],
        ..H::default()
    };
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    assert_eq!(
        h.msgs,
        ["<none>", "chest inventory named \"Chest\"", "diamond", "own"]
    );
}

#[test]
fn slot_of_a_players_inventory_still_loads_everywhere() {
    for line in [
        "set {_x} to slot 3 of player's current inventory",
        "send \"%slot 3 of player's current inventory%\" to player",
        "send \"%slot {_n} of player's current inventory%\" to player",
        "send \"%slot 1 of inventory of player%\" to player",
        "add diamond to player's inventory",
        "if player's inventory contains diamond:\n        stop",
        "loop items in player's inventory:\n        stop",
        "send \"%name of current inventory of player%\" to player",
    ] {
        let src = format!("command /t <integer>:\n    trigger:\n        set {{_n}} to 1\n        {line}\n");
        let mut e = Engine::default();
        let (_, errs) = e.load(&[("t.carve".into(), src)]);
        assert!(errs.is_empty(), "{line}: {errs:?}");
    }
}
