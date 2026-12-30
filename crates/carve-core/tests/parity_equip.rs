//! Equippable component values.

use carve_core::compile::EventKind;
use carve_core::equip_values::{self as eq, Equip};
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
fn defaults_and_bytes_round_trip() {
    for id in [
        "diamond_helmet",
        "saddle",
        "elytra",
        "carved_pumpkin",
        "white_carpet",
        "wolf_armor",
    ] {
        let e = Equip::default_of(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(Equip::from_text(&e.to_text()).as_ref(), Some(&e), "{id}");
        assert_eq!(Equip::from_bytes(&e.to_bytes()).as_ref(), Some(&e), "{id}");
    }
    assert!(Equip::default_of("stone").is_none());
    let mut e = Equip::blank();
    e.entities = Some(vec!["minecraft:zombie".into(), "minecraft:pig".into()]);
    e.model = Some("my:model".into());
    assert_eq!(Equip::from_bytes(&e.to_bytes()), Some(e));
    assert!(Equip::from_bytes(&[9, 9]).is_none());
}

#[test]
fn parts_of_a_component_are_read_and_changed_on_a_variable() {
    let out = run(
        r#"
on join:
    set {_i} to diamond helmet
    set {_c} to equippable component of {_i}
    send "%equipment slot of {_c}%|%equip sound of {_i}%|%{_c}'s equipped model id%"
    set the equipment slot of {_i} to chest
    set equip sound of {_i} to "block.note_block.pling"
    set the camera overlay of {_i} to "my:overlay"
    set the equipped model id of {_i} to "my:model"
    set the shear sound of {_i} to "ui.toast.in"
    set allowed entities of {_i} to "zombie" and "pigs"
    send "%equipment slot of {_i}%|%equip sound of {_i}%|%camera overlay of {_i}%|%equipped asset key of {_i}%|%shear sound of {_i}%|%allowed entities of {_i}%"
    reset equip sound of {_i}
    send "%equip sound of {_i}%"
    send "%equipment slot of {_c}%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(
        out[0],
        "head|minecraft:item.armor.equip_diamond|minecraft:diamond"
    );
    assert_eq!(
        out[1],
        "chest|minecraft:block.note_block.pling|my:overlay|my:model|minecraft:ui.toast.in|zombie and pig"
    );
    assert_eq!(out[2..], ["minecraft:item.armor.equip_diamond", "head"]);
}

#[test]
fn flags_are_changed_and_the_conditions_see_it() {
    let out = run(
        r#"
on join:
    set {_i} to diamond helmet
    make {_i} not dispensable
    prevent {_i} from swapping equipment
    make {_i} not lose durability when injured
    allow {_i} to be equipped onto entities
    allow {_i} to be sheared off of entities
    if {_i} can't be dispensed:
        send "a"
    if {_i} can't swap equipment:
        send "b"
    if {_i} won't lose durability:
        send "c"
    if {_i} can be equipped on entities:
        send "d"
    if {_i} can be sheared off:
        send "e"
    allow {_i} to be dispensed
    make {_i} swap equipment
    if {_i} can be dispensed:
        send "f"
    if {_i} can swap equipment:
        send "g"
    block {_i} from being sheared off
    if {_i} can't be sheared off:
        send "h"
"#,
        &mut Mock::default(),
    );
    assert_eq!(out, ["a", "b", "c", "d", "e", "f", "g", "h"]);
}

#[test]
fn a_blank_component_is_built_and_put_on_the_held_item() {
    let mut host = Mock {
        held: Some(("stick".into(), ItemMeta::default())),
        ..Mock::default()
    };
    let out = run(
        r#"
on join:
    set {_c} to a blank equippable component:
        set the equipment slot to chest
        set the equip sound to "block.note_block.pling"
    send "%equipment slot of {_c}%|%{_c}'s equip sound%"
    set the equippable component of player's tool to {_c}
    send "%equipment slot of player's tool%"
    set the camera overlay of player's tool to "my:overlay"
    make player's tool not dispensable
    send "%camera overlay of equippable component of player's tool%"
    set {_copy} to item component copy of player's tool
    send "%equipment slot of {_copy}%"
"#,
        &mut host,
    );
    assert_eq!(
        out,
        [
            "chest|minecraft:block.note_block.pling",
            "chest",
            "my:overlay",
            "chest"
        ]
    );
    let (id, meta) = host.held.expect("held");
    let e = eq::of_item(&id, Some(&meta)).expect("component");
    assert_eq!((e.slot, e.flags & eq::DISPENSABLE), (3, 0));
    assert_eq!(e.equip_sound.as_deref(), Some("minecraft:block.note_block.pling"));
}

#[test]
fn a_stored_component_uses_the_bytes_of_the_server() {
    let e = Equip::blank();
    let bytes = carve_core::sk_items::stored_bytes(eq::KEY, &e.to_text()).expect("bytes");
    assert_eq!(bytes, e.to_bytes());
    assert_eq!(
        carve_core::sk_items::stored_text(eq::KEY, &bytes),
        Some(e.to_text())
    );
}

#[test]
fn a_component_is_a_parameter_type() {
    let out = run(
        r#"
function worn_at(c: equippable component) :: text:
    return equipment slot of {_c}

on join:
    send "%worn_at(equippable component of elytra)%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(out, ["chest"]);
}
