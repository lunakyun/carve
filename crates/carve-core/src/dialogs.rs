//! Vanilla dialogs: `open dialog ...:`, `close dialog`, `on dialog click:` and
//! `dialog answer "key"`.
//!
//! A dialog is built at run time as a typed NBT tree and handed to the host,
//! which sends it to the client. Every button gets an id with a random token.
//! The click comes back from the client, so nothing in it is trusted: the id must
//! belong to the dialog that is open for that player, and only the inputs the
//! dialog declared are read, each checked against what was declared.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::Arc;

use crate::bedrock::{Declared, FormButton, FormElement, FormMap, Pressed};
use crate::blocks::Line;
use crate::compile::{Code, Cx, Effect, EventKind, Instr};
use crate::engine::{Engine, EventCtx, Exec};
use crate::expr::{Env, Expr, parse_expr};
use crate::host::{Host, LogLevel};
use crate::item_meta::ItemMeta;
use crate::lexer::{Tok, lex};
pub(crate) use crate::nbt_write::Nbt;
use crate::player_flags::PlayerFlag;
use crate::value::{PlayerRef, Recipient, Value};
use crate::vars::Locals;

/// Dialogs remembered at once. The oldest is forgotten first.
pub const MAX_OPEN: usize = 500;
const MAX_BODY: usize = 64;
const MAX_INPUTS: usize = 32;
const MAX_BUTTONS: usize = 64;
const MAX_OPTIONS: usize = 64;
const MAX_TEXT: usize = 2000;
const MAX_INPUT_LENGTH: usize = 2048;
const MAX_NUMBER: f64 = 1.0e9;
/// Largest encoded dialog that is sent.
const MAX_DIALOG_BYTES: usize = 262_144;
const MAX_ID: usize = 256;
/// Limits of the click payload, which the client writes.
const MAX_PAYLOAD: usize = 65_536;
const MAX_DEPTH: usize = 8;
const MAX_ENTRIES: usize = 256;
const ID_PREFIX: &str = "carve:dlg/";

// ---------- compiled form ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    title: Expr,
    to: Expr,
    columns: Option<Expr>,
    no_escape: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputKind {
    Text {
        default: Option<Expr>,
        max: Option<Expr>,
    },
    Number {
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        default: Option<Expr>,
    },
    Check {
        checked: bool,
    },
    Choice {
        options: Vec<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fx {
    Begin(Header),
    Text(Expr),
    Item {
        item: Expr,
        description: Option<Expr>,
    },
    Input {
        key: Expr,
        label: Expr,
        kind: InputKind,
    },
    /// With `body`, the instruction after the next one (a jump) starts the code
    /// that runs on click.
    Button {
        label: Expr,
        tooltip: Option<Expr>,
        body: bool,
    },
    Link {
        label: Expr,
        url: Expr,
        tooltip: Option<Expr>,
    },
    Show,
    Close(Expr),
}

/// `dialog answer "key"`, `dialog button`, `dialog click id`.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogExpr {
    Answer(Expr),
    Button,
    ClickId,
}

/// The values of one click.
#[derive(Debug, Clone, Default)]
pub struct Click {
    button: String,
    id: String,
    answers: Vec<(String, Value)>,
}

// ---------- parsing ----------

/// Where the words `lits` start, at or after `from`, outside brackets.
pub(crate) fn find(toks: &[Tok], from: usize, lits: &[&str]) -> Option<usize> {
    let mut depth = 0i32;
    for i in 0..toks.len() {
        match &toks[i] {
            Tok::Sym("(") => depth += 1,
            Tok::Sym(")") => depth -= 1,
            _ => {}
        }
        if i >= from
            && depth == 0
            && toks
                .get(i..i + lits.len())
                .is_some_and(|s| s.iter().zip(lits).all(|(t, l)| t.is_lit(l)))
        {
            return Some(i);
        }
    }
    None
}

pub(crate) fn starts(toks: &[Tok], lits: &[&str]) -> bool {
    lits.len() <= toks.len() && toks.iter().zip(lits).all(|(t, l)| t.is_lit(l))
}

pub(crate) fn expr(toks: &[Tok], env: &Env, what: &str) -> Result<Expr, String> {
    if toks.is_empty() {
        return Err(format!("missing {what}"));
    }
    parse_expr(toks, env).map_err(|e| format!("can't understand {what}: {e}"))
}

/// Split `toks` at the clauses that are present. Gives the part before the
/// first one and each clause's own tokens, in the order of `clauses`.
fn clauses<'a>(toks: &'a [Tok], clauses: &[&[&str]]) -> (&'a [Tok], Vec<Option<&'a [Tok]>>) {
    let at: Vec<Option<usize>> = clauses.iter().map(|c| find(toks, 1, c)).collect();
    let end_of = |start: usize| at.iter().flatten().copied().filter(|&i| i > start).min();
    let first = at.iter().flatten().copied().min().unwrap_or(toks.len());
    let parts = at
        .iter()
        .zip(clauses)
        .map(|(a, c)| a.map(|i| &toks[(i + c.len()).min(toks.len())..end_of(i).unwrap_or(toks.len())]))
        .collect();
    (&toks[..first], parts)
}

fn opt_expr(t: Option<&[Tok]>, env: &Env, what: &str) -> Result<Option<Expr>, String> {
    t.map(|t| expr(t, env, what)).transpose()
}

/// The header of `open dialog titled "x" to player:`, without the colon.
fn parse_header(toks: &[Tok], env: &Env) -> Result<Header, String> {
    let mut rest: Vec<Tok> = toks.to_vec();
    rest.remove(0);
    while rest.first().is_some_and(|t| t.is_lit("a") || t.is_lit("new")) {
        rest.remove(0);
    }
    rest.remove(0); // "dialog"
    let mut no_escape = false;
    if let Some(i) = find(&rest, 0, &["that", "can't", "be", "closed", "with", "escape"]) {
        rest.drain(i..i + 6);
        no_escape = true;
    }
    let mut columns = None;
    if let Some(end) = find(&rest, 0, &["columns"]).or_else(|| find(&rest, 0, &["column"])) {
        let start = rest[..end]
            .iter()
            .rposition(|t| t.is_lit("with"))
            .ok_or("use 'with 3 columns'")?;
        columns = Some(expr(&rest[start + 1..end], env, "the number of columns")?);
        rest.drain(start..=end);
    }
    let titles: [&[&str]; 3] = [&["titled"], &["named"], &["with", "title"]];
    let (at, len) = titles
        .iter()
        .find_map(|t| find(&rest, 0, t).map(|i| (i, t.len())))
        .ok_or("a dialog needs a title: open dialog titled \"Shop\" to player:")?;
    let to = rest
        .iter()
        .rposition(|t| t.is_lit("to") || t.is_lit("for"))
        .ok_or("say who sees it: open dialog titled \"Shop\" to player:")?;
    let (title, who) = if to > at {
        if at != 0 {
            return Err("can't understand the words before 'titled'".into());
        }
        (&rest[len..to], &rest[to + 1..])
    } else {
        if to != 0 {
            return Err("can't understand the words before 'to'".into());
        }
        (&rest[at + len..], &rest[1..at])
    };
    Ok(Header {
        title: expr(title, env, "the title")?,
        to: expr(who, env, "the player")?,
        columns,
        no_escape,
    })
}

