//! Damage source values: the one of the current `on damage`, and ones a script
//! builds with `a custom damage source` (Skript's damage source syntax).
//!
//! Pumpkin's `damage` call only takes a damage type, so the entities and the
//! location a script gives a custom source can be read back but do not travel
//! with the hit.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::compile::{Cond, Effect};
use crate::data::damage_types::DAMAGE_TYPES;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, parse_expr};
use crate::health_food::HEART;
use crate::host::Host;
use crate::lexer::Tok;
use crate::potions_particles_queues::Obj;
use crate::vals::{VCond, VFx};
use crate::value::Value;

/// How the damage of a type follows the difficulty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scaling {
    Never,
    /// Only when a living entity that is not a player caused it.
    Living,
    Always,
}

/// One damage source.
#[derive(Debug, Clone, PartialEq)]
pub struct DamageSrc {
    /// Vanilla damage type id, like `player_attack`.
    pub kind: String,
    /// The entity that is behind the hit (who shot the arrow).
    pub causing: Value,
    /// The entity that touched (the arrow).
    pub direct: Value,
    /// Where the damage comes from when no entity caused it.
    pub location: Value,
    /// Where the causing entity was when the hit happened.
    pub causing_at: Value,
}

impl DamageSrc {
    pub fn new(kind: &str) -> Self {
        DamageSrc {
            kind: kind.to_string(),
            causing: Value::None,
            direct: Value::None,
            location: Value::None,
            causing_at: Value::None,
        }
    }

    fn row(&self) -> Option<(f64, Scaling)> {
        row(&self.kind)
    }

    pub fn exhaustion(&self) -> Option<f64> {
        self.row().map(|r| r.0)
    }

    /// The damage location, else where the causing entity was.
    pub fn source_location(&self) -> Value {
        match &self.location {
            Value::None => self.causing_at.clone(),
            at => at.clone(),
        }
    }

    pub fn scales_with_difficulty(&self) -> bool {
        match self.row().map(|r| r.1) {
            Some(Scaling::Always) => true,
            // An entity that is behind a hit is alive; players don't count.
            Some(Scaling::Living) => matches!(self.causing, Value::Entity(_)),
            _ => false,
        }
    }

    /// The causing entity and the direct one differ.
    pub fn indirect(&self) -> bool {
        match (&self.causing, &self.direct) {
            (Value::None, Value::None) => false,
            (a, b) => !a.loose_eq(b),
        }
    }

    pub fn push_to(&self, out: &mut String) {
        out.push_str(&self.kind.replace('_', " "));
        out.push_str(" damage source");
    }
}

fn row(kind: &str) -> Option<(f64, Scaling)> {
    let i = DAMAGE_TYPES.binary_search_by_key(&kind, |r| r.0).ok()?;
    DAMAGE_TYPES.get(i).map(|r| (r.1, r.2))
}

/// The vanilla id for a damage type a script wrote (`lava`, `Player Attack`,
/// `minecraft:drown`, or a few Skript names).
pub fn type_id(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let n = n.strip_prefix("minecraft:").unwrap_or(&n);
    let n = match n {
        "drowning" => "drown",
        "lightning" => "lightning_bolt",
        "suffocation" => "in_wall",
        "starvation" => "starve",
        "void" => "out_of_world",
        "freezing" => "freeze",
        "fire" => "in_fire",
        "fire_tick" => "on_fire",
        "projectile" => "arrow",
        "entity_attack" => "mob_attack",
        n => n,
    };
    DAMAGE_TYPES.iter().map(|r| r.0).find(|k| *k == n)
}

pub fn value(s: DamageSrc) -> Value {
    Value::Obj(Box::new(Obj::Source(Box::new(s))))
}

fn source_of(v: &Value) -> Option<&DamageSrc> {
    match v {
        Value::Obj(o) => match o.as_ref() {
            Obj::Source(s) => Some(s),
            _ => None,
        },
        _ => None,
    }
}

/// What a script reads or changes of a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Causing,
    Direct,
    Location,
    SourceLocation,
    Type,
    Exhaustion,
}

/// Property words, longest first where one starts another.
pub const PARTS: &[(&str, &str, Part)] = &[
    ("causing", "entity", Part::Causing),
    ("responsible", "entity", Part::Causing),
    ("direct", "entity", Part::Direct),
    ("damage", "location", Part::Location),
    ("source", "location", Part::SourceLocation),
    ("damage", "type", Part::Type),
    ("food", "exhaustion", Part::Exhaustion),
];

/// Set by the parser once a script reads the damage source of a hit, so the game
/// only looks up its entities then.
static USES_SOURCE: AtomicBool = AtomicBool::new(false);

#[must_use]
pub fn uses_event_source() -> bool {
    USES_SOURCE.load(Ordering::Relaxed)
}

/// `damage source` in `on damage`, as an expression.
pub(crate) fn event_source() -> Src {
    USES_SOURCE.store(true, Ordering::Relaxed);
    Src::Event
}

