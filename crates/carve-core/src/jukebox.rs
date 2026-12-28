//! Jukeboxes: putting a music disc in, taking it out and reading it.
//!
//! Skript and SkBee have no jukebox syntax, so the wording is Carve's own.
//! Pumpkin has no plugin event for a disc going in or out.

use crate::compile::{Cond, Effect};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, parse_expr};
use crate::host::Host;
use crate::lexer::Tok;
use crate::value::Value;
use crate::world_effects::FxPos;

/// What to do with the jukebox at a block (`Host::jukebox`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JukeOp {
    /// Put this disc in (`music_disc_cat`). A disc already inside drops out.
    Insert(String),
    /// Drop the disc out on top.
    Eject,
    /// The disc inside: an item, or nothing.
    Disc,
    /// Is a song playing?
    Playing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Disc {
    /// `music disc cat`, checked when the script loads.
    Id(String),
    /// `music disc "cat"`, `disc {_item}`: read when the script runs.
    Value(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fx {
    Insert { disc: Disc, at: Expr },
    Eject(Expr),
}

/// `[the] jukebox at X is playing`.
#[derive(Debug, Clone, PartialEq)]
pub struct Playing {
    pub at: Expr,
    pub negate: bool,
}

/// `cat`, `music_disc_cat`, `creator music box` -> the disc's item id.
#[must_use]
pub fn disc_id(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase().replace(' ', "_");
    let n = n.strip_prefix("minecraft:").unwrap_or(&n);
    let n = n.strip_prefix("music_disc_").unwrap_or(n);
    let id = format!("music_disc_{n}");
    crate::items::is_known(&id).then_some(id)
}

fn unknown_disc(name: &str) -> String {
    format!("'{name}' is not a music disc (try \"cat\" or \"pigstep\")")
}

fn is(t: Option<&Tok>, words: &[&str]) -> bool {
    t.is_some_and(|t| words.iter().any(|w| t.is_lit(w)))
}

/// The block a jukebox phrase names: `jukebox at X`, `the jukebox X` or `X`.
fn place(toks: &[Tok], env: &Env) -> Result<Expr, String> {
    let mut i = 0;
    if is(toks.get(i), &["the"]) && is(toks.get(i + 1), &["jukebox"]) {
        i += 1;
    }
    if is(toks.get(i), &["jukebox"]) {
        i += 1;
        if is(toks.get(i), &["at", "in"]) {
            i += 1;
        }
    }
    let rest = toks.get(i..).filter(|r| !r.is_empty()).ok_or("missing block")?;
    parse_expr(rest, env)
}

/// Skip `[the] [a] [music] disc` from `i`; `None` when there is no `disc`.
fn disc_words(toks: &[Tok], mut i: usize) -> Option<usize> {
    while is(toks.get(i), &["the", "a", "music", "jukebox"]) {
        i += 1;
    }
    is(toks.get(i), &["disc", "record"]).then_some(i + 1)
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let eject = is(toks.first(), &["eject"]);
    if !eject && !is(toks.first(), &["play", "insert"]) {
        return Ok(None);
    }
    let Some(i) = disc_words(toks, 1) else {
        return Ok(None);
    };
    if eject {
        if !is(toks.get(i), &["from", "of"]) {
            return Err("expected 'eject disc from <jukebox block>'".into());
        }
        let at = place(toks.get(i + 1..).unwrap_or_default(), env)?;
        return Ok(Some(Effect::Jukebox(Box::new(Fx::Eject(at)))));
    }
    let usage = "expected 'play music disc \"cat\" at <jukebox block>'";
    let split = (i..toks.len())
        .find(|k| is(toks.get(*k), &["at", "in", "into"]))
        .ok_or(usage)?;
    let what = toks.get(i..split).filter(|w| !w.is_empty()).ok_or(usage)?;
    let disc = match what {
        [t @ (Tok::Str(_) | Tok::Var(_))] => Disc::Value(parse_expr(std::slice::from_ref(t), env)?),
        _ => {
            let words: Option<Vec<String>> = what
                .iter()
                .map(|t| match t {
                    Tok::Word(w) => Some(w.clone()),
                    Tok::Num(n) => Some(format!("{n}")),
                    _ => None,
                })
                .collect();
            let name = words.ok_or(usage)?.join(" ");
            Disc::Id(disc_id(&name).ok_or_else(|| unknown_disc(&name))?)
        }
    };
    let at = place(toks.get(split + 1..).unwrap_or_default(), env)?;
    Ok(Some(Effect::Jukebox(Box::new(Fx::Insert { disc, at }))))
}

pub fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let p = toks.iter().rposition(|t| t.is_lit("playing"))?;
    let before = toks.get(p.checked_sub(1)?)?;
    let (end, negate) = if before.is_lit("not") {
        (p.checked_sub(2)?, true)
    } else {
        (p.checked_sub(1)?, before.is_lit("isn't"))
    };
    if !is(toks.get(end), &["is", "isn't"]) {
        return None;
    }
    // Only a sentence that names a jukebox or a disc is ours.
    let subject = toks.get(..end)?;
    let after = toks.get(p + 1..)?;
    let named = subject.iter().any(|t| t.is_lit("jukebox"));
    let disc = disc_words(after, 0) == Some(after.len());
    if !(disc || named && after.is_empty()) {
        return None;
    }
    let at = place(subject, env).ok()?;
    Some(Cond::Jukebox(Box::new(Playing { at, negate })))
}

impl Engine {
    fn jukebox_at(
        &mut self,
        at: &Expr,
        op: JukeOp,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let Some(FxPos { x, y, z, world }) = self.fx_pos(at, ex, host)? else {
            return Ok(Value::None);
        };
        let floor = |n: f64| n.floor() as i32;
        host.jukebox(&op, world.as_deref(), floor(x), floor(y), floor(z))
    }

    #[inline(never)]
    pub(crate) fn jukebox_effect(
        &mut self,
        f: &Fx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match f {
            Fx::Eject(at) => {
                self.jukebox_at(at, JukeOp::Eject, ex, host)?;
            }
            Fx::Insert { disc, at } => {
                let id = match disc {
                    Disc::Id(id) => id.clone(),
                    Disc::Value(e) => {
                        let v = self.eval(e, ex, host)?;
                        let name = match &v {
                            Value::Item { id, .. } | Value::Text(id) => id.clone(),
                            other => other.to_string(),
                        };
                        disc_id(&name).ok_or_else(|| unknown_disc(&name))?
                    }
                };
                self.jukebox_at(at, JukeOp::Insert(id), ex, host)?;
            }
        }
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn jukebox_disc(
        &mut self,
        at: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        self.jukebox_at(at, JukeOp::Disc, ex, host)
    }

    #[inline(never)]
    pub(crate) fn jukebox_cond(
        &mut self,
        c: &Playing,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<bool, String> {
        Ok(match self.jukebox_at(&c.at, JukeOp::Playing, ex, host)? {
            Value::Bool(b) => b != c.negate,
            _ => false,
        })
    }
}
