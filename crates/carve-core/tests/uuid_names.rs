//! `use player UUIDs in variable names` and `/carve uuids`.

use carve_core::admin::{AdminEnv, ScriptStore, admin};
use carve_core::config::Config;
use carve_core::uuid_vars::{apply, is_uuid, plan};
use carve_core::vars::Variables;
use carve_core::*;

const STEVE: &str = "11111111-1111-1111-1111-111111111111";
const ALEX: &str = "22222222-2222-2222-2222-222222222222";
const SAM1: &str = "33333333-3333-3333-3333-333333333333";
const SAM2: &str = "44444444-4444-4444-4444-444444444444";

fn p(uuid: &str, name: &str) -> PlayerRef {
    PlayerRef {
        uuid: uuid.into(),
        name: name.into(),
    }
}

#[derive(Default)]
struct H {
    out: Vec<String>,
    /// `None`: the backup fails.
    backup: Option<usize>,
    backups: usize,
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
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == STEVE).then(|| "Steve".into())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case("steve").then(|| p(STEVE, "Steve"))
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![p(STEVE, "Steve")]
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _: LogLevel, _: &str) {}
    fn backup_store(&mut self) -> Result<(String, usize), String> {
        self.backups += 1;
        match self.backup {
            Some(n) => Ok(("carve.redb.backup-1".into(), n)),
            None => Err("disk full".into()),
        }
    }
}

struct NoScripts;

