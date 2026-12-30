//! Syntax that was "not built yet" on the parity page (`parity`).

use carve_core::block_ops::BlockPos;
use carve_core::compile::EventKind;
use carve_core::events_blocks_players::ExtEvent;
use carve_core::events_game::{Ev, make_ctx};
use carve_core::events_player_server::PlayerServerEvent;
use carve_core::events_world_vehicles::{self as wv, ExtEvent as WorldEv};
use carve_core::parity::{self, Firework, HostOp, SlotEdit, fireworks_bytes, humidity};
use carve_core::skbee_nbt::{Compound, Tag};
use carve_core::world_effects::FxPos;
use carve_core::*;

#[derive(Default)]
struct Mock {
    msgs: Vec<String>,
    commands: Vec<String>,
    ops: Vec<HostOp>,
    calls: Vec<String>,
    logs: Vec<(LogLevel, String)>,
    /// Block id answered for every position.
    block: String,
    nbt: Vec<u8>,
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, text: &str) {
        self.msgs.push(text.to_string());
    }
    fn broadcast(&mut self, m: &str) {
        self.msgs.push(m.to_string());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, x: f64, y: f64, z: f64) {
        self.calls.push(format!("tp {x} {y} {z}"));
    }
    fn teleport_facing(&mut self, _: &PlayerRef, at: (f64, f64, f64), _: Option<&str>, rot: (f32, f32)) {
        self.calls.push(format!(
            "tp {} {} {} facing {} {}",
            at.0, at.1, at.2, rot.0, rot.1
        ));
    }
    fn execute_command(&mut self, c: &str) {
        self.commands.push(c.to_string());
    }
    fn resolve_player(&mut self, _: &str) -> Option<String> {
        Some("Steve".into())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case("steve").then(steve)
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        self.logs.push((level, msg.to_string()));
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve()]
    }
    fn player_location(&mut self, _: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((0.5, 64.0, 0.5, "world".into()))
    }
    fn eye_location(&mut self, _: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((0.0, 65.0, 0.0, "world".into()))
    }
    fn default_world(&mut self) -> Option<String> {
        Some("world".into())
    }
    fn block_type(&mut self, _: &BlockPos) -> Option<String> {
        Some(self.block.clone())
    }
    fn block_entity_nbt(&mut self, _: &str, _: i32, _: i32, _: i32) -> Option<Vec<u8>> {
        Some(self.nbt.clone())
    }
    fn biome_at(&mut self, _: &str, _: i32, _: i32, _: i32) -> Option<String> {
        Some("minecraft:jungle".into())
    }
    fn spawn_entity(&mut self, kind: &str, at: &FxPos) -> Option<EntityRef> {
        self.calls
            .push(format!("spawn {kind} {} {} {}", at.x, at.y, at.z));
        Some(EntityRef {
            uuid: COW.into(),
            kind: kind.into(),
        })
    }
    fn entity_location(&mut self, _: &EntityRef) -> Option<(f64, f64, f64, String)> {
        Some((0.0, 64.0, 0.0, "world".into()))
    }
    fn entity_remove(&mut self, e: &EntityRef) {
        self.calls.push(format!("remove {}", e.kind));
    }
    fn parity(&mut self, op: HostOp) -> Result<Value, String> {
        let answer = match &op {
            HostOp::Rotation(_, _, None) => Value::Quaternion {
                w: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            HostOp::Login(_, first) => Value::Date(if *first { 0 } else { 86_400_000 }),
            _ => Value::Bool(true),
        };
        self.ops.push(op);
        Ok(answer)
    }
}

const COW: &str = "00000001-0000-0000-0000-00000000000a";

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "00000001-0000-0000-0000-000000000002".into(),
        name: "Steve".into(),
    }
}

fn load(src: &str) -> Engine {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".to_string(), src.to_string())]);
    assert!(
        errs.is_empty(),
        "errors: {:?}",
        errs.iter().map(|e| e.to_string()).collect::<Vec<_>>()
    );
    e
}

fn errors(src: &str) -> String {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".to_string(), src.to_string())]);
    errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
}

fn body(lines: &str) -> String {
    lines.lines().map(|l| format!("    {l}\n")).collect()
}

fn no_errors(h: &Mock) {
    assert!(
        h.logs.iter().all(|(l, _)| *l != LogLevel::Error),
        "runtime errors: {:?}",
        h.logs
    );
}

fn run(lines: &str, mut h: Mock) -> Mock {
    let mut e = load(&format!("on join:\n{}", body(lines)));
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    no_errors(&h);
    h
}

fn join(lines: &str) -> Mock {
    run(lines, Mock::default())
}

fn block(id: &str, nbt: &Compound) -> Mock {
    Mock {
        block: id.into(),
        nbt: nbt.to_bytes().unwrap(),
        ..Mock::default()
    }
}

