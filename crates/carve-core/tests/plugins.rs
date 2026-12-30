//! Other plugins over IPC, against a fake that answers with the JSON of the
//! published protocols.

use carve_core::plugins::perms::PrefixMode;
use carve_core::*;
use std::collections::HashMap;

const STEVE: &str = "8667ba71-b85a-4004-af54-457a9734eed7";

#[derive(Default)]
struct Mock {
    sent: Vec<String>,
    logs: Vec<String>,
    now: u64,
    /// Plugin name -> what it answers next, by request text. A missing
    /// plugin is not loaded; `"*"` answers everything else.
    plugins: HashMap<&'static str, Vec<(&'static str, Result<String, String>)>>,
    /// Requests that waited for an answer.
    asked: Vec<(String, String)>,
    /// Messages queued for after the script.
    later: Vec<(String, String)>,
    commands: Vec<String>,
}

impl Mock {
    fn with(mut self, plugin: &'static str, when: &'static str, reply: &str) -> Self {
        self.plugins
            .entry(plugin)
            .or_default()
            .push((when, Ok(reply.to_string())));
        self
    }
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, m: &str) {
        self.sent.push(m.to_string());
    }
    fn broadcast(&mut self, m: &str) {
        self.sent.push(m.to_string());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, c: &str) {
        self.commands.push(c.to_string());
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case("steve").then(steve)
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        self.now / 50
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == STEVE).then(|| "Steve".to_string())
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve()]
    }
    fn player_location(&mut self, _: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((1.0, 64.0, 2.0, "world".into()))
    }
    fn wall_clock_millis(&mut self) -> i64 {
        self.now as i64
    }
    fn log(&mut self, _: LogLevel, m: &str) {
        self.logs.push(m.to_string());
    }
    fn plugin_message(&mut self, plugin: &str, message: &[u8]) -> Result<Vec<u8>, PluginError> {
        let text = String::from_utf8_lossy(message).into_owned();
        self.asked.push((plugin.to_string(), text.clone()));
        let Some(replies) = self.plugins.get(plugin) else {
            return Err(PluginError::NotLoaded);
        };
        for (when, reply) in replies {
            if *when == "silent" {
                return Err(PluginError::NoAnswer);
            }
            if *when == "*" || text.contains(when) {
                return reply
                    .clone()
                    .map(String::into_bytes)
                    .map_err(PluginError::Refused);
            }
        }
        Err(PluginError::Refused("unsupported op".into()))
    }
    fn saved_get(&mut self, namespace: &str, _: &str) -> Option<String> {
        Some(format!("own-{namespace}"))
    }
    fn saved_set(&mut self, namespace: &str, _: &str, value: Option<&str>) {
        self.sent.push(format!("saved {namespace} {value:?}"));
    }
    fn plugin_send(&mut self, plugin: &str, message: Vec<u8>) {
        self.later
            .push((plugin.to_string(), String::from_utf8_lossy(&message).into_owned()));
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: STEVE.into(),
        name: "Steve".into(),
    }
}

/// Run `body` as `/t` typed by Steve.
fn engine(body: &str) -> Engine {
    let body: String = body.lines().map(|l| format!("        {l}\n")).collect();
    load(&format!("command /t:\n    trigger:\n{body}"))
}

fn load(script: &str) -> Engine {
    let mut e = Engine::new(Variables::default());
    let (_, errors) = e.load(&[("t.carve".to_string(), script.to_string())]);
    assert!(errors.is_empty(), "{errors:?}\n{script}");
    e
}

fn run(e: &mut Engine, m: &mut Mock) -> Vec<String> {
    e.run_command("t", Recipient::Player(steve()), "", m);
    std::mem::take(&mut m.sent)
}

fn errors(line: &str) -> String {
    let mut e = Engine::new(Variables::default());
    let script = format!("command /t:\n    trigger:\n        {line}\n");
    let (_, errors) = e.load(&[("t.carve".to_string(), script)]);
    assert!(!errors.is_empty(), "loaded: {line}");
    errors[0].msg.clone()
}

