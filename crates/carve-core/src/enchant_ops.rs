//! Changing some of an item's enchantments (Skript's wording): add and remove
//! them, set one level, or delete them all, on a held item or a variable.

use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, VarRef, parse_expr, parse_varref};
use crate::gaps::{held, parts};
use crate::host::{Host, LogLevel};
use crate::item_meta::ItemMeta;
use crate::lexer::Tok;
use crate::value::Value;

/// Where the item is.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// The item in a player's main hand.
    Held(Expr),
    /// An item kept in a variable.
    Var(VarRef),
}

#[derive(Debug, Clone, PartialEq)]
pub enum EnchOp {
    Add(Vec<Expr>),
    Remove(Vec<Expr>),
    Clear,
    /// `set enchantment level of sharpness of x to 3`; below 1 removes it.
    Level(Expr, Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnchFx {
    pub target: Target,
    pub op: EnchOp,
}

fn is(t: Option<&Tok>, w: &str) -> bool {
    t.is_some_and(|t| t.is_lit(w))
}

fn without_the(toks: &[Tok]) -> &[Tok] {
    match toks {
        [t, rest @ ..] if t.is_lit("the") => rest,
        t => t,
    }
}

fn target(toks: &[Tok], env: &Env) -> Option<Target> {
    if let [Tok::Var(raw)] = toks {
        let v = parse_varref(raw, env).ok()?;
        return (!v.is_list()).then_some(Target::Var(v));
    }
    held(toks, env).map(Target::Held)
}

/// `[the] enchantments of <item>` or `<item>'s enchantments`.
fn enchantments_of(toks: &[Tok], env: &Env) -> Option<Target> {
    let toks = without_the(toks);
    let word = |t: Option<&Tok>| is(t, "enchantments") || is(t, "enchants");
    if word(toks.first()) && is(toks.get(1), "of") {
        return target(toks.get(2..)?, env);
    }
    let (last, rest) = toks.split_last()?;
    let (s, item) = rest.split_last()?;
    (word(Some(last)) && s.is_lit("'s")).then(|| target(item, env))?
}

fn level_word(t: Option<&Tok>) -> bool {
    is(t, "level") || is(t, "levels")
}

fn ench_word(t: Option<&Tok>) -> bool {
    is(t, "enchantment") || is(t, "enchant")
}

/// An enchantment written out (`sharpness`), or after the word `enchantment`
/// any value that names one.
fn enchant_expr(toks: &[Tok], env: &Env, any: bool) -> Option<Expr> {
    let literal = crate::item_meta::enchant_at(toks, 0).is_some_and(|(_, _, n)| n == toks.len());
    (literal || any).then(|| parse_expr(toks, env).ok())?
}

/// `[enchantment] level of <e> (on|of) <item>` and the other Skript orders.
/// Gives the enchantment and where the item is.
fn level_of(toks: &[Tok], env: &Env) -> Option<(Expr, Target)> {
    let toks = without_the(toks);
    // `[enchantment] level of <e> (on|of) <item>`
    let named = ench_word(toks.first());
    let at = usize::from(named);
    if level_word(toks.get(at)) && is(toks.get(at + 1), "of") {
        let rest = toks.get(at + 2..)?;
        return (0..rest.len()).rev().find_map(|i| {
            if !(is(rest.get(i), "of") || is(rest.get(i), "on")) {
                return None;
            }
            let e = enchant_expr(rest.get(..i)?, env, named)?;
            Some((e, target(rest.get(i + 1..)?, env)?))
        });
    }
    // `<e> [enchantment] level (on|of) <item>`
    let l = toks.iter().position(|t| level_word(Some(t)))?;
    let named = l > 0 && ench_word(toks.get(l - 1));
    let before = toks.get(..l - usize::from(named))?;
    if is(toks.get(l + 1), "of") || is(toks.get(l + 1), "on") {
        let e = enchant_expr(before, env, named)?;
        return Some((e, target(toks.get(l + 2..)?, env)?));
    }
    // `<item>'s <e> [enchantment] level`
    if l + 1 != toks.len() {
        return None;
    }
    let s = before.iter().rposition(|t| t.is_lit("'s"))?;
    let e = enchant_expr(before.get(s + 1..)?, env, named)?;
    Some((e, target(before.get(..s)?, env)?))
}

/// The read side: `enchantment level of sharpness of <item>`, after the word
/// `enchantment`. Gives the enchantment id and the tokens up to the item.
pub(crate) fn level_read(toks: &[Tok]) -> Option<(&'static str, usize)> {
    if !(level_word(toks.first()) && is(toks.get(1), "of")) {
        return None;
    }
    let (id, _, n) = crate::item_meta::enchant_at(toks, 2)?;
    let at = 2 + n;
    (is(toks.get(at), "of") || is(toks.get(at), "on")).then_some((id, at + 1))
}

/// `Ok(None)`: not one of these lines.
pub(crate) fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<EnchFx>, String> {
    let fx = |target, op| Ok(Some(EnchFx { target, op }));
    let Some((first, rest)) = toks.split_first() else {
        return Ok(None);
    };
    let Tok::Word(w) = first else {
        return Ok(None);
    };
    match w.to_ascii_lowercase().as_str() {
        verb @ ("add" | "remove") => {
            let word = if verb == "add" { "to" } else { "from" };
            let found = (0..rest.len()).rev().find_map(|i| {
                is(rest.get(i), word).then(|| enchantments_of(rest.get(i + 1..)?, env).map(|t| (i, t)))?
            });
            let Some((i, target)) = found else {
                return Ok(None);
            };
            let what = rest.get(..i).unwrap_or_default();
            if what.is_empty() {
                return Err(format!("expected an enchantment after '{verb}'"));
            }
            let what = parts(what, env)?;
            fx(
                target,
                if verb == "add" {
                    EnchOp::Add(what)
                } else {
                    EnchOp::Remove(what)
                },
            )
        }
        "delete" | "clear" | "reset" => match enchantments_of(rest, env) {
            Some(target) => fx(target, EnchOp::Clear),
            None => Ok(None),
        },
        // The held item is handled by `gaps`.
        "disenchant" | "unenchant" => match target(rest, env) {
            Some(t @ Target::Var(_)) => fx(t, EnchOp::Clear),
            _ => Ok(None),
        },
        "set" => {
            let Some(to) = rest.iter().rposition(|t| t.is_lit("to")) else {
                return Ok(None);
            };
            let Some((e, target)) = level_of(rest.get(..to).unwrap_or_default(), env) else {
                return Ok(None);
            };
            let level = parse_expr(rest.get(to + 1..).unwrap_or_default(), env)?;
            fx(target, EnchOp::Level(e, level))
        }
        _ => Ok(None),
    }
}

impl Engine {
    pub(crate) fn enchant_edit(
        &mut self,
        fx: &EnchFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        // Evaluate first, so an error leaves the item alone.
        let mut specs = Vec::new();
        let mut level = 0.0;
        let list: &[Expr] = match &fx.op {
            EnchOp::Add(l) | EnchOp::Remove(l) => l,
            EnchOp::Level(e, n) => {
                level = self.num(n, ex, host)?;
                if !(level.is_finite() && level <= 255.0) {
                    return Err(format!(
                        "enchantment level {level} is out of range, use up to 255"
                    ));
                }
                std::slice::from_ref(e)
            }
            EnchOp::Clear => &[],
        };
        for t in self.held_texts(list, ex, host)? {
            let Some(spec) = crate::item_meta::split_spec(&t) else {
                return Err(format!("'{t}' is not an enchantment"));
            };
            specs.push(spec);
        }
        let change = |m: &mut ItemMeta| match &fx.op {
            EnchOp::Add(_) => {
                for (id, l) in &specs {
                    m.enchant(id, (*l).max(1));
                }
            }
            // With a level (`sharpness 2`) only that level is taken off.
            EnchOp::Remove(_) => m.enchants.retain(|(i, l)| {
                !specs
                    .iter()
                    .any(|(id, want)| id == i && (*want == 0 || want == l))
            }),
            EnchOp::Clear => m.enchants.clear(),
            EnchOp::Level(..) => {
                if let Some((id, _)) = specs.first() {
                    if level >= 1.0 {
                        m.enchant(id, level as u32);
                    } else {
                        m.enchants.retain(|(i, _)| i != id);
                    }
                }
            }
        };
        match &fx.target {
            Target::Held(who) => {
                let Some(p) = self.player(who, ex, host)? else {
                    return Ok(());
                };
                match host.held_item(&p) {
                    Some((id, _)) if id != "air" => {}
                    _ => return Ok(()),
                }
                let mut m = host.held_item_meta(&p).unwrap_or_default();
                let before = m.enchants.clone();
                change(&mut m);
                if m.enchants != before && !host.set_held_item_meta(&p, &m) {
                    host.log(LogLevel::Warn, "this server can't change the held item");
                }
            }
            Target::Var(v) => {
                let Value::Item { id, count, meta } = self.get_var(v, ex, host)? else {
                    return Ok(());
                };
                let mut m = meta.map(|b| *b).unwrap_or_default();
                change(&mut m);
                let item = Value::Item {
                    id,
                    count,
                    meta: (!m.is_empty()).then(|| Box::new(m)),
                };
                let k = self.key(v, ex, host)?.into_owned();
                self.store(v.local, &k, item, ex, host);
            }
        }
        Ok(())
    }
}
