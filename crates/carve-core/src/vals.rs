//! One hook into the parser, compiler and engine for the value syntax of
//! `damage_source`, so the shared files only know `Vals`.

use crate::compile::{Cond, Effect};
use crate::damage_source::{self as ds, Src, SrcCond, SrcFx};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, P, Ty};
use crate::host::Host;
use crate::lexer::Tok;
use crate::value::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum VExpr {
    Source(Src),
}

#[derive(Debug, Clone, PartialEq)]
pub enum VCond {
    Source(SrcCond),
}

#[derive(Debug, Clone, PartialEq)]
pub enum VFx {
    Source(SrcFx),
}

impl VExpr {
    pub fn ty(&self) -> Ty {
        match self {
            VExpr::Source(_) => Ty::Object,
        }
    }
}

fn expr(v: VExpr) -> Expr {
    Expr::Vals(Box::new(v))
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    ds::parse_effect(toks, env)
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
                return Ok(Some(expr(VExpr::Source(Src::Event))));
            }
            "damage" if self.word_at(self.pos, "source") && self.env.has_attacker => {
                self.pos += 1;
                return Ok(Some(expr(VExpr::Source(Src::Event))));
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
        while self.word_at(self.pos, "'s") {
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
        }
    }
}
