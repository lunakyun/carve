//! Addons: other Pumpkin plugins that add effects, expressions, conditions
//! and events. They talk to Carve with JSON messages (docs/addons.md). This
//! module holds the registrations, matches their patterns at load time and
//! encodes the calls; the host only carries the bytes.
//!
//! Built-in syntax always wins: addon patterns are only tried after the
//! built-in compiler has failed, so without addons nothing here runs.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value as Json, json};

use crate::expr::{Env, Expr, Ty};
use crate::item_meta::ItemMeta;
use crate::lexer::{Tok, lex};
use crate::pattern::{Capture, Pattern};
use crate::value::{EntityRef, PlayerRef, Value};

/// The protocol version every message carries as `"carve"`.
pub const PROTOCOL: u64 = 1;
/// Largest registration message.
pub const MAX_REGISTER_BYTES: usize = 256 * 1024;
/// Largest other message or reply.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub const MAX_ADDONS: usize = 32;
/// Patterns of one addon, over all its syntax.
pub const MAX_PATTERNS: usize = 500;
/// Characters of one pattern, description or example.
pub const MAX_TEXT_FIELD: usize = 200;
/// Characters of an id, addon name, version or value name.
pub const MAX_NAME: usize = 64;
pub const MAX_LIST: usize = 1000;
pub const MAX_DEPTH: usize = 8;
/// Characters of one text value.
pub const MAX_VALUE_TEXT: usize = 16 * 1024;
/// Values in one `fire` message.
pub const MAX_EVENT_VALUES: usize = 16;
const MAX_SLOTS: usize = 8;
/// Ways one pattern can be written (`[a]` doubles it, `(a|b|c)` triples it).
const MAX_FORMS: usize = 64;
const MAX_GROUP_DEPTH: usize = 5;
/// Addon expressions matched inside each other.
const MAX_MATCH_DEPTH: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Effect,
    Expression,
    Condition,
    Event,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Effect => "effect",
            Kind::Expression => "expression",
            Kind::Condition => "condition",
            Kind::Event => "event",
        }
    }

    fn parse(s: &str) -> Option<Kind> {
        [Kind::Effect, Kind::Expression, Kind::Condition, Kind::Event]
            .into_iter()
            .find(|k| k.name() == s)
    }
}

/// One piece of syntax as an addon registered it.
#[derive(Debug, Clone, PartialEq)]
pub struct Syntax {
    pub id: String,
    pub kind: Kind,
    pub patterns: Vec<String>,
    /// Expression result type (a name from the pattern types).
    pub returns: String,
    pub settable: bool,
    pub description: String,
    pub example: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Addon {
    /// The plugin name the server reports as the sender.
    pub name: String,
    pub version: String,
    pub syntax: Vec<Syntax>,
    /// Saved, but did not show up after a server start.
    pub gone: bool,
    /// Said hello since this server start.
    pub seen: bool,
}

impl Addon {
    fn to_json(&self) -> Json {
        let syntax: Vec<Json> = self
            .syntax
            .iter()
            .map(|s| {
                json!({"id": s.id, "kind": s.kind.name(), "patterns": s.patterns, "returns": s.returns,
                       "settable": s.settable, "description": s.description, "example": s.example})
            })
            .collect();
        json!({"name": self.name, "version": self.version, "gone": self.gone, "syntax": syntax})
    }

