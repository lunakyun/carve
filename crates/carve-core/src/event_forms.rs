//! Skript's other wordings of event headers: `on piglin bartering`, `on use of
//! riptide enchantment`, `on dispense of a diamond`, `on player leash of a sheep`.
//!
//! A header Carve does not know as written is turned into the plain name here.
//! A type in it (`of a sheep`) becomes a condition in script text, checked
//! before the trigger runs.

use crate::compile::EventKind;

/// The plain header, and a condition that must hold.
pub type Form = (String, Option<String>);

/// Skript writes most events with an optional `-ing`.
const GERUNDS: &[(&str, &str)] = &[
    ("bartering", "barter"),
    ("breaking", "break"),
    ("catching", "catch"),
    ("changing", "change"),
    ("consuming", "consume"),
    ("crafting", "craft"),
    ("creation", "create"),
    ("decaying", "decay"),
    ("dispensing", "dispense"),
    ("drinking", "drink"),
    ("dropping", "drop"),
    ("eating", "eat"),
    ("entering", "enter"),
    ("filling", "fill"),
    ("emptying", "empty"),
    ("leashing", "leash"),
    ("moving", "move"),
    ("preparing", "prepare"),
    ("shooting", "shoot"),
    ("spreading", "spread"),
    ("stepping", "step"),
    ("taming", "tame"),
    ("throwing", "throw"),
    ("unleashing", "unleash"),
    ("walking", "walk"),
];

/// Whole headers that only differ in words.
const SAME: &[(&str, &str)] = &[
    ("use of riptide", "riptide"),
    ("riptide enchant", "riptide"),
    ("riptide enchantment", "riptide"),
    ("use of riptide enchant", "riptide"),
    ("use of riptide enchantment", "riptide"),
    ("pickup arrow", "arrow pickup"),
    ("pick up arrow", "arrow pickup"),
    ("pick up an arrow", "arrow pickup"),
    ("pickup an arrow", "arrow pickup"),
    ("arrow pick up", "arrow pickup"),
    ("arrow picking up", "arrow pickup"),
    ("picking up arrow", "arrow pickup"),
    ("picking up an arrow", "arrow pickup"),
    ("piglin trade", "piglin barter"),
    ("piglin trading", "piglin barter"),
    ("projectile shoot", "shoot"),
    ("projectile launch", "shoot"),
    ("launch", "shoot"),
    ("redstone current", "redstone"),
    ("redstone current change", "redstone"),
    ("attack attempt", "left click on entity"),
    ("turn around", "rotate"),
    ("turning around", "rotate"),
    ("tripwire", "trip"),
    ("a tripwire", "trip"),
];

const ARTICLES: &[&str] = &["a ", "an ", "any "];

fn bare(s: &str) -> &str {
    ARTICLES
        .iter()
        .find_map(|a| s.strip_prefix(a))
        .unwrap_or(s)
        .trim()
}

/// `event-entity is a cow or event-entity is a pig`
fn guard(field: &str, types: &str) -> String {
    let types = types.replace(" or ", ",").replace(" and ", ",");
    let all: Vec<String> = types
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| format!("{field} is a {}", bare(t)))
        .collect();
    all.join(" or ")
}

fn is_entity(name: &str) -> bool {
    let name = bare(name).replace(' ', "_");
    crate::entities::kind_of(&name).is_some()
}

fn all_entities(types: &str) -> bool {
    types
        .split(" or ")
        .flat_map(|t| t.split(','))
        .all(|t| t.trim() == "player" || is_entity(t.trim()))
}

fn known(ev: &str) -> bool {
    EventKind::parse(ev).is_some()
}