#[test]
fn any_plugin_text_in_text_out() {
    let mut e = engine(
        "send plugin message \"{\"\"op\"\":\"\"ping\"\"}\" to \"Other\"\n\
         send reply of plugin \"Other\" to \"hello\"\n\
         send \"got: %reply from plugin \"Other\" to \"x\"%\"",
    );
    let mut m = Mock::default().with("Other", "*", "hi");
    assert_eq!(run(&mut e, &mut m), ["hi", "got: hi"]);
    assert_eq!(m.later, [("Other".into(), "{\"op\":\"ping\"}".into())]);
    assert_eq!(m.asked[0], ("Other".into(), "hello".into()));
}

#[test]
fn a_silent_plugin_is_left_alone_for_a_while() {
    let mut e = engine("send \"%reply of plugin \"Slow\" to \"a\"%\"");
    let mut m = Mock::default().with("Slow", "silent", "");
    assert_eq!(run(&mut e, &mut m), ["<none>"]);
    m.now += 29_000;
    assert_eq!(run(&mut e, &mut m), ["<none>"]);
    assert_eq!(m.asked.len(), 1);
    assert_eq!(m.logs.len(), 1, "{:?}", m.logs);
    m.now += 2_000;
    run(&mut e, &mut m);
    assert_eq!(m.asked.len(), 2);
}

#[test]
fn a_missing_plugin_is_asked_once_and_refusals_warn_once_per_line() {
    let mut e = engine("send \"%reply of plugin \"Gone\" to \"a\"%\"");
    let mut m = Mock::default();
    assert_eq!(run(&mut e, &mut m), ["<none>"]);
    run(&mut e, &mut m);
    assert_eq!(m.asked.len(), 1);
    assert!(m.logs.is_empty(), "{:?}", m.logs);
    m.now += 5_000;
    run(&mut e, &mut m);
    assert_eq!(m.asked.len(), 2);

    let mut e = engine("send \"%reply of plugin \"Picky\" to \"a\"%\"");
    let mut m = Mock::default().with("Picky", "never", "");
    assert_eq!(run(&mut e, &mut m), ["<none>"]);
    run(&mut e, &mut m);
    assert_eq!(m.logs.len(), 1, "{:?}", m.logs);
    assert!(
        m.logs[0].contains("t.carve:3: Picky: unsupported op"),
        "{:?}",
        m.logs
    );
}

#[test]
fn messages_have_limits() {
    let mut e = engine(
        "send plugin message \"x\" to \"carve\"\n\
         send \"%reply of plugin \"Carve\" to \"x\"%\"",
    );
    let mut m = Mock::default();
    assert_eq!(run(&mut e, &mut m), ["<none>"]);
    assert!(m.asked.is_empty() && m.later.is_empty());
    assert_eq!(m.logs.len(), 2);
    let mut e = engine("send \"%reply of plugin \"Big\" to \"x\"%\"");
    let big = "a".repeat(64 * 1024 + 1);
    let mut m = Mock::default().with("Big", "*", &big);
    assert_eq!(run(&mut e, &mut m), ["<none>"]);
    assert!(m.logs[0].contains("64 KiB"));
}

#[test]
fn general_near_misses() {
    assert!(errors("send plugin message \"x\"").contains("send plugin message"));
    assert!(errors("send reply of plugin \"A\"").contains("reply of plugin"));
    // Ordinary sends keep their meaning.
    let mut e = engine("set {_message} to \"m\"\nsend {_message} to player\nsend \"plugin message to x\"");
    assert_eq!(run(&mut e, &mut Mock::default()), ["m", "plugin message to x"]);
    // The loaded wordings are conditions.
    engine(
        "if plugin \"A\" is loaded:\n    stop\nif plugin \"A\" isn't installed:\n    stop\nif the plugin \"A\" is enabled:\n    stop",
    );
}

