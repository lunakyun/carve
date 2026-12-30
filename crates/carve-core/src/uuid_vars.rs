//! Player UUIDs in variable names (`use player UUIDs in variable names`):
//! moving variables saved under a player's name to their UUID.
//!
//! Only a whole part of a name (between `::`) that is a known player's last
//! name is moved. Nothing is ever overwritten.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::value::PlayerRef;
use crate::vars::Variables;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// `(old name, new name)`.
    pub moves: Vec<(String, String)>,
    /// Left alone: the new name is already in use.
    pub taken: Vec<(String, String)>,
    /// Left alone: more than one known player had this name.
    pub ambiguous: BTreeSet<String>,
    /// Variables that move, per player name.
    pub players: BTreeMap<String, usize>,
}

/// Work out what would move. Changes nothing.
pub fn plan(vars: &Variables, players: &[PlayerRef]) -> Plan {
    let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
    for p in players {
        if p.name.is_empty() {
            continue;
        }
        let ids = by_name.entry(p.name.to_ascii_lowercase()).or_default();
        if !ids.contains(&p.uuid.as_str()) {
            ids.push(&p.uuid);
        }
    }
    let mut out = Plan::default();
    let mut planned = HashSet::new();
    for key in vars.keys_with_prefix("") {
        let mut used = Vec::new();
        let mut unsure = false;
        let parts: Vec<String> = key
            .split("::")
            .map(|part| match by_name.get(part).map(Vec::as_slice) {
                Some([id]) => {
                    used.push(part.to_string());
                    id.to_ascii_lowercase()
                }
                Some(_) => {
                    out.ambiguous.insert(part.to_string());
                    unsure = true;
                    part.to_string()
                }
                None => part.to_string(),
            })
            .collect();
        // A name with an ambiguous part stays whole: half a move helps nobody.
        if used.is_empty() || unsure {
            continue;
        }
        let to = parts.join("::");
        if vars.get_ref(&to).is_some() || !planned.insert(to.clone()) {
            out.taken.push((key, to));
            continue;
        }
        used.dedup();
        for name in used {
            *out.players.entry(name).or_default() += 1;
        }
        out.moves.push((key, to));
    }
    out
}

/// Carry out a plan. A target that got used in the meantime is skipped.
pub fn apply(vars: &mut Variables, plan: &Plan) -> usize {
    let mut moved = 0;
    for (from, to) in &plan.moves {
        if vars.get_ref(to).is_some() {
            continue;
        }
        let Some(v) = vars.get_ref(from).cloned() else {
            continue;
        };
        vars.set(to.clone(), v);
        vars.delete(from);
        moved += 1;
    }
    moved
}

/// `8-4-4-4-12` hex digits.
pub fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}
