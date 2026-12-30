//! Forms of values Skript has: chunks of several places and of a world,
//! `whether` with every condition, colour channels after `'s`, and
//! `set {a::*} to keyed {b::*}`.

use crate::engine::{Engine, Exec};
use crate::events_world_vehicles::ExtEvent;
use crate::expr::{Env, Expr, P, Ty, VarRef, parse_expr, parse_varref};
use crate::expr_item_world_facts::{Channel, WorldFact};
use crate::host::Host;
use crate::lexer::Tok;
use crate::list_ops::{INDEX_KEY, INPUT_KEY};
use crate::skbee_raytrace_world::{chunk_floor, chunk_value};
use crate::vals::{VExpr, VFx};
use crate::value::Value;

/// Chunks one expression gives.
const MAX_CHUNKS: usize = 65_536;

#[derive(Debug, Clone, PartialEq)]
pub enum FormExpr {
    /// The chunk of each place; `true`: a list.
    Chunks(Expr, bool),
    /// `loaded chunks of <worlds>`
    Loaded(Expr),
    /// `all blocks`, `blocks of type x`, `items of type x` (true: items too)
    Kinds(Option<Expr>, bool),
}

impl FormExpr {
    pub fn ty(&self) -> Ty {
        match self {
            FormExpr::Chunks(_, false) => Ty::Object,
            _ => Ty::List,
        }
    }
}

/// `set {a::*} to keyed {b::*} [transformed using [..]]`
#[derive(Debug, Clone, PartialEq)]
pub struct KeyedSet {
    to: VarRef,
    from: VarRef,
    with: Option<Expr>,
}

fn node(f: FormExpr) -> Expr {
    Expr::Vals(Box::new(VExpr::Form(Box::new(f))))
}

fn channel(w: &str) -> Option<Channel> {
    Some(match w {
        "red" => Channel::Red,
        "green" => Channel::Green,
        "blue" => Channel::Blue,
        "alpha" => Channel::Alpha,
        _ => return None,
    })
}

/// Skript's names for values of an event, and the slot they are.
const EVENT_WORDS: &[(ExtEvent, &[&str], &str)] = &[
    (ExtEvent::Smelt, &["smelted", "item"], "result"),
    (ExtEvent::Smelt, &["result", "item"], "result"),
    (ExtEvent::Smelt, &["result"], "result"),
    (ExtEvent::StartSmelt, &["smelting", "item"], "source"),
    (ExtEvent::EggThrow, &["hatching", "number"], "hatches"),
    (ExtEvent::EggThrow, &["hatching", "entity", "type"], "hatch-type"),
    (ExtEvent::EggThrow, &["hatching", "entity"], "hatch-type"),
    (ExtEvent::ServerListPing, &["hostname"], "hostname"),
    (ExtEvent::ServerListPing, &["host", "name"], "hostname"),
    (ExtEvent::ServerListPing, &["domain", "name"], "hostname"),
];

fn egg_fields(env: &Env) -> bool {
    env.ev_fields == crate::events_blocks_players::ExtEvent::EggThrow.fields()
}

/// The event value that starts at `toks[at]`, and the index after it.
fn event_word(toks: &[Tok], at: usize, env: &Env) -> Option<(&'static str, usize)> {
    let ev = match env.world_event {
        Some(ev) => ev,
        // `on egg throw` keeps the same values in the same order.
        None if egg_fields(env) => ExtEvent::EggThrow,
        None => return None,
    };
    let at = at + usize::from(toks.get(at).is_some_and(|t| t.is_lit("the")));
    EVENT_WORDS
        .iter()
        .find(|(e, words, _)| {
            *e == ev
                && words
                    .iter()
                    .enumerate()
                    .all(|(i, w)| toks.get(at + i).is_some_and(|t| t.is_lit(w)))
        })
        .map(|(_, words, slot)| (*slot, at + words.len()))
}

