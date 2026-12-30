//! Other plugins over IPC, against a fake that answers with the JSON of the
//! published protocols.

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
    fn execute_command(&mut self, _: &str) {}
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
            if *when == "*" || text.contains(when) {
                return reply
                    .clone()
                    .map(String::into_bytes)
                    .map_err(PluginError::Refused);
            }
        }
        Err(PluginError::Refused("unsupported op".into()))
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