    /// How many pieces of syntax it adds.
    pub fn count(&self) -> usize {
        self.syntax.len()
    }
}

fn str_field(o: &Map<String, Json>, key: &str, max: usize) -> Result<String, String> {
    match o.get(key) {
        None | Some(Json::Null) => Ok(String::new()),
        Some(Json::String(s)) if s.chars().count() <= max && !s.chars().any(char::is_control) => {
            Ok(s.clone())
        }
        Some(Json::String(_)) => Err(format!(
            "'{key}' is longer than {max} characters or has control characters"
        )),
        Some(_) => Err(format!("'{key}' must be text")),
    }
}

fn parse_syntax(list: &Json) -> Result<Vec<Syntax>, String> {
    let list = list.as_array().ok_or("'syntax' must be a list")?;
    if list.len() > MAX_PATTERNS {
        return Err(format!("more than {MAX_PATTERNS} pieces of syntax"));
    }
    let mut out: Vec<Syntax> = Vec::with_capacity(list.len());
    let mut total = 0;
    for item in list {
        let o = item.as_object().ok_or("each syntax entry must be an object")?;
        let id = str_field(o, "id", MAX_NAME)?;
        if id.is_empty() {
            return Err("a syntax entry has no 'id'".into());
        }
        let kind = str_field(o, "kind", MAX_NAME)?;
        let kind = Kind::parse(&kind).ok_or_else(|| format!("'{id}': unknown kind '{kind}'"))?;
        if out.iter().any(|s| s.kind == kind && s.id == id) {
            return Err(format!("two {}s have the id '{id}'", kind.name()));
        }
        let patterns = o
            .get("patterns")
            .and_then(Json::as_array)
            .ok_or_else(|| format!("'{id}': 'patterns' must be a list"))?;
        total += patterns.len();
        if patterns.is_empty() || total > MAX_PATTERNS {
            return Err(format!(
                "'{id}': needs a pattern, and an addon has at most {MAX_PATTERNS}"
            ));
        }
        let mut pats = Vec::with_capacity(patterns.len());
        for p in patterns {
            let p = p
                .as_str()
                .ok_or_else(|| format!("'{id}': a pattern must be text"))?;
            translate(p, kind).map_err(|e| format!("'{id}': pattern '{p}': {e}"))?;
            pats.push(p.to_string());
        }
        let returns = str_field(o, "returns", MAX_NAME)?;
        let returns = if returns.is_empty() {
            "object".to_string()
        } else {
            returns
        };
        if type_of(&returns).is_none() {
            return Err(format!("'{id}': unknown return type '{returns}'"));
        }
        out.push(Syntax {
            id,
            kind,
            patterns: pats,
            returns,
            settable: o.get("settable").and_then(Json::as_bool).unwrap_or(false),
            description: str_field(o, "description", MAX_TEXT_FIELD)?,
            example: str_field(o, "example", MAX_TEXT_FIELD)?,
        });
    }
    Ok(out)
}

/// A type name in a pattern or `returns`: the slot type to match, and the type
/// the value has for the compiler.
fn type_of(name: &str) -> Option<(&'static str, Ty)> {
    Some(match name {
        "number" => ("number", Ty::Number),
        "text" => ("text", Ty::Text),
        "player" => ("player", Ty::Player),
        "boolean" => ("boolean", Ty::Boolean),
        "item" => ("item", Ty::Item),
        "location" => ("location", Ty::Location),
        "timespan" => ("timespan", Ty::Timespan),
        "object" | "entity" | "list" => ("object", Ty::Object),
        _ => return None,
    })
}

/// Check an addon pattern and turn it into a pattern of the built-in matcher.
/// Returns it with the name of each value slot.
fn translate(src: &str, kind: Kind) -> Result<(String, Vec<String>), String> {
    if src.chars().count() > MAX_TEXT_FIELD {
        return Err(format!("longer than {MAX_TEXT_FIELD} characters"));
    }
    if src.chars().any(char::is_control) {
        return Err("has control characters".into());
    }
    let mut out = String::new();
    let mut names: Vec<String> = Vec::new();
    let mut rest = src;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let end = after.find('%').ok_or("a '%' is not closed")?;
        let spec = &after[..end];
        let (name, ty) = match spec.split_once(':') {
            Some((n, t)) => (Some(n), t),
            None => (None, spec),
        };
        let (slot, _) = type_of(ty).ok_or_else(|| format!("unknown type %{ty}%"))?;
        let mut name = name.unwrap_or(ty).to_string();
        let base = name.clone();
        let mut n = 1;
        while names.contains(&name) {
            n += 1;
            name = format!("{base}{n}");
        }
        names.push(name);
        out.push('%');
        out.push_str(slot);
        out.push('%');
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    if names.len() > MAX_SLOTS {
        return Err(format!("more than {MAX_SLOTS} values"));
    }
    if kind == Kind::Event && !names.is_empty() {
        return Err("an event pattern can't have values".into());
    }
    let chars: Vec<char> = out.chars().collect();
    let mut pos = 0;
    let (forms, wordless) = measure(&chars, &mut pos, 0)?;
    if pos != chars.len() {
        return Err("unbalanced brackets".into());
    }
    if forms > MAX_FORMS {
        return Err(format!("can be written in more than {MAX_FORMS} ways"));
    }
    // A form made of values only would match any line.
    if wordless {
        return Err("needs at least one word that is always there".into());
    }
    Pattern::dynamic(&out, ())?;
    Ok((out, names))
}

/// (number of forms, whether some form has no word) of one group.
fn measure(c: &[char], pos: &mut usize, depth: usize) -> Result<(usize, bool), String> {
    if depth > MAX_GROUP_DEPTH {
        return Err("brackets nest too deep".into());
    }
    let (mut forms, mut wordless) = (1usize, true);
    let mut in_slot = false;
    while let Some(&ch) = c.get(*pos) {
        match ch {
            ']' | ')' | '|' if !in_slot => break,
            '%' => in_slot = !in_slot,
            '[' | '(' if !in_slot => {
                let close = if ch == '[' { ']' } else { ')' };
                let (mut sum, mut any_wordless) = (0usize, false);
                loop {
                    *pos += 1;
                    let (f, w) = measure(c, pos, depth + 1)?;
                    sum = sum.saturating_add(f);
                    any_wordless |= w;
                    match c.get(*pos) {
                        Some('|') if close == ')' => continue,
                        Some(&x) if x == close => break,
                        _ => return Err("a bracket is not closed".into()),
                    }
                }
                if close == ']' {
                    sum = sum.saturating_add(1);
                    any_wordless = true;
                }
                forms = forms.saturating_mul(sum).min(MAX_FORMS + 1);
                wordless &= any_wordless;
            }
            ' ' => {}
            _ if !in_slot => wordless = false,
            _ => {}
        }
        *pos += 1;
    }
    Ok((forms, wordless))
}

/// One compiled pattern.
struct Entry {
    addon: Arc<str>,
    id: Arc<str>,
    number: u32,
    pattern: Pattern<()>,
    names: Arc<[String]>,
    ret: Ty,
    settable: bool,
    gone: bool,
}

/// The patterns of every registered addon, in name order. Gone addons come
/// last, so a live one wins and their lines still get a useful error.
#[derive(Default)]
pub struct Set {
    effects: Vec<Entry>,
    expressions: Vec<Entry>,
    conditions: Vec<Entry>,
    events: Vec<Entry>,
}

/// The registered addons, sorted by name. Where two have the same pattern the
/// first name wins, whichever of them said hello first.
#[derive(Default)]
pub struct Registry {
    pub addons: Vec<Addon>,
}

/// What a `register` message changed.
#[derive(Debug, Default, PartialEq)]
pub struct Registered {
    /// The syntax differs from what scripts were compiled with: reload them.
    pub changed: bool,
    pub warnings: Vec<String>,
}

impl Registry {
    pub fn get(&self, name: &str) -> Option<&Addon> {
        self.addons.iter().find(|a| a.name == name)
    }

