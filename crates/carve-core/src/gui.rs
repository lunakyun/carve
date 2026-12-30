//! skript-gui style GUIs: chest windows with a layout, slots that run code on
//! click, pages, ids and open/close sections.
//!
//! A GUI is an inventory value ([`InvVal`]) plus what each layout letter does.
//! The window on screen is a Carve menu with the GUI's id, so changing a slot
//! also changes what the viewers see. Clicks arrive as `on inventory click`
//! ([`Engine::fire`] calls [`Engine::gui_click`]) and are cancelled unless the
//! slot is removable or the GUI is unlocked.
//!
//! Like `inventories.rs` the lines are parsed by hand.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::blocks::Line;
use crate::compile::{Code, Cond, Cx, Effect, EventKind, Instr};
use crate::dialogs::{expr, find, starts};
use crate::engine::{Engine, EventCtx, Exec, online};
use crate::expr::{Env, Expr, P, Ty};
use crate::gaps::InvVal;
use crate::host::Host;
use crate::lexer::{Tok, lex};
use crate::named_types::T_GUI;
use crate::value::{PlayerRef, Value};
use crate::vars::Locals;

/// The `gui` type, for `Expr::ty`.
pub const GUI_TY: Ty = Ty::T1(T_GUI);
/// GUIs kept at once. The one used longest ago is forgotten first.
pub const MAX_GUIS: usize = 1000;
/// GUIs that open from `run on gui open:` inside each other.
const MAX_OPEN_DEPTH: u8 = 4;

// ---------- compiled form ----------

