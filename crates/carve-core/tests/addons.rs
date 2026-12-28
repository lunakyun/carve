//! Addons: registrations, pattern matching at load, the JSON messages and
//! what happens when a run calls into an addon.

use std::collections::BTreeSet;

use carve_core::addons::{Registry, event_values, from_json, parse_message, reply_value, to_json};
use carve_core::*;
use serde_json::{Value as Json, json};

/// The types addon authors build their messages with.
#[allow(dead_code)]
#[path = "../../carve-addon/src/wire.rs"]
mod wire;

/// A host with one addon plugin behind it. `queue` decides whether effects
/// are sent after the script, like the real one does.
#[derive(Default)]
struct H {
    out: Vec<String>,
    /// Every message sent to an addon.
    sent: Vec<(String, Json)>,
    loaded: bool,
    queue: bool,
    pending: Vec<(u64, Result<Vec<u8>, String>)>,
    waiting: bool,
    tokens: Vec<u64>,
}

impl H {
    fn reply(&mut self, addon: &str, msg: &[u8]) -> Result<Vec<u8>, String> {
        if !self.loaded {
            return Err(format!("addon {addon} is not loaded"));
        }
        let req = wire::parse_request(msg)?;
        self.sent
            .push((addon.into(), serde_json::from_slice(msg).unwrap()));
        let v = match (req.verb.as_str(), req.id.as_str()) {
            (_, "fail") => return Err(format!("addon {addon}: told to fail")),
            ("get", "mana") => wire::Value::Number(7.0),
            ("get", "bad") => return Ok(b"not json".to_vec()),
            ("get", "error") => return Ok(br#"{"error":"nope\nsecond line"}"#.to_vec()),
            ("check", _) => wire::Value::Boolean(req.pattern == 0),
            _ => wire::Value::None,
        };
        Ok(wire::value_reply(&v))
    }
}

impl Host for H {
    fn send_message(&mut self, _: &Recipient, text: &str) {
        self.out.push(text.into());
    }
    fn broadcast(&mut self, text: &str) {
        self.out.push(text.into());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {
        self.out.push("healed".into());
    }
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == "u1").then(|| "Steve".to_string())
    }
    fn find_player(&mut self, _: &str) -> Option<PlayerRef> {
        None
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, token: u64) {
        self.waiting = false;
        self.tokens.push(token);
    }
    fn effects_pending(&mut self) -> bool {
        self.waiting
    }
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _: LogLevel, msg: &str) {
        self.out.push(format!("log: {msg}"));
    }
    fn addon_call(&mut self, addon: &str, msg: &[u8]) -> Result<Vec<u8>, String> {
        self.reply(addon, msg)
    }
    fn addon_start(&mut self, addon: &str, msg: Vec<u8>, _: bool) -> AddonStart {
        let r = self.reply(addon, &msg);
        if !self.queue {
            return AddonStart::Done(r);
        }
        let t = self.pending.len() as u64;
        self.pending.push((t, r));
        self.waiting = true;
        AddonStart::Pending(t)
    }
    fn addon_result(&mut self, ticket: u64) -> Option<Result<Vec<u8>, String>> {
        self.pending
            .iter()
            .find(|(t, _)| *t == ticket)
            .map(|(_, r)| r.clone())
    }
}

fn syn(id: &str, kind: &'static str, patterns: &[&str]) -> wire::Syntax {
    wire::Syntax {
        id: id.into(),
        kind,
        patterns: patterns.iter().map(|p| p.to_string()).collect(),
        returns: wire::Type::Object,
        settable: id == "mana",
        description: String::new(),
        example: String::new(),
    }
}

fn magic() -> Vec<wire::Syntax> {
    vec![
        syn("cast", "effect", &["cast %spell:text% [(on|at) %player%]"]),
        syn("fail", "effect", &["make it fail"]),
        syn(
            "mana",
            "expression",
            &["mana of %player%", "%player%'s mana", "my mana"],
        ),
        syn("bad", "expression", &["the bad value"]),
        syn("error", "expression", &["the error value"]),
        syn(
            "magical",
            "condition",
            &["%player% is magical", "%player% is not magical"],
        ),
        syn("empty", "event", &["mana (empty|gone)"]),
    ]
}