    /// Take a `register` message from the plugin `sender`.
    pub fn register(&mut self, sender: &str, msg: &Json) -> Result<Registered, String> {
        if sender.is_empty() || sender.chars().count() > MAX_NAME || sender.chars().any(char::is_control) {
            return Err("bad plugin name".into());
        }
        let o = msg.as_object().ok_or("the message must be an object")?;
        let version = str_field(o, "version", MAX_NAME)?;
        let syntax = parse_syntax(o.get("syntax").unwrap_or(&Json::Null))?;
        let new = Addon {
            name: sender.to_string(),
            version,
            syntax,
            gone: false,
            seen: true,
        };
        let changed = match self.addons.iter_mut().find(|a| a.name == sender) {
            Some(old) => {
                let changed = old.gone || old.syntax != new.syntax || old.version != new.version;
                *old = new;
                changed
            }
            None => {
                if self.addons.len() >= MAX_ADDONS {
                    // Make room by dropping one that is no longer installed.
                    let Some(i) = self.addons.iter().position(|a| a.gone) else {
                        return Err(format!("too many addons (at most {MAX_ADDONS})"));
                    };
                    self.addons.remove(i);
                }
                let i = self.addons.partition_point(|a| a.name.as_str() < sender);
                self.addons.insert(i, new);
                true
            }
        };
        let warnings = if changed { self.clashes(sender) } else { Vec::new() };
        Ok(Registered { changed, warnings })
    }