fn is_header(toks: &[Tok]) -> bool {
    if !toks.first().is_some_and(|t| t.is_lit("open") || t.is_lit("show")) {
        return false;
    }
    let mut i = 1;
    while toks.get(i).is_some_and(|t| t.is_lit("a") || t.is_lit("new")) {
        i += 1;
    }
    toks.get(i).is_some_and(|t| t.is_lit("dialog"))
}

/// `add ...` inside a dialog section. `None`: not a dialog line (for example
/// `add text to {list::*}`).
fn parse_part(toks: &[Tok], env: &Env) -> Option<Result<Fx, String>> {
    if !toks.first()?.is_lit("add") {
        return None;
    }
    if toks.len() > 2 && matches!(toks.last(), Some(Tok::Var(_))) && toks[toks.len() - 2].is_lit("to") {
        return None;
    }
    let t = &toks[1..];
    Some(if starts(t, &["text", "input"]) {
        input(&t[2..], env, Kind::Text)
    } else if starts(t, &["number", "input"]) {
        input(&t[2..], env, Kind::Number)
    } else if starts(t, &["checkbox"]) {
        input(&t[1..], env, Kind::Check)
    } else if starts(t, &["choice"]) {
        input(&t[1..], env, Kind::Choice)
    } else if starts(t, &["link", "button"]) {
        link(&t[2..], env)
    } else if starts(t, &["button"]) {
        button(&t[1..], env, false)
    } else if starts(t, &["text"]) && t.len() > 1 {
        expr(&t[1..], env, "the text").map(Fx::Text)
    } else if starts(t, &["item"]) && t.len() > 1 {
        let (item, c) = clauses(&t[1..], &[&["with", "description"]]);
        expr(item, env, "the item").and_then(|item| {
            Ok(Fx::Item {
                item,
                description: opt_expr(c[0], env, "the description")?,
            })
        })
    } else {
        return None;
    })
}

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Number,
    Check,
    Choice,
}

fn input(t: &[Tok], env: &Env, kind: Kind) -> Result<Fx, String> {
    let labelled = find(t, 1, &["labelled"])
        .or_else(|| find(t, 1, &["labeled"]))
        .ok_or("an input needs a key and a label: add text input \"name\" labelled \"Your name\"")?;
    let key = expr(&t[..labelled], env, "the input key")?;
    if let Some(s) = literal(&key)
        && !valid_key(&s)
    {
        return Err(format!(
            "the input key \"{s}\" may only use letters, digits and '_' (at most 64)"
        ));
    }
    let mut rest = &t[labelled + 1..];
    let (label, kind) = match kind {
        Kind::Text => {
            let (label, c) = clauses(rest, &[&["with", "default"], &["with", "max", "length"]]);
            (
                label,
                InputKind::Text {
                    default: opt_expr(c[0], env, "the default")?,
                    max: opt_expr(c[1], env, "the max length")?,
                },
            )
        }
        Kind::Number => {
            let from = find(rest, 1, &["from"]).ok_or("a number input needs 'from <number> to <number>'")?;
            let range = &rest[from + 1..];
            let (before, c) = clauses(range, &[&["with", "step"], &["with", "default"]]);
            let to = find(before, 1, &["to"]).ok_or("a number input needs 'from <number> to <number>'")?;
            (
                &rest[..from],
                InputKind::Number {
                    from: expr(&before[..to], env, "the first number")?,
                    to: expr(&before[to + 1..], env, "the last number")?,
                    step: opt_expr(c[0], env, "the step")?,
                    default: opt_expr(c[1], env, "the default")?,
                },
            )
        }
        Kind::Check => {
            let checked = rest.len() > 1 && rest.last().is_some_and(|t| t.is_lit("checked"));
            if checked {
                rest = &rest[..rest.len() - 1];
            }
            (rest, InputKind::Check { checked })
        }
        Kind::Choice => {
            let from = find(rest, 1, &["from"]).ok_or("a choice needs 'from \"a\", \"b\" and \"c\"'")?;
            let options = crate::list_literals::split_items(&rest[from + 1..], env)
                .ok_or("can't understand the choices (use \"a\", \"b\" and \"c\" or {list::*})")?;
            (&rest[..from], InputKind::Choice { options })
        }
    };
    Ok(Fx::Input {
        key,
        label: expr(label, env, "the label")?,
        kind,
    })
}

fn button(t: &[Tok], env: &Env, body: bool) -> Result<Fx, String> {
    let (label, c) = clauses(t, &[&["with", "tooltip"]]);
    Ok(Fx::Button {
        label: expr(label, env, "the button text")?,
        tooltip: opt_expr(c[0], env, "the tooltip")?,
        body,
    })
}

fn link(t: &[Tok], env: &Env) -> Result<Fx, String> {
    let (before, c) = clauses(t, &[&["with", "tooltip"]]);
    let to = find(before, 1, &["to"]).ok_or("a link button needs 'to \"https://...\"'")?;
    let url = expr(&before[to + 1..], env, "the link")?;
    if let Some(u) = literal(&url)
        && !valid_url(&u)
    {
        return Err("a link must start with http:// or https:// and have no spaces".into());
    }
    Ok(Fx::Link {
        label: expr(&before[..to], env, "the button text")?,
        url,
        tooltip: opt_expr(c[0], env, "the tooltip")?,
    })
}