fn register(e: &mut Engine, name: &str, syntax: &[wire::Syntax]) -> Result<AddonOutcome, String> {
    let msg = wire::register_message(name, "1.0", syntax);
    e.addon_message(name, &msg, &mut H::default())
}

fn engine() -> Engine {
    let mut e = Engine::new(Variables::default());
    register(&mut e, "magic", &magic()).unwrap();
    e
}

fn load(e: &mut Engine, src: &str) -> Vec<String> {
    let (_, errors) = e.load(&[("a.sk".into(), src.into())]);
    errors.iter().map(|e| format!("{}: {}", e.line, e.msg)).collect()
}

fn host() -> H {
    H {
        loaded: true,
        ..H::default()
    }
}

fn run(e: &mut Engine, h: &mut H, body: &str) {
    let src = format!("on join:\n    {}\n", body.replace('\n', "\n    "));
    assert_eq!(load(e, &src), Vec::<String>::new());
    e.fire(EventKind::Join, join(), h);
    // Resume what paused for a queued message.
    while let Some(t) = h.tokens.pop() {
        e.resume(t, h);
    }
}

fn join() -> EventCtx {
    EventCtx::player(PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    })
}

#[test]
fn every_kind_compiles_and_sends_its_message() {
    let (mut e, mut h) = (engine(), host());
    run(
        &mut e,
        &mut h,
        "cast \"spark\" on player\ncast \"glow\"\nset my mana to 3 + 1\nset {_m} to mana of player + 1\nsend \"%{_m}% %player's mana%\"\nif player is magical:\n    send \"yes\"\nif player is not magical:\n    send \"no\"",
    );
    assert_eq!(h.out, ["8 7", "yes"]);
    let first = &h.sent[0].1;
    assert_eq!(first["type"], "run");
    assert_eq!(first["id"], "cast");
    assert_eq!(first["args"][0], "spark");
    assert_eq!(first["named"]["spell"], "spark");
    assert_eq!(first["args"][1]["player"]["name"], "Steve");
    assert_eq!(first["player"]["uuid"], "u1");
    assert_eq!(first["event"], "on join");
    // The optional part left out.
    assert_eq!(h.sent[1].1["args"][1], Json::Null);
    assert_eq!(h.sent[2].1["type"], "set");
    assert_eq!(h.sent[2].1["value"], 4);
}

#[test]
fn queued_effects_pause_the_run_and_resume_on_their_line() {
    let (mut e, mut h) = (engine(), host());
    h.queue = true;
    run(
        &mut e,
        &mut h,
        "loop 3 times:\n    cast \"a\"\n    send \"after\"\nsend \"done\"",
    );
    assert_eq!(h.out, ["after", "after", "after", "done"]);
    assert_eq!(h.sent.len(), 3);
}

#[test]
fn errors_name_file_and_line_and_can_be_caught() {
    for queue in [false, true] {
        let (mut e, mut h) = (engine(), host());
        h.queue = queue;
        run(&mut e, &mut h, "make it fail\nsend \"not reached\"");
        assert_eq!(h.out, ["log: a.sk:2: addon magic: told to fail"]);
        h.out.clear();
        run(
            &mut e,
            &mut h,
            "catch runtime errors:\n    make it fail\nsend last caught errors",
        );
        assert!(h.out[0].contains("told to fail"), "{:?}", h.out);
    }
    let (mut e, mut h) = (engine(), host());
    run(&mut e, &mut h, "send \"%the error value%\"");
    assert_eq!(h.out, ["log: a.sk:2: addon magic: nope"]);
    h.out.clear();
    run(&mut e, &mut h, "send \"%the bad value%\"");
    assert!(
        h.out[0].starts_with("log: a.sk:2: addon magic: bad JSON"),
        "{:?}",
        h.out
    );
}

#[test]
fn a_missing_addon_is_a_script_error() {
    for body in [
        "cast \"a\"",
        "send \"%my mana%\"",
        "if player is magical:\n    send \"x\"",
    ] {
        let (mut e, mut h) = (engine(), H::default());
        run(&mut e, &mut h, body);
        assert_eq!(h.out.len(), 1, "{:?}", h.out);
        assert!(h.out[0].starts_with("log: a.sk:"), "{:?}", h.out);
        assert!(h.out[0].contains("addon magic is not loaded"), "{:?}", h.out);
    }
}