fn plain(ev: &str) -> String {
    // Only the words of the event, not of a type (`craft of a crafting table`).
    let mut head = true;
    ev.split_whitespace()
        .map(|w| {
            head &= !matches!(w, "of" | "a" | "an" | "any");
            if !head {
                return w;
            }
            GERUNDS.iter().find(|(g, _)| *g == w).map_or(w, |(_, p)| *p)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The header as Carve names it. `None` when nothing here fits it.
pub fn normalize(ev: &str) -> Option<Form> {
    // `on player pickup arrow` is the arrow in the ground, not an item.
    let arrow = matches!(ev, "pickup arrow" | "player pickup arrow");
    if known(ev) && !arrow {
        return None;
    }
    let short = ev.strip_prefix("player ").unwrap_or(ev);
    let same = |s: &str| SAME.iter().find(|(a, _)| *a == s).map(|(_, b)| (*b).to_string());
    if let Some(s) = same(short) {
        return Some((s, None));
    }
    for sep in [" or ", " and "] {
        if let Some((a, b)) = short.split_once(sep) {
            let walk = |s: &str| matches!(s, "move" | "walk" | "step");
            let turn = |s: &str| matches!(s, "rotate" | "turn around" | "turning around");
            if (walk(a) && turn(b)) || (turn(a) && walk(b)) {
                return Some(("move or rotate".into(), None));
            }
        }
    }
    let p = plain(ev);
    let short = p.strip_prefix("player ").unwrap_or(&p);
    if p != ev {
        if known(&p) {
            return Some((p, None));
        }
        if known(short) {
            return Some((short.to_string(), None));
        }
    }
    if let Some(s) = same(short) {
        return Some((s, None));
    }
    if let Some(rest) = short.strip_prefix("zombie break ") {
        let rest = bare(rest);
        if matches!(rest, "door" | "wood door" | "wooden door") {
            return Some(("zombie break door".into(), None));
        }
    }
    for base in ["attempt to attack ", "attempting to attack "] {
        if let Some(who) = short.strip_prefix(base) {
            return Some((format!("left click on {who}"), None));
        }
    }
    for (base, field) in [
        ("dispense", "event-item"),
        ("leash", "event-entity"),
        ("unleash", "event-entity"),
        ("bucket catch", "event-entity"),
        ("bucket catch entity", "event-entity"),
    ] {
        let Some(rest) = short.strip_prefix(base).and_then(|r| r.strip_prefix(' ')) else {
            continue;
        };
        let rest = rest.strip_prefix("of ").unwrap_or(rest).trim();
        if field == "event-item" || all_entities(rest) {
            return Some((base.to_string(), Some(guard(field, rest))));
        }
    }
    if let Some(rest) = short
        .strip_prefix("pick ")
        .or_else(|| short.strip_prefix("picking "))
    {
        let rest = rest.strip_prefix("of ").unwrap_or(rest).trim();
        if !rest.starts_with("up") {
            let as_entity = all_entities(rest);
            return Some(if as_entity {
                ("pick entity".into(), Some(guard("event-entity", rest)))
            } else {
                ("pick block".into(), Some(guard("event-block", rest)))
            });
        }
    }
    // `skeleton or player shoot bow`
    for tail in [" shoot bow", " shoot projectile"] {
        if let Some(who) = p.strip_suffix(tail)
            && all_entities(who)
        {
            return Some(("shoot".into(), Some(guard("event-entity", who))));
        }
    }
    // `player eat a golden apple`, `eat of an apple`: the item filter reads the rest.
    if p != ev
        && ["eat ", "drink ", "consume ", "craft ", "drop "]
            .iter()
            .any(|b| short.starts_with(b))
    {
        return Some((short.to_string(), None));
    }
    None
}

/// `18:00 in world "a" and "b"` -> (`18:00`, the worlds as a condition).
/// `text` keeps the case of the names.
pub fn at_worlds(text: &str) -> Option<(&str, String)> {
    let at = text.to_ascii_lowercase().find(" in ")?;
    let time = text.get(..at)?;
    let rest = text.get(at + 4..)?;
    let rest = rest.trim_start_matches("the ");
    let mut names = Vec::new();
    // Every second part between quotes is a name.
    for (i, part) in rest.split('"').enumerate() {
        if i % 2 == 1 {
            if part.trim().is_empty() || part.contains('%') {
                return None;
            }
            names.push(format!("event-world is world \"{part}\""));
        } else if !matches!(
            part.trim().to_ascii_lowercase().as_str(),
            "" | "world" | "worlds" | "and" | "or" | "," | "and world" | "or world" | ", world"
        ) {
            return None;
        }
    }
    (!names.is_empty()).then(|| (time.trim(), names.join(" or ")))
}

#[cfg(test)]
mod tests {
    use super::{at_worlds, normalize};

    fn form(s: &str) -> (String, String) {
        let (a, b) = normalize(s).unwrap_or_default();
        (a, b.unwrap_or_default())
    }

    #[test]
    fn headers() {
        assert_eq!(form("piglin bartering").0, "piglin barter");
        assert_eq!(form("use of riptide enchantment").0, "riptide");
        assert_eq!(
            form("player leash of a sheep or a cow"),
            (
                "leash".into(),
                "event-entity is a sheep or event-entity is a cow".into()
            )
        );
        assert_eq!(form("player picking any zombie").0, "pick entity");
        assert_eq!(
            form("picking a diamond block").1,
            "event-block is a diamond block"
        );
        assert_eq!(form("player move or turn around").0, "move or rotate");
        assert!(normalize("join").is_none());
        assert!(normalize("nothing like it").is_none());
    }

    #[test]
    fn worlds() {
        let (t, c) = at_worlds("18:00 in world \"My World\" and \"b\"").unwrap_or_default();
        assert_eq!(t, "18:00");
        assert_eq!(
            c,
            "event-world is world \"My World\" or event-world is world \"b\""
        );
        assert!(at_worlds("18:00").is_none());
        assert!(at_worlds("18:00 in {_x}").is_none());
    }
}
