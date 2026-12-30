use std::collections::HashMap;

use carve_core::affixes::{MAX_AFFIX_CHARS, clean, default_chat};
use carve_core::{Engine, EventCtx, EventKind, Host, LogLevel, PlayerRef, Recipient};

#[derive(Default)]
struct Mock {
    sent: Vec<String>,
    saved: HashMap<String, String>,
}

impl Host for Mock {
    fn send_message(&mut self, _to: &Recipient, msg: &str) {
        self.sent.push(msg.to_string());
    }
    fn broadcast(&mut self, msg: &str) {
        self.sent.push(msg.to_string());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == "u-1").then(|| "Ann".into())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case("ann").then(player)
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![player()]
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _: LogLevel, _: &str) {}
    fn saved_get(&mut self, ns: &str, key: &str) -> Option<String> {
        self.saved.get(&format!("{ns}/{key}")).cloned()
    }
    fn saved_set(&mut self, ns: &str, key: &str, value: Option<&str>) {
        let k = format!("{ns}/{key}");
        match value {
            Some(v) => self.saved.insert(k, v.to_string()),
            None => self.saved.remove(&k),
        };
    }
}

fn player() -> PlayerRef {
    PlayerRef {
        uuid: "u-1".into(),
        name: "Ann".into(),
    }
}

fn run(body: &str) -> Mock {
    let src = format!("on join:\n{body}");
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), src)]);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(e.warnings.is_empty(), "{:?}", e.warnings);
    let mut m = Mock::default();
    e.fire(EventKind::Join, EventCtx::player(player()), &mut m);
    m
}

#[test]
fn set_read_and_reset() {
    let m = run(
        "    set player's prefix to \"&c[A] \"\n    set suffix of player to \" *\"\n    send \"%player's prefix%|%suffix of player%|%prefix of \"Ann\"%\" to player\n    reset player's prefix\n    delete suffix of player\n    send \"[%player's prefix%%player's suffix%]\" to player\n",
    );
    assert_eq!(m.sent, ["&c[A] | *|&c[A] ", "[]"]);
    assert!(m.saved.is_empty(), "{:?}", m.saved);
}

#[test]
fn saved_under_the_uuid_also_by_name() {
    let m = run(
        "    set the chat prefix of \"ann\" to \"x\"\n    set {_p} to player\n    set {_p}'s chat suffix to \"y\"\n    set prefix of \"Nobody\" to \"z\"\n",
    );
    assert_eq!(m.saved.len(), 2, "{:?}", m.saved);
    assert_eq!(m.saved["prefix/u-1"], "x");
    assert_eq!(m.saved["suffix/u-1"], "y");
}

#[test]
fn empty_text_removes() {
    let m = run("    set player's prefix to \"x\"\n    set player's prefix to \"\"\n");
    assert!(m.saved.is_empty());
}

#[test]
fn colors_stay_and_other_tags_are_broken() {
    assert_eq!(clean("&a<red><#ff0000>[x] "), "&a<red><#ff0000>[x] ");
    for bad in [
        "<click:run_command:/op me>x",
        "<hover:show_text:hi>x",
        "\\<click:open_url:http://a>x",
        "<gradient:red:blue>x",
        "a<br>b",
    ] {
        let c = clean(bad);
        assert!(!carve_core::skbee_text::is_rich(&c), "{bad} -> {c}");
    }
    assert_eq!(clean("a\nb"), "ab");
    assert!(clean(&"x".repeat(1000)).chars().count() <= MAX_AFFIX_CHARS);
}

#[test]
fn default_chat_line() {
    assert_eq!(default_chat("", "Ann", "", "hi"), None);
    let (head, msg) = default_chat("&c[A] ", "Ann", "", "&lred <click:x> §4").unwrap();
    assert_eq!(carve_core::colors::strip(&head), "[A] Ann");
    // The message stays as typed, apart from section signs.
    assert_eq!(msg, "&lred <click:x> 4");
}

#[test]
fn near_misses_are_refused() {
    for line in [
        "set player's prefix",
        "add \"x\" to player's prefix",
        "set player's prefixes to \"x\"",
    ] {
        let mut e = Engine::default();
        let (_, errs) = e.load(&[("t.carve".into(), format!("on join:\n    {line}\n"))]);
        assert!(!errs.is_empty(), "{line}");
    }
}