#[derive(Debug, Clone, PartialEq)]
pub enum Src {
    /// `damage source` in `on damage`.
    Event,
    /// `a custom damage source [with damage type x]`.
    New(Option<Expr>),
    Part(Part, Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SrcCond {
    Scales(Expr),
    Indirect(Expr, bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SrcFx {
    /// `set the damage type of {_s} to magic`
    Set(Part, crate::expr::VarRef, Expr),
    /// `damage x by 5 using {_s}`: target, hearts, source.
    Damage(Expr, Expr, Expr),
}

fn is(t: Option<&Tok>, w: &str) -> bool {
    t.is_some_and(|t| t.is_lit(w))
}

fn part_at(toks: &[Tok], i: usize) -> Option<Part> {
    PARTS
        .iter()
        .find(|(a, b, _)| is(toks.get(i), a) && is(toks.get(i + 1), b))
        .map(|p| p.2)
}

/// `set [the] <part> of {var} to <value>` and `damage <x> by <n> using <source>`.
pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let fx = |f| Ok(Some(Effect::Vals(Box::new(VFx::Source(f)))));
    if is(toks.first(), "set") {
        let i = 1 + usize::from(is(toks.get(1), "the"));
        let Some(part) = part_at(toks, i) else {
            return Ok(None);
        };
        if !is(toks.get(i + 2), "of") || !is(toks.get(i + 4), "to") {
            return Ok(None);
        }
        let Some(Tok::Var(v)) = toks.get(i + 3) else {
            return Ok(None);
        };
        if matches!(part, Part::SourceLocation | Part::Exhaustion) {
            return Err("the source location and food exhaustion of a damage source can't be set".into());
        }
        let var = crate::expr::parse_varref(v, env)?;
        let to = parse_expr(toks.get(i + 5..).unwrap_or_default(), env)?;
        return fx(SrcFx::Set(part, var, to));
    }
    if !is(toks.first(), "damage") {
        return Ok(None);
    }
    let Some(by) = toks.iter().position(|t| t.is_lit("by")) else {
        return Ok(None);
    };
    let Some(using) = toks
        .iter()
        .skip(by)
        .position(|t| t.is_lit("using") || t.is_lit("with"))
        .map(|i| i + by)
    else {
        return Ok(None);
    };
    let mut end = toks.len();
    if is(toks.get(end.wrapping_sub(1)), "source") && is(toks.get(end.wrapping_sub(3)), "as") {
        end -= 3;
    }
    let mut amount_end = using;
    if is(toks.get(amount_end - 1), "heart") || is(toks.get(amount_end - 1), "hearts") {
        amount_end -= 1;
    }
    let part = |a: usize, b: usize| toks.get(a..b).filter(|s| !s.is_empty()).ok_or("missing value");
    let who = parse_expr(part(1, by)?, env)?;
    let n = parse_expr(part(by + 1, amount_end)?, env)?;
    let src = parse_expr(part(using + 1, end)?, env)?;
    fx(SrcFx::Damage(who, n, src))
}

/// `<source> was [not] indirectly caused`, `<source> does[n't] scale [damage] with difficulty`.
pub fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let cond = |c, negate| Some(Cond::Vals(Box::new((VCond::Source(c), negate))));
    let subject = |end: usize| parse_expr(toks.get(..end).filter(|s| !s.is_empty())?, env).ok();
    let last = toks.len().checked_sub(1)?;
    if is(toks.get(last), "caused") {
        let was = toks
            .iter()
            .position(|t| ["was", "were", "wasn't", "weren't"].iter().any(|w| t.is_lit(w)))?;
        let mut negate = is(toks.get(was), "wasn't") || is(toks.get(was), "weren't");
        let mut i = was + 1;
        if is(toks.get(i), "not") {
            negate = true;
            i += 1;
        }
        let word = toks.get(i..last)?;
        let indirect = match word {
            [w] if w.is_lit("indirectly") => true,
            [w] if w.is_lit("directly") => false,
            _ => return None,
        };
        return cond(SrcCond::Indirect(subject(was)?, indirect), negate);
    }
    if is(toks.get(last), "difficulty") {
        let scale = toks
            .iter()
            .position(|t| t.is_lit("scale") || t.is_lit("scales"))?;
        let mid = toks.get(scale + 1..last)?;
        if !(matches!(mid, [w] if w.is_lit("with"))
            || matches!(mid, [d, w] if d.is_lit("damage") && w.is_lit("with")))
        {
            return None;
        }
        let mut end = scale;
        let mut negate = false;
        for _ in 0..2 {
            let Some(t) = end.checked_sub(1).and_then(|k| toks.get(k)) else {
                break;
            };
            if ["doesn't", "don't", "not"].iter().any(|w| t.is_lit(w)) {
                negate = true;
            } else if !(t.is_lit("does") || t.is_lit("do")) {
                break;
            }
            end -= 1;
        }
        // `x's damage scales with difficulty`
        if is(toks.get(end.wrapping_sub(1)), "damage") {
            end -= 1;
            if is(toks.get(end.wrapping_sub(1)), "'s") {
                end -= 1;
            }
        }
        return cond(SrcCond::Scales(subject(end)?), negate);
    }
    None
}

impl Engine {
    pub(crate) fn source_eval(
        &mut self,
        s: &Src,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match s {
            Src::Event => ex
                .ctx
                .damage_source
                .as_deref()
                .cloned()
                .map_or(Value::None, value),
            Src::New(kind) => {
                let kind = match kind {
                    Some(e) => {
                        let v = self.eval(e, ex, host)?;
                        let name = v.to_string();
                        type_id(&name).ok_or_else(|| format!("'{name}' is not a damage type"))?
                    }
                    None => "generic",
                };
                value(DamageSrc::new(kind))
            }
            Src::Part(part, of) => {
                let v = self.eval(of, ex, host)?;
                let Some(src) = source_of(&v) else {
                    return Ok(Value::None);
                };
                match part {
                    Part::Causing => src.causing.clone(),
                    Part::Direct => src.direct.clone(),
                    Part::Location => src.location.clone(),
                    Part::SourceLocation => src.source_location(),
                    Part::Type => Value::Text(src.kind.clone()),
                    Part::Exhaustion => src.exhaustion().map_or(Value::None, Value::Num),
                }
            }
        })
    }

    pub(crate) fn source_cond(
        &mut self,
        c: &SrcCond,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<bool>, String> {
        Ok(match c {
            SrcCond::Scales(e) => source_of(&self.eval(e, ex, host)?).map(DamageSrc::scales_with_difficulty),
            SrcCond::Indirect(e, want) => source_of(&self.eval(e, ex, host)?).map(|s| s.indirect() == *want),
        })
    }

    pub(crate) fn source_effect(
        &mut self,
        f: &SrcFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match f {
            SrcFx::Set(part, var, to) => {
                let to = self.eval(to, ex, host)?;
                let k = self.key(var, ex, host)?;
                let cur = self.eval(&Expr::Var(var.clone()), ex, host)?;
                let Some(mut src) = source_of(&cur).cloned() else {
                    return Err("that variable does not hold a damage source".into());
                };
                match part {
                    Part::Causing => src.causing = to,
                    Part::Direct => src.direct = to,
                    Part::Location => src.location = to,
                    Part::Type => {
                        let name = to.to_string();
                        src.kind = type_id(&name)
                            .ok_or_else(|| format!("'{name}' is not a damage type"))?
                            .to_string();
                    }
                    Part::SourceLocation | Part::Exhaustion => {}
                }
                self.store(var.local, &k, value(src), ex, host);
            }
            SrcFx::Damage(who, n, src) => {
                let who = self.eval(who, ex, host)?;
                let amount = self.num(n, ex, host)? * HEART;
                let v = self.eval(src, ex, host)?;
                let kind = source_of(&v).map(|s| s.kind.clone()).ok_or_else(|| {
                    format!("'damage ... using' needs a damage source, got {}", v.type_name())
                })?;
                if !amount.is_finite() || amount <= 0.0 {
                    return Ok(());
                }
                let all = match who {
                    Value::List(l) => l,
                    v => vec![v],
                };
                for target in all {
                    host.damage_with(&target, amount, &kind);
                }
            }
        }
        Ok(())
    }
}

/// Lines of a `set {_s} to a custom damage source:` section, as plain lines
/// about that variable.
pub(crate) fn section(cx: &mut crate::compile::Cx, l: &crate::blocks::Line) -> bool {
    let head = l.head().trim_end_matches(':').trim();
    let lower = head.to_ascii_lowercase();
    if !lower.starts_with("set {") || !lower.contains(" custom damage source") {
        return false;
    }
    let Some(var) = head.find('{').and_then(|a| {
        let end = head.find("} to ")?;
        head.get(a..=end)
    }) else {
        return false;
    };
    cx.effect(l.num, head);
    let body: Vec<crate::blocks::Line> = l
        .children
        .iter()
        .map(|c| crate::blocks::Line {
            num: c.num,
            text: body_line(&c.text, var),
            children: c.children.clone(),
        })
        .collect();
    cx.block(&body);
    true
}

/// `set the causing entity to x` -> `set causing entity of {_s} to x`.
pub fn body_line(text: &str, var: &str) -> String {
    let lower = text.to_ascii_lowercase();
    for (a, b, _) in PARTS {
        for start in ["set the ", "set "] {
            let head = format!("{start}{a} {b} to ");
            if lower.starts_with(&head)
                && let Some(rest) = text.get(head.len()..)
            {
                return format!("set {a} {b} of {var} to {rest}");
            }
        }
    }
    text.replace("created damage source", var)
}