/// `set hatching number to 3` as `set event-hatches to 3`.
fn event_effect(toks: &[Tok], env: &Env) -> Option<Result<crate::compile::Effect, String>> {
    if !toks.first()?.is_lit("set") {
        return None;
    }
    let (slot, end) = event_word(toks, 1, env)?;
    let mut line = vec![Tok::Word("set".into()), Tok::Word(format!("event-{slot}"))];
    let value = toks.get(end + 1..)?;
    line.extend(toks.get(end).cloned());
    match value {
        // An entity type is a word: `zombie`.
        [Tok::Word(kind)] if slot == "hatch-type" => {
            let kind = kind.to_ascii_lowercase();
            if crate::entities::kind_of(&kind).is_none() {
                return Some(Err(format!("'{kind}' is not an entity type")));
            }
            line.push(Tok::Str(kind));
        }
        v => line.extend_from_slice(v),
    }
    let world = Env {
        world_event: env.world_event.or(Some(ExtEvent::EggThrow)),
        ..env.clone()
    };
    crate::events_world_vehicles::parse_effect(&line, &world)
}

/// Can `chunk of x` be read from this?
fn placed(of: &Expr, env: &Env) -> bool {
    matches!(of.ty(env), Ty::Location | Ty::Player | Ty::Object | Ty::List)
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<crate::compile::Effect>, String> {
    if let Some(e) = event_effect(toks, env) {
        return e.map(Some);
    }
    let [
        Tok::Word(set),
        Tok::Var(to),
        Tok::Word(w),
        Tok::Word(keyed),
        Tok::Var(from),
        rest @ ..,
    ] = toks
    else {
        return Ok(None);
    };
    if !(set.eq_ignore_ascii_case("set")
        && w.eq_ignore_ascii_case("to")
        && keyed.eq_ignore_ascii_case("keyed"))
    {
        return Ok(None);
    }
    let (to, from) = (parse_varref(to, env)?, parse_varref(from, env)?);
    if !to.is_list() || !from.is_list() {
        return Err("'keyed' copies a list to a list: set {a::*} to keyed {b::*}".into());
    }
    let with = match rest {
        [] => None,
        [how, using, open, inner @ .., close]
            if (how.is_lit("transformed") || how.is_lit("mapped"))
                && (using.is_lit("using") || using.is_lit("with"))
                && (open.is_lit("[") && close.is_lit("]") || open.is_lit("(") && close.is_lit(")")) =>
        {
            Some(parse_expr(&crate::list_ops::input_toks(inner), env)?)
        }
        _ => return Err("after 'keyed {b::*}' only 'transformed using [..]' can follow".into()),
    };
    Ok(Some(crate::compile::Effect::Vals(Box::new(VFx::Keyed(
        Box::new(KeyedSet { to, from, with }),
    )))))
}

/// Any condition a line can check, for use inside an expression.
pub(crate) fn any_cond(toks: &[Tok], env: &Env) -> Option<crate::compile::Cond> {
    if toks.is_empty() {
        return None;
    }
    crate::compile::Cx::new("", env.clone()).parse_cond(toks)
}

/// Does the line start with a list of this module?
pub fn is_list_expr(toks: &[Tok]) -> bool {
    let w = |i: usize, s: &str| toks.get(i).is_some_and(|t| t.is_lit(s));
    let mut i = 0;
    for skip in ["all", "of", "the"] {
        i += usize::from(w(i, skip));
    }
    w(i, "loaded") && w(i + 1, "chunks")
        || w(i, "chunks") && (w(i + 1, "of") || w(i + 1, "at"))
        || toks
            .iter()
            .take(6)
            .position(|t| t.is_lit("'s"))
            .is_some_and(|s| w(s + 1, "chunks") || w(s + 1, "loaded") && w(s + 2, "chunks"))
}

impl P<'_> {
    fn form_word(&self, at: usize, w: &str) -> bool {
        self.toks.get(at).is_some_and(|t| t.is_lit(w))
    }

    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn form_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        if lw == "whether" {
            return self.whether();
        }
        if self.env.world_event.is_some() || egg_fields(self.env) {
            if self.pos + 2 > self.toks.len() {
                self.hit_end.set(true);
            }
            if let Some((slot, end)) = event_word(self.toks, self.pos - 1, self.env)
                && let Some(i) = self
                    .env
                    .world_event
                    .unwrap_or(ExtEvent::EggThrow)
                    .slot_index(slot)
            {
                self.pos = end;
                return Ok(Some(match self.env.world_event {
                    Some(_) => Expr::WorldEventVal(i as u8),
                    None => Expr::ExtVal(i as u8),
                }));
            }
        }
        if let Some(e) = self.kinds(lw)? {
            return Ok(Some(e));
        }
        if !matches!(lw, "all" | "the" | "loaded" | "chunks") {
            return Ok(None);
        }
        let mut at = self.pos - 1;
        for skip in ["all", "of", "the"] {
            at += usize::from(self.form_word(at, skip));
        }
        if self.form_word(at, "loaded")
            && self.form_word(at + 1, "chunks")
            && (self.form_word(at + 2, "of") || self.form_word(at + 2, "in"))
        {
            self.pos = at + 3;
            let of = self.primary()?;
            return Ok(Some(node(FormExpr::Loaded(of))));
        }
        if self.form_word(at, "chunks") && (self.form_word(at + 1, "of") || self.form_word(at + 1, "at")) {
            let start = self.pos;
            self.pos = at + 2;
            let of = self.primary()?;
            if placed(&of, self.env) {
                return Ok(Some(node(FormExpr::Chunks(of, true))));
            }
            self.pos = start;
        }
        Ok(None)
    }

    /// `[all [of] the] blocks`, `every block`, `items of type x`.
    fn kinds(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        if !matches!(
            lw,
            "all" | "the" | "every" | "block" | "blocks" | "item" | "items" | "blocktypes"
        ) {
            return Ok(None);
        }
        let mut at = self.pos - 1;
        let every = lw == "every";
        if every {
            at += 1;
        } else {
            for skip in ["all", "of", "the"] {
                at += usize::from(self.form_word(at, skip));
            }
        }
        let lead = at + 1 - self.pos > 0;
        let items = self.form_word(at, "items") || self.form_word(at, "item");
        let blocks = self.form_word(at, "blocks") || self.form_word(at, "block");
        if (items || blocks)
            && self.form_word(at + 1, "of")
            && (self.form_word(at + 2, "type") || self.form_word(at + 2, "types"))
        {
            self.pos = at + 3;
            let of = self.primary()?;
            return Ok(Some(node(FormExpr::Kinds(Some(of), items))));
        }
        let mut end = if every && self.form_word(at, "block") || self.form_word(at, "blocks") {
            at + 1
        } else if self.form_word(at, "blocktypes") {
            at + 1
        } else {
            return Ok(None);
        };
        if self.form_word(at, "block") && self.form_word(at + 1, "type") {
            end += 1;
        }
        // `all blocks in radius 5 of x` and the like are places, not kinds.
        if end >= self.toks.len() {
            self.hit_end.set(true);
        } else if matches!(self.toks.get(end), Some(Tok::Word(w)) if !matches!(w.to_ascii_lowercase().as_str(), "where" | "at" | "to" | "and"))
        {
            return Ok(None);
        }
        if !lead && end < self.toks.len() {
            return Ok(None);
        }
        self.pos = end;
        Ok(Some(node(FormExpr::Kinds(None, false))))
    }

    /// The longest condition after `whether`.
    fn whether(&mut self) -> Result<Option<Expr>, String> {
        let start = self.pos;
        let mut depth = 0i32;
        let mut end = self.toks.len();
        for (i, t) in self.toks.iter().enumerate().skip(start) {
            if t.is_lit("(") || t.is_lit("[") {
                depth += 1;
            } else if t.is_lit(")") || t.is_lit("]") {
                depth -= 1;
                if depth < 0 {
                    end = i;
                    break;
                }
            }
        }
        // The line may go on: `whether a is b or c is d`.
        if end == self.toks.len() {
            self.hit_end.set(true);
        }
        // A bounded number of tries: each parses a condition.
        for end in (start + 1..=end).rev().take(12) {
            let inner = self.toks.get(start..end).unwrap_or_default();
            if let Some(cond) = any_cond(inner, self.env) {
                self.pos = end;
                return Ok(Some(self.whether_expr(cond)));
            }
        }
        Ok(None)
    }

    /// `x's chunk[s]`, `x's red value` with the position on `'s`.
    pub(crate) fn form_poss(&mut self, e: &Expr) -> Option<Expr> {
        let at = self.pos + 1;
        if self.form_word(at, "loaded") && self.form_word(at + 1, "chunks") {
            self.pos = at + 2;
            return Some(node(FormExpr::Loaded(e.clone())));
        }
        let many = self.form_word(at, "chunks");
        if (many || self.form_word(at, "chunk")) && placed(e, self.env) {
            self.pos = at + 1;
            return Some(node(FormExpr::Chunks(e.clone(), many)));
        }
        if let Some(Tok::Word(w)) = self.toks.get(at)
            && let Some(ch) = channel(&w.to_ascii_lowercase())
            && (self.form_word(at + 1, "value") || self.form_word(at + 1, "component"))
        {
            self.pos = at + 2;
            return Some(Expr::ItemWorldFacts(Box::new(WorldFact::Channel(ch, e.clone()))));
        }
        None
    }
}