#[test]
fn an_effect_inside_a_value_function_does_not_pause() {
    let (mut e, mut h) = (engine(), host());
    h.queue = true;
    let src = "function f() :: number:\n    cast \"a\"\n    return 1\non join:\n    send \"%f()%\"\n";
    assert!(load(&mut e, src).is_empty());
    e.fire(EventKind::Join, join(), &mut h);
    while let Some(t) = h.tokens.pop() {
        e.resume(t, &mut h);
    }
    assert_eq!(h.out, ["1"]);
    assert_eq!(h.sent.len(), 1);
}

#[test]
fn built_in_syntax_wins() {
    let mut e = Engine::new(Variables::default());
    register(
        &mut e,
        "greedy",
        &[
            syn("heal", "effect", &["heal %player%"]),
            syn("send", "effect", &["send %text%"]),
            syn("name", "expression", &["name of %player%"]),
            syn("eq", "condition", &["%number% is %number%"]),
            syn("join", "event", &["join"]),
        ],
    )
    .unwrap();
    let mut h = host();
    run(
        &mut e,
        &mut h,
        "heal player\nsend \"%name of player%\"\nif 1 is 1:\n    send \"ok\"",
    );
    assert_eq!(h.out, ["healed", "Steve", "ok"]);
    assert!(h.sent.is_empty(), "{:?}", h.sent);
}

#[test]
fn without_addons_the_errors_are_the_same_as_with_unrelated_ones() {
    let src = "on join:\n    frobnicate the player\n    set {_a} to flux of player\n";
    let mut plain = Engine::new(Variables::default());
    assert_eq!(load(&mut plain, src), load(&mut engine(), src));
    assert!(!load(&mut plain, "on spell cast:\n    stop\n").is_empty());
}

#[test]
fn events_run_their_triggers_and_can_be_cancelled() {
    let mut e = engine();
    let src = "on mana gone:\n    send \"%player% %event-left% %event-unknown%\"\n    if event-left is 0:\n        cancel event\n";
    assert_eq!(load(&mut e, src), Vec::<String>::new());
    let player = wire::Value::Player {
        name: "Steve".into(),
        uuid: "u1".into(),
    };
    for (left, cancelled) in [(0, true), (1, false)] {
        let msg = wire::fire_message("empty", &[("player", player.clone()), ("left", left.into())]);
        let mut h = host();
        let out = e.addon_message("magic", &msg, &mut h).unwrap();
        let reply: Json = serde_json::from_slice(&out.reply).unwrap();
        assert_eq!(reply["cancelled"], cancelled);
        assert!(h.out[0].starts_with(&format!("Steve {left}")), "{:?}", h.out);
    }
    // Only the addon itself may fire its events.
    let msg = wire::fire_message("empty", &[]);
    assert!(e.addon_message("other", &msg, &mut host()).is_err());
    let msg = wire::fire_message("nothing", &[]);
    assert!(e.addon_message("magic", &msg, &mut host()).is_err());
}

#[test]
fn the_first_name_wins_a_pattern_in_either_order() {
    let cast = || [syn("c", "effect", &["cast %text% [(on|at) %player%]"])];
    for order in [["apple", "zebra"], ["zebra", "apple"]] {
        let mut e = Engine::new(Variables::default());
        let mut log = Vec::new();
        for name in order {
            log.extend(register(&mut e, name, &cast()).unwrap().log);
        }
        assert!(
            log.iter()
                .any(|(_, l)| l.contains("addon zebra: ") && l.contains("taken by addon apple")),
            "{order:?}: {log:?}"
        );
        let saved = e.addons.save();
        let (loaded, problems) = Registry::load(&saved);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(loaded.save(), saved);
        for reg in [None, Some(loaded)] {
            if let Some(reg) = reg {
                e.addons = reg;
            }
            let mut h = host();
            run(&mut e, &mut h, "cast \"a\"");
            assert_eq!(h.sent[0].0, "apple", "{order:?}");
        }
    }
}

#[test]
fn a_later_name_does_not_take_a_pattern() {
    let mut e = engine();
    let out = register(
        &mut e,
        "other",
        &[syn("c", "effect", &["cast %text% [(on|at) %player%]"])],
    )
    .unwrap();
    assert!(
        out.log.iter().any(|(_, l)| l.contains("taken by addon magic")),
        "{:?}",
        out.log
    );
    let mut h = host();
    run(&mut e, &mut h, "cast \"a\"");
    assert_eq!(h.sent[0].0, "magic");
}