impl ScriptStore for NoScripts {
    fn list(&mut self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    fn read(&mut self, _: &str) -> Result<String, String> {
        Err("none".into())
    }
    fn rename(&mut self, _: &str, _: &str) -> Result<(), String> {
        Err("none".into())
    }
}

fn keys(v: &Variables) -> Vec<String> {
    v.keys_with_prefix("")
}

fn vars(names: &[&str]) -> Variables {
    let mut v = Variables::default();
    for (i, n) in names.iter().enumerate() {
        v.set((*n).into(), Value::Num(i as f64));
    }
    v
}

fn run(src: &str, uuids: bool) -> (Engine, H) {
    let mut e = Engine::default();
    e.apply_config(&Config {
        uuid_names: uuids,
        ..Config::default()
    });
    let (_, errs) = e.load(&[("t.carve".into(), format!("on join:\n{src}"))]);
    assert!(errs.is_empty(), "{errs:?}");
    let mut h = H::default();
    e.fire(EventKind::Join, EventCtx::player(p(STEVE, "Steve")), &mut h);
    (e, h)
}

#[test]
fn the_setting_is_off_by_default_and_names_are_written_as_before() {
    assert!(!Config::default().uuid_names);
    let (c, w) = Config::parse("use player UUIDs in variable names: true");
    assert!(c.uuid_names && w.is_empty(), "{w:?}");
    let (e, _) = run(
        "    set {a::%player%} to 1\n    set {b::%uuid of player%} to 1",
        false,
    );
    assert_eq!(keys(&e.vars), vec!["a::steve".to_string(), format!("b::{STEVE}")]);
}

#[test]
fn with_it_players_in_names_are_their_uuid() {
    let src = "    set {a::%player%} to 1\n    set {_p} to player\n    set {b.%{_p}%} to 2\n    set {c::%name of player%} to 3\n    set {d::%player%::%player%} to 4\n    loop {a::*}:\n        send \"%loop-index%\" to player\n        set {_n} to loop-index\n        send \"hi %name of {_n}%\" to player\n    send \"%{a::%player%}% %player%\" to player";
    let (e, h) = run(src, true);
    assert_eq!(
        keys(&e.vars),
        vec![
            format!("a::{STEVE}"),
            format!("b.{STEVE}"),
            "c::steve".to_string(),
            format!("d::{STEVE}::{STEVE}"),
        ]
    );
    // Messages still show the name; a UUID text finds the player.
    assert_eq!(
        h.out,
        vec![STEVE.to_string(), "hi Steve".into(), "1 Steve".into()]
    );
}

#[test]
fn only_whole_parts_that_are_known_names_move() {
    let v = vars(&[
        "home::steve",
        "steve::money",
        "pay::steve::alex",
        "kit::stevens",
        "steve.x",
        "owner::nobody",
        "count",
    ]);
    let plan = plan(&v, &[p(STEVE, "Steve"), p(ALEX, "Alex")]);
    assert_eq!(
        plan.moves,
        vec![
            ("home::steve".into(), format!("home::{STEVE}")),
            ("pay::steve::alex".into(), format!("pay::{STEVE}::{ALEX}")),
            ("steve::money".into(), format!("{STEVE}::money")),
        ]
    );
    assert_eq!(plan.players["steve"], 3);
    assert_eq!(plan.players["alex"], 1);
    assert!(plan.taken.is_empty() && plan.ambiguous.is_empty());
}

#[test]
fn a_name_two_players_had_is_left_alone() {
    let mut v = vars(&["a::sam", "b::sam::steve", "c::steve"]);
    let plan = plan(&v, &[p(SAM1, "Sam"), p(SAM2, "sam"), p(STEVE, "Steve")]);
    assert_eq!(plan.ambiguous.iter().collect::<Vec<_>>(), ["sam"]);
    assert_eq!(apply(&mut v, &plan), 1);
    assert_eq!(
        keys(&v),
        vec![
            "a::sam".to_string(),
            "b::sam::steve".into(),
            format!("c::{STEVE}")
        ]
    );
}

#[test]
fn an_existing_variable_is_never_overwritten() {
    let uuid_key = format!("a::{STEVE}");
    let mut v = vars(&["a::steve", &uuid_key, "b::steve"]);
    let plan = plan(&v, &[p(STEVE, "Steve")]);
    assert_eq!(plan.taken, vec![("a::steve".into(), uuid_key.clone())]);
    assert_eq!(apply(&mut v, &plan), 1);
    assert_eq!(v.get("a::steve"), Value::Num(0.0));
    assert_eq!(v.get(&uuid_key), Value::Num(1.0));
    assert_eq!(v.get(&format!("b::{STEVE}")), Value::Num(2.0));
    // A target made after the plan is kept too.
    let mut v = vars(&["a::steve"]);
    let plan = carve_core::uuid_vars::plan(&v, &[p(STEVE, "Steve")]);
    v.set(uuid_key.clone(), Value::Num(9.0));
    assert_eq!(apply(&mut v, &plan), 0);
    assert_eq!(
        (v.get("a::steve"), v.get(&uuid_key)),
        (Value::Num(0.0), Value::Num(9.0))
    );
}

fn command(backup: Option<usize>, args: &str) -> (Engine, H, String) {
    let mut e = Engine::new(vars(&["a::steve", "plain"]));
    e.vars.clear_changes();
    e.remember_player(p(STEVE, "Steve"));
    let mut h = H {
        backup,
        ..H::default()
    };
    let env = AdminEnv {
        sender: Recipient::Console,
        allowed: &|_| false,
        version: "0",
        api: "0",
        data_folder: "d",
    };
    let out = admin(&mut e, &mut NoScripts, &mut h, &env, args).lines.join("\n");
    (e, h, out)
}

#[test]
fn the_command_is_a_dry_run_without_confirm() {
    let (e, h, out) = command(Some(2), "uuids");
    assert_eq!(keys(&e.vars), ["a::steve", "plain"]);
    assert_eq!(h.backups, 0);
    assert!(
        out.contains("1 of 2 variable(s)") && out.contains("Nothing was changed"),
        "{out}"
    );
    let (e, h, out) = command(Some(2), "uuids now");
    assert_eq!((keys(&e.vars).len(), h.backups), (2, 0));
    assert!(out.contains("Usage"), "{out}");
}

#[test]
fn confirm_backs_up_first_and_stops_when_that_fails() {
    for backup in [None, Some(1)] {
        let (e, h, out) = command(backup, "uuids confirm");
        assert_eq!(keys(&e.vars), ["a::steve", "plain"], "{out}");
        assert_eq!(h.backups, 1);
        assert!(out.contains("Nothing was changed"), "{out}");
    }
    let (mut e, _, out) = command(Some(2), "uuids confirm");
    assert_eq!(keys(&e.vars), [format!("a::{STEVE}"), "plain".into()]);
    assert!(
        out.contains("Moved 1") && out.contains("carve.redb.backup-1"),
        "{out}"
    );
    // One batch for the store: the new name and the removed one together.
    let changes = e.persist_now().unwrap().vars;
    assert_eq!(changes.len(), 2);
}

#[test]
fn uuid_text() {
    assert!(is_uuid(STEVE));
    assert!(!is_uuid("Steve") && !is_uuid("11111111-1111-1111-1111-11111111111"));
}