fn written(h: &Mock) -> Compound {
    let bytes = h
        .ops
        .iter()
        .rev()
        .find_map(|o| match o {
            HostOp::BlockNbt(_, b) => Some(b.clone()),
            _ => None,
        })
        .expect("no block data written");
    Compound::from_bytes(&bytes).unwrap()
}

#[test]
fn patterns_compile() {
    assert!(parity::check_patterns().unwrap() >= 15);
}

#[test]
fn command_blocks_and_lids() {
    let h = join(
        "make command block at location(1, 64, 2) conditional\n\
         make command block at location(1, 64, 2) unconditional\n\
         open lid of location(3, 64, 3)\n\
         close location(3, 64, 3)'s lid",
    );
    let kinds: Vec<(bool, bool)> = h
        .ops
        .iter()
        .map(|o| match o {
            HostOp::Conditional(_, on) => (true, *on),
            HostOp::Lid(_, open) => (false, *open),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [(true, true), (true, false), (false, true), (false, false)]
    );
}

#[test]
fn repair_and_fire_resistance() {
    let h = join(
        "repair player's tool\n\
         repair player's helmet by 5\n\
         make player's off hand item fire resistant\n\
         make player's boots not fire resistant",
    );
    let p = steve();
    assert_eq!(
        h.ops,
        [
            HostOp::Slot(p.clone(), 0, SlotEdit::Repair(None)),
            HostOp::Slot(p.clone(), 2, SlotEdit::Repair(Some(5))),
            HostOp::Slot(p.clone(), 1, SlotEdit::FireResistant(true)),
            HostOp::Slot(p, 5, SlotEdit::FireResistant(false)),
        ]
    );
    let h = join("set {_i} to netherite sword\nmake {_i} not fire resistant\nsend \"ok %{_i}%\"");
    assert_eq!(h.msgs, ["ok netherite sword"]);
}

#[test]
fn loot_is_generated_with_the_loot_command() {
    let h = join(
        "generate loot of \"chests/simple_dungeon\" in location(1, 64, 2)\n\
         generate the loot of loot table \"chests/end_city_treasure\" using loot context at player in player's inventory",
    );
    assert_eq!(
        h.commands,
        [
            "loot insert 1 64 2 loot chests/simple_dungeon",
            "loot give Steve loot chests/end_city_treasure",
        ]
    );
}

#[test]
fn server_list_and_eggs() {
    let mut e = load("on server list ping:\n    hide player from the server list");
    let mut h = Mock::default();
    let out = e.fire(
        EventKind::WorldVehicles(WorldEv::ServerListPing),
        wv::ctx(
            None,
            vec![Value::Text("motd".into()), Value::Num(20.0), Value::Num(3.0)],
        ),
        &mut h,
    );
    no_errors(&h);
    // Nobody to hide without a player; a list hides each once.
    assert!(out.cancelled.eq(&false));
    let mut e = load(
        "on server list ping:\n    hide \"steve\" parsed as player's info on server list\n    send \"%players%\" to console",
    );
    e.fire(
        EventKind::WorldVehicles(WorldEv::ServerListPing),
        wv::ctx(
            None,
            vec![Value::Text("m".into()), Value::Num(20.0), Value::Num(3.0)],
        ),
        &mut h,
    );
    assert!(errors("on join:\n    hide player from the server list").contains("server list ping"));
    assert!(errors("on join:\n    make the egg hatch").contains("egg throw"));
    load("on egg throw:\n    make the egg hatch\n    make egg not hatch");
}

#[test]
fn hives_store_and_release_bees() {
    let mut empty = Compound::default();
    empty.insert("id".into(), Tag::Str("minecraft:beehive".into()));
    let h = run(
        "spawn a bee\nadd last spawned entity into the entity storage of location(0, 64, 0)",
        block("beehive", &empty),
    );
    let nbt = written(&h);
    assert!(matches!(nbt.get("bees"), Some(Tag::List(l)) if l.len() == 1));
    assert_eq!(h.calls.last().unwrap(), "remove bee");

    let h = run(
        "release the stored entities of location(0, 64, 0) for 1 minute",
        block("beehive", &nbt),
    );
    assert!(matches!(written(&h).get("bees"), Some(Tag::List(l)) if l.is_empty()));
    assert_eq!(h.calls, ["spawn bee 0.5 65 0.5"]);
}

#[test]
fn furnace_times() {
    let mut nbt = Compound::default();
    nbt.insert("cooking_time_spent".into(), Tag::Short(40));
    nbt.insert("cooking_total_time".into(), Tag::Short(200));
    let h = run(
        "set {_b} to location(0, 64, 0)\n\
         send \"%cook time of {_b}% / %{_b}'s total cook time%\"\n\
         add 1 second to the furnace cook time of {_b}",
        block("furnace", &nbt),
    );
    assert_eq!(h.msgs, ["2 seconds / 10 seconds"]);
    assert!(matches!(
        written(&h).get("cooking_time_spent"),
        Some(Tag::Short(60))
    ));
    let h = run(
        "set fuel burn time of location(0, 64, 0) to 5 seconds",
        block("smoker", &nbt),
    );
    let out = written(&h);
    assert!(matches!(out.get("lit_time_remaining"), Some(Tag::Short(100))));
    assert!(matches!(out.get("lit_total_time"), Some(Tag::Short(100))));
}

#[test]
fn humidity_and_facing_and_logins() {
    let h = join(
        "send \"%humidity of player's location%\"\n\
         send \"%location(0, 64, 0)'s humidity%\"\n\
         set {_l} to location(1, 70, 1) with yaw 90 and pitch 10\n\
         send \"%yaw of {_l}% %pitch of {_l}%\"\n\
         teleport player to {_l}\n\
         teleport player to location(2, 70, 2) with a pitch of -45\n\
         send \"%first login of player%|%player's last login%\"",
    );
    assert_eq!(h.msgs[..3], ["0.9", "0.9", "90 10"]);
    assert_eq!(h.calls, ["tp 1 70 1 facing 90 10", "tp 2 70 2 facing 0 -45"]);
    assert!(h.msgs[3].contains("1970"), "{}", h.msgs[3]);
    assert!(parity::uses_logins());
    assert_eq!(humidity("minecraft:desert"), 0.0);
}

#[test]
fn despawn_play_dead_poison_and_effects() {
    let h = join(
        "spawn a cow\n\
         set {_c} to last spawned entity\n\
         poison {_c} for 3 seconds\n\
         cure {_c} of poison\n\
         make {_c} start playing dead\n\
         play bone meal at {_c}\n\
         show love hearts on {_c}\n\
         play dispenser smoke effect at player's location",
    );
    assert_eq!(
        h.commands,
        [
            format!("effect give {COW} poison 3"),
            format!("effect clear {COW} poison"),
        ]
    );
    // A cow cannot play dead.
    assert!(h.logs.iter().any(|(_, m)| m.contains("axolotls")));
    assert!(matches!(h.ops[0], HostOp::WorldEvent(_, 1505, 15)), "{:?}", h.ops);
    assert!(matches!(h.ops[1], HostOp::Status(_, "in-love-hearts")));
    assert!(matches!(h.ops[2], HostOp::WorldEvent(_, 2000, 1)));
    let h = join("spawn an axolotl\nforce last spawned entity to play dead\nspawn a armor stand");
    assert!(matches!(h.ops[..], [HostOp::PlayDead(_, true)]));
    let h = join(
        "spawn an item\nprevent last spawned entity from naturally despawning\n\
         allow natural despawning of last spawned entity",
    );
    assert_eq!(
        h.commands,
        [
            format!("data merge entity {COW} {{Age:-32768s}}"),
            format!("data merge entity {COW} {{Age:0s}}"),
        ]
    );
}

#[test]
fn custom_tags() {
    let h = join(
        "register a custom item tag named \"weapons\" using diamond sword and stick\n\
         if diamond sword is tagged as \"skript:weapons\":\n    send \"yes\"\n\
         if dirt is not tagged with \"weapons\":\n    send \"no dirt\"",
    );
    assert_eq!(h.msgs, ["yes", "no dirt"]);
}

#[test]
fn functions_by_name() {
    let mut e = load(
        "function greet(who: text, n: number):\n    send \"%{_who}% %{_n}%\" to console\n\
         on join:\n    set {_f} to \"greet\"\n    run function {_f} with arguments \"hi\" and 3\n    send \"after\"",
    );
    let mut h = Mock::default();
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    no_errors(&h);
    assert_eq!(h.msgs, ["hi 3", "after"]);
    let mut e = load("on join:\n    execute function \"nope\"");
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    assert!(h.logs.iter().any(|(_, m)| m.contains("no function named 'nope'")));
}

#[test]
fn books_rotation_and_fireworks() {
    let h = join(
        "open book of player's tool to player\n\
         open book written book to player\n\
         spawn a cow\n\
         set {_q} to left transformation rotation of last spawned entity\n\
         set left rotation of last spawned entity to {_q}\n\
         reset last spawned entity's right rotation\n\
         set {_e} to trailing flickering star firework colored red and blue fading to white\n\
         add {_e} to firework effects of player's tool\n\
         send \"%{_e}%\"",
    );
    assert!(matches!(h.ops[0], HostOp::OpenHeld(_, _, 0)));
    assert!(matches!(h.ops[1], HostOp::OpenBook(..)));
    assert!(matches!(h.ops[2], HostOp::Rotation(_, true, None)));
    assert!(matches!(h.ops[3], HostOp::Rotation(_, true, Some(q)) if q == [0.0, 0.0, 0.0, 1.0]));
    assert!(matches!(h.ops[4], HostOp::Rotation(_, false, Some(_))));
    let HostOp::Fireworks(_, 0, f) = &h.ops[5] else {
        panic!("{:?}", h.ops)
    };
    assert_eq!(f[0].shape, "star");
    assert_eq!((f[0].colors.len(), f[0].fade.len()), (2, 1));
    assert!(f[0].trail && f[0].flicker);
    assert_eq!(h.msgs, ["flickering trailing star firework effect"]);
    // The older book effect still means the held book.
    load("on join:\n    open book to player\n    open the book in main hand to player");
}

#[test]
fn firework_component_bytes() {
    let f = Firework {
        shape: "burst",
        colors: vec![(1, 2, 3)],
        fade: vec![],
        flicker: true,
        trail: false,
    };
    let one = fireworks_bytes(None, std::slice::from_ref(&f));
    assert_eq!(one, [1, 1, 4, 1, 0, 1, 2, 3, 0, 0, 1]);
    let two = fireworks_bytes(Some(&one), &[f]);
    assert_eq!(two[..2], [1, 2]);
    assert_eq!(two.len(), 2 + 9 * 2);
}

#[test]
fn block_states_before_and_after() {
    let src = "on grow:\n    send \"%former state of event-block% > %event-block after the event%\" to console\n\
               on entity change block:\n    send \"%the future state of the block%\" to console";
    let mut e = load(src);
    let mut h = Mock::default();
    let ctx = make_ctx(Ev::Grow, None, &[1.0, 64.0, -3.0], &["wheat", "wheat_2"], &[]);
    e.fire(EventKind::Game(Ev::Grow), ctx, &mut h);
    no_errors(&h);
    assert_eq!(h.msgs, ["wheat > wheat 2"]);
    assert!(errors("on join:\n    send \"%event-block before the event%\"").len() > 0);
}

#[test]
fn moved_blocks() {
    let mut e = load("on piston extend:\n    loop moved blocks:\n        send \"%loop-value%\" to console");
    let mut h = Mock::default();
    let mut ctx = EventCtx::console();
    let at = |x: f64| Value::Location {
        x,
        y: 64.0,
        z: 0.0,
        world: None,
        rot: None,
        block: false,
    };
    ctx.ev = vec![at(0.0), Value::List(vec![at(1.0), at(2.0)])];
    e.fire(
        EventKind::PlayerServer(PlayerServerEvent::PistonExtend),
        ctx,
        &mut h,
    );
    no_errors(&h);
    assert_eq!(h.msgs.len(), 2);
    assert!(errors("on join:\n    send \"%moved blocks%\"").contains("piston"));
}

#[test]
fn new_events_load() {
    let e = load(
        "on enderman enrage:\n    cancel event\n\
         on player trade:\n    send \"%event-item%\"\n\
         on player deep sleep:\n    send \"zzz\"\n\
         on block physics:\n    cancel event\n",
    );
    for k in [
        ExtEvent::EndermanEnrage,
        ExtEvent::Trade,
        ExtEvent::DeepSleep,
        ExtEvent::Physics,
    ] {
        assert!(e.table().has_event(EventKind::Ext(k)), "{}", k.name());
    }
    load("on join:\n    send \"%last date player was attacked%\"");
    load("on join:\n    send \"%leash holder of player%\"");
    assert!(parity::uses_clicks() && parity::uses_leash());
    assert!(errors("on join:\n    send \"%initiator inventory%\"").contains("item move"));
    load("on inventory item move:\n    send \"%initiator inventory%\"");
}

#[test]
fn suggestion_filtering() {
    let mut e = load(
        "command /pick <text>:\n\
         \x20   suggestions:\n\
         \x20       set tab completions to \"apple\", \"pineapple\" and \"kiwi\"\n\
         \x20       use contains filtering for tab completions\n\
         \x20   trigger:\n\
         \x20       send \"ok\"\n\
         command /all <text>:\n\
         \x20   suggestions:\n\
         \x20       set tab completions to \"apple\" and \"kiwi\"\n\
         \x20       disable filtering for tab completions\n\
         \x20   trigger:\n\
         \x20       send \"ok\"",
    );
    let mut h = Mock::default();
    let got = e.suggest("pick", Recipient::Player(steve()), "app", &mut h);
    assert_eq!(got, ["apple", "pineapple"]);
    let got = e.suggest("all", Recipient::Player(steve()), "zz", &mut h);
    assert_eq!(got, ["apple", "kiwi"]);
}