    /// The patterns `name` shares with other addons, saying who gets each.
    fn clashes(&self, name: &str) -> Vec<String> {
        let norm = |p: &str, k: Kind| translate(p, k).map(|(t, _)| t.to_ascii_lowercase()).ok();
        let mut out = Vec::new();
        let Some(me) = self.addons.iter().find(|a| a.name == name) else {
            return out;
        };
        for s in &me.syntax {
            for p in &s.patterns {
                let mine = norm(p, s.kind);
                let others = self
                    .addons
                    .iter()
                    .filter(|a| !a.gone && a.name != name)
                    .filter(|a| {
                        a.syntax
                            .iter()
                            .any(|o| o.kind == s.kind && o.patterns.iter().any(|q| norm(q, o.kind) == mine))
                    });
                for other in others {
                    // The list is sorted by name, and so is the winner.
                    let (winner, loser) = if other.name.as_str() < name {
                        (other.name.as_str(), name)
                    } else {
                        (name, other.name.as_str())
                    };
                    out.push(format!(
                        "addon {loser}: the {} pattern '{p}' is taken by addon {winner}, which comes first by name",
                        s.kind.name(),
                    ));
                }
            }
        }
        out
    }

    /// Saved addons that did not say hello since the start. They are marked
    /// gone and returned.
    pub fn forget_missing(&mut self) -> Vec<String> {
        self.addons
            .iter_mut()
            .filter(|a| !a.gone && !a.seen)
            .map(|a| {
                a.gone = true;
                a.name.clone()
            })
            .collect()
    }

    /// The saved form (`addons.json`).
    pub fn save(&self) -> String {
        json!({"carve": PROTOCOL, "addons": self.addons.iter().map(Addon::to_json).collect::<Vec<_>>()})
            .to_string()
    }

    /// Read `addons.json`. Entries that don't check out are left out and named.
    pub fn load(text: &str) -> (Registry, Vec<String>) {
        let mut reg = Registry::default();
        let mut problems = Vec::new();
        let json: Json = match serde_json::from_str(text) {
            Ok(j) => j,
            Err(e) => return (reg, vec![format!("addons.json is broken: {e}")]),
        };
        let list = json.get("addons").and_then(Json::as_array);
        for item in list.into_iter().flatten().take(MAX_ADDONS) {
            let name = item.get("name").and_then(Json::as_str).unwrap_or("");
            match reg.register(name, item) {
                Ok(_) => {
                    if let Some(a) = reg.addons.iter_mut().find(|a| a.name == name) {
                        a.seen = false;
                        a.gone = item.get("gone").and_then(Json::as_bool).unwrap_or(false);
                    }
                }
                Err(e) => problems.push(format!("addons.json: addon '{name}' left out: {e}")),
            }
        }
        (reg, problems)
    }

    /// The patterns to compile scripts with, `None` when there are no addons.
    pub fn set(&self) -> Option<Arc<Set>> {
        if self.addons.is_empty() {
            return None;
        }
        let mut set = Set::default();
        let ordered = self
            .addons
            .iter()
            .filter(|a| !a.gone)
            .chain(self.addons.iter().filter(|a| a.gone));
        for a in ordered {
            let addon: Arc<str> = a.name.as_str().into();
            for s in &a.syntax {
                let id: Arc<str> = s.id.as_str().into();
                let ret = type_of(&s.returns).map_or(Ty::Object, |t| t.1);
                for (n, p) in s.patterns.iter().enumerate() {
                    let Ok((src, names)) = translate(p, s.kind) else {
                        continue;
                    };
                    let Ok(pattern) = Pattern::dynamic(&src, ()) else {
                        continue;
                    };
                    let entry = Entry {
                        addon: addon.clone(),
                        id: id.clone(),
                        number: n as u32,
                        pattern,
                        names: names.into(),
                        ret,
                        settable: s.settable,
                        gone: a.gone,
                    };
                    match s.kind {
                        Kind::Effect => set.effects.push(entry),
                        Kind::Expression => set.expressions.push(entry),
                        Kind::Condition => set.conditions.push(entry),
                        Kind::Event => set.events.push(entry),
                    }
                }
            }
        }
        Some(Arc::new(set))
    }
}

/// A compiled use of addon syntax.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub addon: Arc<str>,
    pub id: Arc<str>,
    /// Which of the syntax's patterns matched, from 0.
    pub pattern: u32,
    pub names: Arc<[String]>,
    /// By pattern slot; `None` for a slot in an optional part that was left out.
    pub args: Vec<Option<Expr>>,
    pub ret: Ty,
}