#[test]
fn saved_registrations_come_back_and_missing_ones_are_forgotten() {
    let e = engine();
    let saved = e.addons.save();
    let (reg, problems) = Registry::load(&saved);
    assert!(problems.is_empty());
    assert_eq!(reg.addons[0].syntax, e.addons.addons[0].syntax);
    assert!(!reg.addons[0].seen);

    // Saved syntax compiles before the addon says hello; saying the same
    // again needs no reload, something new does.
    let mut e = Engine::new(Variables::default());
    e.addons = reg;
    assert!(load(&mut e, "on join:\n    make it fail\n").is_empty());
    assert_eq!(e.addon_users("magic"), ["a.sk"]);
    assert!(!register(&mut e, "magic", &magic()).unwrap().reload);
    assert!(register(&mut e, "magic", &magic()[..2]).unwrap().reload);

    let (reg, _) = Registry::load(&saved);
    e.addons = reg;
    assert_eq!(e.addons.forget_missing(), ["magic"]);
    assert!(e.addons.forget_missing().is_empty());
    let (reg, _) = Registry::load(&e.addons.save());
    e.addons = reg;
    for src in [
        "on join:\n    make it fail\n",
        "on join:\n    if player is magical:\n        stop\n",
        "on join:\n    send \"%my mana%\"\n",
        "on mana gone:\n    stop\n",
    ] {
        let errors = load(&mut e, src);
        assert!(
            errors[0].contains("needs the addon magic, which is not loaded"),
            "{errors:?}"
        );
    }
    assert!(register(&mut e, "magic", &magic()).unwrap().reload);
    assert!(load(&mut e, "on join:\n    make it fail\n").is_empty());
}

#[test]
fn a_broken_save_file_is_reported_not_fatal() {
    for text in ["", "[", "{\"addons\":[{\"name\":\"x\",\"syntax\":3}]}"] {
        let (reg, problems) = Registry::load(text);
        assert!(reg.addons.is_empty());
        assert_eq!(problems.len(), 1, "{text}");
    }
    let names: BTreeSet<_> = Registry::load("{}")
        .0
        .addons
        .iter()
        .map(|a| a.name.clone())
        .collect();
    assert!(names.is_empty());
}

#[test]
fn bad_messages_are_refused() {
    let mut e = Engine::new(Variables::default());
    for msg in [
        &b"\xff\xfe"[..],
        b"{",
        b"[]",
        b"{}",
        b"{\"carve\":2,\"type\":\"register\"}",
        b"{\"carve\":1}",
        b"{\"carve\":1,\"type\":\"dance\"}",
        b"{\"carve\":1,\"type\":\"register\"}",
        b"{\"carve\":1,\"type\":\"register\",\"syntax\":[{}]}",
        b"{\"carve\":1,\"type\":\"register\",\"syntax\":[{\"id\":\"a\",\"kind\":\"spell\",\"patterns\":[\"a\"]}]}",
        b"{\"carve\":1,\"type\":\"register\",\"syntax\":[{\"id\":\"a\",\"kind\":\"effect\",\"patterns\":[3]}]}",
        b"{\"carve\":1,\"type\":\"fire\"}",
    ] {
        assert!(
            e.addon_message("x", msg, &mut host()).is_err(),
            "{}",
            String::from_utf8_lossy(msg)
        );
    }
    let deep = format!("{{\"carve\":1,\"type\":{}", "[".repeat(100_000));
    assert!(parse_message(deep.as_bytes()).is_err());
    assert!(e.addons.addons.is_empty());
}