const SHOP: &str = "on placeholder request for prefix \"shop\":
    if the identifier is \"sales\":
        set the result to \"7\"
    if the identifier is \"loop\":
        set {_a} to placeholder \"rank_name\" for player
        set {_b} to parse placeholders in \"%%rank_name%%\" for player
        set the result to \"[%{_a}%|%{_b}%]\"
        send plugin message \"x\" to \"PumpkinPIE\"
        set {pie} to reply of plugin \"PumpkinPIE\" to \"{\"\"op\"\":\"\"ping\"\"}\"
        if plugin \"PumpkinPIE\" is loaded:
            set the result to \"[%{_a}%|%{_b}%] loaded\"
command /t:
    trigger:
        send parse placeholders in \"%%rank_name%% sold %%shop_sales%% %%shop_no%% %%server_online%%\" for player
        send placeholder \"rank_name\" for player
        send \"%placeholder \"rank_none\" for player%\"
";

fn pie() -> Mock {
    Mock::default()
        .with(
            "PumpkinPIE",
            "unregister_expansion",
            r#"{"ok":true,"unregistered":{"namespaces":[]}}"#,
        )
        .with(
            "PumpkinPIE",
            "register_expansion",
            r#"{"ok":true,"registered_expansion":{"namespace":"x"}}"#,
        )
        .with(
            "PumpkinPIE",
            "get_registered",
            r#"{"ok":true,"registered":{"placeholders":[]}}"#,
        )
        .with(
            "PumpkinPIE",
            "rank_none",
            r#"{"ok":true,"resolved":{"text":"%rank_none%","unresolved":["rank_none"]}}"#,
        )
        .with(
            "PumpkinPIE",
            "sold",
            "{\"ok\":true,\"resolved\":{\"text\":\"Admin sold 7 \u{E000}0\u{E001} 1\",\"unresolved\":[]}}",
        )
        .with(
            "PumpkinPIE",
            "rank_name",
            r#"{"ok":true,"resolved":{"text":"Admin","unresolved":[]}}"#,
        )
}

#[test]
fn unknown_placeholders_are_asked_from_pumpkinpie_once_a_text() {
    let mut e = load(SHOP);
    let mut m = pie();
    assert_eq!(
        run(&mut e, &mut m),
        ["Admin sold 7 %shop_no% 1", "Admin", "<none>"]
    );
    assert_eq!(m.asked.len(), 3, "{:?}", m.asked);
    let first: serde_json::Value = serde_json::from_str(&m.asked[0].1).unwrap();
    assert_eq!(first["op"], "set_placeholders");
    assert_eq!(first["viewer"], "Steve");
    let text = first["text"].as_str().unwrap();
    assert!(!text.contains("shop"), "Carve's own placeholder was sent: {text}");
}

#[test]
fn without_pumpkinpie_texts_stay() {
    let mut e = load(SHOP);
    let mut m = Mock::default();
    assert_eq!(
        run(&mut e, &mut m),
        ["%rank_name% sold 7 %shop_no% 1", "<none>", "<none>"]
    );
    assert_eq!(m.asked.len(), 1);
    assert!(m.logs.is_empty(), "{:?}", m.logs);
}

#[test]
fn carve_registers_its_namespaces_and_again_when_forgotten() {
    let mut e = load(&format!(
        "{SHOP}on placeholder request for prefix \"server\":\n    set the result to \"x\"\n"
    ));
    let mut m = pie();
    e.pie_register(&mut m);
    let names: Vec<String> = m
        .asked
        .iter()
        .filter_map(|(_, t)| {
            let v: serde_json::Value = serde_json::from_str(t).unwrap();
            v["namespace"].as_str().map(str::to_string)
        })
        .collect();
    assert_eq!(names, ["carve", "shop"]);
    assert!(m.asked[0].1.contains("unregister_expansion"));
    assert!(m.logs.iter().any(|l| l.contains("\"server\"")), "{:?}", m.logs);
    // The list does not have `carve`: everything is registered again.
    m.asked.clear();
    e.pie_tick(10, &mut m);
    assert_eq!(m.asked.len(), 4, "{:?}", m.asked);
    e.pie_tick(11, &mut m);
    assert_eq!(m.asked.len(), 4);
    let mut m = Mock::default().with(
        "PumpkinPIE",
        "*",
        r#"{"ok":true,"registered":{"placeholders":[{"id":"carve_var","namespace":"carve"}]}}"#,
    );
    e.pie_tick(1000, &mut m);
    assert_eq!(m.asked.len(), 1);
}