// ---------- load time ----------

struct Active {
    set: Arc<Set>,
    file: String,
    /// (addon, script file) pairs.
    used: BTreeSet<(String, String)>,
    /// A line matched an addon that is gone: its name.
    gone: Option<String>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
    static ON: Cell<bool> = const { Cell::new(false) };
    static DEPTH: Cell<u8> = const { Cell::new(0) };
}

/// Is there any addon syntax to try? Cheap: this is all a server without
/// addons ever pays.
#[inline]
pub(crate) fn active() -> bool {
    ON.with(Cell::get)
}

/// Compile with these patterns. Returns what `f` did and which script files
/// use which addon.
pub(crate) fn compile_with<R>(
    set: Option<Arc<Set>>,
    f: impl FnOnce() -> R,
) -> (R, BTreeSet<(String, String)>) {
    let Some(set) = set else {
        return (f(), BTreeSet::new());
    };
    ACTIVE.with(|a| {
        *a.borrow_mut() = Some(Active {
            set,
            file: String::new(),
            used: BTreeSet::new(),
            gone: None,
        });
    });
    ON.with(|o| o.set(true));
    let r = f();
    ON.with(|o| o.set(false));
    let used = ACTIVE.with(|a| a.borrow_mut().take()).map(|a| a.used);
    (r, used.unwrap_or_default())
}

pub(crate) fn set_file(name: &str) {
    if active() {
        ACTIVE.with(|a| {
            if let Some(a) = a.borrow_mut().as_mut() {
                name.clone_into(&mut a.file);
            }
        });
    }
}

/// The addon that is not loaded but whose syntax the last line matched.
pub(crate) fn take_gone() -> Option<String> {
    ACTIVE.with(|a| a.borrow_mut().as_mut().and_then(|a| a.gone.take()))
}

fn current() -> Option<Arc<Set>> {
    ACTIVE.with(|a| a.borrow().as_ref().map(|a| a.set.clone()))
}

fn used(e: &Entry) -> bool {
    ACTIVE.with(|a| {
        if let Some(a) = a.borrow_mut().as_mut() {
            if e.gone {
                a.gone = Some(e.addon.to_string());
                return false;
            }
            let file = a.file.clone();
            a.used.insert((e.addon.to_string(), file));
        }
        true
    })
}

/// Match `toks` against one list of patterns.
fn find(entries: &[Entry], toks: &[Tok], env: &Env, settable: bool) -> Option<Call> {
    let depth = DEPTH.with(Cell::get);
    if depth >= MAX_MATCH_DEPTH || toks.len() > crate::expr::MAX_EXPR_TOKENS {
        return None;
    }
    DEPTH.with(|d| d.set(depth + 1));
    let found = entries.iter().filter(|e| !settable || e.settable).find_map(|e| {
        let caps = e.pattern.matches(toks, env).ok()?;
        if !used(e) {
            return None;
        }
        Some(Call {
            addon: e.addon.clone(),
            id: e.id.clone(),
            pattern: e.number,
            names: e.names.clone(),
            args: caps
                .into_iter()
                .map(|c| match c {
                    Some(Capture::Expr(x)) => Some(x),
                    _ => None,
                })
                .collect(),
            ret: e.ret,
        })
    });
    DEPTH.with(|d| d.set(depth));
    found
}

pub(crate) fn effect(toks: &[Tok], env: &Env) -> Option<Call> {
    find(&current()?.effects, toks, env, false)
}

pub(crate) fn condition(toks: &[Tok], env: &Env) -> Option<Call> {
    if !active() {
        return None;
    }
    find(&current()?.conditions, toks, env, false)
}

/// An addon expression made of exactly these tokens.
pub(crate) fn expression(toks: &[Tok], env: &Env) -> Option<Call> {
    find(&current()?.expressions, toks, env, false)
}

/// The left side of `set ... to`: an expression that can be set.
pub(crate) fn settable(toks: &[Tok], env: &Env) -> Option<Call> {
    find(&current()?.expressions, toks, env, true)
}

/// The longest addon expression that starts at `toks[0]`, and its length.
pub(crate) fn expression_prefix(toks: &[Tok], env: &Env) -> Option<(Call, usize)> {
    let set = current()?;
    (1..=toks.len())
        .rev()
        .find_map(|n| find(&set.expressions, &toks[..n], env, false).map(|c| (c, n)))
}

