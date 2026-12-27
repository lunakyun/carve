//! The built-in economy (`player's balance`, `set/add/remove ... balance`),
//! its saving, and `loop all offline players` over the players saved at load.

use carve_core::economy::{Balances, EcoOp, MAX_ACCOUNTS, MAX_BALANCE};
use carve_core::persist::Seen;
use carve_core::*;

#[derive(Default)]
struct Mock {
    calls: Vec<String>,
    now: u64,
}

impl Mock {
    fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.calls)
    }
}

impl Host for Mock {
    fn send_message(&mut self, to: &Recipient, text: &str) {
        let who = match to {
            Recipient::Player(p) => p.name.clone(),
            Recipient::Console => "console".into(),
        };
        self.calls.push(format!("send {who} {text}"));
    }
    fn broadcast(&mut self, _: &str) {}
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == "u1").then(|| "Steve".to_string())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case("steve").then(steve)
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve()]
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        self.now
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        if level == LogLevel::Error {
            self.calls.push(format!("ERROR {msg}"));
        }
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn alex() -> PlayerRef {
    PlayerRef {
        uuid: "u2".into(),
        name: "Alex".into(),
    }
}

fn engine(src: &str) -> Engine {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), src.into())]);
    assert!(
        errs.iter().all(|e| e.warning),
        "unexpected errors: {}",
        errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
    );
    assert!(errs.is_empty(), "no warnings either: {errs:?}");
    e
}

fn cmd(e: &mut Engine, name: &str, args: &str, h: &mut Mock) -> CommandOutcome {
    e.run_command(name, Recipient::Player(steve()), args, h)
}

// ---------- syntax ----------

#[test]
fn balance_starts_at_zero_and_reads_three_ways() {
    let mut e = engine(
        "command /b:\n    trigger:\n        send \"%player's balance% %balance of player% %player's money%\"\n",
    );
    let mut h = Mock::default();
    cmd(&mut e, "b", "", &mut h);
    assert_eq!(h.take(), ["send Steve 0 0 0"]);
}

#[test]
fn set_add_remove_subtract_and_reset() {
    let mut e = engine(
        "command /eco:\n    trigger:\n        set player's balance to 100\n        add 50 to player's balance\n        remove 20 from balance of player\n        subtract 5 from player's money\n        send \"%player's balance%\"\n        add 1.5 to money of player\n        send \"%balance of player%\"\n        reset player's balance\n        send \"%player's balance%\"\n",
    );
    let mut h = Mock::default();
    cmd(&mut e, "eco", "", &mut h);
    assert_eq!(h.take(), ["send Steve 125", "send Steve 126.5", "send Steve 0"]);
}

#[test]
fn balance_never_goes_below_zero() {
    let mut e = engine(
        "command /broke:\n    trigger:\n        set player's balance to 10\n        remove 25 from player's balance\n        send \"%player's balance%\"\n",
    );
    let mut h = Mock::default();
    cmd(&mut e, "broke", "", &mut h);
    assert_eq!(h.take(), ["send Steve 0"]);
}

#[test]
fn balance_comparisons() {
    let mut e = engine(
        "command /rich:\n    trigger:\n        set player's balance to 150\n        if player's balance is greater than 100:\n            send \"rich\"\n        if player's balance is less than 100:\n            send \"poor\"\n        if balance of player >= 150:\n            send \"exactly\"\n        player's money is at least 200\n        send \"never\"\n",
    );
    let mut h = Mock::default();
    cmd(&mut e, "rich", "", &mut h);
    assert_eq!(h.take(), ["send Steve rich", "send Steve exactly"]);
}

#[test]
fn offline_players_have_a_balance_by_uuid() {
    let mut e = engine(
        "command /pay <offline player> <number>:\n    trigger:\n        remove arg-2 from player's balance\n        add arg-2 to arg-1's balance\n        send \"%arg-1%: %arg-1's balance%, me: %player's balance%\"\n",
    );
    e.remember_players([alex()]);
    e.balances.set("u1", 30.0, 0).unwrap();
    let mut h = Mock::default();
    cmd(&mut e, "pay", "alex 12", &mut h);
    assert_eq!(h.take(), ["send Steve Alex: 12, me: 18"]);
    assert_eq!(e.balances.get("u2"), 12.0, "Alex's saved uuid is used");
}

#[test]
fn loop_values_and_variables_holding_players() {
    let mut e = engine(
        "command /all:\n    trigger:\n        loop all offline players:\n            add 5 to loop-offline player's balance\n        set {_p} to player\n        send \"%{_p}'s balance% %balance of {_p}%\"\n",
    );
    e.remember_players([alex()]);
    let mut h = Mock::default();
    cmd(&mut e, "all", "", &mut h);
    assert_eq!(h.take(), ["send Steve 5 5"]);
    assert_eq!(e.balances.get("u2"), 5.0);
}

#[test]
fn a_wrong_type_is_a_load_error() {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[(
        "t.carve".into(),
        "command /x:\n    trigger:\n        set player's balance to \"lots\"\n".into(),
    )]);
    assert!(errs.iter().any(|e| !e.warning), "{errs:?}");
}

#[test]
fn patterns_compile() {
    carve_core::compile::check_registry().unwrap();
}

// ---------- saving ----------

