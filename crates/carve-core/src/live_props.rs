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
    /// Entity age in ticks. Read through `age of` (`block_state_lists`).
    Age,
    SlimeSize,
    Owner,
    Charged,
    PickupDelay,
    /// The item of a dropped item or item display.
    ItemInside,
    Billboard,
    GlowColor,
    ViewRange,
    ShadowRadius,
    ShadowStrength,
    InterpolationDelay,
    InterpolationDuration,
    TeleportDuration,
    Brightness,
    BlockLight,
    SkyLight,
    Translation,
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
    ("entity size", Lp::SlimeSize),
    ("tamer", Lp::Owner),
    ("owner", Lp::Owner),
    ("charged state", Lp::Charged),
    ("pickup delay", Lp::PickupDelay),
    ("pick up delay", Lp::PickupDelay),
    ("item inside", Lp::ItemInside),
    ("item", Lp::ItemInside),
    ("billboard", Lp::Billboard),
    ("billboarding", Lp::Billboard),
    ("bill board", Lp::Billboard),
    ("glow color override", Lp::GlowColor),
    ("glow colour override", Lp::GlowColor),
    ("glowing color override", Lp::GlowColor),
    ("glowing colour override", Lp::GlowColor),
    ("view range", Lp::ViewRange),
    ("view radius", Lp::ViewRange),
    ("display view range", Lp::ViewRange),
    ("display view radius", Lp::ViewRange),
    ("shadow radius", Lp::ShadowRadius),
    ("shadow strength", Lp::ShadowStrength),
    ("interpolation delay", Lp::InterpolationDelay),
    ("interpolation duration", Lp::InterpolationDuration),
    ("teleport duration", Lp::TeleportDuration),
    ("brightness override", Lp::Brightness),
    ("block brightness override", Lp::BlockLight),
    ("sky brightness override", Lp::SkyLight),
    ("block light override", Lp::BlockLight),
    ("sky light override", Lp::SkyLight),
    ("block light level override", Lp::BlockLight),
    ("sky light level override", Lp::SkyLight),
    ("display translation", Lp::Translation),
    ("transformation translation", Lp::Translation),
    ("display transformation translation", Lp::Translation),
];