/// What a new GUI is made from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Virtual {
        rows: Option<Expr>,
        size: Option<Expr>,
        title: Option<Expr>,
    },
    /// A chest inventory value, with what is in it.
    Inventory(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Unmake {
    Next,
    Slots(Vec<Expr>),
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuiProp {
    Title,
    Rows,
    Layout,
    Lock,
    Id,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GuiFx {
    Create {
        id: Option<Expr>,
        source: Source,
        removable: bool,
        layout: Vec<Expr>,
        locked: Option<Expr>,
    },
    Edit(Expr),
    /// End of a create or edit section.
    End,
    /// With `body`, the instruction after the next one (a jump) starts the
    /// code that runs on click. `slots` is `None` for the next free slot.
    Make {
        slots: Option<Vec<Expr>>,
        item: Expr,
        removable: bool,
        body: bool,
    },
    Unmake(Unmake),
    /// `run on gui open:` / `run on gui close:`, followed like `Make`.
    OnOpen {
        close: bool,
    },
    Open {
        gui: Expr,
        to: Expr,
    },
    Close(Option<Expr>),
    Lock {
        gui: Expr,
        locked: bool,
    },
    Set {
        prop: GuiProp,
        gui: Expr,
        value: Expr,
    },
    /// `cancel gui close` / `uncancel gui close`.
    KeepOpen(bool),
    /// `format slot 3 of player with ... to run ...`: a slot of the chest the
    /// player has open. The lines after the jump run when it is clicked.
    Format {
        slot: Expr,
        who: Expr,
        item: Expr,
        removable: bool,
        close: bool,
        /// `with "right" click`: only this kind of click runs it.
        click: Option<String>,
    },
}

/// The slots a script formatted in the chest a player has open.
#[derive(Debug, Default)]
struct Formatted {
    /// Title and rows of that chest: another window has other slots.
    shape: (String, u8),
    slots: HashMap<u32, Vec<FormatSlot>>,
}

#[derive(Debug, Clone)]
struct FormatSlot {
    only: Option<String>,
    removable: bool,
    close: bool,
    click: Body,
}

/// A value of the click or close that runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Player,
    ClickType,
    Slot,
    SlotId,
    Item,
    Cursor,
    Hotbar,
    Viewers,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GuiExpr {
    Current,
    Last,
    WithId(Expr),
    All,
    Of(Expr),
    Event(Which),
    IdOf(Expr),
    LayoutOf(Expr),
    LockOf(Expr),
}

impl GuiExpr {
    pub fn ty(&self) -> Ty {
        match self {
            GuiExpr::Current | GuiExpr::Last | GuiExpr::WithId(_) | GuiExpr::Of(_) => GUI_TY,
            GuiExpr::All => Ty::List,
            GuiExpr::IdOf(_) | GuiExpr::LayoutOf(_) => Ty::Text,
            GuiExpr::LockOf(_) => Ty::Boolean,
            GuiExpr::Event(w) => match w {
                Which::Player => Ty::Player,
                Which::ClickType | Which::SlotId => Ty::Text,
                Which::Slot | Which::Hotbar => Ty::Number,
                Which::Item | Which::Cursor => Ty::Item,
                Which::Viewers => Ty::List,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GuiCond {
    Has { player: Expr, negate: bool },
    Locked { gui: Expr, negate: bool },
}

// ---------- parsing ----------

fn is(t: Option<&Tok>, w: &str) -> bool {
    t.is_some_and(|t| t.is_lit(w))
}

fn any(t: Option<&Tok>, words: &[&str]) -> bool {
    words.iter().any(|w| is(t, w))
}

/// How many of the `words` the line starts with, each optional, in order.
fn skip(toks: &[Tok], mut i: usize, words: &[&str]) -> usize {
    for w in words {
        if is(toks.get(i), w) {
            i += 1;
        }
    }
    i
}

/// An expression that is a GUI for sure (`gui`, `the last created gui`, ...).
fn gui_typed(toks: &[Tok], env: &Env) -> Option<Expr> {
    let e = crate::expr::parse_expr(toks, env).ok()?;
    (e.ty(env) == GUI_TY).then_some(e)
}

/// Whether words that other syntax could take too (`unlock ...`, `change ...`)
/// mean a GUI: `gui ...`, something that is a GUI, or a variable.
fn means_gui(toks: &[Tok], env: &Env) -> bool {
    matches!(toks, [Tok::Var(_)]) || any(toks.first(), &["gui", "guis"]) || gui_typed(toks, env).is_some()
}

/// A GUI after the word `gui` or as a variable: `gui {_g}`, `{_g}`, `the last created gui`.
fn gui_arg(toks: &[Tok], env: &Env) -> Result<Expr, String> {
    if let Some(e) = gui_typed(toks, env) {
        return Ok(e);
    }
    let rest = match toks.first() {
        Some(t) if t.is_lit("gui") || t.is_lit("guis") => &toks[1..],
        _ => toks,
    };
    let e = expr(rest, env, "the gui")?;
    match e.ty(env) {
        t if t == GUI_TY || t == Ty::Object => Ok(e),
        t => Err(format!("that is a {}, not a gui", t.name())),
    }
}

fn list_of(toks: &[Tok], env: &Env, what: &str) -> Result<Vec<Expr>, String> {
    if toks.is_empty() {
        return Err(format!("missing {what}"));
    }
    crate::list_literals::split_items(toks, env).ok_or_else(|| format!("can't understand {what}"))
}

/// `[a] virtual chest inventory [with N rows] [named "x"]` in either order.
fn source(toks: &[Tok], env: &Env) -> Result<Source, String> {
    let i = skip(toks, 0, &["a", "an", "new"]);
    let mut i = skip(toks, i, &["new"]);
    if !is(toks.get(i), "virtual") {
        let e = expr(toks, env, "the inventory")?;
        return match e.ty(env) {
            t if t == crate::gaps::INV_TY || t == Ty::Object => Ok(Source::Inventory(e)),
            _ => Err("create a gui with a virtual chest inventory or a chest inventory".into()),
        };
    }
    i += 1;
    if !is(toks.get(i), "chest") && !is(toks.get(i), "inventory") {
        return Err("only 'virtual chest inventory' is supported".into());
    }
    if is(toks.get(i), "chest") {
        i += 1;
    }
    i = skip(toks, i, &["inventory", "gui", "menu"]);
    let rest = &toks[i..];
    let marks: Vec<(usize, usize, u8)> = (0..rest.len())
        .filter_map(|k| {
            let t = |n: usize, w: &str| is(rest.get(k + n), w);
            if t(0, "named") || t(0, "titled") || t(0, "called") {
                Some((k, 1, 0))
            } else if t(0, "with") && (t(1, "name") || t(1, "title")) {
                Some((k, 2, 0))
            } else if t(0, "with") && t(1, "size") {
                Some((k, 2, 2))
            } else if t(0, "with") {
                Some((k, 1, 1))
            } else {
                None
            }
        })
        .collect();
    if marks.first().map_or(!rest.is_empty(), |m| m.0 != 0) {
        return Err("use 'virtual chest inventory with 3 rows named \"Shop\"'".into());
    }
    let (mut rows, mut size, mut title) = (None, None, None);
    for (n, &(at, len, kind)) in marks.iter().enumerate() {
        let end = marks.get(n + 1).map_or(rest.len(), |m| m.0);
        let mut part = &rest[at + len..end];
        match kind {
            0 => title = Some(expr(part, env, "the title")?),
            2 => size = Some(expr(part, env, "the size")?),
            _ => {
                if !any(part.last(), &["row", "rows"]) {
                    return Err("expected 'with <number> rows'".into());
                }
                part = &part[..part.len() - 1];
                rows = Some(expr(part, env, "the number of rows")?);
            }
        }
    }
    if let Some(Expr::Num(n)) = rows
        && !(1.0..=6.0).contains(&n)
    {
        return Err("a gui has 1 to 6 rows".into());
    }
    Ok(Source::Virtual { rows, size, title })
}

/// `create [a] [new] gui [with id X] with INV [with removable items]
/// [with layout L] [and lock status B]`.
fn create(toks: &[Tok], env: &Env) -> Option<Result<GuiFx, String>> {
    if !is(toks.first(), "create") {
        return None;
    }
    let i = skip(toks, 1, &["a", "an", "new"]);
    let i = skip(toks, i, &["new"]);
    if !is(toks.get(i), "gui") {
        return None;
    }
    Some(create_rest(&toks[i + 1..], env))
}

fn create_rest(mut t: &[Tok], env: &Env) -> Result<GuiFx, String> {
    let mut id = None;
    if is(t.first(), "with") && any(t.get(1), &["id", "identifier"]) {
        let next = find(t, 3, &["with"]).ok_or("expected 'with id <text> with <inventory>'")?;
        id = Some(expr(&t[2..next], env, "the id")?);
        t = &t[next..];
    }
    if !is(t.first(), "with") {
        return Err("use 'create a gui with virtual chest inventory with 3 rows named \"Shop\"'".into());
    }
    let t = &t[1..];
    // The clauses after the inventory: (start, words, kind).
    let mut marks: Vec<(usize, usize, u8)> = Vec::new();
    for k in 0..t.len() {
        if !any(t.get(k), &["and", "with"]) {
            continue;
        }
        if any(t.get(k + 1), &["layout", "layouts", "shape", "shapes"]) {
            marks.push((k, 2, 0));
        } else if is(t.get(k + 1), "lock") && is(t.get(k + 2), "status") {
            marks.push((k, 3, 1));
        } else if any(
            t.get(k + 1),
            &["removable", "removeable", "movable", "moveable", "stealable"],
        ) && is(t.get(k + 2), "items")
        {
            marks.push((k, 3, 2));
        }
    }
    let inv = &t[..marks.first().map_or(t.len(), |m| m.0)];
    let (mut layout, mut locked, mut removable) = (Vec::new(), None, false);
    for (n, &(at, len, kind)) in marks.iter().enumerate() {
        let end = marks.get(n + 1).map_or(t.len(), |m| m.0);
        let part = &t[at + len..end];
        match kind {
            0 => layout = list_of(part, env, "the layout")?,
            1 => locked = Some(expr(part, env, "the lock status")?),
            _ if part.is_empty() => removable = true,
            _ => return Err("unexpected words after 'removable items'".into()),
        }
    }
    Ok(GuiFx::Create {
        id,
        source: source(inv, env)?,
        removable,
        layout,
        locked,
    })
}

fn removable_word(t: Option<&Tok>) -> bool {
    any(
        t,
        &["removable", "removeable", "movable", "moveable", "stealable"],
    )
}

/// `make gui slot[s] X with ITEM`, `make [the] next gui slot with ITEM`.
fn make(toks: &[Tok], env: &Env) -> Option<Result<GuiFx, String>> {
    if !any(toks.first(), &["make", "format"]) {
        return None;
    }
    let i = skip(toks, 1, &["the"]);
    let next = is(toks.get(i), "next");
    let i = i + usize::from(next);
    if !is(toks.get(i), "gui") {
        return None;
    }
    let mut i = i + 1;
    if any(toks.get(i), &["slot", "slots"]) {
        i += 1;
    }
    Some((|| {
        let sep = find(toks, i, &["with"])
            .or_else(|| find(toks, i, &["to"]))
            .ok_or("use 'make gui slot \"a\" with stone'")?;
        let slots = if next {
            if sep != i {
                return Err("'the next gui slot' takes no slot names".to_string());
            }
            None
        } else {
            Some(list_of(&toks[i..sep], env, "the slots")?)
        };
        let removable = removable_word(toks.get(sep + 1));
        let item = expr(&toks[sep + 1 + usize::from(removable)..], env, "the item")?;
        if !matches!(item.ty(env), Ty::Item | Ty::Object) {
            return Err("a gui slot needs an item".into());
        }
        Ok(GuiFx::Make {
            slots,
            item,
            removable,
            body: false,
        })
    })())
}

/// `remove gui slot "a"`, `unmake the next gui slot`, `remove all gui slots`.
fn unmake(toks: &[Tok], env: &Env) -> Option<Result<GuiFx, String>> {
    if !any(toks.first(), &["remove", "unmake", "unformat"]) {
        return None;
    }
    let mut i = skip(toks, 1, &["all", "of", "the"]);
    let which = any(toks.get(i), &["next", "last"]);
    i += usize::from(which);
    if !is(toks.get(i), "gui") || !any(toks.get(i + 1), &["slot", "slots"]) {
        return None;
    }
    let rest = &toks[i + 2..];
    Some(if which {
        Ok(GuiFx::Unmake(Unmake::Next))
    } else if rest.is_empty() {
        Ok(GuiFx::Unmake(Unmake::All))
    } else {
        list_of(rest, env, "the slots").map(|s| GuiFx::Unmake(Unmake::Slots(s)))
    })
}

/// The property words at `toks[i..]` and how many they are.
fn prop_at(toks: &[Tok], i: usize) -> Option<(GuiProp, usize)> {
    if is(toks.get(i), "lock") && is(toks.get(i + 1), "status") {
        return Some((GuiProp::Lock, 2));
    }
    let p = match toks.get(i)? {
        t if t.is_lit("name") || t.is_lit("title") => GuiProp::Title,
        t if t.is_lit("rows") || t.is_lit("size") => GuiProp::Rows,
        t if t.is_lit("layout") || t.is_lit("shape") => GuiProp::Layout,
        t if t.is_lit("id") => GuiProp::Id,
        _ => return None,
    };
    Some((p, 1))
}

/// `set (name|rows|layout|lock status|id) of GUI to X` and `set GUI's ... to X`.
fn set(toks: &[Tok], env: &Env) -> Option<Result<GuiFx, String>> {
    if !is(toks.first(), "set") {
        return None;
    }
    let to = find(toks, 2, &["to"])?;
    let head = &toks[1..to];
    let i = skip(head, 0, &["the"]);
    let (prop, gui) = if let Some((p, n)) = prop_at(head, i)
        && is(head.get(i + n), "of")
    {
        (p, &head[i + n + 1..])
    } else {
        let s = head.iter().rposition(|t| t.is_lit("'s"))?;
        let (p, n) = prop_at(head, s + 1)?;
        if s + 1 + n != head.len() {
            return None;
        }
        (p, &head[..s])
    };
    // Layout and lock status can only mean a gui; the others need one for sure.
    let gui = gui_typed(gui, env).or_else(|| {
        let e = crate::expr::parse_expr(gui, env).ok()?;
        (matches!(prop, GuiProp::Layout | GuiProp::Lock) && matches!(e, Expr::Var(_))).then_some(e)
    })?;
    Some(expr(&toks[to + 1..], env, "the new value").map(|value| GuiFx::Set { prop, gui, value }))
}

fn open(toks: &[Tok], env: &Env) -> Option<Result<GuiFx, String>> {
    if !any(toks.first(), &["open", "show", "display"]) {
        return None;
    }
    let at = toks.iter().rposition(|t| t.is_lit("to") || t.is_lit("for"))?;
    let what = toks.get(1..at)?;
    // `open gui ...` or something that is a gui for sure; a variable is left to
    // `open {_gui} to player`, which also takes a chest inventory.
    if !is(what.first(), "gui") && gui_typed(what, env).is_none() {
        return None;
    }
    Some((|| {
        Ok(GuiFx::Open {
            gui: gui_arg(what, env)?,
            to: expr(&toks[at + 1..], env, "the player")?,
        })
    })())
}

fn close(toks: &[Tok], env: &Env) -> Option<Result<GuiFx, String>> {
    if !is(toks.first(), "close") {
        return None;
    }
    let n = toks.len();
    let i = skip(toks, 1, &["the"]);
    let who = if is(toks.get(i), "gui") {
        match toks.get(i + 1) {
            None => None,
            Some(t) if t.is_lit("of") || t.is_lit("for") => Some(&toks[i + 2..]),
            _ => return None,
        }
    } else if n > 3 && is(toks.get(n - 1), "gui") && is(toks.get(n - 2), "'s") {
        Some(&toks[1..n - 2])
    } else {
        return None;
    };
    Some(match who {
        None => Ok(GuiFx::Close(None)),
        Some(w) => expr(w, env, "the player").map(|e| GuiFx::Close(Some(e))),
    })
}

/// `lock the gui`, `unlock {_g}`, `allow items to be removed from gui`.
fn lock(toks: &[Tok], env: &Env) -> Option<Result<GuiFx, String>> {
    let (gui, locked) = if any(toks.first(), &["lock", "unlock"]) {
        (&toks[1..], is(toks.first(), "lock"))
    } else if starts(toks, &["allow", "items", "to", "be"]) && any(toks.get(4), &["removed", "changed"]) {
        (toks.get(6..)?, false)
    } else if any(toks.first(), &["prevent", "disallow"]) && is(toks.get(1), "items") {
        let from = find(toks, 2, &["being"])?;
        (toks.get(from + 3..)?, true)
    } else {
        return None;
    };
    if !means_gui(gui, env) {
        return None;
    }
    Some(gui_arg(gui, env).map(|gui| GuiFx::Lock { gui, locked }))
}

/// `run on gui close:` and `run when the gui opens:`: `Some(true)` for close.
fn open_close_head(toks: &[Tok]) -> Option<bool> {
    if !is(toks.first(), "run") || !any(toks.get(1), &["on", "when", "while"]) {
        return None;
    }
    let rest: Vec<String> = toks[2..]
        .iter()
        .filter_map(|t| match t {
            Tok::Word(w) => Some(w.to_ascii_lowercase()),
            _ => None,
        })
        .filter(|w| w != "the" && w != "gui")
        .collect();
    match rest.as_slice() {
        [w] if ["open", "opening", "opens"].contains(&w.as_str()) => Some(false),
        [w] if ["close", "closing", "closes"].contains(&w.as_str()) => Some(true),
        _ => None,
    }
}

/// The names the code of a slot or an open/close section can use. Local
/// variables are copied at run time.
pub(crate) fn body_env(outer: &Env, click: bool) -> Env {
    Env {
        trigger_name: if click { "a gui slot" } else { "a gui section" }.into(),
        functions: outer.functions.clone(),
        gui: true,
        has_inv: click,
        ..Env::default()
    }
}

/// `fx`, a jump over the body, the body and a stop.
fn with_body(cx: &mut Cx, l: &Line, fx: GuiFx, env: Env) {
    emit(cx, l.num, fx);
    let jump = cx.emit(Instr::Jump(usize::MAX), l.num);
    cx.body(&l.children, env);
    cx.emit(Instr::Stop, l.num);
    let end = cx.code.len();
    if let Some(Instr::Jump(t)) = cx.code.get_mut(jump) {
        *t = end;
    }
}

fn emit(cx: &mut Cx, num: usize, fx: GuiFx) {
    cx.emit(Instr::Eff(Effect::Gui(Box::new(fx))), num);
}

/// Where `make gui slot` and the like are allowed: in a gui section, and in a
/// function (it works on the gui of the caller).
fn in_gui(env: &Env) -> Result<(), String> {
    if env.gui || env.in_function {
        Ok(())
    } else {
        Err("this only works inside 'create a gui ...:', 'edit gui ...:' or a gui slot".into())
    }
}

/// The section forms. Returns true when the line was one.
pub(crate) fn section(cx: &mut Cx, l: &Line) -> bool {
    let Ok(toks) = lex(l.head()) else {
        return false;
    };
    if let Some(r) = create(&toks, &cx.env) {
        match r {
            Ok(fx) => gui_block(cx, l, fx),
            Err(e) => cx.err(l.num, e),
        }
        return true;
    }
    if any(toks.first(), &["edit", "change"]) && means_gui(&toks[1..], &cx.env) {
        match gui_arg(&toks[1..], &cx.env) {
            Ok(g) => gui_block(cx, l, GuiFx::Edit(g)),
            Err(e) => cx.err(l.num, e),
        }
        return true;
    }
    if let Some(r) = make(&toks, &cx.env) {
        match r.and_then(|fx| in_gui(&cx.env).map(|()| fx)) {
            Ok(GuiFx::Make {
                slots,
                item,
                removable,
                ..
            }) => {
                let env = body_env(&cx.env, true);
                let fx = GuiFx::Make {
                    slots,
                    item,
                    removable,
                    body: true,
                };
                with_body(cx, l, fx, env);
            }
            Ok(_) => {}
            Err(e) => cx.err(l.num, e),
        }
        return true;
    }
    if let Some(close) = open_close_head(&toks) {
        match in_gui(&cx.env) {
            Ok(()) => {
                let env = body_env(&cx.env, false);
                with_body(cx, l, GuiFx::OnOpen { close }, env);
            }
            Err(e) => cx.err(l.num, e),
        }
        return true;
    }
    false
}

/// A create or edit section: its lines run right away with `gui` set.
fn gui_block(cx: &mut Cx, l: &Line, fx: GuiFx) {
    emit(cx, l.num, fx);
    let was = std::mem::replace(&mut cx.env.gui, true);
    cx.block(&l.children);
    cx.env.gui = was;
    emit(cx, l.num, GuiFx::End);
}

/// The one-line forms. Returns true when the line was one.
pub(crate) fn effect(cx: &mut Cx, num: usize, toks: &[Tok]) -> bool {
    let env = &cx.env;
    let mut needs_gui = false;
    let parsed = if let Some(r) = create(toks, env) {
        match r {
            Ok(fx) => {
                emit(cx, num, fx);
                emit(cx, num, GuiFx::End);
            }
            Err(e) => cx.err(num, e),
        }
        return true;
    } else if let Some(r) = make(toks, env).or_else(|| unmake(toks, env)) {
        needs_gui = true;
        r
    } else if starts(toks, &["cancel", "gui", "close"]) || starts(toks, &["cancel", "the", "gui", "close"]) {
        needs_gui = true;
        Ok(GuiFx::KeepOpen(true))
    } else if starts(toks, &["uncancel", "gui", "close"])
        || starts(toks, &["uncancel", "the", "gui", "close"])
    {
        needs_gui = true;
        Ok(GuiFx::KeepOpen(false))
    } else if let Some(r) = open(toks, env)
        .or_else(|| close(toks, env))
        .or_else(|| set(toks, env))
        .or_else(|| lock(toks, env))
    {
        r
    } else if open_close_head(toks).is_some() {
        Err("'run on gui open/close' needs ':' and lines below it".into())
    } else {
        return false;
    };
    match parsed.and_then(|fx| {
        if needs_gui || matches!(fx, GuiFx::Close(None)) {
            in_gui(&cx.env)?;
        }
        Ok(fx)
    }) {
        Ok(fx) => emit(cx, num, fx),
        Err(e) => cx.err(num, e),
    }
    true
}

/// `player has a gui open`, `gui is locked`.
pub(crate) fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let wrap = |c: GuiCond| Some(Cond::Gui(Box::new(c)));
    let mut head = toks;
    if is(head.last(), "open") {
        head = &head[..head.len() - 1];
    }
    let n = head.len();
    if n > 2 && is(head.get(n - 1), "gui") {
        let h = &head[..n - 1];
        let h = match h {
            [h @ .., a] if a.is_lit("a") => h,
            h => h,
        };
        let (who, negate) = match h {
            [w @ .., a, b, c] if a.is_lit("does") && b.is_lit("not") && c.is_lit("have") => (w, true),
            [w @ .., a, b] if a.is_lit("doesn't") && b.is_lit("have") => (w, true),
            [w @ .., a] if a.is_lit("has") || a.is_lit("have") => (w, false),
            _ => (&[][..], false),
        };
        if !who.is_empty() {
            let player = crate::expr::parse_expr(who, env).ok()?;
            return (player.ty(env) == Ty::Player)
                .then_some(())
                .and_then(|()| wrap(GuiCond::Has { player, negate }));
        }
    }
    let n = toks.len();
    let want_unlocked = is(toks.last(), "unlocked");
    if !want_unlocked && !is(toks.last(), "locked") {
        return None;
    }
    let (gui, negate) = match toks.get(..n - 1)? {
        [g @ .., a, b] if a.is_lit("is") && b.is_lit("not") => (g, true),
        [g @ .., a] if a.is_lit("isn't") => (g, true),
        [g @ .., a] if a.is_lit("is") => (g, false),
        _ => return None,
    };
    let gui = gui_typed(gui, env)?;
    wrap(GuiCond::Locked {
        gui,
        negate: negate != want_unlocked,
    })
}

// ---------- expression heads ----------

impl P<'_> {
    /// `gui`, `gui player`, `gui-click-type`, `last created gui`, `id of gui`.
    /// `self.pos` is after the first word `lw`.
    pub(crate) fn gui_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let at = |p: &Self, n: usize, w: &str| is(p.toks.get(p.pos + n), w);
        let node = |g: GuiExpr| Ok(Some(Expr::Gui(Box::new(g))));
        match lw {
            "last" | "lastly" | "created" | "edited" => {
                let n = usize::from(
                    (lw == "last" || lw == "lastly") && (at(self, 0, "created") || at(self, 0, "edited")),
                );
                if !at(self, n, "gui") {
                    return Ok(None);
                }
                self.pos += n + 1;
                node(GuiExpr::Last)
            }
            "all" | "global" => {
                let mut n = 0;
                if lw == "all" {
                    n += usize::from(at(self, n, "of"));
                    n += usize::from(at(self, n, "the"));
                    n += usize::from(at(self, n, "global"));
                }
                if !at(self, n, "guis") {
                    return Ok(None);
                }
                self.pos += n + 1;
                node(GuiExpr::All)
            }
            "id" | "layout" | "shape" | "lock" => {
                let mut n = 0;
                if lw == "lock" {
                    if !at(self, 0, "status") {
                        return Ok(None);
                    }
                    n = 1;
                }
                if !at(self, n, "of") {
                    return Ok(None);
                }
                let save = self.pos;
                self.pos += n + 1;
                let of = self.primary()?;
                let known = of.ty(self.env) == GUI_TY || (lw != "id" && matches!(of, Expr::Var(_)));
                if !known {
                    self.pos = save;
                    return Ok(None);
                }
                node(match lw {
                    "id" => GuiExpr::IdOf(of),
                    "lock" => GuiExpr::LockOf(of),
                    _ => GuiExpr::LayoutOf(of),
                })
            }
            "gui" | "guis" => {
                if at(self, 0, "with") {
                    let n = 1 + usize::from(at(self, 1, "the"));
                    if at(self, n, "id") || at(self, n, "identifier") {
                        self.pos += n + 1;
                        return node(GuiExpr::WithId(self.primary()?));
                    }
                }
                if at(self, 0, "of") {
                    self.pos += 1;
                    return node(GuiExpr::Of(self.primary()?));
                }
                let words: [(&[&str], Which); 14] = [
                    (&["player"], Which::Player),
                    (&["click", "type"], Which::ClickType),
                    (&["click", "action"], Which::ClickType),
                    (&["clicked", "slot"], Which::Slot),
                    (&["raw", "slot"], Which::Slot),
                    (&["slot", "id"], Which::SlotId),
                    (&["slot"], Which::Slot),
                    (&["clicked", "item"], Which::Item),
                    (&["current", "item"], Which::Item),
                    (&["item"], Which::Item),
                    (&["cursor", "item"], Which::Cursor),
                    (&["cursor"], Which::Cursor),
                    (&["hotbar", "slot"], Which::Hotbar),
                    (&["viewers"], Which::Viewers),
                ];
                for (ws, which) in words {
                    if ws.iter().enumerate().all(|(n, w)| at(self, n, w)) {
                        self.click_only(which)?;
                        self.pos += ws.len();
                        return node(GuiExpr::Event(which));
                    }
                }
                if at(self, 0, "inventory") {
                    self.pos += 1;
                }
                self.current_gui()
            }
            _ => {
                let Some(rest) = lw.strip_prefix("gui-") else {
                    return Ok(None);
                };
                let which = match rest {
                    "player" => Which::Player,
                    "click-type" | "click-action" => Which::ClickType,
                    "clicked-slot" | "raw-slot" | "slot" => Which::Slot,
                    "slot-id" => Which::SlotId,
                    "item" | "clicked-item" | "current-item" => Which::Item,
                    "cursor-item" | "cursor" => Which::Cursor,
                    "hotbar-slot" => Which::Hotbar,
                    "viewers" => Which::Viewers,
                    "inventory" => return self.current_gui(),
                    _ => return Ok(None),
                };
                self.click_only(which)?;
                node(GuiExpr::Event(which))
            }
        }
    }

    fn current_gui(&mut self) -> Result<Option<Expr>, String> {
        in_gui(self.env).map_err(|_| "'gui' only works in a gui section".to_string())?;
        Ok(Some(Expr::Gui(Box::new(GuiExpr::Current))))
    }

    fn click_only(&self, which: Which) -> Result<(), String> {
        let ok = match which {
            Which::Player | Which::Viewers => self.env.gui || self.env.in_function,
            _ => self.env.has_inv || self.env.in_function,
        };
        if ok {
            Ok(())
        } else {
            Err("this value only exists when a gui slot is clicked".into())
        }
    }
}

// ---------- state ----------

/// Code that runs later, with the local variables at the time it was made.
type Body = (Arc<Code>, usize, Locals);

#[derive(Debug, Clone, Default)]
struct Slot {
    click: Option<Body>,
    removable: bool,
}

#[derive(Debug)]
struct Gui {
    used: u64,
    inv: InvVal,
    name_id: Option<String>,
    /// One letter per slot; a space has no name.
    layout: Vec<char>,
    slots: HashMap<char, Slot>,
    unlocked: bool,
    on_open: Option<Body>,
    on_close: Option<Body>,
}

impl Gui {
    fn removable(&self, slot: usize) -> bool {
        match self.layout.get(slot).and_then(|c| self.slots.get(c)) {
            Some(s) => s.removable || (self.unlocked && s.click.is_none()),
            None => self.unlocked,
        }
    }

    /// Nothing can be taken or put: the window can refuse it by itself too.
    fn sealed(&self) -> bool {
        !self.unlocked && !self.slots.values().any(|s| s.removable)
    }

    /// The layout letter a slot number or name stands for.
    fn letter(&self, v: &Value) -> Option<char> {
        let c = match v {
            Value::Num(n) if *n >= 0.0 => *self.layout.get(*n as usize)?,
            Value::Text(s) => {
                let text: String = self.layout.iter().collect();
                if s.is_empty() || !text.contains(s.as_str()) {
                    return None;
                }
                s.chars().next()?
            }
            _ => return None,
        };
        (c != ' ').then_some(c)
    }

    /// Put `item` in every slot with the letter `c`; gives the changed slots.
    fn fill(&mut self, c: char, item: &Value) -> Vec<(u32, Value)> {
        let mut out = Vec::new();
        for (i, (l, s)) in self.layout.iter().zip(&mut self.inv.slots).enumerate() {
            if *l == c {
                *s = item.clone();
                out.push((i as u32, item.clone()));
            }
        }
        out
    }

    fn set_layout(&mut self, text: &str) {
        let size = self.inv.size();
        let mut new: Vec<char> = text.chars().take(size).collect();
        new.resize(size, ' ');
        // Items move with their letters; letters that are gone are forgotten.
        let mut items: HashMap<char, Value> = HashMap::new();
        for (l, v) in self.layout.iter().zip(&self.inv.slots) {
            items.entry(*l).or_insert_with(|| v.clone());
        }
        self.slots.retain(|c, _| new.contains(c));
        self.layout = new;
        self.inv.slots = self
            .layout
            .iter()
            .map(|c| {
                self.slots
                    .contains_key(c)
                    .then(|| items.get(c).cloned())
                    .flatten()
                    .unwrap_or(Value::None)
            })
            .collect();
    }
}

/// `n` rows, or with `per` 9 also a size in slots (27 is 3 rows).
fn rows_of(n: f64, per: f64) -> Result<u8, String> {
    let rows = if per == 9.0 && n > 6.0 { n / 9.0 } else { n };
    if !(1.0..=6.0).contains(&rows) || rows.fract() != 0.0 {
        return Err(format!("a gui has 1 to 6 rows, not {n}"));
    }
    Ok(rows as u8)
}

fn default_layout(size: usize) -> Vec<char> {
    (0..size as u8).map(|i| char::from(b'A' + i)).collect()
}

/// Every GUI, and who looks at which.
#[derive(Debug, Default)]
pub(crate) struct Guis {
    map: HashMap<u64, Gui>,
    /// Player uuid to the GUI they have open.
    viewing: HashMap<String, u64>,
    /// The next close of this window is one Carve caused by opening it again.
    reopening: HashSet<(String, u64)>,
    /// Players who drag items across slots right now.
    dragging: HashSet<String>,
    last: Option<u64>,
    clock: u64,
    /// Players whose window belongs to scripts that were reloaded.
    orphans: Vec<String>,
    keep_open: bool,
    open_depth: u8,
    /// Player uuid to their formatted slots.
    formats: HashMap<String, Formatted>,
}

impl Guis {
    /// Forget everything (a reload).
    pub(crate) fn clear(&mut self) {
        self.orphans.extend(self.viewing.drain().map(|(u, _)| u));
        self.map.clear();
        self.reopening.clear();
        self.dragging.clear();
        self.last = None;
    }

    pub(crate) fn forget_player(&mut self, uuid: &str) {
        self.viewing.remove(uuid);
        self.reopening.retain(|(u, _)| u != uuid);
        self.dragging.remove(uuid);
    }

    fn get(&mut self, id: u64) -> Option<&mut Gui> {
        self.clock += 1;
        let clock = self.clock;
        let g = self.map.get_mut(&id)?;
        g.used = clock;
        Some(g)
    }

    fn insert(&mut self, mut g: Gui) -> Result<(), String> {
        if self.map.len() >= MAX_GUIS {
            let old = self
                .map
                .iter()
                .filter(|(id, g)| g.name_id.is_none() && !self.viewing.values().any(|v| v == *id))
                .min_by_key(|(_, g)| g.used)
                .map(|(id, _)| *id)
                .ok_or_else(|| format!("there are already {MAX_GUIS} guis, the most Carve keeps"))?;
            self.map.remove(&old);
        }
        self.clock += 1;
        g.used = self.clock;
        self.map.insert(g.inv.id, g);
        Ok(())
    }

    fn with_id(&self, name: &str) -> Option<u64> {
        self.map
            .iter()
            .find(|(_, g)| g.name_id.as_deref() == Some(name))
            .map(|(id, _)| *id)
    }
}

// ---------- running ----------

impl Engine {
    /// GUIs that exist.
    pub fn gui_count(&self) -> usize {
        self.guis.map.len() + self.guis.formats.len()
    }

    /// A click in a chest whose slots were formatted: whether to cancel it.
    pub(crate) fn format_click(&mut self, ctx: &EventCtx, host: &mut dyn Host) -> bool {
        let (Some(p), Some(c)) = (ctx.player.clone(), ctx.inv.as_deref()) else {
            return false;
        };
        let Some((_, title, rows)) = &c.menu else {
            return false;
        };
        let Some(f) = self.guis.formats.get(&p.uuid) else {
            return false;
        };
        if f.shape.0 != *title || f.shape.1 != *rows {
            return false;
        }
        // Double clicking collects items from other slots too.
        if c.click == "double click" && f.slots.values().flatten().any(|s| !s.removable) {
            return true;
        }
        let Some(all) = u32::try_from(c.slot).ok().and_then(|n| f.slots.get(&n)) else {
            return false;
        };
        let fits = |s: &&FormatSlot| s.only.as_ref().is_none_or(|o| c.click.contains(o.as_str()));
        // Other clicks on a button do not take it either.
        let Some(s) = all.iter().find(fits).cloned() else {
            return all.iter().any(|s| !s.removable);
        };
        let (code, pc, locals) = s.click;
        let gui = c
            .menu
            .as_ref()
            .map(|m| m.0)
            .filter(|id| self.guis.map.contains_key(id));
        if s.close {
            host.close_inventory(&p);
        }
        let (budget, slice) = (self.budget, self.slice_t0);
        self.run_from_gui(gui, code, pc, locals, ctx.clone(), host);
        self.budget = budget;
        self.slice_t0 = slice;
        !s.removable
    }

    /// The player's window closed, or they left.
    pub(crate) fn formats_closed(&mut self, p: &PlayerRef, host: &mut dyn Host) {
        // A menu that replaces it keeps what was formatted for it.
        if self.guis.formats.contains_key(&p.uuid) && host.coming_menu(p).is_none() {
            self.guis.formats.remove(&p.uuid);
        }
    }

    /// A new chest is opened for this player.
    pub(crate) fn formats_drop(&mut self, uuid: &str) {
        self.guis.formats.remove(uuid);
    }

    /// Players whose GUI window was left by scripts that are gone. The host
    /// closes these windows.
    pub fn take_gui_orphans(&mut self) -> Vec<String> {
        std::mem::take(&mut self.guis.orphans)
    }

    /// The contents of a GUI, as the inventory value of its window.
    pub(crate) fn gui_inv(&mut self, id: u64) -> Option<InvVal> {
        self.guis.get(id).map(|g| {
            let mut inv = g.inv.clone();
            inv.locked = g.sealed();
            inv
        })
    }

    pub(crate) fn gui_title(&mut self, id: u64) -> Option<String> {
        self.guis.get(id).map(|g| g.inv.title.clone())
    }

    /// Change the items of a GUI and show it to whoever looks.
    pub(crate) fn gui_edit_inv(
        &mut self,
        id: u64,
        host: &mut dyn Host,
        f: impl FnOnce(&mut InvVal) -> Vec<(u32, Value)>,
    ) -> Result<(), String> {
        let g = self.guis.get(id).ok_or("that gui is gone")?;
        for (slot, item) in f(&mut g.inv) {
            host.menu_update(id, slot, &item);
        }
        Ok(())
    }

    /// A click in the window `id`. Returns whether it must be cancelled.
    pub(crate) fn gui_click(&mut self, id: u64, ctx: &EventCtx, host: &mut dyn Host) -> bool {
        let (Some(c), Some(p)) = (ctx.inv.as_deref(), ctx.player.as_ref()) else {
            return false;
        };
        let click = c.click.as_str();
        // A drag starts with a left click outside the window while an item is
        // on the cursor, then every slot it crosses arrives as a right click.
        if c.slot < 0 {
            if click == "left" && c.cursor.is_some() {
                self.guis.dragging.insert(p.uuid.clone());
            } else {
                self.guis.dragging.remove(&p.uuid);
            }
        }
        if c.cursor.is_none() {
            self.guis.dragging.remove(&p.uuid);
        }
        let dragging = c.slot >= 0 && click == "right" && self.guis.dragging.contains(&p.uuid);
        let Some(g) = self.guis.get(id) else {
            return false;
        };
        if c.slot < 0 {
            return false;
        }
        let slot = c.slot as usize;
        if slot >= g.inv.size() {
            // The player's own inventory: only clicks that reach the GUI matter.
            let reaches = click.starts_with("shift") || click == "double click";
            return reaches && !g.unlocked;
        }
        let cancel = !g.removable(slot) || (click == "double click" && !g.unlocked);
        if dragging {
            return cancel;
        }
        let body = g
            .layout
            .get(slot)
            .and_then(|l| g.slots.get(l))
            .and_then(|s| s.click.clone());
        if let Some((code, pc, locals)) = body {
            let mut ctx = ctx.clone();
            ctx.dialog = None;
            self.run_gui(id, code, pc, locals, ctx, host);
        }
        cancel
    }

    /// Run a body of GUI `id`, keeping the budget of a run that is going on.
    fn run_gui(
        &mut self,
        id: u64,
        code: Arc<Code>,
        pc: usize,
        locals: Locals,
        ctx: EventCtx,
        host: &mut dyn Host,
    ) {
        let (budget, slice) = (self.budget, self.slice_t0);
        self.run_from_gui(Some(id), code, pc, locals, ctx, host);
        self.budget = budget;
        self.slice_t0 = slice;
    }

    /// A window with GUI `id` closed for `player`.
    pub(crate) fn gui_close(&mut self, id: u64, player: &PlayerRef, ctx: &EventCtx, host: &mut dyn Host) {
        self.guis.dragging.remove(&player.uuid);
        if self.guis.reopening.remove(&(player.uuid.clone(), id)) {
            return;
        }
        // Switching to another GUI has set `viewing` to that one already.
        let switched = self.guis.viewing.get(&player.uuid).is_some_and(|v| *v != id);
        if !switched {
            self.guis.viewing.remove(&player.uuid);
        }
        let Some(body) = self.guis.get(id).and_then(|g| g.on_close.clone()) else {
            return;
        };
        self.guis.keep_open = false;
        self.run_gui(id, body.0, body.1, body.2, ctx.clone(), host);
        if std::mem::take(&mut self.guis.keep_open)
            && !switched
            && !self.guis.viewing.contains_key(&player.uuid)
            && let Some(inv) = self.gui_inv(id)
        {
            self.guis.viewing.insert(player.uuid.clone(), id);
            host.open_inventory(player, &inv);
        }
    }

    fn gui_show(&mut self, id: u64, p: &PlayerRef, host: &mut dyn Host) {
        let Some(inv) = self.gui_inv(id) else {
            return;
        };
        let again = self.guis.viewing.get(&p.uuid) == Some(&id);
        if again {
            self.guis.reopening.insert((p.uuid.clone(), id));
        }
        self.guis.viewing.insert(p.uuid.clone(), id);
        self.formats_drop(&p.uuid);
        host.open_inventory(p, &inv);
        if again || self.guis.open_depth >= MAX_OPEN_DEPTH {
            return;
        }
        if let Some((code, pc, locals)) = self.guis.get(id).and_then(|g| g.on_open.clone()) {
            self.guis.open_depth += 1;
            self.run_gui(id, code, pc, locals, EventCtx::player(p.clone()), host);
            self.guis.open_depth -= 1;
        }
    }

    /// Show a GUI again to everyone who has it open (its title, size or lock changed).
    fn gui_refresh(&mut self, id: u64, host: &mut dyn Host) {
        let viewers: Vec<String> = self
            .guis
            .viewing
            .iter()
            .filter(|(_, v)| **v == id)
            .map(|(u, _)| u.clone())
            .collect();
        for uuid in viewers {
            if let Some(name) = host.resolve_player(&uuid) {
                self.gui_show(id, &PlayerRef { uuid, name }, host);
            }
        }
    }

    /// The GUI an expression means; `None` when there is none.
    pub(crate) fn gui_of(
        &mut self,
        e: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<u64>, String> {
        match self.eval(e, ex, host)? {
            Value::Gui(id) => Ok(self.guis.map.contains_key(&id).then_some(id)),
            Value::None => Ok(None),
            other => Err(format!("expected a gui, got {} ({other})", other.type_name())),
        }
    }

    fn gui_texts(&mut self, es: &[Expr], ex: &mut Exec, host: &mut dyn Host) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        for e in es {
            match e {
                Expr::Var(v) if v.is_list() => {
                    out.extend(self.list_items(v, ex, host)?.into_iter().map(|(_, v)| v));
                }
                e => match self.eval(e, ex, host)? {
                    Value::List(items) => out.extend(items),
                    v => out.push(v),
                },
            }
        }
        Ok(out)
    }

    fn gui_rows(&mut self, e: &Expr, per: f64, ex: &mut Exec, host: &mut dyn Host) -> Result<u8, String> {
        rows_of(self.num(e, ex, host)?, per)
    }

    #[inline(never)]
    pub(crate) fn gui_effect(
        &mut self,
        fx: &GuiFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match fx {
            GuiFx::Create {
                id,
                source,
                removable,
                layout,
                locked,
            } => {
                // The section restores the gui that was current before.
                ex.gui_stack.push(ex.gui);
                ex.gui = None;
                let name_id = match id {
                    Some(e) => Some(self.text(e, ex, host)?).filter(|s| !s.is_empty()),
                    None => None,
                };
                let inv = match source {
                    Source::Virtual { rows, size, title } => {
                        let rows = match (rows, size) {
                            (Some(r), _) => self.gui_rows(r, 1.0, ex, host)?,
                            (None, Some(s)) => self.gui_rows(s, 9.0, ex, host)?,
                            (None, None) => 3,
                        };
                        let title = match title {
                            Some(t) => self.text(t, ex, host)?,
                            None => "Chest".to_string(),
                        };
                        InvVal::new(crate::gaps::next_id(host.wall_clock_millis()), rows, title)
                    }
                    Source::Inventory(e) => match self.eval(e, ex, host)? {
                        Value::Inventory(mut i) => {
                            i.id = crate::gaps::next_id(host.wall_clock_millis());
                            i.viewer = None;
                            *i
                        }
                        other => {
                            return Err(format!("expected an inventory, got {}", other.type_name()));
                        }
                    },
                };
                let mut text = String::new();
                for v in self.gui_texts(layout, ex, host)? {
                    text.push_str(&v.to_string());
                }
                let mut unlocked = *removable;
                if let Some(e) = locked {
                    unlocked = !matches!(self.eval(e, ex, host)?, Value::Bool(true));
                }
                let size = inv.size();
                let mut layout = default_layout(size);
                if !text.is_empty() {
                    layout = text.chars().take(size).collect();
                    layout.resize(size, ' ');
                }
                if let Some(old) = name_id.as_deref().and_then(|n| self.guis.with_id(n))
                    && let Some(g) = self.guis.get(old)
                {
                    g.name_id = None;
                }
                let gid = inv.id;
                self.guis.insert(Gui {
                    used: 0,
                    inv,
                    name_id,
                    layout,
                    slots: HashMap::new(),
                    unlocked,
                    on_open: None,
                    on_close: None,
                })?;
                self.guis.last = Some(gid);
                ex.gui = Some(gid);
                ex.made_gui = Some(gid);
            }
            GuiFx::Edit(g) => {
                let id = self.gui_of(g, ex, host)?;
                ex.gui_stack.push(ex.gui);
                ex.gui = id;
                if id.is_some() {
                    self.guis.last = id;
                    ex.made_gui = id;
                }
            }
            GuiFx::End => ex.gui = ex.gui_stack.pop().flatten(),
            GuiFx::Format {
                slot,
                who,
                item,
                removable,
                close,
                click: only,
            } => {
                let slots = match self.eval(slot, ex, host)? {
                    Value::List(l) => l,
                    v => vec![v],
                };
                let item = self.eval(item, ex, host)?;
                let item = self.as_item(item, ex, host);
                let item = crate::gaps::slot_item(item)?;
                let click = ex.click_body();
                let players = match self.eval(who, ex, host)? {
                    Value::List(l) => l,
                    v => vec![v],
                };
                for who in players {
                    let Some(p) = crate::engine::online(&who, &mut ex.seen, host) else {
                        continue;
                    };
                    let Some((_, title, rows)) = host.coming_menu(&p) else {
                        return Err(format!("{} has no chest open to format", p.name));
                    };
                    let f = self.guis.formats.entry(p.uuid.clone()).or_default();
                    if f.shape != (title.clone(), rows) {
                        f.shape = (title, rows);
                        f.slots.clear();
                    }
                    for n in &slots {
                        let Value::Num(n) = n else {
                            return Err("a slot is a number".into());
                        };
                        if !(0.0..f64::from(rows) * 9.0).contains(n) {
                            return Err(format!("that chest has no slot {n}"));
                        }
                        let n = *n as u32;
                        let new = FormatSlot {
                            only: only.clone(),
                            removable: *removable,
                            close: *close,
                            click: click.clone(),
                        };
                        let all = f.slots.entry(n).or_default();
                        // One button for each kind of click; a plain one replaces all.
                        all.retain(|s| only.is_some() && s.only.is_some() && s.only != *only);
                        all.push(new);
                        host.menu_set(&p, n, &item);
                    }
                }
            }
            GuiFx::Make {
                slots,
                item,
                removable,
                body,
            } => {
                let item = self.eval(item, ex, host)?;
                let item = crate::gaps::slot_item(item)?;
                let names = match slots {
                    Some(s) => Some(self.gui_texts(s, ex, host)?),
                    None => None,
                };
                let click = body.then(|| ex.click_body());
                let Some(id) = ex.gui else {
                    return Ok(());
                };
                let Some(g) = self.guis.get(id) else {
                    return Ok(());
                };
                let sealed = g.sealed();
                let letters: Vec<char> = match &names {
                    Some(n) => n.iter().filter_map(|v| g.letter(v)).collect(),
                    None => g
                        .layout
                        .iter()
                        .copied()
                        .find(|c| *c != ' ' && !g.slots.contains_key(c))
                        .into_iter()
                        .collect(),
                };
                let mut changed = Vec::new();
                for c in letters {
                    g.slots.insert(
                        c,
                        Slot {
                            click: click.clone(),
                            removable: *removable,
                        },
                    );
                    changed.extend(g.fill(c, &item));
                }
                let reseal = sealed != g.sealed();
                for (slot, item) in changed {
                    host.menu_update(id, slot, &item);
                }
                if reseal {
                    self.gui_refresh(id, host);
                }
            }
            GuiFx::Unmake(what) => {
                let names = match what {
                    Unmake::Slots(s) => self.gui_texts(s, ex, host)?,
                    _ => Vec::new(),
                };
                let Some(id) = ex.gui else {
                    return Ok(());
                };
                let Some(g) = self.guis.get(id) else {
                    return Ok(());
                };
                let letters: Vec<char> = match what {
                    Unmake::Next => g
                        .layout
                        .iter()
                        .rev()
                        .copied()
                        .find(|c| g.slots.contains_key(c))
                        .into_iter()
                        .collect(),
                    Unmake::Slots(_) => names.iter().filter_map(|v| g.letter(v)).collect(),
                    Unmake::All => g.slots.keys().copied().collect(),
                };
                let mut changed = Vec::new();
                for c in letters {
                    g.slots.remove(&c);
                    changed.extend(g.fill(c, &Value::None));
                }
                if matches!(what, Unmake::All) {
                    for (i, s) in g.inv.slots.iter_mut().enumerate() {
                        if *s != Value::None {
                            *s = Value::None;
                            changed.push((i as u32, Value::None));
                        }
                    }
                }
                for (slot, item) in changed {
                    host.menu_update(id, slot, &item);
                }
            }
            GuiFx::OnOpen { close } => {
                let body = ex.click_body();
                if let Some(g) = ex.gui.and_then(|id| self.guis.get(id)) {
                    if *close {
                        g.on_close = Some(body);
                    } else {
                        g.on_open = Some(body);
                    }
                }
            }
            GuiFx::Open { gui, to } => {
                let id = self.gui_of(gui, ex, host)?;
                let to = self.gui_texts(std::slice::from_ref(to), ex, host)?;
                let Some(id) = id else {
                    return Ok(());
                };
                for v in to {
                    if let Some(p) = online(&v, &mut ex.seen, host) {
                        self.gui_show(id, &p, host);
                    }
                }
            }
            GuiFx::Close(who) => {
                let who = match who {
                    Some(e) => self.player(e, ex, host)?,
                    None => self.player(&Expr::Player, ex, host)?,
                };
                if let Some(p) = who
                    && self.guis.viewing.contains_key(&p.uuid)
                {
                    host.close_inventory(&p);
                }
            }
            GuiFx::Lock { gui, locked } => {
                if let Some(id) = self.gui_of(gui, ex, host)?
                    && let Some(g) = self.guis.get(id)
                    && g.unlocked == *locked
                {
                    g.unlocked = !*locked;
                    self.gui_refresh(id, host);
                }
            }
            GuiFx::Set { prop, gui, value } => {
                let value = self.eval(value, ex, host)?;
                let Some(id) = self.gui_of(gui, ex, host)? else {
                    return Ok(());
                };
                let rows = match prop {
                    GuiProp::Rows => match value {
                        Value::Num(n) => Some(rows_of(n, 9.0)?),
                        _ => return Err("the rows of a gui are a number".into()),
                    },
                    _ => None,
                };
                if *prop == GuiProp::Id {
                    let name = value.to_string();
                    if let Some(old) = self.guis.with_id(&name)
                        && let Some(g) = self.guis.get(old)
                    {
                        g.name_id = None;
                    }
                }
                let Some(g) = self.guis.get(id) else {
                    return Ok(());
                };
                match prop {
                    GuiProp::Title => g.inv.title = value.to_string(),
                    GuiProp::Rows => {
                        g.inv.rows = rows.unwrap_or(g.inv.rows);
                        let size = g.inv.size();
                        g.inv.slots.resize(size, Value::None);
                        g.layout.resize(size, ' ');
                    }
                    GuiProp::Layout => g.set_layout(&value.to_string()),
                    GuiProp::Lock => g.unlocked = !matches!(value, Value::Bool(true)),
                    GuiProp::Id => {
                        g.name_id = (value != Value::None).then(|| value.to_string());
                    }
                }
                if *prop != GuiProp::Id {
                    self.gui_refresh(id, host);
                }
            }
            GuiFx::KeepOpen(on) => self.guis.keep_open = *on,
        }
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn gui_expr(
        &mut self,
        e: &GuiExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let gui = |id: Option<u64>| id.map_or(Value::None, Value::Gui);
        Ok(match e {
            GuiExpr::Current => gui(ex.gui),
            // The gui this run made or edited, else the newest of all.
            GuiExpr::Last => gui(ex
                .made_gui
                .or(self.guis.last)
                .filter(|id| self.guis.map.contains_key(id))),
            GuiExpr::WithId(name) => {
                let name = self.text(name, ex, host)?;
                gui(self.guis.with_id(&name))
            }
            GuiExpr::All => {
                let mut ids: Vec<u64> = self
                    .guis
                    .map
                    .iter()
                    .filter(|(_, g)| g.name_id.is_some())
                    .map(|(id, _)| *id)
                    .collect();
                ids.sort_unstable();
                Value::List(ids.into_iter().map(Value::Gui).collect())
            }
            GuiExpr::Of(p) => {
                let p = self.player(p, ex, host)?;
                gui(p.and_then(|p| self.guis.viewing.get(&p.uuid).copied()))
            }
            GuiExpr::IdOf(g) => self
                .gui_of(g, ex, host)?
                .and_then(|id| self.guis.map.get(&id)?.name_id.clone())
                .map_or(Value::None, Value::Text),
            GuiExpr::LayoutOf(g) => self
                .gui_of(g, ex, host)?
                .and_then(|id| self.guis.map.get(&id))
                .map_or(Value::None, |g| Value::Text(g.layout.iter().collect())),
            GuiExpr::LockOf(g) => self
                .gui_of(g, ex, host)?
                .and_then(|id| self.guis.map.get(&id))
                .map_or(Value::None, |g| Value::Bool(!g.unlocked)),
            GuiExpr::Event(which) => {
                let click = ex.ctx.inv.as_deref();
                let item = |v: Option<&(String, u32)>| {
                    v.map_or(Value::None, |(id, count)| Value::Item {
                        id: id.clone(),
                        count: *count,
                        meta: None,
                    })
                };
                match which {
                    Which::Player => ex.ctx.player.clone().map_or(Value::None, Value::Player),
                    Which::ClickType => click.map_or(Value::None, |c| Value::Text(c.click.clone())),
                    Which::Slot => click.map_or(Value::None, |c| Value::Num(f64::from(c.slot))),
                    Which::SlotId => click
                        .and_then(|c| {
                            let g = self.guis.map.get(&ex.gui?)?;
                            g.layout.get(usize::try_from(c.slot).ok()?)
                        })
                        .map_or(Value::None, |c| Value::Text(c.to_string())),
                    // A GUI slot knows the item with its name and lore.
                    Which::Item => click
                        .and_then(|c| {
                            let g = self.guis.map.get(&ex.gui?)?;
                            g.inv.slots.get(usize::try_from(c.slot).ok()?)
                        })
                        .cloned()
                        .unwrap_or_else(|| item(click.and_then(|c| c.item.as_ref()))),
                    Which::Cursor => item(click.and_then(|c| c.cursor.as_ref())),
                    Which::Hotbar => click
                        .and_then(|c| c.hotbar)
                        .map_or(Value::None, |n| Value::Num(f64::from(n))),
                    Which::Viewers => {
                        let id = ex.gui;
                        let mut uuids: Vec<String> = self
                            .guis
                            .viewing
                            .iter()
                            .filter(|(_, v)| Some(**v) == id)
                            .map(|(u, _)| u.clone())
                            .collect();
                        uuids.sort();
                        Value::List(
                            uuids
                                .into_iter()
                                .filter_map(|uuid| {
                                    let name = host.resolve_player(&uuid)?;
                                    Some(Value::Player(PlayerRef { uuid, name }))
                                })
                                .collect(),
                        )
                    }
                }
            }
        })
    }

    pub(crate) fn gui_cond(
        &mut self,
        c: &GuiCond,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<bool, String> {
        Ok(match c {
            GuiCond::Has { player, negate } => {
                let p = self.player(player, ex, host)?;
                p.is_some_and(|p| self.guis.viewing.contains_key(&p.uuid)) != *negate
            }
            GuiCond::Locked { gui, negate } => {
                let locked = self
                    .gui_of(gui, ex, host)?
                    .and_then(|id| self.guis.map.get(&id))
                    .is_some_and(|g| !g.unlocked);
                locked != *negate
            }
        })
    }
}

/// The events a GUI window needs even when no script listens.
pub fn wants(kind: EventKind) -> bool {
    matches!(kind, EventKind::InventoryClick | EventKind::InventoryClose)
}
