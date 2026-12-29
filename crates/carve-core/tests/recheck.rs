//! Syntax rechecked on Pumpkin 0.3.1 (`carve_core::recheck`).

use carve_core::compile::EventKind;
use carve_core::events_blocks_players::ExtEvent;
use carve_core::recheck::Call;
use carve_core::value::{EntityRef, Value};
use carve_core::world_effects::FxPos;
use carve_core::*;

#[derive(Default)]
struct Mock {
    calls: Vec<String>,
    msgs: Vec<String>,
    logs: Vec<(LogLevel, String)>,
    ents: u32,
}

impl Host for Mock {
    fn send_message(&mut self, _to: &Recipient, text: &str) {
        self.msgs.push(text.to_string());
    }
    fn broadcast(&mut self, text: &str) {
        self.msgs.push(text.to_string());
    }
    fn send_title(&mut self, _p: &PlayerRef, _t: &str, _s: Option<&str>) {}
    fn send_action_bar(&mut self, _p: &PlayerRef, _t: &str) {}
    fn heal(&mut self, _p: &PlayerRef) {}
    fn set_health(&mut self, _p: &PlayerRef, _h: f64) {}
    fn kill(&mut self, _p: &PlayerRef) {}
    fn teleport(&mut self, _p: &PlayerRef, _x: f64, _y: f64, _z: f64) {}
    fn execute_command(&mut self, _c: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == "u1").then(|| "Steve".into())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case("steve").then(steve)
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
    fn spawn_entity(&mut self, kind: &str, _at: &FxPos) -> Option<EntityRef> {
        self.ents += 1;
        Some(EntityRef {
            uuid: format!("e{}", self.ents),
            kind: kind.to_string(),
        })
    }
    fn entity_rotation(&mut self, _e: &EntityRef) -> Option<(f64, f64)> {
        Some((90.0, 0.0))
    }
    fn recheck(&mut self, call: Call<'_>) -> Value {
        self.calls.push(format!("{call:?}"));
        match call {
            Call::HasTag(_, tag) => Value::Bool(tag == "vip"),
            Call::LastDamage(_) => Value::Num(3.0),
            _ => Value::Bool(true),
        }
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn load(src: &str) -> Engine {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("test.carve".into(), src.to_string())]);
    assert!(
        errs.is_empty(),
        "errors: {}",
        errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
    );
    e
}

fn run(body: &str) -> Mock {
    let lines: String = body.lines().map(|l| format!("    {l}\n")).collect();
    let mut e = load(&format!("on join:\n{lines}"));
    let mut h = Mock::default();
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    let errors: Vec<_> = h.logs.iter().filter(|(l, _)| *l == LogLevel::Error).collect();
    assert!(errors.is_empty(), "runtime errors: {errors:?}");
    h
}

/// Each line makes one host call whose text holds the given words.
fn calls(body: &str, want: &[&str]) {
    let h = run(body);
    assert_eq!(h.calls.len(), want.len(), "{:#?}", h.calls);
    for (got, want) in h.calls.iter().zip(want) {
        assert!(got.contains(want), "{got} lacks {want}");
    }
}

#[test]
fn block_effects() {
    calls(
        "update location(1, 2, 3) as \"stone\" without physics updates\nenable pvp\ndisable PVP in \"world\"\nring block at location(1, 2, 3) from the north\nmake player ring block at location(1, 2, 3)",
        &[
            "physics: false",
            "Pvp(None, true)",
            "Pvp(Some(\"world\"), false)",
            "side: Some(\"north\")",
            "side: None",
        ],
    );
}

#[test]
fn furnace_beacon_and_hotbar() {
    calls(
        "set {_b} to location(1, 2, 3)\nset {_b}'s fuel slot to coal\ndelete output slot of location(1, 2, 3)\nset primary beacon effect of location(1, 2, 3) to \"speed\"\nset player's selected hotbar slot to 4",
        &[
            "SlotSet((1.0, 2.0, 3.0, None), 1, Some(",
            "SlotSet((1.0, 2.0, 3.0, None), 2, None)",
            "effect: Some(\"speed\")",
            "SetHotbar(",
        ],
    );
}

#[test]
fn entities() {
    calls(
        "spawn an interaction at location(1, 2, 3)\nset {e} to last spawned entity\nset interaction width of {e} to 2\nset {e}'s item display transform to \"first person left handed\"\nmake {e} left handed\nset {d} to last damage of {e}\nset last damage of {e} to 5\nset {f} to facing of {e}\nforbid {e} from picking up items",
        &[
            "InteractionSet(",
            "\"firstperson_lefthand\"",
            "Handed(",
            "LastDamage(",
            "SetLastDamage(",
        ],
    );
}

#[test]
fn facing_of_an_entity() {
    let h = run("spawn a cow at location(1, 2, 3)\nsend facing of last spawned entity");
    assert_eq!(h.msgs, vec!["west"]);
}

#[test]
fn scoreboard_tags() {
    let h = run(
        "if player has the scoreboard tag \"vip\":\n    send \"a\"\nif player doesn't have scoreboard tag \"x\":\n    send \"b\"\nif player has scoreboard tags \"vip\" and \"x\":\n    send \"c\"",
    );
    assert_eq!(h.msgs, vec!["a", "b"]);
}

#[test]
fn game_effects() {
    calls(
        "play stone break effect at location(1, 2, 3)\nplay bone meal effect with 20 particles at location(1, 2, 3)\nplay black smoke effect in direction north at location(1, 2, 3) to player\nplay composter fill success sound at location(1, 2, 3)",
        &["id: 2014", "Num(20)", "Num(2)", "id: 1500"],
    );
}

#[test]
fn quaternions_turn() {
    let h = run(
        "set {_q} to quaternion(1, 0, 0, 0)\nrotate {_q} around the local y-axis by 180\nsend \"%{_q}%\"",
    );
    assert_eq!(h.msgs, vec!["w: 0, x: 0, y: 1, z: 0"]);
    run(
        "set {_q} to quaternion(1, 0, 0, 0)\nrotate {_q} around the y axis by 90\nrotate {_q} by x 10, y 20 and z 30",
    );
}

#[test]
fn events_parse() {
    let e = load(
        "on stop using item:\n    stop\non player end item use:\n    stop\non stonecutting:\n    cancel event\non non-existent command:\n    set the unknown command message to \"x\"",
    );
    for ev in [
        ExtEvent::StopUsing,
        ExtEvent::Stonecutting,
        ExtEvent::UnknownCommand,
    ] {
        assert!(e.table().has_event(EventKind::Ext(ev)), "{}", ev.name());
    }
}

#[test]
fn unknown_command_message_is_kept() {
    let mut e = load("on unknown command:\n    set the unknown command message to \"no /%event-text%\"");
    let mut ctx = EventCtx::player(steve());
    ctx.ev = vec![Value::Text("foo".into())];
    e.fire(
        EventKind::Ext(ExtEvent::UnknownCommand),
        ctx,
        &mut Mock::default(),
    );
    assert_eq!(e.recheck.unknown_message.as_deref(), Some("no /foo"));
}