/// The text of a constant text expression.
pub(crate) fn literal(e: &Expr) -> Option<String> {
    match e {
        Expr::Text(parts) => parts
            .iter()
            .map(|p| match p {
                crate::expr::Part::Lit(s) => Some(s.as_str()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// The effect lines of this module: `close dialog of player`, and the `add`
/// lines inside a dialog section. Returns true when the line was one.
pub(crate) fn effect(cx: &mut Cx, num: usize, toks: &[Tok]) -> bool {
    let close = if starts(toks, &["close", "dialog", "of"]) || starts(toks, &["close", "dialog", "for"]) {
        Some(&toks[3..])
    } else if starts(toks, &["close"])
        && toks.last().is_some_and(|t| t.is_lit("dialog"))
        && toks.len() > 3
        && toks[toks.len() - 2].is_lit("'s")
    {
        Some(&toks[1..toks.len() - 2])
    } else {
        None
    };
    let parsed = if let Some(who) = close {
        expr(who, &cx.env, "the player").map(Fx::Close)
    } else if is_header(toks) {
        Err("'open dialog' needs ':' and its parts indented below (add text, add button, ...)".into())
    } else if cx.in_dialog {
        match parse_part(toks, &cx.env) {
            Some(p) => p,
            None => return false,
        }
    } else if starts(toks, &["add", "button"]) && !matches!(toks.last(), Some(Tok::Var(_))) {
        Err("'add button' only works inside an 'open dialog ...:' section".into())
    } else {
        return false;
    };
    match parsed {
        Ok(fx) => {
            cx.emit(Instr::Eff(Effect::Dialog(Box::new(fx))), num);
        }
        Err(e) => cx.err(num, e),
    }
    true
}

/// `open dialog ...:` and `add button ...:`. Returns true when the line was one.
pub(crate) fn section(cx: &mut Cx, l: &Line) -> bool {
    let Ok(toks) = lex(l.head()) else {
        return false;
    };
    if is_header(&toks) {
        if cx.in_dialog {
            cx.err(
                l.num,
                "a dialog can't be opened inside another 'open dialog' section",
            );
            return true;
        }
        match parse_header(&toks, &cx.env) {
            Ok(h) => {
                cx.emit(Instr::Eff(Effect::Dialog(Box::new(Fx::Begin(h)))), l.num);
                cx.in_dialog = true;
                cx.block(&l.children);
                cx.in_dialog = false;
                cx.emit(Instr::Eff(Effect::Dialog(Box::new(Fx::Show))), l.num);
            }
            Err(e) => cx.err(l.num, e),
        }
        return true;
    }
    if !cx.in_dialog || !starts(&toks, &["add", "button"]) {
        return false;
    }
    match button(&toks[2..], &cx.env, true) {
        Ok(fx) => {
            cx.emit(Instr::Eff(Effect::Dialog(Box::new(fx))), l.num);
            let jump = cx.emit(Instr::Jump(usize::MAX), l.num);
            cx.body(&l.children, click_env(&cx.env));
            cx.emit(Instr::Stop, l.num);
            let end = cx.code.len();
            if let Some(Instr::Jump(t)) = cx.code.get_mut(jump) {
                *t = end;
            }
        }
        Err(e) => cx.err(l.num, e),
    }
    true
}

/// The names a button's code can use: the clicker and the answers. Local
/// variables are copied at run time.
fn click_env(outer: &Env) -> Env {
    Env {
        trigger_name: "a dialog button".into(),
        functions: outer.functions.clone(),
        dialog: true,
        ..Env::default()
    }
}

/// `dialog answer "key"`, `dialog button`, `dialog click id`, and inside a
/// click also `answer "key"`.
pub(crate) fn is_expr_start(word: &str, rest: &[Tok], env: &Env) -> bool {
    match word {
        "dialog" => rest
            .first()
            .is_some_and(|t| t.is_lit("answer") || t.is_lit("button") || t.is_lit("click")),
        "answer" => env.dialog && matches!(rest.first(), Some(Tok::Str(_))),
        _ => false,
    }
}

// ---------- the dialog as NBT ----------

pub(crate) fn compound<const N: usize>(entries: [(&str, Nbt); N]) -> Vec<(String, Nbt)> {
    entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

pub(crate) fn put(to: &mut Vec<(String, Nbt)>, key: &str, value: Nbt) {
    to.push((key.to_string(), value));
}

pub(crate) fn str_tag(s: &str) -> Nbt {
    Nbt::Str(s.to_string())
}

pub(crate) fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// A text component with Carve's color codes turned into fields.
pub(crate) fn component(s: &str) -> Nbt {
    let s = cut(s, MAX_TEXT);
    if crate::modern::icons::may_have_icons(&s) {
        return crate::modern::wire::parts_nbt(&crate::skbee_text::parse(&s));
    }
    let spans = crate::colors::parse(&s);
    let part = |span: &crate::colors::Span| {
        let st = span.style;
        let mut o = compound([("text", str_tag(&span.text))]);
        if let Some((r, g, b)) = st.color {
            put(&mut o, "color", Nbt::Str(format!("#{r:02x}{g:02x}{b:02x}")));
        }
        for (on, name) in [
            (st.bold, "bold"),
            (st.italic, "italic"),
            (st.underlined, "underlined"),
            (st.strikethrough, "strikethrough"),
            (st.obfuscated, "obfuscated"),
        ] {
            if on {
                put(&mut o, name, Nbt::Bool(true));
            }
        }
        Nbt::Compound(o)
    };
    match spans.as_slice() {
        [] => Nbt::Compound(compound([("text", str_tag(""))])),
        [one] => part(one),
        many => Nbt::Compound(compound([
            ("text", str_tag("")),
            ("extra", Nbt::List(many.iter().map(part).collect())),
        ])),
    }
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-/:".contains(c))
}

fn valid_key(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) fn valid_url(u: &str) -> bool {
    let lower = u.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
        && u.len() <= 1000
        && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn namespaced(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}

fn item_tag(id: &str, count: u32, meta: Option<&ItemMeta>) -> Result<Nbt, String> {
    if !valid_id(id) {
        return Err(format!("'{id}' is not an item"));
    }
    let mut o = compound([
        ("id", Nbt::Str(namespaced(id))),
        ("count", Nbt::Int(count.clamp(1, 99) as i32)),
    ]);
    let mut comps = Vec::new();
    if let Some(m) = meta {
        if let Some(n) = &m.name {
            put(&mut comps, "minecraft:custom_name", component(n));
        }
        if !m.lore.is_empty() {
            let lines = m.lore.iter().take(64).map(|l| component(l)).collect();
            put(&mut comps, "minecraft:lore", Nbt::List(lines));
        }
        let ench: Vec<(String, Nbt)> = m
            .enchants
            .iter()
            .filter(|(e, l)| valid_id(e) && (1..=255).contains(l))
            .map(|(e, l)| (namespaced(e), Nbt::Int(*l as i32)))
            .collect();
        if !ench.is_empty() {
            put(&mut comps, "minecraft:enchantments", Nbt::Compound(ench));
        }
    }
    if !comps.is_empty() {
        put(&mut o, "components", Nbt::Compound(comps));
    }
    Ok(Nbt::Compound(o))
}

// ---------- building and remembering ----------

#[derive(Debug, Clone)]
struct Button {
    label: String,
    tooltip: Option<String>,
    /// Where the click code starts, and the local variables at that moment.
    body: Option<(Arc<Code>, usize, Locals)>,
    url: Option<String>,
}

/// A dialog that is being built by a run.
#[derive(Debug)]
pub(crate) struct Builder {
    to: Option<PlayerRef>,
    title: String,
    columns: Option<u32>,
    no_escape: bool,
    body: Vec<Nbt>,
    inputs: Vec<(String, Declared, Nbt)>,
    buttons: Vec<Button>,
    /// The same texts and inputs for a Bedrock form.
    texts: Vec<String>,
    elements: Vec<FormElement>,
    /// Something only a Java dialog can show.
    java_only: Vec<&'static str>,
}

impl Builder {
    /// The dialog, with `token` in the button ids.
    ///
    /// One button is still sent as `multi_action`: vanilla runs the button of a
    /// `notice` when the player presses Escape.
    fn nbt(&self, token: &str) -> Nbt {
        let actions: Vec<Nbt> = self
            .buttons
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let mut o = compound([("label", component(&b.label))]);
                if let Some(t) = &b.tooltip {
                    put(&mut o, "tooltip", component(t));
                }
                let action = match &b.url {
                    Some(u) => compound([("type", str_tag("minecraft:open_url")), ("url", str_tag(u))]),
                    None => compound([
                        ("type", str_tag("minecraft:dynamic/custom")),
                        ("id", Nbt::Str(format!("{ID_PREFIX}{token}/{i}"))),
                    ]),
                };
                put(&mut o, "action", Nbt::Compound(action));
                Nbt::Compound(o)
            })
            .collect();
        let kind = if actions.is_empty() {
            "minecraft:notice"
        } else {
            "minecraft:multi_action"
        };
        let mut o = compound([("type", str_tag(kind)), ("title", component(&self.title))]);
        if self.no_escape {
            put(&mut o, "can_close_with_escape", Nbt::Bool(false));
        }
        if !self.body.is_empty() {
            put(&mut o, "body", Nbt::List(self.body.clone()));
        }
        if !self.inputs.is_empty() {
            let list = self.inputs.iter().map(|(_, _, n)| n.clone()).collect();
            put(&mut o, "inputs", Nbt::List(list));
        }
        if actions.is_empty() {
            let close = compound([("label", component("Close"))]);
            put(&mut o, "action", Nbt::Compound(close));
        } else {
            let columns = self.columns.unwrap_or(if actions.len() == 1 { 1 } else { 2 });
            put(&mut o, "actions", Nbt::List(actions));
            put(&mut o, "columns", Nbt::Int(columns as i32));
        }
        Nbt::Compound(o)
    }
}

#[derive(Debug)]
struct Open {
    seq: u64,
    token: String,
    buttons: Vec<Button>,
    inputs: Vec<(String, Declared)>,
    /// For a Bedrock player: the form's id and how its answer reads.
    form: Option<(u32, FormMap)>,
}

/// The dialog open for each player, by uuid.
#[derive(Debug, Default)]
pub(crate) struct Opens {
    map: HashMap<String, Open>,
    seq: u64,
    random: RandomState,
}

impl Opens {
    /// 128 bits from a keyed hash with a random key, so ids can't be guessed.
    fn token(&mut self) -> String {
        self.seq += 1;
        let a = self.random.hash_one((self.seq, 0u8));
        let b = RandomState::new().hash_one((self.seq, 1u8));
        format!("{a:016x}{b:016x}")
    }

    fn insert(&mut self, uuid: String, open: Open) {
        if self.map.len() >= MAX_OPEN && !self.map.contains_key(&uuid) {
            let oldest = self.map.iter().min_by_key(|(_, o)| o.seq).map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.map.remove(&k);
            }
        }
        self.map.insert(uuid, open);
    }

    pub(crate) fn forget(&mut self, uuid: &str) {
        self.map.remove(uuid);
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}

// ---------- the click payload ----------

#[derive(Debug, PartialEq)]
enum Tag {
    Byte(i8),
    Number(f64),
    Text(String),
    Other,
}

struct Reader<'a> {
    data: &'a [u8],
    entries: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.data.split_at_checked(n)?;
        self.data = tail;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn length(&mut self) -> Option<usize> {
        usize::try_from(i32::from_be_bytes(self.array()?)).ok()
    }

    /// Java's modified UTF-8: NUL is two bytes and characters outside the
    /// basic plane are two surrogates of three bytes each.
    fn string(&mut self) -> Option<String> {
        let len = usize::from(u16::from_be_bytes(self.array()?));
        let mut b = self.take(len)?.iter().copied();
        let mut units = Vec::with_capacity(len);
        let next = |b: &mut dyn Iterator<Item = u8>| {
            let c = b.next()?;
            (c & 0xC0 == 0x80).then_some(u16::from(c & 0x3F))
        };
        while let Some(c) = b.next() {
            let unit = match c {
                0x01..=0x7F => u16::from(c),
                0xC0..=0xDF => u16::from(c & 0x1F) << 6 | next(&mut b)?,
                0xE0..=0xEF => u16::from(c & 0x0F) << 12 | next(&mut b)? << 6 | next(&mut b)?,
                _ => return None,
            };
            units.push(unit);
        }
        String::from_utf16(&units).ok()
    }

    fn count(&mut self) -> Option<()> {
        self.entries += 1;
        (self.entries <= MAX_ENTRIES).then_some(())
    }

    fn value(&mut self, kind: u8, depth: usize) -> Option<Tag> {
        self.count()?;
        Some(match kind {
            1 => Tag::Byte(i8::from_be_bytes(self.array()?)),
            2 => Tag::Number(f64::from(i16::from_be_bytes(self.array()?))),
            3 => Tag::Number(f64::from(i32::from_be_bytes(self.array()?))),
            4 => Tag::Number(i64::from_be_bytes(self.array()?) as f64),
            5 => {
                // The shortest form of the float, so 1.1 stays 1.1.
                let f = f32::from_be_bytes(self.array()?);
                Tag::Number(f.to_string().parse().ok()?)
            }
            6 => Tag::Number(f64::from_be_bytes(self.array()?)),
            7 => {
                let n = self.length()?;
                self.take(n)?;
                Tag::Other
            }
            8 => Tag::Text(self.string()?),
            9 => {
                let [item] = self.array()?;
                let n = self.length()?;
                if depth >= MAX_DEPTH || (item == 0 && n > 0) {
                    return None;
                }
                for _ in 0..n {
                    self.value(item, depth + 1)?;
                }
                Tag::Other
            }
            10 => {
                self.compound(depth + 1)?;
                Tag::Other
            }
            11 | 12 => {
                let n = self.length()?;
                self.take(n.checked_mul(if kind == 11 { 4 } else { 8 })?)?;
                Tag::Other
            }
            _ => return None,
        })
    }

    fn compound(&mut self, depth: usize) -> Option<Vec<(String, Tag)>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let [kind] = self.array()?;
            if kind == 0 {
                return Some(out);
            }
            let name = self.string()?;
            let value = self.value(kind, depth)?;
            out.push((name, value));
        }
    }
}

/// The entries of the payload: network NBT, a type byte then the value with no
/// name. `None` when it is not a well formed compound within the limits.
fn parse_payload(data: &[u8]) -> Option<Vec<(String, Tag)>> {
    if data.len() > MAX_PAYLOAD {
        return None;
    }
    if matches!(data, [] | [0]) {
        return Some(Vec::new());
    }
    let mut r = Reader { data, entries: 0 };
    let [kind] = r.array()?;
    if kind != 10 {
        return None;
    }
    let out = r.compound(1)?;
    r.data.is_empty().then_some(out)
}

/// The declared inputs that hold a valid value.
fn answers(declared: &[(String, Declared)], data: Vec<(String, Tag)>) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = Vec::new();
    for (key, tag) in data {
        let Some((_, d)) = declared.iter().find(|(k, _)| *k == key) else {
            continue;
        };
        let value = match (d, tag) {
            (Declared::Text { max }, Tag::Text(s)) => Some(Value::Text(
                s.chars()
                    .filter(|c| !c.is_control() && *c != '§')
                    .take(*max)
                    .collect(),
            )),
            (Declared::Number { min, max }, Tag::Number(n)) if n.is_finite() => {
                Some(Value::Num(n.clamp(*min, *max)))
            }
            (Declared::Check, Tag::Byte(b @ (0 | 1))) => Some(Value::Bool(b == 1)),
            (Declared::Choice { options }, Tag::Text(s)) => s
                .parse::<usize>()
                .ok()
                .filter(|i| i.to_string() == s)
                .and_then(|i| options.get(i))
                .map(|o| Value::Text(o.clone())),
            _ => None,
        };
        out.retain(|(k, _)| *k != key);
        if let Some(v) = value {
            out.push((key, v));
        }
    }
    out
}

// ---------- running ----------

impl Engine {
    /// Forget the player's open dialog (on quit).
    pub fn dialog_forget(&mut self, uuid: &str) {
        self.dialogs.forget(uuid);
        self.guis.forget_player(uuid);
    }

    /// Dialogs that wait for a click.
    pub fn open_dialogs(&self) -> usize {
        self.dialogs.len()
    }

    /// A custom click from the client. Returns whether a script cancelled it.
    ///
    /// Ids that Carve made only count for the player the dialog was opened for,
    /// once. Other ids just run `on dialog click`, with no answers.
    pub fn dialog_click(
        &mut self,
        player: PlayerRef,
        id: &str,
        payload: Option<&[u8]>,
        host: &mut dyn Host,
    ) -> bool {
        if id.len() > MAX_ID || id.chars().any(char::is_control) {
            return false;
        }
        let Some(data) = parse_payload(payload.unwrap_or_default()) else {
            return false;
        };
        let mut click = Click {
            button: id.to_string(),
            id: id.to_string(),
            answers: Vec::new(),
        };
        let mut body = None;
        if let Some(rest) = id.strip_prefix(ID_PREFIX) {
            let Some((token, index)) = rest.split_once('/') else {
                return false;
            };
            let button = self
                .dialogs
                .map
                .get(&player.uuid)
                .filter(|o| o.token == token)
                .and_then(|o| {
                    let i = index.parse::<usize>().ok().filter(|i| i.to_string() == index)?;
                    o.buttons.get(i).filter(|b| b.url.is_none())
                });
            if button.is_none() {
                return false;
            }
            let Some(mut open) = self.dialogs.map.remove(&player.uuid) else {
                return false;
            };
            let Some(button) = index
                .parse::<usize>()
                .ok()
                .filter(|i| *i < open.buttons.len())
                .map(|i| open.buttons.swap_remove(i))
            else {
                return false;
            };
            click.button = crate::colors::strip(&button.label);
            click.answers = answers(&open.inputs, data);
            body = button.body;
        }
        self.run_click(player, click, body, host)
    }

    fn run_click(
        &mut self,
        player: PlayerRef,
        click: Click,
        body: Option<(Arc<Code>, usize, Locals)>,
        host: &mut dyn Host,
    ) -> bool {
        let mut ctx = EventCtx::player(player);
        ctx.dialog = Some(Box::new(click));
        let cancelled = self.fire(EventKind::DialogClick, ctx.clone(), host).cancelled;
        if !cancelled && let Some((code, pc, locals)) = body {
            self.run_from(code, pc, locals, ctx, host);
        }
        cancelled
    }

    fn bedrock_warn(&mut self, what: &'static str, host: &mut dyn Host) {
        if self.bedrock_warned.insert(what) {
            host.log(
                LogLevel::Warn,
                &format!("dialogs: Bedrock forms can't do {what}; it is left out for Bedrock players"),
            );
        }
    }

    /// Show a dialog to a Bedrock player as a form.
    fn show_form(&mut self, p: PlayerRef, b: Builder, token: String, host: &mut dyn Host) {
        let mut missing = b.java_only.clone();
        if b.buttons.iter().any(|x| x.tooltip.is_some()) {
            missing.push("tooltips");
        }
        if b.columns.is_some() {
            missing.push("columns");
        }
        if b.no_escape {
            missing.push("'without escape' (a form can always be closed)");
        }
        for what in missing {
            self.bedrock_warn(what, host);
        }
        let buttons: Vec<FormButton> = b
            .buttons
            .iter()
            .map(|x| FormButton {
                label: &x.label,
                url: x.url.as_deref(),
                has_code: x.body.is_some(),
            })
            .collect();
        let (form, map) = crate::bedrock::build(&b.title, &b.texts, &b.elements, &buttons);
        let id = match host.show_bedrock_form(&p, &form) {
            Ok(id) => id,
            Err(why) => {
                host.fail(&why);
                return;
            }
        };
        let seq = self.dialogs.seq;
        self.dialogs.insert(
            p.uuid,
            Open {
                seq,
                token,
                buttons: b.buttons,
                inputs: b.inputs.into_iter().map(|(k, d, _)| (k, d)).collect(),
                form: Some((id, map)),
            },
        );
    }

    /// A Bedrock player answered or closed (`data` is `None`) a form. Returns
    /// whether the form was one of Carve's dialogs.
    pub fn form_response(
        &mut self,
        player: PlayerRef,
        form_id: u32,
        data: Option<&str>,
        host: &mut dyn Host,
    ) -> bool {
        let ours = self
            .dialogs
            .map
            .get(&player.uuid)
            .is_some_and(|o| o.form.as_ref().is_some_and(|(id, _)| *id == form_id));
        if !ours {
            return false;
        }
        let Some(mut open) = self.dialogs.map.remove(&player.uuid) else {
            return false;
        };
        let (Some(data), Some((_, map))) = (data, open.form.take()) else {
            return true;
        };
        if data.len() > MAX_PAYLOAD {
            return true;
        }
        let declared: Vec<&Declared> = open.inputs.iter().map(|(_, d)| d).collect();
        let Pressed::Button(index, answers) = crate::bedrock::read(&map, &declared, data) else {
            return true;
        };
        let answers = answers
            .into_iter()
            .filter_map(|(i, v)| Some((open.inputs.get(i)?.0.clone(), v)))
            .collect();
        if index >= open.buttons.len() {
            return true;
        }
        let button = open.buttons.swap_remove(index);
        // A link can't open a browser from a form: the address goes to chat.
        if let Some(url) = &button.url {
            host.send_message(&Recipient::Player(player), &format!("{}: {url}", button.label));
            return true;
        }
        let click = Click {
            button: crate::colors::strip(&button.label),
            id: format!("{ID_PREFIX}{}/{index}", open.token),
            answers,
        };
        self.run_click(player, click, button.body, host);
        true
    }

    pub(crate) fn dialog_value(
        &mut self,
        e: &DialogExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let key = match e {
            DialogExpr::Answer(k) => Some(self.text(k, ex, host)?),
            _ => None,
        };
        let Some(click) = ex.ctx.dialog.as_deref() else {
            return Ok(Value::None);
        };
        Ok(match e {
            DialogExpr::Answer(_) => click
                .answers
                .iter()
                .find(|(k, _)| Some(k) == key.as_ref())
                .map_or(Value::None, |(_, v)| v.clone()),
            DialogExpr::Button => Value::Text(click.button.clone()),
            DialogExpr::ClickId => Value::Text(click.id.clone()),
        })
    }

    fn dialog_text(&mut self, e: &Expr, ex: &mut Exec, host: &mut dyn Host) -> Result<String, String> {
        Ok(cut(&self.text(e, ex, host)?, MAX_TEXT))
    }

    fn dialog_opt_text(
        &mut self,
        e: Option<&Expr>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<String>, String> {
        e.map(|e| self.dialog_text(e, ex, host)).transpose()
    }

    fn dialog_number(&mut self, e: &Expr, ex: &mut Exec, host: &mut dyn Host) -> Result<f64, String> {
        let n = self.num(e, ex, host)?;
        if !n.is_finite() || n.abs() > MAX_NUMBER {
            return Err("a dialog number must be between -1000000000 and 1000000000".into());
        }
        Ok(n)
    }

    pub(crate) fn dialog_effect(
        &mut self,
        fx: &Fx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match fx {
            Fx::Begin(h) => {
                let title = self.dialog_text(&h.title, ex, host)?;
                let columns = match &h.columns {
                    Some(c) => {
                        let n = self.dialog_number(c, ex, host)?;
                        if !(1.0..=16.0).contains(&n) {
                            return Err("a dialog has 1 to 16 columns".into());
                        }
                        Some(n as u32)
                    }
                    None => None,
                };
                let to = self.player(&h.to, ex, host)?;
                ex.dialog = Some(Box::new(Builder {
                    to,
                    title,
                    columns,
                    no_escape: h.no_escape,
                    body: Vec::new(),
                    inputs: Vec::new(),
                    buttons: Vec::new(),
                    texts: Vec::new(),
                    elements: Vec::new(),
                    java_only: Vec::new(),
                }));
            }
            Fx::Close(who) => {
                if let Some(p) = self.player(who, ex, host)? {
                    self.dialogs.forget(&p.uuid);
                    if host.player_flag(&p, PlayerFlag::Bedrock) {
                        self.bedrock_warn("'close dialog'", host);
                    } else {
                        host.clear_dialog(&p);
                    }
                }
            }
            Fx::Show => {
                let Some(b) = ex.dialog.take() else {
                    return Ok(());
                };
                let Some(p) = b.to.clone() else {
                    return Ok(());
                };
                let token = self.dialogs.token();
                if host.player_flag(&p, PlayerFlag::Bedrock) {
                    self.show_form(p, *b, token, host);
                    return Ok(());
                }
                let data = b.nbt(&token).encode();
                if data.len() > MAX_DIALOG_BYTES {
                    return Err("this dialog is too big to send".into());
                }
                if let Err(why) = host.show_dialog(&p, &data) {
                    host.fail(&why);
                    return Ok(());
                }
                let seq = self.dialogs.seq;
                self.dialogs.insert(
                    p.uuid,
                    Open {
                        seq,
                        token,
                        buttons: b.buttons,
                        inputs: b.inputs.into_iter().map(|(k, d, _)| (k, d)).collect(),
                        form: None,
                    },
                );
            }
            part => {
                // Taken out while the values are read, which needs `ex`.
                let Some(mut b) = ex.dialog.take() else {
                    return Ok(());
                };
                let done = self.dialog_part(part, &mut b, ex, host);
                ex.dialog = Some(b);
                done?;
            }
        }
        Ok(())
    }

    fn dialog_part(
        &mut self,
        fx: &Fx,
        b: &mut Builder,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let full = |n: usize, max: usize, what: &str| {
            if n >= max {
                Err(format!("a dialog has at most {max} {what}"))
            } else {
                Ok(())
            }
        };
        match fx {
            Fx::Text(t) => {
                full(b.body.len(), MAX_BODY, "texts and items")?;
                let t = self.dialog_text(t, ex, host)?;
                b.body.push(Nbt::Compound(compound([
                    ("type", str_tag("minecraft:plain_message")),
                    ("contents", component(&t)),
                ])));
                b.texts.push(t);
            }
            Fx::Item { item, description } => {
                full(b.body.len(), MAX_BODY, "texts and items")?;
                let v = self.eval(item, ex, host)?;
                let Value::Item { id, count, meta } = v else {
                    return Err(format!("'add item' needs an item, got '{v}'"));
                };
                let mut o = compound([
                    ("type", str_tag("minecraft:item")),
                    ("item", item_tag(&id, count, meta.as_deref())?),
                ]);
                // Forms have no item icons: the item in words.
                let mut line = format!(
                    "{count} {}",
                    id.trim_start_matches("minecraft:").replace('_', " ")
                );
                if let Some(d) = self.dialog_opt_text(description.as_ref(), ex, host)? {
                    line = format!("{line}: {d}");
                    let d = compound([("contents", component(&d))]);
                    put(&mut o, "description", Nbt::Compound(d));
                }
                b.texts.push(line);
                b.java_only.push("item icons");
                b.body.push(Nbt::Compound(o));
            }
            Fx::Input { key, label, kind } => {
                full(b.inputs.len(), MAX_INPUTS, "inputs")?;
                let key = self.text(key, ex, host)?;
                if !valid_key(&key) {
                    return Err(format!(
                        "the input key \"{key}\" may only use letters, digits and '_' (at most 64)"
                    ));
                }
                if b.inputs.iter().any(|(k, _, _)| *k == key) {
                    return Err(format!("this dialog already has an input \"{key}\""));
                }
                let shown = self.dialog_text(label, ex, host)?;
                let label = component(&shown);
                let mut o = compound([("key", str_tag(&key)), ("label", label)]);
                let (declared, tag) = match kind {
                    InputKind::Text { default, max } => {
                        let max = match max {
                            Some(m) => {
                                let n = self.dialog_number(m, ex, host)?;
                                if !(1.0..=MAX_INPUT_LENGTH as f64).contains(&n) {
                                    return Err(format!("the max length is 1 to {MAX_INPUT_LENGTH}"));
                                }
                                n as usize
                            }
                            None => 32,
                        };
                        if let Some(d) = self.dialog_opt_text(default.as_ref(), ex, host)? {
                            // The client counts UTF-16 units and refuses a longer text.
                            let mut units = 0;
                            let d: String = d
                                .chars()
                                .take_while(|c| {
                                    units += c.len_utf16();
                                    units <= max
                                })
                                .collect();
                            put(&mut o, "initial", Nbt::Str(d));
                        }
                        put(&mut o, "max_length", Nbt::Int(max as i32));
                        let initial = match o.iter().find(|(k, _)| k == "initial") {
                            Some((_, Nbt::Str(d))) => d.clone(),
                            _ => String::new(),
                        };
                        b.elements.push(FormElement::Input(shown, initial));
                        (Declared::Text { max }, "minecraft:text")
                    }
                    InputKind::Number {
                        from,
                        to,
                        step,
                        default,
                    } => {
                        let min = self.dialog_number(from, ex, host)?;
                        let max = self.dialog_number(to, ex, host)?;
                        if min >= max {
                            return Err("the first number of a number input must be the smaller one".into());
                        }
                        let step = match step {
                            Some(s) => {
                                let s = self.dialog_number(s, ex, host)?;
                                if s <= 0.0 {
                                    return Err("the step must be more than 0".into());
                                }
                                Some(s)
                            }
                            // Whole bounds: whole steps.
                            None => (min.fract() == 0.0 && max.fract() == 0.0).then_some(1.0),
                        };
                        let initial = match default {
                            Some(d) => Some(self.dialog_number(d, ex, host)?.clamp(min, max)),
                            // Steps are counted from the initial value.
                            None => step.map(|_| min),
                        };
                        put(&mut o, "start", Nbt::Float(min as f32));
                        put(&mut o, "end", Nbt::Float(max as f32));
                        if let Some(s) = step {
                            put(&mut o, "step", Nbt::Float(s as f32));
                        }
                        if let Some(i) = initial {
                            put(&mut o, "initial", Nbt::Float(i as f32));
                        }
                        b.elements.push(FormElement::Slider(
                            shown,
                            min,
                            max,
                            step.unwrap_or((max - min) / 100.0),
                            initial.unwrap_or(min),
                        ));
                        (Declared::Number { min, max }, "minecraft:number_range")
                    }
                    InputKind::Check { checked } => {
                        put(&mut o, "initial", Nbt::Bool(*checked));
                        b.elements.push(FormElement::Toggle(shown, *checked));
                        (Declared::Check, "minecraft:boolean")
                    }
                    InputKind::Choice { options } => {
                        let mut texts = Vec::new();
                        for o in options {
                            match o {
                                Expr::Var(v) if v.is_list() => {
                                    for (_, item) in self.list_items(v, ex, host)? {
                                        texts.push(item.to_string());
                                    }
                                }
                                o => match self.eval(o, ex, host)? {
                                    Value::None => {}
                                    v => texts.push(v.to_string()),
                                },
                            }
                        }
                        if texts.is_empty() || texts.len() > MAX_OPTIONS {
                            return Err(format!("a choice needs 1 to {MAX_OPTIONS} options"));
                        }
                        let list = texts
                            .iter()
                            .enumerate()
                            .map(|(i, t)| {
                                Nbt::Compound(compound([
                                    ("id", Nbt::Str(i.to_string())),
                                    ("display", component(t)),
                                ]))
                            })
                            .collect();
                        put(&mut o, "options", Nbt::List(list));
                        b.elements.push(FormElement::Dropdown(shown, texts.clone()));
                        let options = texts.iter().map(|t| crate::colors::strip(t)).collect();
                        (Declared::Choice { options }, "minecraft:single_option")
                    }
                };
                o.insert(0, ("type".to_string(), str_tag(tag)));
                b.inputs.push((key, declared, Nbt::Compound(o)));
            }
            Fx::Button { label, tooltip, body } => {
                full(b.buttons.len(), MAX_BUTTONS, "buttons")?;
                let button = Button {
                    label: self.dialog_text(label, ex, host)?,
                    tooltip: self.dialog_opt_text(tooltip.as_ref(), ex, host)?,
                    body: body.then(|| ex.click_body()),
                    url: None,
                };
                b.buttons.push(button);
            }
            Fx::Link { label, url, tooltip } => {
                full(b.buttons.len(), MAX_BUTTONS, "buttons")?;
                let label = self.dialog_text(label, ex, host)?;
                let url = self.text(url, ex, host)?;
                if !valid_url(&url) {
                    return Err("a link must start with http:// or https:// and have no spaces".into());
                }
                let tooltip = self.dialog_opt_text(tooltip.as_ref(), ex, host)?;
                b.buttons.push(Button {
                    label,
                    tooltip,
                    body: None,
                    url: Some(url),
                });
            }
            Fx::Begin(_) | Fx::Show | Fx::Close(_) => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt_write::write_string;

    /// The strings that must come back from the encoder unchanged.
    fn hostile() -> Vec<String> {
        let mut v: Vec<String> = [
            "",
            "a\"}]}\\",
            "line\nbreak\r\t\u{1}\u{7f}",
            "nul\0in the middle\0",
            "é€ᚠ\u{ffff}",
            "\u{1f600}\u{10000}\u{10ffff}",
        ]
        .map(String::from)
        .to_vec();
        v.push("x".repeat(usize::from(u16::MAX)));
        v
    }

    /// Read an encoded compound without the size limit of client payloads.
    fn decode(bytes: &[u8]) -> Option<Vec<(String, Tag)>> {
        let mut r = Reader {
            data: bytes.get(1..)?,
            entries: 0,
        };
        let out = r.compound(1)?;
        r.data.is_empty().then_some(out)
    }

    #[test]
    fn strings_round_trip_through_the_strict_reader() {
        for s in hostile() {
            let bytes = Nbt::Compound(compound([("k", str_tag(&s))])).encode();
            assert_eq!(decode(&bytes), Some(vec![("k".to_string(), Tag::Text(s))]));
        }
    }

    #[test]
    fn strings_are_modified_utf8() {
        let mut out = Vec::new();
        write_string("a\0é\u{1f600}", &mut out);
        assert_eq!(
            out,
            [
                0, 11, b'a', 0xc0, 0x80, 0xc3, 0xa9, 0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80
            ]
        );
    }

    #[test]
    fn too_long_strings_are_cut_between_characters() {
        for (c, size) in [('x', 1), ('\0', 2), ('€', 3), ('\u{1f600}', 6)] {
            let s = std::iter::repeat_n(c, 70_000).collect::<String>();
            let bytes = Nbt::Compound(compound([("k", Nbt::Str(s))])).encode();
            // type, entry type, name, then the string, then the end tag.
            let len = usize::from(u16::from_be_bytes([bytes[5], bytes[6]]));
            assert_eq!(len, usize::from(u16::MAX) / size * size);
            assert_eq!(bytes.len(), 7 + len + 1);
            assert!(decode(&bytes).is_some());
        }
    }

    #[test]
    fn tags_are_typed_and_the_root_has_no_name() {
        let n = Nbt::Compound(compound([
            ("b", Nbt::Bool(true)),
            ("i", Nbt::Int(-2)),
            ("f", Nbt::Float(1.5)),
            ("l", Nbt::List(vec![Nbt::Int(7)])),
            ("e", Nbt::List(Vec::new())),
        ]));
        assert_eq!(
            n.encode(),
            [
                10, 1, 0, 1, b'b', 1, 3, 0, 1, b'i', 0xff, 0xff, 0xff, 0xfe, 5, 0, 1, b'f', 0x3f, 0xc0, 0, 0,
                9, 0, 1, b'l', 3, 0, 0, 0, 1, 0, 0, 0, 7, 9, 0, 1, b'e', 0, 0, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn links() {
        assert!(valid_url("https://example.com/a?b=1"));
        for bad in [
            "javascript:alert(1)",
            "file:///c",
            "https://",
            "http://a b",
            "https:///x",
            "",
        ] {
            assert!(!valid_url(bad), "{bad}");
        }
    }

    /// `{name: value}` entries as network NBT.
    fn wrap(entries: &[u8]) -> Vec<u8> {
        let mut v = vec![10];
        v.extend_from_slice(entries);
        v.push(0);
        v
    }

    #[test]
    fn payload_limits() {
        assert_eq!(parse_payload(&[]), Some(Vec::new()));
        assert_eq!(parse_payload(&[0]), Some(Vec::new()));
        assert_eq!(
            parse_payload(&wrap(&[1, 0, 1, b'a', 1])),
            Some(vec![("a".into(), Tag::Byte(1))])
        );
        // Not a compound, cut short, trailing bytes, unknown type.
        assert_eq!(parse_payload(&[8, 0, 0]), None);
        assert_eq!(parse_payload(&[10, 8, 0, 1, b'a', 0xff, 0xff]), None);
        assert_eq!(parse_payload(&[10, 0, 0]), None);
        assert_eq!(parse_payload(&wrap(&[99, 0, 0])), None);
        // Deep nesting.
        let mut deep = vec![10];
        for _ in 0..10_000 {
            deep.extend_from_slice(&[10, 0, 0]);
        }
        assert_eq!(parse_payload(&deep), None);
        // Huge list and array lengths.
        assert_eq!(parse_payload(&wrap(&[9, 0, 0, 1, 0x7f, 0xff, 0xff, 0xff])), None);
        assert_eq!(parse_payload(&wrap(&[9, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff])), None);
        assert_eq!(parse_payload(&wrap(&[12, 0, 0, 0x7f, 0xff, 0xff, 0xff])), None);
        assert_eq!(parse_payload(&wrap(&[7, 0, 0, 0xff, 0xff, 0xff, 0xff])), None);
        // Too many entries.
        assert_eq!(parse_payload(&wrap(&[1, 0, 0, 1].repeat(MAX_ENTRIES + 1))), None);
        assert_eq!(parse_payload(&vec![10; MAX_PAYLOAD + 1]), None);
        // Modified UTF-8: a surrogate pair is one character.
        let s = [8, 0, 0, 0, 8, 0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80, 0xc0, 0x80];
        assert_eq!(
            parse_payload(&wrap(&s)),
            Some(vec![(String::new(), Tag::Text("\u{1f600}\0".into()))])
        );
    }

    #[test]
    fn only_declared_values_of_the_right_kind() {
        let declared = vec![
            ("t".to_string(), Declared::Text { max: 3 }),
            ("n".to_string(), Declared::Number { min: 1.0, max: 9.0 }),
            ("b".to_string(), Declared::Check),
            (
                "c".to_string(),
                Declared::Choice {
                    options: vec!["Red".into()],
                },
            ),
        ];
        let got = answers(
            &declared,
            vec![
                ("t".into(), Tag::Text("a§\nbcd".into())),
                ("n".into(), Tag::Number(1e300)),
                ("b".into(), Tag::Byte(2)),
                ("c".into(), Tag::Text("1".into())),
                ("other".into(), Tag::Text("x".into())),
            ],
        );
        assert_eq!(
            got,
            vec![
                ("t".to_string(), Value::Text("abc".into())),
                ("n".to_string(), Value::Num(9.0))
            ]
        );
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(answers(&declared, vec![("n".into(), Tag::Number(bad))]).is_empty());
        }
        for bad in ["+0", "00", "Red", "-1"] {
            assert!(answers(&declared, vec![("c".into(), Tag::Text(bad.into()))]).is_empty());
        }
    }

    #[test]
    fn tokens_differ_and_the_number_kept_is_capped() {
        let mut o = Opens::default();
        let a = o.token();
        assert_eq!(a.len(), 32);
        assert_ne!(a, o.token());
        for i in 0..MAX_OPEN + 5 {
            let token = o.token();
            let seq = o.seq;
            o.insert(
                i.to_string(),
                Open {
                    seq,
                    token,
                    buttons: Vec::new(),
                    inputs: Vec::new(),
                    form: None,
                },
            );
        }
        assert_eq!(o.len(), MAX_OPEN);
        assert!(!o.map.contains_key("0") && o.map.contains_key(&(MAX_OPEN + 4).to_string()));
    }
}
