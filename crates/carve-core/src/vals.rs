//! One hook into the parser, compiler and engine for the value syntax of
//! `damage_source`, so the shared files only know `Vals`.

use crate::compile::{Cond, Effect};
use crate::config_nodes::NodeExpr;
use crate::damage_source::{self as ds, Src, SrcCond, SrcFx};
use crate::engine::{Engine, Exec};
use crate::equip_values::{self as eq, EqExpr, EqFx};
use crate::expr::{Env, Expr, P, Ty};
use crate::finish::{self, FinExpr, FinFx};
use crate::host::Host;
use crate::item_comps::{self as ic, CompExpr, CompFx};
use crate::lexer::Tok;
use crate::list_values::ListExpr;
use crate::server_things::{self as st, SrvExpr, SrvFx};
use crate::value::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum VExpr {
    Source(Src),
    Equip(EqExpr),
    Node(Box<NodeExpr>),
    List(Box<ListExpr>),
    Comp(Box<CompExpr>),
    Server(Box<SrvExpr>),
    Fin(Box<FinExpr>),
    Form(Box<crate::value_forms::FormExpr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum VCond {
    Source(SrcCond),
}

#[derive(Debug, Clone, PartialEq)]
pub enum VFx {
    Source(SrcFx),
    Equip(EqFx),
    Comp(Box<CompFx>),
    Server(Box<SrvFx>),
    Fin(Box<FinFx>),
    Keyed(Box<crate::value_forms::KeyedSet>),
    Act(Box<crate::acts::ActFx>),
}

impl VExpr {
    pub fn ty(&self) -> Ty {
        match self {
            VExpr::Equip(EqExpr::Part(eq::Part::Entities, _)) => Ty::List,
            VExpr::Source(_) | VExpr::Equip(_) => Ty::Object,
            VExpr::Node(n) => n.ty(),
            VExpr::List(l) => l.ty(),
            VExpr::Form(f) => f.ty(),
            VExpr::Comp(c) => c.ty(),
            VExpr::Server(s) => s.ty(),
            VExpr::Fin(f) => f.ty(),
        }
    }
}

fn expr(v: VExpr) -> Expr {
    Expr::Vals(Box::new(v))
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    if let Some(e) = ds::parse_effect(toks, env)? {
        return Ok(Some(e));
    }
    if let Some(e) = eq::parse_effect(toks, env)? {
        return Ok(Some(e));
    }
    if let Some(e) = ic::parse_effect(toks, env)? {
        return Ok(Some(e));
    }
    if let Some(e) = st::parse_effect(toks, env)? {
        return Ok(Some(e));
    }
    if let Some(e) = crate::value_forms::parse_effect(toks, env)? {
        return Ok(Some(e));
    }
    if let Some(e) = finish::parse_effect(toks, env)? {
        return Ok(Some(e));
    }
    crate::acts::parse_effect(toks, env)
}

pub fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    ds::parse_cond(toks, env)
}

impl P<'_> {
    fn word_at(&self, at: usize, w: &str) -> bool {
        self.toks.get(at).is_some_and(|t| t.is_lit(w))
    }

    fn words_at(&self, at: usize, words: &[&str]) -> bool {
        words.iter().enumerate().all(|(i, w)| self.word_at(at + i, w))
    }

    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn vals_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        if matches!(lw, "a" | "an" | "custom" | "damage" | "event-damage") && self.pos + 3 > self.toks.len() {
            self.hit_end.set(true);
        }
        match lw {
            "event-damage" if self.word_at(self.pos, "source") => {
                self.pos += 1;
                return Ok(Some(expr(VExpr::Source(ds::event_source()))));
            }
            "damage" if self.word_at(self.pos, "source") && self.env.has_attacker => {
                self.pos += 1;
                return Ok(Some(expr(VExpr::Source(ds::event_source()))));
            }
            "a" | "an" | "custom" => {
                let at = start + usize::from(lw != "custom");
                if self.words_at(at, &["custom", "damage", "source"]) {
                    self.pos = at + 3;
                    return self.custom_source().map(Some);
                }
            }
            _ => {}
        }
        if let Some(e) = self.form_head(lw)? {
            return Ok(Some(e));
        }
        if let Some(e) = self.fin_head(lw)? {
            return Ok(Some(e));
        }
        if let Some(e) = self.things_head(lw)? {
            return Ok(Some(e));
        }
        if let Some(e) = self.node_head(lw)? {
            return Ok(Some(e));
        }
        if let Some(e) = self.within_head(lw)? {
            return Ok(Some(e));
        }
        if let Some(e) = self.comp_head(lw)? {
            return Ok(Some(e));
        }
        if let Some(e) = self.equip_head(lw)? {
            return Ok(Some(e));
        }
        for (a, b, part) in ds::PARTS {
            if lw == *a && self.words_at(self.pos, &[b, "of"]) {
                self.pos += 2;
                let of = self.primary()?;
                return Ok(Some(expr(VExpr::Source(Src::Part(*part, of)))));
            }
        }
        Ok(None)
    }

    /// `[(with|using) [the|a] [damage type [of]] x]` after `custom damage source`.
    fn custom_source(&mut self) -> Result<Expr, String> {
        if !(self.word_at(self.pos, "with") || self.word_at(self.pos, "using")) {
            if self.pos >= self.toks.len() {
                self.hit_end.set(true);
            }
            return Ok(expr(VExpr::Source(Src::New(None))));
        }
        self.pos += 1;
        if self.word_at(self.pos, "the") || self.word_at(self.pos, "a") {
            self.pos += 1;
        }
        if self.words_at(self.pos, &["damage", "type"]) {
            self.pos += 2;
            if self.word_at(self.pos, "of") {
                self.pos += 1;
            }
        }
        let kind = self.primary()?;
        Ok(expr(VExpr::Source(Src::New(Some(kind)))))
    }

    /// `x's causing entity`.
    pub(crate) fn vals_post(&mut self, mut e: Expr) -> Result<Expr, String> {
        self.transform_post(&mut e)?;
        if self.sign_ordinal(&mut e) {
            return Ok(e);
        }
        while self.comp_post(&mut e) || self.things_post(&mut e)? {}
        while self.word_at(self.pos, "'s") {
            if self.comp_post(&mut e) || self.things_post(&mut e)? || self.node_post(&mut e)? {
                continue;
            }
            if let Some((part, n)) = eq::part_at(self.toks, self.pos + 1) {
                self.pos += 1 + n;
                e = expr(VExpr::Equip(EqExpr::Part(part, e)));
                continue;
            }
            if self.words_at(self.pos + 1, &["equippable"]) {
                self.pos += 2;
                self.pos +=
                    usize::from(self.word_at(self.pos, "component") || self.word_at(self.pos, "components"));
                e = expr(VExpr::Equip(EqExpr::Of(e)));
                continue;
            }
            let Some((_, _, part)) = ds::PARTS
                .iter()
                .find(|(a, b, _)| self.words_at(self.pos + 1, &[a, b]))
            else {
                break;
            };
            self.pos += 3;
            e = expr(VExpr::Source(Src::Part(*part, e)));
        }
        Ok(e)
    }

    fn equip_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        if matches!(
            lw,
            "a" | "an" | "blank" | "empty" | "equippable" | "equipped" | "item" | "component"
        ) && self.pos + 3 > self.toks.len()
        {
            self.hit_end.set(true);
        }
        // `a blank equippable component`
        let at = start + usize::from(matches!(lw, "a" | "an"));
        if (self.word_at(at, "blank") || self.word_at(at, "empty"))
            && self.words_at(at + 1, &["equippable", "component"])
        {
            self.pos = at + 3;
            return Ok(Some(expr(VExpr::Equip(EqExpr::Blank))));
        }
        // `equippable component of x`, `[item] component copy of x`
        let copy = start + usize::from(lw == "item");
        let of = if lw == "equippable"
            && (self.word_at(self.pos, "component") || self.word_at(self.pos, "components"))
            && self.word_at(self.pos + 1, "of")
        {
            Some(self.pos + 2)
        } else if self.word_at(copy, "component")
            && (self.word_at(copy + 1, "copy") || self.word_at(copy + 1, "copies"))
            && self.word_at(copy + 2, "of")
        {
            Some(copy + 3)
        } else {
            None
        };
        if let Some(of) = of {
            self.pos = of;
            let v = self.primary()?;
            return Ok(Some(expr(VExpr::Equip(EqExpr::Of(v)))));
        }
        if let Some((part, n)) = eq::part_at(self.toks, start)
            && self.word_at(start + n, "of")
        {
            self.pos = start + n + 1;
            let v = self.primary()?;
            return Ok(Some(expr(VExpr::Equip(EqExpr::Part(part, v)))));
        }
        Ok(None)
    }
}

