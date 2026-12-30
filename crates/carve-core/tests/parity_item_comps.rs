//! Colour, rarity, banner patterns and fire resistance of items.

use carve_core::compile::EventKind;
use carve_core::item_comps as ic;
use carve_core::item_meta::ItemMeta;
use carve_core::*;

#[derive(Default)]
struct Mock {
    out: Vec<String>,
    held: Option<(String, ItemMeta)>,
    logs: Vec<String>,
}

impl Host for Mock {
    fn send_message(&mut self, _to: &Recipient, text: &str) {
        self.out.push(text.to_string());
    }
    fn broadcast(&mut self, text: &str) {
        self.out.push(text.to_string());
    }
    fn send_title(&mut self, _p: &PlayerRef, _t: &str, _s: Option<&str>) {}
    fn send_action_bar(&mut self, _p: &PlayerRef, _t: &str) {}
    fn heal(&mut self, _p: &PlayerRef) {}
    fn set_health(&mut self, _p: &PlayerRef, _h: f64) {}
    fn kill(&mut self, _p: &PlayerRef) {}
    fn teleport(&mut self, _p: &PlayerRef, _x: f64, _y: f64, _z: f64) {}
    fn execute_command(&mut self, _c: &str) {}
    fn resolve_player(&mut self, _uuid: &str) -> Option<String> {
        Some("Steve".into())
    }
    fn find_player(&mut self, _name: &str) -> Option<PlayerRef> {
        None
    }
    fn has_permission(&mut self, _p: &PlayerRef, _n: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _t: u64, _k: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _level: LogLevel, msg: &str) {
        self.logs.push(msg.to_string());
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        Vec::new()
    }
    fn held_item(&mut self, _p: &PlayerRef) -> Option<(String, u32)> {
        self.held.as_ref().map(|(id, _)| (id.clone(), 1))
    }
    fn held_item_meta(&mut self, _p: &PlayerRef) -> Option<ItemMeta> {
        self.held.as_ref().map(|(_, m)| m.clone())
    }
    fn set_held_item_meta(&mut self, _p: &PlayerRef, m: &ItemMeta) -> bool {
        match &mut self.held {
            Some(h) => {
                h.1 = m.clone();
                true
            }
            None => false,
        }
    }
}

fn run(script: &str, host: &mut Mock) -> Vec<String> {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), script.into())]);
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    let ctx = EventCtx::player(PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    });
    e.fire(EventKind::Join, ctx, host);
    assert!(host.logs.is_empty(), "{:?}", host.logs);
    std::mem::take(&mut host.out)
}

#[test]
fn bytes_round_trip() {
    for (key, text) in [
        (ic::COLOR, "11546150"),
        (ic::RARITY, "\"epic\""),
        (
            ic::PATTERN_KEY,
            "[{pattern:\"minecraft:creeper\",color:\"red\"},{pattern:\"minecraft:flow\",color:\"light_blue\"}]",
        ),
        (ic::RESISTANT, "{types:\"#minecraft:is_fire\"}"),
        (ic::RESISTANT, "{types:[]}"),
    ] {
        let b = ic::to_bytes(key, text).unwrap_or_else(|| panic!("{key} {text}"));
        assert_eq!(ic::from_bytes(key, &b).as_deref(), Some(text), "{key}");
    }
    assert_eq!(ic::to_bytes(ic::COLOR, "255"), Some(vec![0, 0, 0, 255]));
    assert_eq!(ic::to_bytes(ic::RARITY, "\"epic\""), Some(vec![3]));
    assert!(ic::from_bytes(ic::PATTERN_KEY, &[200, 1]).is_none());
}

#[test]
fn colour_and_rarity_of_items() {
    let out = run(
        r##"
on join:
    set {_i} to leather chestplate
    if colour of {_i} is not set:
        send "plain"
    set the color of {_i} to red
    send "%color of {_i}%|%{_i}'s colour%"
    set {_i}'s colour to "#000080"
    send "%colour of {_i}%"
    reset the colour of {_i}
    if colour of {_i} is not set:
        send "reset"
    send "%item rarity of {_i}% %item rarity of enchanted golden apple% %item rarity of elytra%"
    set item rarity of {_i} to "rare"
    send "%{_i}'s item rarity%"
    reset item rarity of {_i}
    send "%item rarity of {_i}%"
"##,
        &mut Mock::default(),
    );
    assert_eq!(out.len(), 7, "{out:?}");
    assert_eq!(out[0], "plain");
    assert_eq!(out[3], "reset");
    assert_eq!(out[4], "common rare epic", "{out:?}");
    assert_eq!(&out[5..], ["rare", "common"]);
}

#[test]
fn banner_patterns_of_an_item() {
    let out = run(
        r#"
on join:
    set {_b} to white banner
    set {_p} to a creeper banner pattern colored red
    send "%{_p}%"
    add {_p} to banner patterns of {_b}
    add a stripe top banner pattern coloured light blue to {_b}'s banner patterns
    send "%banner patterns of {_b}%"
    remove {_p} from the banner patterns of {_b}
    send "%banner patterns of {_b}%"
    set banner patterns of {_b} to {_p}
    send "%banner patterns of {_b}%"
    clear banner patterns of {_b}
    send "%size of banner patterns of {_b}%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(
        out,
        [
            "red creeper banner pattern",
            "red creeper banner pattern and light blue stripe top banner pattern",
            "light blue stripe top banner pattern",
            "red creeper banner pattern",
            "0"
        ]
    );
}

#[test]
fn held_items_and_fire_resistance() {
    let mut mock = Mock {
        held: Some(("leather_boots".into(), ItemMeta::default())),
        ..Mock::default()
    };
    run(
        r#"
on join:
    set colour of player's tool to blue
    set item rarity of player's tool to "uncommon"
    send "%item rarity of player's tool%"
    reset item rarity of player's tool
"#,
        &mut mock,
    );
    let comps = |m: &Mock| m.held.as_ref().map(|h| h.1.comps.clone()).unwrap_or_default();
    assert_eq!(comps(&mock), [(ic::COLOR.to_string(), "3949738".to_string())]);
    run(
        r#"
on join:
    reset colour of player's tool
"#,
        &mut mock,
    );
    assert!(comps(&mock).is_empty());
    run(
        r#"
on join:
    set {_a} to netherite sword without fire resistance
    set {_b} to fire resistant stone
    set {_c} to stick with fire resistance
"#,
        &mut Mock::default(),
    );
}

#[test]
fn parameter_types() {
    let out = run(
        r#"
function show(p: banner pattern, r: item rarity, f: firework effect) :: text:
    return "%{_p}%, %{_r}%, %{_f}%"

on join:
    send show(a globe banner pattern colored black, item rarity of nether star, star firework colored red)
"#,
        &mut Mock::default(),
    );
    assert_eq!(out.len(), 1);
    assert!(
        out[0].starts_with("black globe banner pattern, rare, "),
        "{out:?}"
    );
}
