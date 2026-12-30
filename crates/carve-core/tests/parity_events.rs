//! The `acts` module and the later event values: wording and the host calls it makes.

use std::collections::HashMap;

use carve_core::finish::FinOp;
use carve_core::quaternions_protocol::Get;
use carve_core::server_things::SrvOp;
use carve_core::world_effects::FxPos;
use carve_core::*;

const PIG: &str = "00000000-0000-0001-0000-000000000002";
const STEVE: &str = "0000000a-0000-000b-ffff-ffff0000000c";

#[derive(Default)]
struct Mock {
    out: Vec<String>,
    logs: Vec<String>,
    /// Commands, spawns, velocities, sounds and riders, in order.
    ops: Vec<String>,
    gear: HashMap<i64, Value>,
    kind: Option<&'static str>,
    spawned: u32,
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: STEVE.into(),
        name: "Steve".into(),
    }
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
    fn execute_command(&mut self, c: &str) {
        self.ops.push(c.to_string());
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == STEVE).then(|| "Steve".into())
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
        vec![steve()]
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        (name == "Steve").then(steve)
    }
    fn default_world(&mut self) -> Option<String> {
        Some("world".into())
    }
    fn player_location(&mut self, _p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((8.0, 64.0, 9.0, "world".into()))
    }
    fn entity_by_uuid(&mut self, uuid: &str) -> Option<EntityRef> {
        (uuid == PIG).then(|| EntityRef {
            uuid: PIG.into(),
            kind: self.kind.unwrap_or("pig").into(),
        })
    }
    fn entity_location(&mut self, _e: &EntityRef) -> Option<(f64, f64, f64, String)> {
        Some((1.0, 2.0, 3.0, "world".into()))
    }
    fn entity_rotation(&mut self, _e: &EntityRef) -> Option<(f64, f64)> {
        Some((0.0, 0.0))
    }
    fn spawn_entity(&mut self, kind: &str, _at: &FxPos) -> Option<EntityRef> {
        self.spawned += 1;
        self.ops.push(format!("spawn {kind}"));
        Some(EntityRef {
            uuid: format!("s{}", self.spawned),
            kind: kind.into(),
        })
    }
    fn set_entity_velocity(&mut self, e: &EntityRef, v: (f64, f64, f64)) {
        self.ops.push(format!(
            "push {} {:.0} {:.0} {:.0}",
            e.uuid,
            v.0.round() + 0.0,
            v.1.round() + 0.0,
            v.2.round() + 0.0
        ));
    }
    fn play_sound(&mut self, _p: &PlayerRef, id: &str, v: f64, p: f64, _at: Option<(f64, f64, f64)>) {
        self.ops.push(format!("sound {id} {v} {p}"));
    }
    fn equip(&mut self, _p: &PlayerRef, slot: &str, id: &str) {
        let slot = if slot == "armor.feet" { 36 } else { 0 };
        let item = Value::Item {
            id: id.into(),
            count: 1,
            meta: None,
        };
        self.gear.insert(slot, item);
    }
    fn inv_item(&mut self, _p: &PlayerRef, _c: bool, slot: i64) -> Option<Value> {
        self.gear.get(&slot).cloned()
    }
    fn inv_set_item(&mut self, _p: &PlayerRef, _c: bool, slot: i64, item: &Value) {
        self.gear.insert(slot, item.clone());
    }
    fn protocol_get(&mut self, q: Get<'_>) -> Option<Value> {
        match q {
            Get::Passengers(_) => Some(Value::List(vec![Value::Player(steve())])),
            _ => None,
        }
    }
    fn server_op(&mut self, op: SrvOp<'_>) -> Option<Value> {
        match op {
            SrvOp::Fin(FinOp::Passenger(v, r, on)) => {
                self.ops.push(format!("ride {v} {r} {on}"));
                Some(Value::Bool(true))
            }
            SrvOp::Fin(FinOp::Gear(_, slot, new)) => {
                if let Some(v) = new {
                    self.gear.insert(slot, v.clone());
                }
                self.gear.get(&slot).cloned()
            }
            SrvOp::Sound(c) => {
                self.ops.push(format!(
                    "sound {} {} {:?} {}",
                    c.sound,
                    c.category,
                    c.seed,
                    c.from.map_or("-".into(), Value::to_string)
                ));
                Some(Value::Bool(true))
            }
            _ => None,
        }
    }
}