impl Engine {
    #[inline(never)]
    pub(crate) fn vals_eval(
        &mut self,
        v: &VExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        match v {
            VExpr::Source(s) => self.source_eval(s, ex, host),
            VExpr::Equip(q) => self.equip_eval(q, ex, host),
            VExpr::Node(n) => self.node_eval(n, ex, host),
            VExpr::List(l) => self.list_value_eval(l, ex, host),
            VExpr::Comp(c) => self.comp_eval(c, ex, host),
            VExpr::Server(s) => self.things_eval(s, ex, host),
            VExpr::Fin(f) => self.fin_eval(f, ex, host),
            VExpr::Form(f) => self.form_eval(f, ex, host),
        }
    }

    /// `negate` only applies to a subject the condition understands.
    #[inline(never)]
    pub(crate) fn vals_cond(
        &mut self,
        c: &VCond,
        negate: bool,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<bool, String> {
        let got = match c {
            VCond::Source(s) => self.source_cond(s, ex, host)?,
        };
        Ok(got.is_some_and(|b| b != negate))
    }

    #[inline(never)]
    pub(crate) fn vals_effect(&mut self, f: &VFx, ex: &mut Exec, host: &mut dyn Host) -> Result<(), String> {
        match f {
            VFx::Source(f) => self.source_effect(f, ex, host),
            VFx::Equip(f) => self.equip_effect(f, ex, host),
            VFx::Comp(f) => self.comp_effect(f, ex, host),
            VFx::Server(f) => self.things_effect(f, ex, host),
            VFx::Fin(f) => self.fin_effect(f, ex, host),
            VFx::Keyed(k) => self.keyed_set(k, ex, host),
            VFx::Act(f) => self.act_effect(f, ex, host),
        }
    }
}