#[test]
fn patterns_are_checked() {
    let mut e = Engine::new(Variables::default());
    let many = "[a] ".repeat(10);
    let long = "a".repeat(201);
    let nested = format!("x {}a{}", "[".repeat(7), "]".repeat(7));
    for bad in [
        "",
        "%player%",
        "[cast] %text%",
        "(a|%text%) %text%",
        "cast %dragon%",
        "cast %text",
        "cast (a|b",
        "cast a]",
        &many,
        &long,
        &nested,
        "a %text% %text% %text% %text% %text% %text% %text% %text% %text%",
    ] {
        assert!(
            register(&mut e, "x", &[syn("a", "effect", &[bad])]).is_err(),
            "{bad}"
        );
    }
    assert!(register(&mut e, "x", &[syn("a", "event", &["a %number%"])]).is_err());
    let lots: Vec<wire::Syntax> = (0..501)
        .map(|i| syn(&format!("s{i}"), "effect", &["a"]))
        .collect();
    assert!(register(&mut e, "x", &lots).is_err());
    let pats: Vec<&str> = vec!["a b"; 501];
    assert!(register(&mut e, "x", &[syn("a", "effect", &pats)]).is_err());
    register(
        &mut e,
        "x",
        &[syn("a", "effect", &["a (b|c|d) [e] %n:number% %entity% %list%"])],
    )
    .unwrap();
    for i in 0..40 {
        let r = register(&mut e, &format!("n{i}"), &[syn("a", "effect", &["z"])]);
        assert_eq!(r.is_ok(), i < 31, "{i}");
    }
}

#[test]
fn values_cross_both_ways() {
    let values = [
        wire::Value::None,
        wire::Value::Text("hi".into()),
        wire::Value::Number(2.5),
        wire::Value::Number(-3.0),
        wire::Value::Boolean(true),
        wire::Value::Player {
            name: "Steve".into(),
            uuid: "u1".into(),
        },
        wire::Value::Entity {
            uuid: "e1".into(),
            kind: "zombie".into(),
        },
        wire::Value::Location {
            x: 1.5,
            y: 64.0,
            z: -2.0,
            world: Some("world".into()),
        },
        wire::Value::Item {
            id: "stone".into(),
            count: 3,
            name: Some("Rock".into()),
            lore: vec!["a".into()],
        },
        wire::Value::Item {
            id: "dirt".into(),
            count: 1,
            name: None,
            lore: vec![],
        },
        wire::Value::Timespan(1500),
        wire::Value::List(vec![wire::Value::Number(1.0), wire::Value::Text("b".into())]),
    ];
    for v in values {
        let core = from_json(&v.to_json()).unwrap();
        assert_eq!(wire::Value::from_json(&to_json(&core)), v);
    }
}

#[test]
fn bad_values_are_refused() {
    let mut deep = json!(1);
    for _ in 0..10 {
        deep = json!([deep]);
    }
    for bad in [
        deep,
        json!(vec![1; 1001]),
        json!("a".repeat(16 * 1024 + 1)),
        json!({}),
        json!({"a": 1, "b": 2}),
        json!({"dragon": 1}),
        json!({"player": {"name": 1}}),
        json!({"location": {"x": 1, "y": 2}}),
        json!({"location": {"x": "1", "y": 2, "z": 3}}),
        json!({"item": {"id": "stone", "count": -1}}),
        json!({"item": {"id": "stone", "lore": [1]}}),
    ] {
        assert!(from_json(&bad).is_err(), "{bad}");
    }
    assert!(reply_value(b"{\"value\":1e999}").is_err());
    assert!(reply_value(&vec![b' '; 65 * 1024]).is_err());
    assert_eq!(reply_value(b"").unwrap(), Value::None);
    let many: serde_json::Map<String, Json> = (0..17).map(|i| (i.to_string(), json!(1))).collect();
    assert!(event_values(&json!({"values": many})).is_err());
}

#[test]
fn info_and_addons_list_them() {
    use carve_core::admin::{AdminEnv, ScriptStore, admin};
    struct S;
    impl ScriptStore for S {
        fn list(&mut self) -> Result<Vec<String>, String> {
            Ok(vec![])
        }
        fn read(&mut self, _: &str) -> Result<String, String> {
            Err("none".into())
        }
        fn rename(&mut self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    let mut e = engine();
    let env = AdminEnv {
        sender: Recipient::Console,
        allowed: &|_| true,
        registered: &BTreeSet::new(),
        version: "0",
        api: "0",
        data_folder: "d",
    };
    let text = |e: &mut Engine, cmd| admin(e, &mut S, &mut host(), &env, cmd).lines.join("\n");
    assert!(text(&mut e, "info").contains("magic"));
    assert!(text(&mut e, "addons").contains("magic &71.0: 7 pieces of syntax"));
}