/// An event header (without the `on`): the event kind number.
pub(crate) fn event(header: &str) -> Option<u16> {
    if !active() {
        return None;
    }
    let toks = lex(header).ok()?;
    let set = current()?;
    let env = Env::default();
    let e = set
        .events
        .iter()
        .find(|e| e.pattern.matches(&toks, &env).is_ok())?;
    if !used(e) {
        return None;
    }
    Some(event_number(&e.addon, &e.id))
}

/// What error messages call an addon event.
pub const EVENT_NAME: &str = "addon event";

/// `EventKind` is `Copy`, so addon events are numbers into this list.
static EVENTS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub fn event_number(addon: &str, id: &str) -> u16 {
    let mut all = EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let at = all.iter().position(|(a, i)| a == addon && i == id);
    let at = at.unwrap_or_else(|| {
        all.push((addon.to_string(), id.to_string()));
        all.len() - 1
    });
    u16::try_from(at).unwrap_or(u16::MAX)
}

// ---------- values ----------

pub fn player_json(p: &PlayerRef) -> Json {
    json!({"name": p.name, "uuid": p.uuid})
}

/// A value as JSON. Types the protocol has no form for become their text.
pub fn to_json(v: &Value) -> Json {
    match v {
        Value::None => Json::Null,
        Value::Num(n) => number_json(*n),
        Value::Text(s) => Json::String(s.clone()),
        Value::Bool(b) => Json::Bool(*b),
        Value::Player(p) => json!({"player": player_json(p)}),
        Value::Entity(e) => json!({"entity": {"uuid": e.uuid, "type": e.kind}}),
        Value::Location { x, y, z, world, .. } => {
            json!({"location": {"x": number_json(*x), "y": number_json(*y), "z": number_json(*z), "world": world}})
        }
        Value::Item { id, count, meta } => {
            let name = meta.as_ref().and_then(|m| m.name.clone());
            let lore = meta.as_ref().map(|m| m.lore.clone()).unwrap_or_default();
            json!({"item": {"id": id, "count": count, "name": name, "lore": lore}})
        }
        Value::Timespan { millis } => json!({"timespan": millis}),
        Value::List(l) => Json::Array(l.iter().take(MAX_LIST).map(to_json).collect()),
        other => Json::String(other.to_string()),
    }
}

fn number_json(n: f64) -> Json {
    // Whole numbers without ".0", so other languages read them as integers.
    if n.fract() == 0.0 && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number)
    }
}

fn bounded(s: &str, max: usize, what: &str) -> Result<String, String> {
    if s.len() > max {
        Err(format!("{what} is longer than {max} bytes"))
    } else {
        Ok(s.to_string())
    }
}

fn finite(v: Option<&Json>, what: &str) -> Result<f64, String> {
    v.and_then(Json::as_f64)
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{what} must be a number"))
}

fn text_of(o: &Json, key: &str, max: usize) -> Result<String, String> {
    let s = o
        .get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("'{key}' must be text"))?;
    bounded(s, max, key)
}

pub fn from_json(v: &Json) -> Result<Value, String> {
    value_at(v, 0)
}

fn value_at(v: &Json, depth: usize) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err(format!("a value nests more than {MAX_DEPTH} levels"));
    }
    Ok(match v {
        Json::Null => Value::None,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(_) => Value::Num(finite(Some(v), "a value")?),
        Json::String(s) => Value::Text(bounded(s, MAX_VALUE_TEXT, "a text")?),
        Json::Array(a) => {
            if a.len() > MAX_LIST {
                return Err(format!("a list is longer than {MAX_LIST}"));
            }
            Value::List(
                a.iter()
                    .map(|x| value_at(x, depth + 1))
                    .collect::<Result<_, _>>()?,
            )
        }
        Json::Object(o) => {
            let mut it = o.iter();
            let (Some((tag, body)), None) = (it.next(), it.next()) else {
                return Err("an object value needs exactly one type key".into());
            };
            match tag.as_str() {
                "player" => Value::Player(PlayerRef {
                    name: text_of(body, "name", MAX_NAME)?,
                    uuid: text_of(body, "uuid", MAX_NAME)?,
                }),
                "entity" => Value::Entity(EntityRef {
                    uuid: text_of(body, "uuid", MAX_NAME)?,
                    kind: text_of(body, "type", MAX_NAME)?,
                }),
                "location" => Value::Location {
                    x: finite(body.get("x"), "location x")?,
                    y: finite(body.get("y"), "location y")?,
                    z: finite(body.get("z"), "location z")?,
                    world: match body.get("world") {
                        None | Some(Json::Null) => None,
                        Some(_) => Some(text_of(body, "world", MAX_NAME * 2)?),
                    },
                    rot: None,
                    block: false,
                },
                "item" => item_value(body)?,
                "timespan" => Value::Timespan {
                    millis: finite(Some(body), "timespan")? as i64,
                },
                other => return Err(format!("unknown value type '{other}'")),
            }
        }
    })
}

