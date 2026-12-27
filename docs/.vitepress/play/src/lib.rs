//! Runs real Carve scripts on the docs home page. The page passes one JSON
//! request to `call` and gets one JSON answer; see `TryCarve.vue`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use carve_core::compile::{Cond, Code, EventKind, Instr, compile_all};
use carve_core::engine::{CommandOutcome, Engine, EventCtx, trigger_label};
use carve_core::host::{Host, LogLevel};
use carve_core::value::{PlayerRef, Recipient};
use carve_core::vars::Variables;
use serde_json::{Value as Json, json};

const PLAYER: &str = "mochi";
const MAX_OUT: usize = 200;

/// A server with one player on it. It writes down what a script does.
struct Page {
    out: Vec<Json>,
    lines: Vec<usize>,
    waits: Vec<(u64, u64)>,
    health: f64,
}

impl Page {
    fn say(&mut self, kind: &str, text: impl Into<String>) {
        if self.out.len() < MAX_OUT {
            self.out.push(json!({ "kind": kind, "text": text.into() }));
        }
    }
}

impl Host for Page {
    fn send_message(&mut self, to: &Recipient, text: &str) {
        self.say(if matches!(to, Recipient::Console) { "console" } else { "chat" }, text);
    }
    fn broadcast(&mut self, text: &str) {
        self.say("chat", text);
    }
    fn send_title(&mut self, _: &PlayerRef, title: &str, subtitle: Option<&str>) {
        self.say("title", title);
        if let Some(s) = subtitle {
            self.say("subtitle", s);
        }
    }
    fn send_action_bar(&mut self, _: &PlayerRef, text: &str) {
        self.say("actionbar", text);
    }
    fn heal(&mut self, p: &PlayerRef) {
        self.set_health(p, 20.0);
    }
    fn set_health(&mut self, _: &PlayerRef, health: f64) {
        self.health = health.clamp(0.0, 20.0);
        self.out.push(json!({ "kind": "health", "text": "", "health": self.health }));
    }
    fn kill(&mut self, p: &PlayerRef) {
        self.set_health(p, 0.0);
    }
    fn teleport(&mut self, p: &PlayerRef, x: f64, y: f64, z: f64) {
        self.say("server", format!("teleport {} {x} {y} {z}", p.name));
    }
    fn execute_command(&mut self, command: &str) {
        self.say("server", format!("/{command}"));
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == player().uuid).then(|| PLAYER.to_string())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case(PLAYER).then(player)
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn effect_at(&mut self, _: &Arc<str>, line: usize) {
        if self.lines.last() != Some(&line) && self.lines.len() < 2000 {
            self.lines.push(line);
        }
    }
    fn schedule_wait(&mut self, ticks: u64, token: u64) {
        self.waits.push((ticks, token));
    }
    fn now(&mut self) -> u64 {
        self.wall_clock_millis() as u64
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        let kind = match level {
            LogLevel::Info => "console",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        };
        self.say(kind, msg);
    }
}

fn player() -> PlayerRef {
    PlayerRef { uuid: "6d6f6368-6900-4000-8000-000000000001".into(), name: PLAYER.into() }
}

struct State {
    engine: Engine,
    page: Page,
    vars: BTreeMap<String, String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        engine: Engine::new(Default::default()),
        page: Page { out: Vec::new(), lines: Vec::new(), waits: Vec::new(), health: 20.0 },
        vars: BTreeMap::new(),
    });
    static ANSWER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// `Send` from `Send { text: .. }`.