fn run_on(h: &mut Mock, body: &str) {
    let mut e = Engine::new(Variables::default());
    let lines: String = body.lines().map(|l| format!("    {l}\n")).collect();
    let src = format!("on chat:\n    set {{_e}} to entity from uuid \"{PIG}\"\n{lines}");
    let (_, errs) = e.load(&[("t.carve".into(), src)]);
    let errs: Vec<_> = errs.iter().filter(|e| !e.warning).collect();
    assert!(errs.is_empty(), "load errors: {errs:?}\n{body}");
    e.fire(EventKind::Chat, EventCtx::chat(steve(), "hi"), h);
    assert!(h.logs.is_empty(), "{:?}\n{body}", h.logs);
}

fn ops(body: &str) -> Vec<String> {
    let mut h = Mock::default();
    run_on(&mut h, body);
    h.ops
}

fn worn(h: &Mock, slot: i64) -> String {
    h.gear.get(&slot).map_or("-".into(), Value::to_string)
}

#[test]
fn equip_keeps_the_item_and_unequip_takes_it_off() {
    let mut h = Mock::default();
    run_on(
        &mut h,
        "equip player with diamond helmet named \"&aHat\" and iron boots\nequip {_e} with leather leggings and saddle",
    );
    assert!(matches!(h.gear.get(&39), Some(Value::Item { meta: Some(m), .. }) if m.name.is_some()));
    assert_eq!(
        (worn(&h, 36), worn(&h, 37)),
        ("iron boots".into(), "leather leggings".into())
    );
    assert_eq!(worn(&h, 42), "saddle");
    run_on(
        &mut h,
        "unequip diamond helmet and golden boots from player\nunequip gold boots from player",
    );
    assert_eq!((worn(&h, 39), worn(&h, 36)), ("air".into(), "iron boots".into()));
    run_on(&mut h, "unequip player's armour");
    assert_eq!(worn(&h, 36), "air");
    run_on(&mut h, "unequip {_e}'s equipment");
    assert_eq!((worn(&h, 37), worn(&h, 42)), ("air".into(), "air".into()));
}

#[test]
fn riders_of_any_entity() {
    for line in [
        "eject passengers of {_e}",
        "dismount the passenger from {_e}",
        "eject any passengers of {_e}",
    ] {
        assert_eq!(ops(line), ["ride pig Steve false"], "{line}");
    }
    assert_eq!(
        ops("make player ride a saddled pig"),
        [
            "spawn pig",
            "item replace entity s1 saddle with minecraft:saddle",
            "ride pig Steve true"
        ]
    );
    assert_eq!(
        ops("make player ride a pig"),
        ["spawn pig", "ride pig Steve true"]
    );
}

#[test]
fn a_zombie_villager_is_cured_by_the_game() {
    let run = |line: &str| {
        let mut h = Mock {
            kind: Some("zombie_villager"),
            ..Mock::default()
        };
        run_on(&mut h, line);
        h.ops
    };
    let merge = |n: u32| vec![format!("data merge entity {PIG} {{ConversionTime:{n}}}")];
    assert_eq!(run("unzombify {_e}"), merge(1));
    assert_eq!(run("unzombify {_e} after 2 seconds"), merge(40));
    assert_eq!(run("unzombify {_e} in 1 minute"), merge(1200));
    assert!(ops("unzombify {_e}").is_empty());
}

#[test]
fn zombify_updates_the_variable() {
    let mut h = Mock {
        kind: Some("villager"),
        ..Mock::default()
    };
    run_on(&mut h, "zombify {_e}\nsend \"%type of {_e}%\"");
    assert_eq!(h.out, ["zombie_villager"]);
}

#[test]
fn sounds_with_category_seed_and_entity() {
    let cases = [
        (
            "play sound \"a.b\" in jukebox category to player",
            "sound a.b record None -",
        ),
        (
            "play sound \"a.b\" from the block category with volume 2 at player's location",
            "sound a.b block None -",
        ),
        (
            "play sound \"a.b\" with seed 7 to player",
            "sound a.b master Some(7) -",
        ),
        (
            "play sound \"a.b\" with seed 1 in weather category with pitch 2 on {_e} for player",
            "sound a.b weather Some(1) pig",
        ),
        ("play sound \"a.b\" at {_e}", "sound a.b master None pig"),
        ("play sound \"a.b\" to player", "sound a.b 1 1"),
    ];
    for (line, want) in cases {
        assert_eq!(ops(line), [want], "{line}");
    }
    assert_eq!(
        ops("play sounds \"a.b\" and \"c.d\" in music category to player").len(),
        2
    );
}

