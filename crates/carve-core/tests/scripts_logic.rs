//! Conditions, sections, expressions, structures and event names that public
//! Skript scripts use.

use std::collections::HashMap;

use carve_core::compile::{EventKind, compile_file};
use carve_core::*;

#[derive(Default)]
struct Mock {
    calls: Vec<String>,
    online: HashMap<String, String>, // uuid -> name
    perms: Vec<(String, String)>,    // (uuid, node)
    waits: Vec<(u64, u64)>,          // (ticks, token)
    now: u64,
    logs: Vec<(LogLevel, String)>,
    resolves: usize,
    held: Option<(String, u32)>,
    inv: HashMap<String, u32>,
}

impl Mock {
    fn with_steve() -> Self {
        let mut m = Mock::default();
        m.online.insert("u1".into(), "Steve".into());
        m
    }
    fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.calls)
    }
    fn errors(&self) -> Vec<&String> {
        self.logs
            .iter()
            .filter(|(l, _)| *l == LogLevel::Error)
            .map(|(_, m)| m)
            .collect()
    }
}

fn who(r: &Recipient) -> String {
    match r {
        Recipient::Player(p) => p.name.clone(),
        Recipient::Console => "console".into(),
    }
}

impl Host for Mock {
    fn send_message(&mut self, to: &Recipient, text: &str) {
        self.calls.push(format!("send {} {}", who(to), text));
    }
    fn broadcast(&mut self, text: &str) {
        self.calls.push(format!("broadcast {text}"));
    }
    fn send_title(&mut self, p: &PlayerRef, title: &str, sub: Option<&str>) {
        self.calls
            .push(format!("title {} {} / {}", p.name, title, sub.unwrap_or("-")));
    }
    fn send_action_bar(&mut self, p: &PlayerRef, text: &str) {
        self.calls.push(format!("actionbar {} {}", p.name, text));
    }
    fn heal(&mut self, p: &PlayerRef) {
        self.calls.push(format!("heal {}", p.name));
    }
    fn set_health(&mut self, p: &PlayerRef, h: f64) {
        self.calls.push(format!("health {} {h}", p.name));
    }
    fn kill(&mut self, p: &PlayerRef) {
        self.calls.push(format!("kill {}", p.name));
    }
    fn teleport(&mut self, p: &PlayerRef, x: f64, y: f64, z: f64) {
        self.calls.push(format!("tp {} {x} {y} {z}", p.name));
    }
    fn execute_command(&mut self, c: &str) {
        self.calls.push(format!("cmd {c}"));
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        self.resolves += 1;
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
    fn has_permission(&mut self, p: &PlayerRef, node: &str) -> bool {
        self.perms.iter().any(|(u, n)| *u == p.uuid && n == node)
    }
    fn schedule_wait(&mut self, ticks: u64, token: u64) {
        self.waits.push((ticks, token));
    }
    fn now(&mut self) -> u64 {
        self.now
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        self.logs.push((level, msg.to_string()));
    }
    fn player_location(&mut self, p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        self.online
            .contains_key(&p.uuid)
            .then(|| (1.5, 64.0, -3.0, "world".to_string()))
    }
    fn teleport_to(&mut self, p: &PlayerRef, x: f64, y: f64, z: f64, world: Option<&str>) {
        self.calls
            .push(format!("tp {} {x} {y} {z} {}", p.name, world.unwrap_or("-")));
    }
    fn held_item(&mut self, _p: &PlayerRef) -> Option<(String, u32)> {
        self.held.clone()
    }
    fn count_item(&mut self, _p: &PlayerRef, id: &str) -> u32 {
        self.inv.get(id).copied().unwrap_or(0)
    }
    fn health(&mut self, _p: &PlayerRef) -> Option<f64> {
        Some(17.0)
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        let mut v: Vec<PlayerRef> = self
            .online
            .iter()
            .map(|(u, n)| PlayerRef {
                uuid: u.clone(),
                name: n.clone(),
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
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
    let (_, errs) = e.load(&[("test.carve".into(), src.into())]);
    assert!(
        errs.is_empty(),
        "unexpected errors: {}",
        errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
    );
    e
}

fn errors_of(src: &str) -> Vec<ScriptError> {
    compile_file("bad.carve", src).err().unwrap_or_default()
}

fn join(src: &str) -> Vec<String> {
    let mut e = engine(src);
    let mut h = Mock::with_steve();
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    assert!(h.errors().is_empty(), "runtime errors: {:?}", h.errors());
    h.take()
}

fn lines_of(src: &str) -> Vec<usize> {
    errors_of(src).iter().map(|e| e.line).collect()
}

/// The join trigger with `body` inside, and what it broadcast.
fn said(body: &str) -> Vec<String> {
    let body: String = body.lines().map(|l| format!("    {l}\n")).collect();
    join(&format!("on join:\n{body}"))
        .iter()
        .map(|c| c.trim_start_matches("broadcast ").to_string())
        .collect()
}

#[test]
fn if_all_and_if_any_with_then() {
    let body = r#"set {_n} to 3
if all:
    {_n} is 3
    {_n} > 1
then:
    broadcast "all"
if any:
    {_n} is 9
    {_n} is 8
then run:
    broadcast "wrong"
else if all:
    {_n} is 3
then:
    broadcast "second"
else:
    broadcast "wrong""#;
    assert_eq!(said(body), ["all", "second"]);
}

#[test]
fn if_all_needs_then() {
    assert_eq!(
        lines_of("on join:\n    if all:\n        1 is 1\n    broadcast \"a\"\n"),
        [2]
    );
}

#[test]
fn a_broken_condition_is_one_error_with_its_else() {
    let src = "on join:\n    if frobnicated:\n        broadcast \"a\"\n    else if 1 is 1:\n        broadcast \"b\"\n    else:\n        broadcast \"c\"\n    broadcast \"d\"\n";
    assert_eq!(lines_of(src), [2]);
    // An `else` with no `if` is still an error.
    assert_eq!(lines_of("on join:\n    else:\n        broadcast \"c\"\n"), [2]);
}

#[test]
fn a_condition_as_a_section_and_as_true_or_false() {
    let body = r#"set {_n} to 4
{_n} <= 4:
    broadcast "small"
else:
    broadcast "big"
(true):
    broadcast "yes"
if false:
    broadcast "wrong"
chance of 100%:
    broadcast "lucky""#;
    assert_eq!(said(body), ["small", "yes", "lucky"]);
}

#[test]
fn one_condition_for_a_list_of_values() {
    let body = r#"set {_a} to "one"
set {_b} to "two"
if {_a} contains "x" or "o":
    broadcast "1"
if {_a} does not contain "x" or "o":
    broadcast "wrong"
if {_a} does not contain "x" or "y":
    broadcast "2"
if {_a} and {_b} are set:
    broadcast "3"
if {_a} and {_c} is set:
    broadcast "wrong"
if {_c} and {_d} is not set:
    broadcast "4"
if {_c} or {_a} is set:
    broadcast "5"
if {_a}, {_b} and {_c} is not set:
    broadcast "wrong""#;
    assert_eq!(said(body), ["1", "2", "3", "4", "5"]);
}

#[test]
fn exists_is_is_set() {
    let body = r#"set {_a} to 1
if {_a} exists:
    broadcast "1"
if {_b} does not exist:
    broadcast "2""#;
    assert_eq!(said(body), ["1", "2"]);
}

#[test]
fn powers_otherwise_and_modulo() {
    let body = r#"set {_a} to 2 + 3 * 2 ^ 2
broadcast "%{_a}%"
broadcast "%2 ^ 3 ^ 2%"
set {_b} to {_missing} otherwise 7
broadcast "%{_b}%"
broadcast "%7 modulo 4%""#;
    assert_eq!(said(body), ["14", "64", "7", "3"]);
    assert_eq!(lines_of("on join:\n    set {_a} to 2 ^ \"a\"\n"), [2]);
}

#[test]
fn parsed_as_more_types() {
    let body = r#"set {_i} to "3 apples" parsed as an item type
broadcast "%{_i}%"
set {_t} to "5s" parsed as timespan
broadcast "%{_t}%"
set {_n} to "12" parsed as a number
broadcast "%{_n} + 1%"
set {_p} to "Steve" parsed as offline player
broadcast "%{_p}%"
set {_bad} to "nothing" parsed as item type
if {_bad} is not set:
    broadcast "none""#;
    assert_eq!(said(body), ["3 apple", "5 seconds", "13", "Steve", "none"]);
}

#[test]
fn short_time_spans() {
    let body = r#"broadcast "%5s%"
broadcast "%2m%""#;
    assert_eq!(said(body), ["5 seconds", "2 minutes"]);
}

#[test]
fn location_tilde_and_block_offsets() {
    let body = r#"set {_l} to location(1, 2, 3) ~ vector(0, 5, 0)
broadcast "%y-coord of {_l}%"
set {_b} to block 2 blocks above location(1, 2, 3)
broadcast "%y position of {_b}%""#;
    assert_eq!(said(body), ["7", "4"]);
}

#[test]
fn for_loops_over_lists() {
    let body = r#"set {_l::a} to 1
set {_l::b} to 2
for {_v} in {_l::*}:
    broadcast "%{_v}%"
for {_k}, {_v} in {_l::*}:
    broadcast "%{_k}%=%{_v}%"
for key {_k} and value {_v} in {_l::*}:
    broadcast "%{_k}%""#;
    assert_eq!(said(body), ["1", "2", "a=1", "b=2", "a", "b"]);
}

fn run(src: &str, typed: &str) -> Vec<String> {
    let mut e = engine(src);
    let mut h = Mock::with_steve();
    let me = Recipient::Player(steve());
    let (name, rest) = typed.split_once(' ').unwrap_or((typed, ""));
    let out = e.run_command(name, me, rest, &mut h);
    assert!(h.errors().is_empty(), "runtime errors: {:?}", h.errors());
    let mut calls = h.take();
    if let CommandOutcome::Usage(m) = out {
        calls.push(format!("usage {m}"));
    }
    calls
        .iter()
        .map(|c| c.trim_start_matches("broadcast ").to_string())
        .collect()
}

#[test]
fn plural_and_named_arguments() {
    let src = "command /n <numbers> <what: text>:\n    trigger:\n        loop arg-1:\n            broadcast \"%loop-value%\"\n        broadcast \"%{_what}%\"\n";
    assert_eq!(
        run(src, "n 1, 2 and 3 hello there"),
        ["1", "2", "3", "hello there"]
    );
    let src =
        "command /i <items>:\n    trigger:\n        loop arg:\n            broadcast \"%loop-value%\"\n";
    assert_eq!(run(src, "i diamond, iron ingot"), ["diamond", "iron ingot"]);
}

#[test]
fn optional_argument_before_a_required_one() {
    let src =
        "command /g [<number>] <text>:\n    trigger:\n        broadcast \"%arg-1 otherwise 0% %arg-2%\"\n";
    assert_eq!(run(src, "g 5 hi"), ["5 hi"]);
    assert_eq!(run(src, "g hi"), ["0 hi"]);
    assert_eq!(run(src, "g hi there"), ["0 hi there"]);
}

#[test]
fn arguments_by_type_and_as_text() {
    let src = "command /a <number> <text>:\n    trigger:\n        broadcast \"%number arg + 1% %arg-text% %args-1%\"\n";
    assert_eq!(run(src, "a 4 word"), ["5 word 4"]);
    let two = "command /a <number> <number>:\n    trigger:\n        broadcast \"%number arg%\"\n";
    assert_eq!(lines_of(two), [3]);
}

#[test]
fn function_headers_and_defaults_without_braces() {
    let src = "variables:\n    greeting = \"hi\"\nfunction one() -> number:\n    return 1\nfunction two() returns number:\n    return 2\non join:\n    broadcast \"%one() + two()%\"\n";
    assert_eq!(join(src), ["broadcast 3"]);
    let mut e = engine(src);
    let mut h = Mock::with_steve();
    e.fire(EventKind::Load, EventCtx::console(), &mut h);
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    assert!(lines_of("variables:\n    no equals sign\n") == [2]);
}

#[test]
fn event_names_skript_accepts() {
    for header in [
        "skript start",
        "enable",
        "script init",
        "inventory-click",
        "right click holding a barrier",
        "drop of a barrier",
        "consume of potion",
        "player eat bread",
        "pick up of stone or dirt",
        "death of sheep, zombie and cow",
        "right click on any trapdoor",
        "right click on sign",
        "place of ore",
    ] {
        let src = format!("on {header}:\n    broadcast \"a\"\n");
        assert!(
            compile_file("e.sk", &src).is_ok(),
            "{header}: {:?}",
            errors_of(&src)
        );
    }
    for header in ["drop of frobnicator", "enderman pickup", "disable"] {
        let src = format!("on {header}:\n    broadcast \"a\"\n");
        assert_eq!(lines_of(&src), [1], "{header}");
    }
}

#[test]
fn contractions_and_plural_is() {
    assert_eq!(
        said(
            "set {_a} to 1\nif {_a} isn't 2:\n    send \"a\"\nif {_a} aren't 1:\n    send \"b\"\nif {_a} isn't set:\n    send \"c\""
        ),
        ["send Steve a"]
    );
}

#[test]
fn a_ternary_with_a_comma_and_an_amount_of_a_variable() {
    assert_eq!(
        said("set {_a} to 3 if 1 is 2, else 4\nsend \"%{_a}%\""),
        ["send Steve 4"]
    );
    let src = "on join:\n    set {_i} to stone\n    set {_j} to 2 of {_i}\n    send \"%{_j}%\"\n";
    assert!(errors_of(src).is_empty(), "{:?}", errors_of(src));
}

#[test]
fn a_default_before_a_needed_parameter_cannot_be_left_out() {
    let f = "function f(a: text = \"x\", b: number) :: text:\n    return \"%{_a}%%{_b}%\"\n";
    let ok = format!("{f}on join:\n    send f(\"y\", 1)\n");
    assert!(errors_of(&ok).is_empty(), "{:?}", errors_of(&ok));
    let bad = format!("{f}on join:\n    send f(1)\n");
    assert!(!errors_of(&bad).is_empty());
}

#[test]
fn loops_without_all_and_over_an_inventory() {
    for body in [
        "loop entities in radius 5 of player:\n        send \"a\"",
        "loop player's inventory:\n        send \"%loop-item%\"",
        "set {_n} to number of players in world of player",
    ] {
        let src = format!("on join:\n    {body}\n");
        assert!(errors_of(&src).is_empty(), "{body}: {:?}", errors_of(&src));
    }
}