impl Engine {
    pub(crate) fn form_eval(
        &mut self,
        f: &FormExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match f {
            FormExpr::Chunks(of, many) => {
                let mut out = Vec::new();
                for v in self.things_values(Some(of), ex, host)?.iter().take(MAX_CHUNKS) {
                    let chunk = match v {
                        Value::Chunk { .. } => Some(v.clone()),
                        v => self
                            .as_location(v, ex, host)
                            .map(|(x, _, z, w)| chunk_value(w, chunk_floor(x), chunk_floor(z))),
                    };
                    out.extend(chunk);
                }
                if *many {
                    Value::List(out)
                } else {
                    out.into_iter().next().unwrap_or(Value::None)
                }
            }
            FormExpr::Kinds(of, items) => {
                let blocks = crate::data::custom_item_ids::BLOCK_IDS;
                let is_block = |id: &str| blocks.binary_search_by_key(&id, |(b, _)| b).is_ok();
                let one = |id: &str| Value::Item {
                    id: id.into(),
                    count: 1,
                    meta: None,
                };
                let Some(of) = of else {
                    return Ok(Value::List(
                        blocks
                            .iter()
                            .filter(|(b, _)| crate::items::is_known(b))
                            .map(|(b, _)| one(b))
                            .collect(),
                    ));
                };
                let mut out = Vec::new();
                for v in self.things_values(Some(of), ex, host)? {
                    let v = self.as_item(v, ex, host);
                    let Value::Item { id, .. } = &v else { continue };
                    if id.starts_with('#') {
                        // A kind like `sword` stands for every item of it.
                        out.extend(
                            crate::items::NAMES
                                .iter()
                                .filter(|n| crate::items::same_kind(n, id) && (*items || is_block(n)))
                                .map(|n| one(n)),
                        );
                    } else if *items || is_block(id) {
                        out.push(v);
                    }
                }
                Value::List(out)
            }
            FormExpr::Loaded(of) => {
                let mut out = Vec::new();
                for v in self.things_values(Some(of), ex, host)? {
                    let world = match v {
                        Value::World(w) | Value::Text(w) => w,
                        _ => continue,
                    };
                    let op = crate::finish::FinOp::Loaded(&world);
                    if let Some(Value::List(l)) = host.server_op(crate::server_things::SrvOp::Fin(op)) {
                        out.extend(l);
                    }
                }
                out.truncate(MAX_CHUNKS);
                Value::List(out)
            }
        })
    }

    pub(crate) fn keyed_set(
        &mut self,
        k: &KeyedSet,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let mut items = self.list_items(&k.from, ex, host)?;
        if let Some(with) = &k.with {
            let saved = self.input_save(ex);
            let mut failed = None;
            let mut out = Vec::with_capacity(items.len());
            for (key, v) in items {
                self.input_set(Some(&key), v, ex);
                match self.eval(with, ex, host) {
                    Ok(Value::None) => {}
                    // One place can't hold several values: numbered as usual.
                    Ok(Value::List(_)) => {
                        failed = Some("'keyed' needs one value for each input".into());
                        break;
                    }
                    Ok(v) => out.push((key, v)),
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
            }
            self.input_restore(saved, ex);
            if let Some(e) = failed {
                return Err(e);
            }
            items = out;
        }
        self.write_keyed(&k.to, items, ex, host)
    }

    /// What `input` and `input index` were, for [`Engine::input_restore`].
    pub(crate) fn input_save(&self, ex: &Exec) -> [Option<Value>; 2] {
        [INPUT_KEY, INDEX_KEY].map(|k| ex.locals.get(k).cloned())
    }

    pub(crate) fn input_set(&self, index: Option<&str>, v: Value, ex: &mut Exec) {
        ex.locals.set(INPUT_KEY, v);
        ex.locals
            .set(INDEX_KEY, index.map_or(Value::None, |i| Value::Text(i.into())));
    }

    pub(crate) fn input_restore(&self, saved: [Option<Value>; 2], ex: &mut Exec) {
        for (k, v) in [INPUT_KEY, INDEX_KEY].into_iter().zip(saved) {
            ex.locals.set(k, v.unwrap_or(Value::None));
        }
    }
}