fn item_value(body: &Json) -> Result<Value, String> {
    let id = text_of(body, "id", MAX_NAME * 2)?;
    let count = match body.get("count") {
        None | Some(Json::Null) => 1,
        Some(c) => c
            .as_u64()
            .filter(|c| *c <= 1_000_000)
            .ok_or("item count must be a whole number up to 1000000")? as u32,
    };
    let name = match body.get("name") {
        None | Some(Json::Null) => None,
        Some(_) => Some(text_of(body, "name", MAX_VALUE_TEXT)?),
    };
    let lore = match body.get("lore") {
        None | Some(Json::Null) => Vec::new(),
        Some(l) => {
            let l = l.as_array().ok_or("item lore must be a list")?;
            if l.len() > 256 {
                return Err("item lore has more than 256 lines".into());
            }
            l.iter()
                .map(|x| {
                    bounded(
                        x.as_str().ok_or("lore must be text")?,
                        MAX_VALUE_TEXT,
                        "a lore line",
                    )
                })
                .collect::<Result<_, String>>()?
        }
    };
    let meta = (name.is_some() || !lore.is_empty()).then(|| {
        Box::new(ItemMeta {
            name,
            lore,
            ..ItemMeta::default()
        })
    });
    let id = id.strip_prefix("minecraft:").unwrap_or(&id).to_string();
    Ok(Value::Item { id, count, meta })
}

/// A message from an addon: its type and the object.
pub fn parse_message(bytes: &[u8]) -> Result<(String, Json), String> {
    if bytes.len() > MAX_REGISTER_BYTES {
        return Err("the message is too long".into());
    }
    let json: Json = serde_json::from_slice(bytes).map_err(|e| format!("bad JSON: {e}"))?;
    if json.get("carve").and_then(Json::as_u64) != Some(PROTOCOL) {
        return Err(format!("this Carve speaks protocol \"carve\": {PROTOCOL}"));
    }
    let kind = json
        .get("type")
        .and_then(Json::as_str)
        .ok_or("the message has no 'type'")?
        .to_string();
    if kind != "register" && bytes.len() > MAX_MESSAGE_BYTES {
        return Err("the message is too long".into());
    }
    Ok((kind, json))
}

/// The named values of a `fire` message.
pub fn event_values(msg: &Json) -> Result<Vec<(String, Value)>, String> {
    let Some(values) = msg.get("values").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let values = values.as_object().ok_or("'values' must be an object")?;
    if values.len() > MAX_EVENT_VALUES {
        return Err(format!("more than {MAX_EVENT_VALUES} values"));
    }
    values
        .iter()
        .map(|(k, v)| {
            Ok((
                bounded(&k.to_ascii_lowercase(), MAX_NAME, "a value name")?,
                from_json(v)?,
            ))
        })
        .collect()
}

/// The value in an addon's reply (`{"value": ...}`; nothing means none).
pub fn reply_value(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err("the reply is too long".into());
    }
    if bytes.is_empty() {
        return Ok(Value::None);
    }
    let json: Json = serde_json::from_slice(bytes).map_err(|e| format!("bad JSON in the reply: {e}"))?;
    if let Some(e) = json.get("error").and_then(Json::as_str) {
        return Err(clean_error(e));
    }
    from_json(json.get("value").unwrap_or(&Json::Null)).map_err(|e| format!("bad reply: {e}"))
}

/// An error text from an addon, made safe for one log line.
pub fn clean_error(e: &str) -> String {
    let line = e.lines().next().unwrap_or("").trim();
    line.chars().filter(|c| !c.is_control()).take(300).collect()
}