impl Lp {
    pub fn name(self) -> &'static str {
        match self {
            Lp::WalkSpeed => "walk speed",
            Lp::FlySpeed => "fly speed",
            Lp::FlightMode => "flight mode",
            Lp::NoDamageTicks => "no damage ticks",
            Lp::NoDamageTime => "no damage time",
            Lp::Age => "age",
            Lp::SlimeSize => "entity size",
            Lp::Owner => "owner",
            Lp::Charged => "charged state",
            Lp::PickupDelay => "pickup delay",
            Lp::ItemInside => "item inside",
            Lp::Billboard => "billboard",
            Lp::GlowColor => "glow color override",
            Lp::ViewRange => "view range",
            Lp::ShadowRadius => "shadow radius",
            Lp::ShadowStrength => "shadow strength",
            Lp::InterpolationDelay => "interpolation delay",
            Lp::InterpolationDuration => "interpolation duration",
            Lp::TeleportDuration => "teleport duration",
            Lp::Brightness => "brightness override",
            Lp::BlockLight => "block light override",
            Lp::SkyLight => "sky light override",
            Lp::Translation => "display translation",
        }
    }

    pub fn ty(self) -> Ty {
        match self {
            Lp::FlightMode | Lp::Charged => Ty::Boolean,
            Lp::NoDamageTime
            | Lp::PickupDelay
            | Lp::InterpolationDelay
            | Lp::InterpolationDuration
            | Lp::TeleportDuration => Ty::Timespan,
            Lp::Billboard => Ty::Text,
            Lp::Owner | Lp::ItemInside | Lp::GlowColor | Lp::Translation => Ty::Object,
            _ => Ty::Number,
        }
    }

    /// Can `add` and `remove` change it?
    pub fn counts(self) -> bool {
        matches!(self.ty(), Ty::Number | Ty::Timespan)
    }

    /// Does `reset` (or `delete`) have a meaning?
    pub fn resets(self) -> bool {
        !matches!(self, Lp::Age | Lp::SlimeSize | Lp::ItemInside | Lp::Translation)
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
        if how.is_none() && !self.resets() {
            return Err(format!("the {} can't be reset", self.name()));
        }
        if matches!(how, Some(Step::Add | Step::Remove)) && !self.counts() {
            return Err(format!("the {} can only be set or reset", self.name()));
        }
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
            Lp::Age => Value::Num(
                match value {
                    Value::Num(n) if n.is_finite() => stepped(*n).round(),
                    _ => return Err(wrong()),
                }
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)),
            ),
            Lp::SlimeSize => Value::Num(
                match value {
                    Value::Num(n) if n.is_finite() => stepped(*n).round(),
                    _ => return Err(wrong()),
                }
                .clamp(1.0, 127.0),
            ),
            // Reset gives the default: view range 1, no shadow, full strength.
            Lp::ViewRange | Lp::ShadowRadius | Lp::ShadowStrength => {
                let n = match how {
                    None if self == Lp::ShadowRadius => 0.0,
                    None => 1.0,
                    Some(_) => match value {
                        Value::Num(n) if n.is_finite() => stepped(*n),
                        _ => return Err(wrong()),
                    },
                };
                Value::Num(n.clamp(0.0, 1000.0))
            }
            // -1 is "no override".
            Lp::Brightness | Lp::BlockLight | Lp::SkyLight => Value::Num(match how {
                None => -1.0,
                Some(_) => match value {
                    Value::Num(n) if n.is_finite() => stepped(*n).round().clamp(0.0, 15.0),
                    _ => return Err(wrong()),
                },
            }),
            Lp::Charged => match (how, value) {
                (None, _) => Value::Bool(false),
                (_, Value::Bool(b)) => Value::Bool(*b),
                _ => return Err(wrong()),
            },
            Lp::PickupDelay | Lp::InterpolationDelay | Lp::InterpolationDuration | Lp::TeleportDuration => {
                let millis = match how {
                    None => 0.0,
                    Some(_) => match value {
                        Value::Timespan { millis } => stepped(*millis as f64),
                        _ => return Err(wrong()),
                    },
                };
                // The server keeps the pickup delay in one byte.
                let max = if self == Lp::PickupDelay {
                    255.0
                } else {
                    f64::from(i32::MAX)
                };
                Value::Timespan {
                    millis: millis.clamp(0.0, max * 50.0) as i64,
                }
            }
            Lp::Billboard => {
                let mode = match how {
                    None => "fixed".into(),
                    Some(_) => value.to_string().to_ascii_lowercase(),
                };
                if !["fixed", "vertical", "horizontal", "center"].contains(&mode.as_str()) {
                    return Err(format!(
                        "a billboard is fixed, vertical, horizontal or center, not '{mode}'"
                    ));
                }
                Value::Text(mode)
            }
            // ARGB as a number; -1 is "no override".
            Lp::GlowColor => Value::Num(match how {
                None => -1.0,
                Some(_) => {
                    let [r, g, b] = crate::skbee_particles_display::rgb_of_text(&value.to_string())?;
                    f64::from(i32::from_be_bytes([0xff, r, g, b]))
                }
            }),
            Lp::Owner => match (how, value) {
                (None, _) => Value::None,
                (_, Value::Player(_) | Value::Entity(_) | Value::Text(_)) => value.clone(),
                _ => return Err(wrong()),
            },
            Lp::ItemInside => match value {
                Value::Item { .. } => value.clone(),
                _ => return Err(wrong()),
            },
            Lp::Translation => match value {
                Value::Vector { .. } => value.clone(),
                _ => return Err(wrong()),
            },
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
    PHRASES
        .iter()
        .any(|(p, _)| p.split(' ').next().is_some_and(|f| word.eq_ignore_ascii_case(f)))
}

/// A phrase starting with the word `first` (already read) followed by `rest`:
/// the value and how many tokens of `rest` it used.
pub fn head(first: &str, rest: &[Tok]) -> Option<(Lp, usize)> {
    // `owner of bound x` belongs to Carve bounds.
    if first.eq_ignore_ascii_case("owner") && rest.iter().take(3).any(|t| t.is_lit("bound")) {
        return None;
    }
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

/// `make <creeper> [un|not |non-]charged` as `set charged state of <creeper> to ...`.
pub fn rewrite_charge_effect(toks: &[Tok]) -> Option<Vec<Tok>> {
    let (make, rest) = toks.split_first()?;
    let (last, mut mid) = rest.split_last()?;
    if !make.is_lit("make") {
        return None;
    }
    let is = |t: &Tok, w: &str| t.is_lit(w);
    let mut on = !(is(last, "uncharged") || is(last, "unpowered"));
    if on && !(is(last, "charged") || is(last, "powered")) {
        return None;
    }
    if let [head @ .., dash] = mid
        && is(dash, "-")
    {
        mid = head;
    }
    if let [head @ .., w] = mid
        && (is(w, "not") || is(w, "non") || is(w, "un"))
    {
        on = false;
        mid = head;
    }
    if mid.is_empty() {
        return None;
    }
    let word = |w: &str| Tok::Word(w.into());
    let mut out = vec![word("set"), word("charged"), word("state"), word("of")];
    out.extend_from_slice(mid);
    out.extend([word("to"), word(if on { "true" } else { "false" })]);
    Some(out)
}