#[test]
fn changes_wait_for_the_save_delay_then_go_out_once() {
    let mut e = engine("command /s:\n    trigger:\n        set player's balance to 7\n");
    let mut h = Mock {
        now: 1_000,
        ..Mock::default()
    };
    cmd(&mut e, "s", "", &mut h);
    assert!(e.persist_due(2_000).is_none(), "too soon");
    let c = e.persist_due(6_000).expect("due after 5 seconds");
    assert_eq!(c.balances, vec![("u1".to_string(), Some(b"7".to_vec()))]);
    assert!(c.vars.is_empty() && c.bounds.is_empty());
    assert!(e.persist_due(20_000).is_none(), "nothing new");
}

#[test]
fn reset_deletes_the_row_and_persist_now_flushes_at_once() {
    let mut e = engine("command /r:\n    trigger:\n        reset player's balance\n");
    e.balances = Balances::from_entries([("u1".to_string(), b"9".to_vec())]).0;
    let mut h = Mock::default();
    cmd(&mut e, "r", "", &mut h);
    let c = e.persist_now().expect("flushed on stop or reload");
    assert_eq!(c.balances, vec![("u1".to_string(), None)]);
    assert!(e.persist_now().is_none());
}

#[test]
fn rows_round_trip_and_bad_rows_are_reported() {
    let mut b = Balances::default();
    b.set("a", 12.25, 0).unwrap();
    b.set("b", 3.0, 0).unwrap();
    let (back, bad) = Balances::from_entries(b.entries());
    assert!(bad.is_empty());
    assert_eq!(back.get("a"), 12.25);
    assert_eq!(back.get("b"), 3.0);
    let (back, bad) = Balances::from_entries([
        ("ok".to_string(), b"4".to_vec()),
        ("junk".to_string(), b"lots".to_vec()),
        ("nan".to_string(), b"NaN".to_vec()),
    ]);
    assert_eq!(back.len(), 1);
    assert_eq!(bad, ["junk", "nan"]);
}

#[test]
fn limits_hold() {
    let mut b = Balances::default();
    b.set("a", 1e30, 0).unwrap();
    assert_eq!(b.get("a"), MAX_BALANCE);
    assert!(b.set("a", f64::NAN, 0).is_err());
    assert!(b.apply(EcoOp::Add, "a", f64::INFINITY, 0).is_err());
    let rows = (0..MAX_ACCOUNTS).map(|i| (format!("u{i}"), b"1".to_vec()));
    let (mut full, _) = Balances::from_entries(rows);
    assert_eq!(full.len(), MAX_ACCOUNTS);
    assert!(full.set("new", 1.0, 0).is_err(), "no account past the cap");
    full.set("u0", 2.0, 0).unwrap();
    full.set("u0", 0.0, 0).unwrap();
    full.set("new", 1.0, 0).unwrap();
}

#[test]
fn a_runtime_error_stops_the_trigger() {
    let mut e =
        engine("command /n:\n    trigger:\n        set player's balance to 1 / 0\n        send \"after\"\n");
    let mut h = Mock::default();
    cmd(&mut e, "n", "", &mut h);
    let out = h.take();
    assert!(out.iter().all(|l| l != "send Steve after"), "{out:?}");
}

// ---------- players that ever joined ----------

#[test]
fn loop_all_offline_players_covers_saved_players() {
    let mut e = engine(
        "command /everyone:\n    trigger:\n        loop all offline players:\n            send \"%loop-offline player%\"\n",
    );
    e.remember_players([alex()]);
    let mut h = Mock::default();
    cmd(&mut e, "everyone", "", &mut h);
    assert_eq!(h.take(), ["send Steve Steve", "send Steve Alex"]);
}

#[test]
fn a_rejoin_with_a_new_name_updates_the_known_name() {
    let mut e = engine(
        "command /everyone:\n    trigger:\n        loop all offline players:\n            send \"%loop-offline player%\"\n",
    );
    e.remember_players([alex()]);
    let mut h = Mock::default();
    e.fire(
        EventKind::Join,
        EventCtx::player(PlayerRef {
            uuid: "u2".into(),
            name: "Alexa".into(),
        }),
        &mut h,
    );
    cmd(&mut e, "everyone", "", &mut h);
    assert_eq!(h.take(), ["send Steve Steve", "send Steve Alexa"]);
}

#[test]
fn seen_rows_keep_the_name_and_read_old_rows() {
    let s = Seen {
        uuid: "u2".into(),
        first_ms: 1234,
        name: Some("Alex".into()),
    };
    assert_eq!(s.value(), b"1234 Alex");
    assert_eq!(Seen::from_row("u2".into(), &s.value()), s);
    // Rows from 0.3.3 and older hold only the time.
    let old = Seen::from_row("u3".into(), b"99");
    assert_eq!(old.first_ms, 99);
    assert_eq!(old.name, None);
    assert_eq!(old.value(), b"99");
    assert_eq!(Seen::from_row("u4".into(), b"garbage").first_ms, 0);
}

#[test]
fn known_players_are_capped() {
    let n = carve_core::engine::MAX_KNOWN_PLAYERS + 5;
    let mut e = engine(
        "command /c:
    trigger:
        set {_n} to 0
        loop all offline players:
            add 1 to {_n}
        send \"%{_n}%\"
",
    );
    e.remember_players((0..n).map(|i| PlayerRef {
        uuid: format!("u{i}"),
        name: format!("P{i}"),
    }));
    let mut h = Mock::default();
    cmd(&mut e, "c", "", &mut h);
    // u1 (Steve, online) is among the known ones.
    assert_eq!(
        h.take(),
        [format!("send Steve {}", carve_core::engine::MAX_KNOWN_PLAYERS)]
    );
}
