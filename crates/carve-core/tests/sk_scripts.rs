//! Items, effects and world forms the way Skript scripts write them.

use std::collections::HashMap;

use carve_core::compile::{EventKind, compile_file};
use carve_core::expr_player_state::PStat;
use carve_core::*;

#[derive(Default)]
struct Mock {
    stats: HashMap<PStat, f64>,
    sent: Vec<String>,
    errors: Vec<String>,
    titles: Vec<String>,
    bars: Vec<String>,
    menu: Option<String>,
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, text: &str) {
        self.sent.push(text.to_string());
    }
    fn broadcast(&mut self, text: &str) {
        self.sent.push(format!("all:{text}"));
    }
    fn send_title(&mut self, _: &PlayerRef, t: &str, s: Option<&str>) {
        self.titles.push(format!("{t}/{}", s.unwrap_or("")));
    }
    fn send_action_bar(&mut self, _: &PlayerRef, t: &str) {
        self.bars.push(t.to_string());
    }
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, _: &str) -> Option<String> {
        Some("Steve".into())
    }
    fn find_player(&mut self, _: &str) -> Option<PlayerRef> {
        None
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
            self.errors.push(msg.to_string());
        }
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve()]
    }
    fn player_location(&mut self, _: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((10.0, 64.0, 20.0, "world".into()))
    }
    fn pstat(&mut self, _: &PlayerRef, s: PStat) -> Option<f64> {
        self.stats.get(&s).copied()
    }
    fn menu_title(&mut self, _: &PlayerRef) -> Option<String> {
        self.menu.clone()
    }
}

fn run_with(body: &str, mut h: Mock) -> Mock {
    let src = format!(
        "on join:\n{}",
        body.lines().map(|l| format!("    {l}\n")).collect::<String>()
    );
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), src)]);
    assert!(
        errs.is_empty(),
        "{}",
        errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
    );
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    assert!(h.errors.is_empty(), "runtime errors: {:?}", h.errors);
    h
}

fn run(body: &str) -> Mock {
    run_with(body, Mock::default())
}

fn eval(expr: &str) -> String {
    run(&format!("set {{_v}} to {expr}\nsend \"%{{_v}}%\" to player"))
        .sent
        .join("|")
}

fn bad(line: &str) -> bool {
    compile_file("b.carve", &format!("on join:\n    {line}\n")).is_err()
}

#[test]
fn item_names_and_counts() {
    assert_eq!(eval("type of book and quill"), "writable book");
    assert_eq!(eval("type of water bottle"), "potion");
    assert_eq!(eval("type of poisonous potato"), "poisonous potato");
    run("set {_n} to 3\nset {_i} to stone\nset {_s} to {_n} of {_i}\nif item amount of {_s} is 3:\n    send \"three\" to player")
        .sent
        .iter()
        .for_each(|s| assert_eq!(s, "three"));
    let h = run("set {_i} to any pickaxe\nif stone pickaxe is {_i}:\n    send \"yes\" to player");
    assert_eq!(h.sent, vec!["yes"]);
    assert!(bad("set {_i} to any banana phone"));
    assert!(bad("set {_i} to water bucket of doom"));
}

#[test]
fn item_changes_on_a_variable() {
    let h = run(
        "set {_i} to diamond sword\nset {_i}'s name to \"Blade\"\nadd \"one\" and \"two\" to lore of {_i}\nsend \"%name of {_i}%\" to player",
    );
    assert_eq!(h.sent, vec!["Blade"]);
}

#[test]
fn model_data_of_any_item() {
    let h = run(
        "set {_i} to stone\nset {_i}'s custom model data to 7\nsend \"%custom model data of {_i}%\" to player",
    );
    assert_eq!(h.sent, vec!["7"]);
    assert!(bad("set {_n} to custom model data of 5"));
}