/// PumpkinPIE asks from inside its own handler: asking it back would stop the
/// server, so nothing is sent to it while Carve answers.
#[test]
fn pumpkinpie_is_never_asked_while_carve_answers_it() {
    let mut e = load(SHOP);
    let mut m = pie();
    e.pie_register(&mut m);
    m.asked.clear();
    let ask = |e: &mut Engine, m: &mut Mock, id: &str| {
        let request = format!(
            r#"{{"op":"on_request","namespace":"x","id":"{id}","name":"n","viewer":"Steve","argument":null}}"#
        );
        String::from_utf8(e.pie_request(request.as_bytes(), m).unwrap()).unwrap()
    };
    assert_eq!(
        ask(&mut e, &mut m, "shop_sales"),
        r#"{"ok":true,"on_request":{"value":"7"}}"#
    );
    assert_eq!(
        ask(&mut e, &mut m, "shop_nothing"),
        r#"{"ok":true,"on_request":{}}"#
    );
    assert_eq!(ask(&mut e, &mut m, "other_x"), r#"{"ok":true,"on_request":{}}"#);
    let looped = ask(&mut e, &mut m, "shop_loop");
    assert!(looped.contains("[<none>|%rank_name%] loaded"), "{looped}");
    assert!(
        m.asked.is_empty() && m.later.is_empty(),
        "{:?} {:?}",
        m.asked,
        m.later
    );
    // Another plugin's plain request is answered without PumpkinPIE too.
    let out = carve_core::placeholders::handle_ipc(&mut e, b"carve:parse\n\n%rank_name%", &mut m).unwrap();
    assert_eq!(out, b"%rank_name%");
    assert!(m.asked.is_empty());
    assert!(
        e.pie_request(br#"{"carve":1,"type":"register"}"#, &mut m)
            .is_none()
    );
    assert!(e.pie_request(b"carve:parse", &mut m).is_none());
    // Afterwards it is asked again.
    assert_eq!(run(&mut e, &mut m)[1], "Admin");
}

#[test]
fn a_waiting_message_that_would_loop_back_is_not_sent() {
    for message in [
        "{\"\"op\"\":\"\"set_placeholders\"\",\"\"text\"\":\"\"%%carve_var_x%%\"\"}",
        "{\"\"op\"\":\"\"get_placeholder_value\"\",\"\"id\"\":\"\"carve_var_x\"\"}",
        "{\"\"op\"\":\"\"set_placeholders_batch\"\",\"\"requests\"\":[{\"\"text\"\":\"\"%%CARVE_var_x%%\"\"}]}",
    ] {
        let mut e = engine(&format!("send reply of plugin \"PumpkinPIE\" to \"{message}\""));
        let mut m = pie();
        assert_eq!(run(&mut e, &mut m), ["<none>"]);
        assert!(m.asked.is_empty(), "{:?}", m.asked);
    }
    let mut e = engine("send reply of plugin \"PumpkinPIE\" to \"{\"\"op\"\":\"\"ping\"\"}\"");
    let mut m = Mock::default().with("PumpkinPIE", "ping", "pong");
    assert_eq!(run(&mut e, &mut m), ["pong"]);
}

const INFO: &str = r#"{"ok":true,"name":"Steve","rank":"admin","rank_display":"Admin","prefix":"[A] ","suffix":"","groups":["admin","default"],"meta":{},"weight":10}"#;

fn perms() -> Mock {
    Mock::default()
        .with(
            "pumboperms",
            "hello",
            r#"{"ok":true,"plugin":"PumboPerms","version":"1","protocol":1}"#,
        )
        .with("pumboperms", "info", INFO)
}

const GROUPS: &str = "send \"%player's group% %primary group of player% %group of player%\"
send \"%groups of player%\"
loop player's groups:
    send loop-value
if player is in group \"Default\":
    send \"in\"
if player isn't in the permission group \"vip\":
    send \"not vip\"";

#[test]
fn groups_come_from_pumboperms_and_are_cached_a_second() {
    let mut e = engine(GROUPS);
    let mut m = perms();
    assert_eq!(
        run(&mut e, &mut m),
        [
            "admin admin admin",
            "admin and default",
            "admin",
            "default",
            "in",
            "not vip"
        ]
    );
    assert_eq!(m.asked.len(), 1, "{:?}", m.asked);
    let request: serde_json::Value = serde_json::from_str(&m.asked[0].1).unwrap();
    assert_eq!(
        request,
        serde_json::json!({"op": "info", "uuid": STEVE, "world": "world"})
    );
    m.now += 1_000;
    run(&mut e, &mut m);
    assert_eq!(m.asked.len(), 2);
}

#[test]
fn without_pumboperms_groups_are_none_and_conditions_false() {
    let mut e = engine(GROUPS);
    let mut m = Mock::default();
    assert_eq!(run(&mut e, &mut m), ["<none> <none> <none>", "<none>"]);
    assert_eq!(m.asked.len(), 1);
    assert!(m.logs.is_empty(), "{:?}", m.logs);
    for broken in [r#"{"ok":false,"error":"bad uuid"}"#, "nonsense"] {
        let mut e = engine(GROUPS);
        let mut m = Mock::default().with("pumboperms", "info", broken);
        assert_eq!(run(&mut e, &mut m), ["<none> <none> <none>", "<none>"]);
        assert!(!m.logs.is_empty());
    }
}

const PREFIX: &str = "send \"%player's prefix%|%suffix of player%\"
set player's prefix to \"x\"
send \"done\"";

#[test]
fn the_prefix_setting_says_where_prefixes_come_from() {
    let go = |mode: PrefixMode, mut m: Mock| {
        let mut e = engine(PREFIX);
        e.set_prefix_mode(mode);
        let out = run(&mut e, &mut m);
        (out, m.logs.join("\n"))
    };
    let own = ["own-prefix|own-suffix", "saved prefix Some(\"x\")", "done"];
    assert_eq!(go(PrefixMode::Carve, perms()).0, own);
    assert_eq!(go(PrefixMode::Auto, Mock::default()).0, own);
    for mode in [PrefixMode::PumboPerms, PrefixMode::Auto] {
        let (out, log) = go(mode, perms());
        assert_eq!(out[0], "[A] |");
        assert!(!out.iter().any(|l| l.starts_with("saved")), "{out:?}");
        assert!(log.contains("/pp"), "{log}");
    }
    let (out, _) = go(PrefixMode::PumboPerms, Mock::default());
    assert_eq!(out[0], "<none>|<none>");
    let (c, warnings) = carve_core::config::Config::parse("prefixes: pumboperms");
    assert_eq!(c.prefixes, PrefixMode::PumboPerms);
    assert!(warnings.is_empty());
    assert_eq!(carve_core::config::Config::default().prefixes, PrefixMode::Carve);
    assert_eq!(carve_core::config::Config::parse("prefixes: x").1.len(), 1);
}

fn holograms(exists: bool) -> Mock {
    let get = if exists {
        r#"{"ok":true,"exists":true,"name":"shop","lines":["Buy","Sell"],"linked_npc":null}"#
    } else {
        r#"{"ok":true,"exists":false}"#
    };
    Mock::default().with("SimpleHolograms", "\"get\"", get)
}

fn sent(m: &Mock) -> Vec<serde_json::Value> {
    m.later
        .iter()
        .map(|(p, t)| {
            assert_eq!(p, "SimpleHolograms");
            serde_json::from_str(t).unwrap()
        })
        .collect()
}

#[test]
fn hologram_changes_are_queued_and_reads_wait() {
    let mut e = engine(
        "set {_l::*} to \"two\" and \"three\"\n\
         create a hologram \"shop\" at player with lines \"&aone\" and {_l::*}\n\
         move hologram \"shop\" to location of player\n\
         set the lines of hologram \"shop\" to \"x\"\n\
         delete hologram \"shop\"",
    );
    let mut m = holograms(true);
    run(&mut e, &mut m);
    let s = sent(&m);
    assert_eq!(s.len(), 4, "{s:?}");
    assert_eq!(
        s[0],
        serde_json::json!({"op": "upsert", "name": "shop", "world": "world", "x": 1.0, "y": 64.0, "z": 2.0,
            "lines": ["§aone", "two", "three"]})
    );
    assert_eq!(s[1]["y"], 64.0);
    assert!(s[1].get("lines").is_none());
    assert_eq!(
        s[2],
        serde_json::json!({"op": "upsert", "name": "shop", "lines": ["x"]})
    );
    assert_eq!(s[3], serde_json::json!({"op": "remove", "name": "shop"}));
    assert!(
        m.asked.iter().all(|(_, t)| t.contains("\"get\"")),
        "{:?}",
        m.asked
    );

    let mut e = engine(
        "send \"%lines of hologram \"shop\"%\"\n\
         if hologram \"shop\" exists:\n    send \"yes\"\n\
         if the hologram \"shop\" does not exist:\n    send \"no\"",
    );
    assert_eq!(run(&mut e, &mut holograms(true)), ["Buy and Sell", "yes"]);
    assert_eq!(run(&mut e, &mut holograms(false)), ["<none>", "no"]);
    // No plugin: neither.
    assert_eq!(run(&mut e, &mut Mock::default()), ["<none>"]);
}

#[test]
fn a_new_hologram_can_be_changed_in_the_same_run_and_an_unknown_one_not() {
    let mut e = engine(
        "create hologram \"new\" at player\n\
         set lines of hologram \"new\" to \"a\"\n\
         move hologram \"other\" to player\n\
         delete hologram \"other\"",
    );
    let mut m = holograms(false);
    run(&mut e, &mut m);
    assert_eq!(sent(&m).len(), 2);
    assert!(
        m.logs.iter().any(|l| l.contains("no hologram named 'other'")),
        "{:?}",
        m.logs
    );
}

#[test]
fn without_simpleholograms_each_line_warns_once() {
    let mut e = engine("create hologram \"a\" at player\ndelete hologram \"a\"");
    let mut m = Mock::default();
    run(&mut e, &mut m);
    run(&mut e, &mut m);
    assert!(m.later.is_empty());
    assert_eq!(m.asked.len(), 1);
    assert_eq!(m.logs.len(), 2, "{:?}", m.logs);
}

#[test]
fn hologram_near_misses() {
    assert!(errors("create hologram \"a\"").contains("create hologram"));
    assert!(errors("move hologram \"a\"").contains("hologram"));
    // Taking the word out of a list stays a list line.
    engine("set {_x::*} to \"hologram\"\nremove \"hologram\" from {_x::*}");
}

fn skins() -> Mock {
    Mock::default()
        .with(
            "PumpkinSkins",
            "get_skin_id_of_player",
            r#"{"ok":true,"skin":{"identifier":"hero","type":"CUSTOM"}}"#,
        )
        .with("PumpkinSkins", "\"nobody\"", r#"{"ok":true,"property":null}"#)
        .with(
            "PumpkinSkins",
            "get_skin_data_by_identifier",
            r#"{"ok":true,"property":{"value":"v","signature":"s"}}"#,
        )
        .with("PumpkinSkins", "*", r#"{"ok":true}"#)
}

fn skin_requests(body: &str) -> (Vec<serde_json::Value>, Mock) {
    let mut e = engine(body);
    let mut m = skins();
    run(&mut e, &mut m);
    let asked = m
        .asked
        .iter()
        .map(|(_, t)| serde_json::from_str(t).unwrap())
        .collect();
    (asked, m)
}

#[test]
fn skins_are_stored_while_the_line_waits_and_applied_after() {
    for (value, identifier, kind) in [
        ("hero", "hero", "CUSTOM"),
        ("steve", STEVE, "PLAYER"),
        ("8667BA71B85A4004AF54457A9734EED7", STEVE, "PLAYER"),
    ] {
        let (asked, m) = skin_requests(&format!("set skin of player to \"{value}\""));
        let set = asked.last().unwrap();
        assert_eq!(set["op"], "set_skin_id_of_player", "{value}");
        assert_eq!(set["uuid"], STEVE);
        assert_eq!(
            set["skin"],
            serde_json::json!({"identifier": identifier, "type": kind})
        );
        assert_eq!(m.later.len(), 1);
        assert!(m.later[0].1.contains("\"apply_skin\""));
    }
    let (asked, m) = skin_requests("reset player's skin");
    assert_eq!(asked[0]["op"], "remove_skin_id_of_player");
    assert_eq!(m.later.len(), 1);
    let (_, m) = skin_requests("set player's skin to \"nobody\"");
    assert!(m.later.is_empty() && m.logs.is_empty());
    // Not saved yet: its command looks the skin up.
    assert_eq!(m.commands, ["skin set nobody Steve"]);
    let (asked, m) = skin_requests("set player's skin to \"https://example.com/a.png\"");
    assert!(asked.iter().all(|a| a["op"] != "set_skin_id_of_player"));
    assert_eq!(m.commands, ["skin set https://example.com/a.png Steve"]);
    // Nothing else can get into that command.
    for bad in [
        "https://a.b/\"\"x",
        "https://a.b/c @a",
        "https://a.b/@e",
        "https://a.b/\\n",
    ] {
        let (_, m) = skin_requests(&format!("set player's skin to \"{bad}\""));
        assert!(
            m.commands.is_empty() && !m.logs.is_empty(),
            "{bad} {:?}",
            m.commands
        );
    }
    let mut e = engine("send \"%player's skin% %skin of player%\"");
    assert_eq!(run(&mut e, &mut skins()), ["hero hero"]);
    assert_eq!(run(&mut e, &mut Mock::default()), ["<none> <none>"]);
    let mut e = engine("set player's skin to \"hero\"");
    let mut m = Mock::default();
    run(&mut e, &mut m);
    assert!(m.later.is_empty() && m.logs.len() == 1, "{:?}", m.logs);
}

#[test]
fn logged_in_asks_pumboauth() {
    let mut e = engine(
        "if player is logged in:\n    send \"in\"\n\
         if player isn't logged in:\n    send \"out\"\n\
         if player is not logged in:\n    send \"out\"",
    );
    let state = |s: &'static str| Mock::default().with("pumboauth", "holding", s);
    let mut m = state(r#"{"ok":true,"state":"free"}"#);
    assert_eq!(run(&mut e, &mut m), ["in"]);
    let request: serde_json::Value = serde_json::from_str(&m.asked[0].1).unwrap();
    assert_eq!(request, serde_json::json!({"op": "holding", "uuid": STEVE}));
    for held in [
        r#"{"ok":true,"state":"holding"}"#,
        r#"{"ok":true,"state":"unknown"}"#,
    ] {
        assert_eq!(run(&mut e, &mut state(held)), ["out", "out"]);
    }
    // Nobody can tell: neither way.
    assert!(run(&mut e, &mut Mock::default()).is_empty());
    for broken in [r#"{"ok":false,"error":"bad request"}"#, "?", r#"{"ok":true}"#] {
        assert!(run(&mut e, &mut state(broken)).is_empty(), "{broken}");
    }
}