#[test]
fn shots_have_an_owner_and_a_direction() {
    let own = "data merge entity s1 {Owner:[I;10,11,-1,12]}";
    assert_eq!(
        ops("shoot an arrow from player at speed 2 upwards"),
        ["spawn arrow", "push s1 0 2 0", own]
    );
    assert_eq!(
        ops("shoot an arrow with speed 3 north"),
        ["spawn arrow", "push s1 0 0 -3", own]
    );
    assert_eq!(
        ops("make {_e} shoot a snowball at speed 4"),
        [
            "spawn snowball",
            "push s1 0 0 4",
            "data merge entity s1 {Owner:[I;0,1,0,2]}"
        ]
    );
    assert_eq!(
        ops("shoot a pig from player's location at speed 2 vector(3, 0, 0)"),
        ["spawn pig", "push s1 2 0 0"]
    );
}

#[test]
fn the_shoot_section_runs_for_each_shooter() {
    let mut h = Mock::default();
    run_on(
        &mut h,
        "shoot an arrow at speed 2 up:\n    send \"%type of event-entity%\"\nshoot a pig from all players:\n    send \"%type of event-entity%\"",
    );
    assert_eq!(h.out, ["arrow", "pig"]);
    assert_eq!(h.ops.first().map(String::as_str), Some("spawn arrow"));
    assert!(h.ops.contains(&"push s1 0 2 0".to_string()), "{:?}", h.ops);
}

fn fired(src: &str, fire: impl FnOnce(&mut Engine, &mut Mock)) -> Vec<String> {
    let mut e = Engine::new(Variables::default());
    let (_, errs) = e.load(&[("t.carve".to_string(), src.to_string())]);
    assert!(errs.is_empty(), "{errs:?}");
    let mut h = Mock::default();
    fire(&mut e, &mut h);
    h.out
}

#[test]
fn a_type_in_the_header_filters() {
    use carve_core::EventKind;
    use carve_core::events_blocks_players::ExtEvent;
    let src = "on dispense of a diamond or an arrow:\n    broadcast \"yes\"\non dispensing:\n    broadcast \"any\"\n";
    let out = fired(src, |e, h| {
        for id in ["diamond", "stone"] {
            let mut c = EventCtx::console();
            c.ev = vec![
                Value::None,
                Value::Item {
                    id: id.into(),
                    count: 1,
                    meta: None,
                },
            ];
            e.fire(EventKind::Ext(ExtEvent::Dispense), c, h);
        }
    });
    assert_eq!(out.iter().filter(|o| *o == "yes").count(), 1, "{out:?}");
    assert_eq!(out.iter().filter(|o| *o == "any").count(), 2, "{out:?}");
}

#[test]
fn at_a_time_in_a_world() {
    let src =
        "at 12:00:\n    broadcast \"main\"\nat 12:00 in world \"B\":\n    broadcast \"b %event-world%\"\n";
    let out = fired(src, |e, h| {
        e.fire_at_time("world", true, 5999, 6000, h);
        e.fire_at_time("B", false, 5999, 6000, h);
    });
    assert_eq!(out, ["main", "b B"]);
}

#[test]
fn potion_values_and_loot() {
    let mut h = Mock::default();
    run_on(
        &mut h,
        "set {_p} to infinite potion effect of speed\nif {_p} is infinite:\n    send \"inf\"\nif {_p} has an icon:\n    send \"icon\"\nset {_q} to potion effect of speed of tier 1 without particles for 5 seconds\nif {_q} doesn't have particles:\n    send \"none\"\nif {_q} is not infinite:\n    send \"ends\"\nif an eternity is infinite:\n    send \"ever\"\nif {_e} is lootable:\n    send \"loot\"\nset {_r} to \"epic\" parsed as item rarity\nif {_r} is epic:\n    send \"%{_r}%\"",
    );
    assert_eq!(h.out, ["inf", "icon", "none", "ends", "ever", "loot", "epic"]);
}

#[test]
fn the_projectile_of_a_shot() {
    use carve_core::events_world_vehicles::ExtEvent;
    let src = "on projectile launch:\n    if projectile is an arrow:\n        broadcast \"plain\"\n    if event-projectile is an arrow:\n        broadcast \"%type of event-projectile%\"\n";
    let out = fired(src, |e, h| {
        let mut c = EventCtx::player(steve());
        let arrow = Value::Entity(EntityRef {
            uuid: String::new(),
            kind: "arrow".into(),
        });
        c.args = vec![
            Value::Player(steve()),
            Value::None,
            Value::None,
            arrow,
            Value::None,
        ];
        e.fire(EventKind::WorldVehicles(ExtEvent::Shoot), c, h);
    });
    assert_eq!(out, ["plain", "arrow"]);
}