#[test]
fn directions() {
    assert_eq!(eval("y-coord of (block 1 below player)'s location"), "63");
    assert_eq!(eval("y-coordinate of location 2 above player"), "66");
    assert_eq!(eval("y-coord of location 1.5 above player"), "65.5");
    assert_eq!(eval("z-coord of location 3 blocks south of player"), "23");
    assert_eq!(eval("x-coord of location at (1, 2, 3)"), "1");
    assert_eq!(eval("z-coord of location at (1, 2, 3) in world \"world\""), "3");
    assert_eq!(eval("y-coord of (player's location ~ vector(0, 5, 0))"), "69");
    assert_eq!(
        eval("x-coord of (location of player offset by vector(2, 0, 0))"),
        "12"
    );
    assert!(bad("set {_l} to location 3 sideways of player"));
    assert!(bad("set {_l} to location at (1, 2)"));
}

#[test]
fn coordinates_change() {
    let h = run(
        "set {_l} to location(1, 2, 3)\nadd 4 to y-coord of {_l}\nremove 1 from {_l}'s x-coordinate\nset z-coords of {_l} to 9\nsend \"%x-coord of {_l}% %y-coord of {_l}% %z-coord of {_l}%\" to player",
    );
    assert_eq!(h.sent, vec!["0 6 9"]);
    assert!(bad("add 1 to x-coord of all players"));
}

#[test]
fn metadata_and_inventory_names() {
    let h = run(
        "set metadata \"a\" of player to 1\nsend \"%metadata \"a\" of player%\" to player\nset player's metadata tag \"b\" to \"two\"\nsend \"%player's metadata \"b\"%\" to player",
    );
    assert_eq!(h.sent, vec!["1", "two"]);
    assert_eq!(eval("name of player's inventory"), "Inventory");
    assert_eq!(eval("name of player's current inventory"), "Crafting");
    let mock = Mock {
        menu: Some("Shop".into()),
        ..Mock::default()
    };
    let h = run_with("send \"%player's current inventory's name%\" to player", mock);
    assert_eq!(h.sent, vec!["Shop"]);
}

#[test]
fn message_forms() {
    let h = run("send \"a\" and \"b\" to player\nsend \"c\" to all players");
    assert_eq!(h.sent, vec!["a", "b", "all:c"]);
    let h = run("send title \"T\" with subtitle \"S\" to player\nsend action bar \"bar\" to player");
    assert_eq!(h.titles, vec!["T/S"]);
    assert_eq!(h.bars, vec!["bar"]);
    let h = run("set {_m} to \"a-b-c\"\nreplace all \"-\" and \"c\" with \"+\" in {_m}\nsend {_m} to player");
    assert_eq!(h.sent, vec!["a+b++"]);
}

#[test]
fn health_and_display_wordings() {
    assert!(!bad("set player's maximum health to 30"));
    assert!(!bad("add 2 to maximum health of player"));
    assert!(!bad("spawn text display 1.5 above player"));
    assert!(bad("spawn text display somewhere nice"));
}

#[test]
fn script_aliases() {
    for line in [
        "send \"%player's displayname%\" to player",
        "send \"%displayname of player%\" to player",
    ] {
        assert!(!bad(line), "{line}");
    }
    assert!(!bad("break block at player"));
}

#[test]
fn world_spawn_and_dropped_items() {
    assert!(!bad(
        "set the spawn point of world of player to location of player"
    ));
    assert!(!bad("delete all dropped items"));
    assert!(bad("set the spawn point of player to 5"));
}

#[test]
fn lore_lines_and_custom_nbt() {
    let h = run(
        "set {_b} to \"two\"\nset {_i} to stone with lore \"one\", {_b} and uncolored \"three\"\nsend \"%lore of {_i}%\" to player",
    );
    assert_eq!(h.sent, vec!["one, two and three"]);
    assert!(!bad(
        "set {_n} to string tag \"a\" of custom nbt of player's tool"
    ));
    assert!(bad("set {_n} to custom nbt player's tool"));
}

#[test]
fn nbt_tags_of_the_tool_stay_nbt() {
    assert!(!bad("set int tag \"power\" of nbt of player's tool to 7"));
    assert!(!bad(
        "set string tag \"id;name\" of nbt of player's tool to \"blade\""
    ));
}