fn variant(debug: String) -> String {
    let name: String = debug.chars().take_while(|c| c.is_alphanumeric()).collect();
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn cond_name(c: &Cond) -> String {
    variant(format!("{c:?}"))
}

/// Opcode, detail and jump target of one instruction.
fn describe(i: &Instr) -> (String, String, Option<usize>) {
    let op = |s: &str| s.to_string();
    match i {
        Instr::Eff(e) => (variant(format!("{e:?}")), String::new(), None),
        Instr::JumpIfNot(c, t) => (op("jump_if_not"), cond_name(c), Some(*t)),
        Instr::Jump(t) => (op("jump"), String::new(), Some(*t)),
        Instr::LoopInit(s) => (op("loop_init"), variant(format!("{s:?}")), None),
        Instr::LoopNext(t) => (op("loop_next"), op("done"), Some(*t)),
        Instr::LoopBreak(t) => (op("loop_break"), String::new(), Some(*t)),
        Instr::LoopPop => (op("loop_pop"), String::new(), None),
        Instr::Stop => (op("stop"), String::new(), None),
        Instr::Call(f, args) => (op("call"), format!("fn#{f}, {} args", args.len()), None),
        Instr::Return(_) => (op("return"), String::new(), None),
        Instr::StopUnless(c) => (op("stop_unless"), cond_name(c), None),
        Instr::CatchBegin(t) => (op("catch_begin"), String::new(), Some(*t)),
        Instr::CatchEnd => (op("catch_end"), String::new(), None),
    }
}

fn listing(label: String, code: &Code) -> Json {
    let instrs: Vec<Json> = code
        .instrs
        .iter()
        .enumerate()
        .map(|(n, i)| {
            let (op, detail, to) = describe(i);
            json!({ "op": op, "detail": detail, "to": to, "line": code.lines.get(n) })
        })
        .collect();
    json!({ "label": label, "line": code.line, "instrs": instrs })
}

fn load(s: &mut State, file: &str, src: &str) -> Json {
    let files = [(file.to_string(), src.to_string())];
    let compiled = compile_all(&files);
    let mut code: Vec<Json> = Vec::new();
    for (_, triggers) in &compiled.files {
        code.extend(triggers.iter().map(|t| listing(trigger_label(t), &t.code)));
    }
    for f in compiled.functions.iter().flatten() {
        code.push(listing(format!("function #{}", code.len()), &f.code));
    }
    let (sum, errors) = s.engine.reload(&files);
    let errors: Vec<Json> = errors
        .iter()
        .map(|e| json!({ "line": e.line, "warning": e.warning, "text": e.skript_lines() }))
        .collect();
    let on: Vec<&str> = [(EventKind::Join, "join"), (EventKind::Chat, "chat"), (EventKind::Break, "break"), (EventKind::Quit, "quit")]
        .into_iter()
        .filter(|(k, _)| s.engine.table().has_event(*k))
        .map(|(_, n)| n)
        .collect();
    s.engine.fire(EventKind::Load, EventCtx::console(), &mut s.page);
    json!({ "errors": errors, "code": code, "triggers": sum.triggers, "functions": sum.functions,
            "commands": sum.commands, "on": on })
}

fn handle(s: &mut State, req: &Json) -> Json {
    let text = |k: &str| req[k].as_str().unwrap_or("");
    s.page.out.clear();
    s.page.lines.clear();
    s.page.waits.clear();
    let mut info = Json::Null;
    match text("do") {
        "load" => info = load(s, text("file"), text("src")),
        "join" => drop(s.engine.fire(EventKind::Join, EventCtx::player(player()), &mut s.page)),
        "quit" => drop(s.engine.fire(EventKind::Quit, EventCtx::player(player()), &mut s.page)),
        "break" => {
            let mut ctx = EventCtx::player(player());
            ctx.block = Some("pumpkin".into());
            ctx.block_at = Some((8.0, 64.0, 8.0, Some("overworld".into())));
            s.engine.fire(EventKind::Break, ctx, &mut s.page);
        }
        "chat" => {
            let r = s.engine.fire(EventKind::Chat, EventCtx::chat(player(), text("text")), &mut s.page);
            if !r.cancelled {
                s.page.out.insert(0, json!({ "kind": "chat", "text": format!("<{PLAYER}> {}", text("text")) }));
            }
        }
        "hurt" => s.page.health = 6.0,
        "command" => {
            let (name, args) = text("text").trim_start_matches('/').split_once(' ').unwrap_or((text("text"), ""));
            match s.engine.run_command(name, Recipient::Player(player()), args, &mut s.page) {
                CommandOutcome::Ran => {}
                CommandOutcome::NotFound => s.page.say("error", format!("Unknown command: {name}")),
                CommandOutcome::NoPermission(m) => s.page.say("error", m.unwrap_or_else(|| "No permission".into())),
                CommandOutcome::Usage(m) => s.page.say("error", m),
            }
        }
        "resume" => s.engine.resume(req["token"].as_u64().unwrap_or(0), &mut s.page),
        "reset" => {
            s.engine = Engine::new(Default::default());
            s.vars.clear();
        }
        _ => {}
    }
    if let Some(c) = s.engine.persist_now() {
        for (name, value) in c.vars {
            match value {
                Some(v) => {
                    let (one, _) = Variables::from_entries([(name.clone(), v)]);
                    s.vars.insert(name.clone(), one.get(&name).to_string())
                }
                None => s.vars.remove(&name),
            };
        }
    }
    let waits: Vec<Json> = s.page.waits.iter().map(|(t, k)| json!({ "ticks": t, "token": k })).collect();
    let vars: Vec<Json> = s.vars.iter().take(50).map(|(k, v)| json!([k, v])).collect();
    json!({ "info": info, "out": s.page.out, "lines": s.page.lines, "waits": waits, "vars": vars, "health": s.page.health })
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Takes a request made with `alloc`; returns the answer's length.
///
/// # Safety
/// `ptr` and `len` must come from one `alloc` call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn call(ptr: *mut u8, len: usize) -> usize {
    let bytes = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) };
    let req: Json = serde_json::from_slice(&bytes).unwrap_or(Json::Null);
    let answer = STATE.with(|s| handle(&mut s.borrow_mut(), &req)).to_string().into_bytes();
    ANSWER.with(|a| {
        *a.borrow_mut() = answer;
        a.borrow().len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn answer() -> *const u8 {
    ANSWER.with(|a| a.borrow().as_ptr())
}
