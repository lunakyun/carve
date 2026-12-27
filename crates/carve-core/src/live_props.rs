//! Values of live players and entities that the server keeps: speeds, flight
//! mode, no damage ticks. They are read and changed through
//! [`entity_block_properties`](crate::entity_block_properties).

use crate::expr::Ty;
use crate::lexer::Tok;
use crate::value::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lp {
    WalkSpeed,
    FlySpeed,
    FlightMode,
    NoDamageTicks,
    NoDamageTime,
}

/// Skript's speed scale: 0.2 walking and 0.1 flying are normal.
pub const DEFAULT_WALK_SPEED: f64 = 0.2;
pub const DEFAULT_FLY_SPEED: f64 = 0.1;

/// Phrases for each value. The second field: with no `of`, it means the player.
const PHRASES: &[(&str, Lp)] = &[
    ("walk speed", Lp::WalkSpeed),
    ("walking speed", Lp::WalkSpeed),
    ("walkspeed", Lp::WalkSpeed),
    ("fly speed", Lp::FlySpeed),
    ("flying speed", Lp::FlySpeed),
    ("flight speed", Lp::FlySpeed),
    ("flyspeed", Lp::FlySpeed),
    ("flight mode", Lp::FlightMode),
    ("fly mode", Lp::FlightMode),
    ("flying mode", Lp::FlightMode),
    ("flight state", Lp::FlightMode),
    ("fly state", Lp::FlightMode),
    ("flying state", Lp::FlightMode),
    ("no damage ticks", Lp::NoDamageTicks),
    ("no damage tick", Lp::NoDamageTicks),
    ("invulnerability ticks", Lp::NoDamageTicks),
    ("invulnerability tick", Lp::NoDamageTicks),
    ("invincibility ticks", Lp::NoDamageTicks),
    ("invincibility tick", Lp::NoDamageTicks),
    ("no damage time", Lp::NoDamageTime),
    ("no damage timespan", Lp::NoDamageTime),
    ("invulnerability time", Lp::NoDamageTime),
    ("invulnerability timespan", Lp::NoDamageTime),
    ("invincibility time", Lp::NoDamageTime),
    ("invincibility timespan", Lp::NoDamageTime),
];

impl Lp {
    pub fn name(self) -> &'static str {
        match self {
            Lp::WalkSpeed => "walk speed",
            Lp::FlySpeed => "fly speed",
            Lp::FlightMode => "flight mode",
            Lp::NoDamageTicks => "no damage ticks",
            Lp::NoDamageTime => "no damage time",
        }
    }

    pub fn ty(self) -> Ty {
        match self {
            Lp::FlightMode => Ty::Boolean,
            Lp::NoDamageTime => Ty::Timespan,
            _ => Ty::Number,
        }
    }

    /// The new value for `set`, `add`, `remove` and `reset` (`how` is
    /// `None`), or why the value does not fit.
    pub fn next(self, how: Option<Step>, cur: Option<Value>, value: &Value) -> Result<Value, String> {
        let wrong = || {
            format!(
                "expected a {} for the {}, got {} ({value})",
                self.ty().name(),
                self.name(),
                value.type_name()
            )
        };
        let num = |v: &Value| match v {
            Value::Num(n) if n.is_finite() => Some(*n),
            Value::Timespan { millis } => Some(*millis as f64),
            _ => None,
        };
        // A number with a step applied to the current one.
        let stepped = |d: f64| {
            let c = cur.as_ref().and_then(num).unwrap_or(0.0);
            match how {
                Some(Step::Add) => c + d,
                Some(Step::Remove) => c - d,
                _ => d,
            }
        };
        Ok(match self {
            Lp::WalkSpeed | Lp::FlySpeed => {
                let n = match how {
                    None if self == Lp::WalkSpeed => DEFAULT_WALK_SPEED,
                    None => DEFAULT_FLY_SPEED,
                    Some(_) => match value {
                        Value::Num(n) if n.is_finite() => stepped(*n),
                        _ => return Err(wrong()),
                    },
                };
                Value::Num(n.clamp(-1.0, 1.0))
            }
            Lp::FlightMode => match (how, value) {
                (None, _) => Value::Bool(false),
                (Some(Step::Set), Value::Bool(b)) => Value::Bool(*b),
                (Some(Step::Set), _) => return Err(wrong()),
                _ => return Err("the flight mode can only be set or reset".into()),
            },
            Lp::NoDamageTicks => {
                let n = match how {
                    None => 0.0,
                    Some(_) => match value {
                        Value::Num(n) if n.is_finite() => stepped(*n),
                        _ => return Err(wrong()),
                    },
                };
                Value::Num(n.round().clamp(0.0, f64::from(i32::MAX)))
            }
            Lp::NoDamageTime => {
                let millis = match how {
                    None => 0.0,
                    Some(_) => match value {
                        Value::Timespan { millis } => stepped(*millis as f64),
                        _ => return Err(wrong()),
                    },
                };
                Value::Timespan {
                    millis: millis.clamp(0.0, f64::from(i32::MAX) * 50.0) as i64,
                }
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Set,
    Add,
    Remove,
}

fn words(phrase: &str, first: &str, rest: &[Tok]) -> Option<usize> {
    let mut parts = phrase.split(' ');
    if parts.next() != Some(first) {
        return None;
    }
    let mut n = 0;
    for w in parts {
        if !rest.get(n).is_some_and(|t| t.is_lit(w)) {
            return None;
        }
        n += 1;
    }
    Some(n)
}

/// Can `word` start one of the phrases?
pub fn is_head(word: &str) -> bool {
    PHRASES.iter().any(|(p, _)| {
        p.split(' ')
            .next()
            .is_some_and(|f| word.eq_ignore_ascii_case(f))
    })
}

/// A phrase starting with the word `first` (already read) followed by `rest`:
/// the value and how many tokens of `rest` it used.
pub fn head(first: &str, rest: &[Tok]) -> Option<(Lp, usize)> {
    PHRASES
        .iter()
        .find_map(|(p, lp)| words(p, first, rest).map(|n| (*lp, n)))
}

/// The same for a phrase that starts at `toks[0]` (after `'s`).
pub fn at(toks: &[Tok]) -> Option<(Lp, usize)> {
    let Some(Tok::Word(first)) = toks.first() else {
        return None;
    };
    head(&first.to_ascii_lowercase(), toks.get(1..)?).map(|(lp, n)| (lp, n + 1))
}
