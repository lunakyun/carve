//! Damage source values.

use std::collections::HashMap;

use carve_core::compile::EventKind;
use carve_core::damage_source::{DamageSrc, type_id};
use carve_core::*;

/// Records messages and knows a few players and entities by entity id.
#[derive(Default)]
struct Mock {
    out: Vec<String>,
    online: HashMap<String, String>,
    /// entity id -> (uuid, kind, custom name)
    ents: HashMap<i32, (String, String, Option<String>)>,
    lookups: usize,
    logs: Vec<(LogLevel, String)>,
}

impl Mock {
    fn new() -> Self {
        let mut m = Mock::default();
        m.online.insert("u1".into(), "Steve".into());
        m.online.insert("u2".into(), "Alex".into());
        m.ents.insert(7, ("z7".into(), "zombie".into(), None));
        m.ents
            .insert(8, ("s8".into(), "skeleton".into(), Some("Bones".into())));
        m
    }
    fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.out)
    }
}

impl Host for Mock {
    fn send_message(&mut self, to: &Recipient, text: &str) {
        let who = match to {
            Recipient::Player(p) => p.name.clone(),
            Recipient::Console => "console".into(),
        };
        self.out.push(format!("{who}: {text}"));
    }
    fn broadcast(&mut self, text: &str) {
        self.out.push(format!("all: {text}"));
    }
    fn send_title(&mut self, _p: &PlayerRef, _t: &str, _s: Option<&str>) {}
    fn send_action_bar(&mut self, _p: &PlayerRef, _t: &str) {}
    fn heal(&mut self, _p: &PlayerRef) {}
    fn set_health(&mut self, _p: &PlayerRef, _h: f64) {}
    fn kill(&mut self, _p: &PlayerRef) {}
    fn teleport(&mut self, _p: &PlayerRef, _x: f64, _y: f64, _z: f64) {}
    fn execute_command(&mut self, _c: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        self.online.get(uuid).cloned()
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        self.online
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|(u, n)| PlayerRef {
                uuid: u.clone(),
                name: n.clone(),
            })
    }
    fn has_permission(&mut self, _p: &PlayerRef, _n: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _t: u64, _k: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        self.logs.push((level, msg.to_string()));
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        Vec::new()
    }
    fn entity_by_id(&mut self, id: i32) -> Option<EntityRef> {
        self.lookups += 1;
        self.ents.get(&id).map(|(u, k, _)| EntityRef {
            uuid: u.clone(),
            kind: k.clone(),
        })
    }
    fn entity_name(&mut self, e: &EntityRef) -> Option<String> {
        self.ents.values().find(|(u, _, _)| *u == e.uuid)?.2.clone()
    }
    fn damage_with(&mut self, target: &Value, amount: f64, kind: &str) {
        self.out.push(format!("damage {target} {amount} {kind}"));
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn engine(src: &str) -> Engine {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), src.into())]);
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    e
}

fn run(script: &str, source: Option<DamageSrc>) -> Vec<String> {
    let mut e = engine(script);
    let mut host = Mock::new();
    let mut ctx = EventCtx::player(steve());
    ctx.damage = Some(4.0);
    ctx.damage_source = source.map(Box::new);
    e.fire(EventKind::Damage, ctx, &mut host);
    assert!(host.logs.is_empty(), "{:?}", host.logs);
    host.take()
}

fn arrow() -> DamageSrc {
    let mut s = DamageSrc::new("arrow");
    s.causing = Value::Entity(EntityRef {
        uuid: "s8".into(),
        kind: "skeleton".into(),
    });
    s.direct = Value::Entity(EntityRef {
        uuid: "a1".into(),
        kind: "arrow".into(),
    });
    s.causing_at = Value::Location {
        x: 1.0,
        y: 2.0,
        z: 3.0,
        world: None,
        rot: None,
        block: false,
    };
    s
}

#[test]
fn the_source_of_a_hit_is_read() {
    let out = run(
        r#"
on damage:
    send "%damage type of damage source%|%food exhaustion of event-damage source%"
    set {_s} to the damage source
    send "%{_s}'s damage type%|%source location of {_s}%|%damage location of {_s}%"
    if damage source was indirectly caused:
        send "indirect"
    if {_s} wasn't directly caused:
        send "not direct"
    if damage source does scale damage with difficulty:
        send "scales"
    if damage source doesn't scale damage with difficulty:
        send "no scale"
    if causing entity of {_s} is direct entity of {_s}:
        send "same"
    else:
        send "differ"
"#,
        Some(arrow()),
    );
    let out: Vec<&str> = out.iter().map(String::as_str).collect();
    assert_eq!(out[0], "Steve: arrow|0.1");
    assert!(
        out[1].starts_with("Steve: arrow|") && out[1].contains('1') && out[1].ends_with("<none>"),
        "{}",
        out[1]
    );
    assert_eq!(
        &out[2..],
        [
            "Steve: indirect",
            "Steve: not direct",
            "Steve: scales",
            "Steve: differ"
        ]
    );
}

#[test]
fn a_fall_is_direct_and_does_not_scale_without_a_living_cause() {
    let out = run(
        r#"
on damage:
    if damage source was directly caused:
        send "direct"
    if damage source doesn't scale damage with difficulty:
        send "no scale"
"#,
        Some(DamageSrc::new("fall")),
    );
    assert_eq!(out, ["Steve: direct", "Steve: no scale"]);
}

#[test]
fn a_custom_source_is_built_and_used() {
    let out = run(
        r#"
on damage:
    set {_s} to a custom damage source:
        set the damage type to magic
        set the damage location to location(0, 0, 10)
        send "%damage type of created damage source%"
    send "%food exhaustion of {_s}%|%damage type of {_s}%"
    damage player by 3 hearts using {_s}
    damage player by 1 with a custom damage source with damage type "drowning" as the source
"#,
        None,
    );
    assert_eq!(
        out,
        [
            "Steve: magic",
            "Steve: 0|magic",
            "damage Steve 6 magic",
            "damage Steve 2 drown",
        ]
    );
}

#[test]
fn damage_type_names() {
    assert_eq!(type_id("Player Attack"), Some("player_attack"));
    assert_eq!(type_id("minecraft:lava"), Some("lava"));
    assert_eq!(type_id("drowning"), Some("drown"));
    assert_eq!(type_id("nonsense"), None);
}

#[test]
fn a_damage_source_is_a_parameter_type() {
    let out = run(
        r#"
function kind(s: damage source) :: text:
    return damage type of {_s}

on damage:
    send "%kind(damage source)%"
"#,
        Some(DamageSrc::new("lava")),
    );
    assert_eq!(out, ["Steve: lava"]);
}
