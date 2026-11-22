//! A built-in economy: `player's balance` (also `balance of player`,
//! `player's money`), and `set`, `add`, `remove`/`subtract`, `reset` on it.
//! Balances are kept by player uuid, so offline players have one too, and
//! are saved in the store's `balances` table like variables: changes are
//! collected here and written in one transaction with the rest.

use std::collections::{BTreeSet, HashMap};

use crate::compile::{EffKind, Effect};
use crate::expr::Expr;
use crate::pattern::Capture;
use crate::vars::{Change, Entry};

/// Most accounts kept. A new account past this is refused with an error.
pub const MAX_ACCOUNTS: usize = 100_000;
/// Highest balance. Larger values are lowered to this.
pub const MAX_BALANCE: f64 = 1e15;
const SAVE_DEBOUNCE_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcoOp {
    Set,
    Add,
    Remove,
    /// `reset player's balance`: back to 0.
    Reset,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EcoEffect {
    pub op: EcoOp,
    pub player: Expr,
    pub amount: Option<Expr>,
}

use EcoOp::{Add, Remove, Reset, Set};
use EffKind::Economy as Eco;

/// Effect patterns, tried after the main list.
pub const EFFECT_PATTERNS: &[(&str, EffKind)] = &[
    ("set %player%'s (balance|money) to %number%", Eco(Set)),
    ("set (balance|money) of %player% to %number%", Eco(Set)),
    ("add %number% to %player%'s (balance|money)", Eco(Add)),
    ("add %number% to (balance|money) of %player%", Eco(Add)),
    (
        "(remove|subtract) %number% from %player%'s (balance|money)",
        Eco(Remove),
    ),
    (
        "(remove|subtract) %number% from (balance|money) of %player%",
        Eco(Remove),
    ),
    ("(reset|delete|clear) %player%'s (balance|money)", Eco(Reset)),
    ("(reset|delete|clear) (balance|money) of %player%", Eco(Reset)),
];

fn cap(caps: &mut [Option<Capture>], i: usize) -> Option<Expr> {
    match caps.get_mut(i).and_then(Option::take) {
        Some(Capture::Expr(e)) => Some(e),
        _ => None,
    }
}

/// Build the effect from the pattern captures. `add` and `remove` capture the
/// number first and the player second; `set` is player, number.
pub fn build(op: EcoOp, caps: &mut [Option<Capture>]) -> Option<Effect> {
    let (player, amount) = match op {
        Add | Remove => (cap(caps, 1)?, Some(cap(caps, 0)?)),
        Set => (cap(caps, 0)?, Some(cap(caps, 1)?)),
        Reset => (cap(caps, 0)?, None),
    };
    Some(Effect::Economy(Box::new(EcoEffect { op, player, amount })))
}

/// Every balance, by player uuid. Accounts at 0 are not kept.
#[derive(Debug, Default)]
pub struct Balances {
    map: HashMap<String, f64>,
    /// Uuids changed since the last [`Balances::take_changes`].
    changed: BTreeSet<String>,
    dirty_since: Option<u64>,
}

impl Balances {
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The balance of a uuid; 0 for a player without one.
    pub fn get(&self, uuid: &str) -> f64 {
        self.map.get(uuid).copied().unwrap_or(0.0)
    }

    /// Set a balance (`now`: any clock, for the save delay). The value is kept
    /// between 0 and [`MAX_BALANCE`].
    pub fn set(&mut self, uuid: &str, n: f64, now: u64) -> Result<(), String> {
        if !n.is_finite() {
            return Err(format!("a balance must be a number, got {n}"));
        }
        let n = n.clamp(0.0, MAX_BALANCE);
        if n == 0.0 {
            if self.map.remove(uuid).is_none() {
                return Ok(());
            }
        } else if let Some(v) = self.map.get_mut(uuid) {
            if *v == n {
                return Ok(());
            }
            *v = n;
        } else {
            if self.map.len() >= MAX_ACCOUNTS {
                return Err(format!(
                    "the economy already has {MAX_ACCOUNTS} accounts, the most it keeps"
                ));
            }
            self.map.insert(uuid.to_string(), n);
        }
        self.changed.insert(uuid.to_string());
        self.dirty_since.get_or_insert(now);
        Ok(())
    }

    /// Run one change. `n` is ignored for [`EcoOp::Reset`].
    pub fn apply(&mut self, op: EcoOp, uuid: &str, n: f64, now: u64) -> Result<(), String> {
        let cur = self.get(uuid);
        match op {
            Set => self.set(uuid, n, now),
            Add => self.set(uuid, cur + n, now),
            Remove => self.set(uuid, cur - n, now),
            Reset => self.set(uuid, 0.0, now),
        }
    }

    /// Balances changed since the store was last told, as `(uuid, number
    /// text or None for 0)`.
    pub fn take_changes(&mut self) -> Vec<Change> {
        self.dirty_since = None;
        std::mem::take(&mut self.changed)
            .into_iter()
            .map(|u| {
                let v = self.map.get(&u).map(|n| n.to_string().into_bytes());
                (u, v)
            })
            .collect()
    }

    /// Like [`Balances::take_changes`], once a balance changed at least 5 seconds before `now_ms`.
    pub fn changes_due(&mut self, now_ms: u64) -> Option<Vec<Change>> {
        let since = self.dirty_since?;
        (now_ms.saturating_sub(since) >= SAVE_DEBOUNCE_MS).then(|| self.take_changes())
    }

    /// Every saved balance, as store rows.
    pub fn entries(&self) -> Vec<Entry> {
        let mut out: Vec<Entry> = self
            .map
            .iter()
            .map(|(u, n)| (u.clone(), n.to_string().into_bytes()))
            .collect();
        out.sort();
        out
    }

    /// Rebuild from the store's rows. Rows that don't parse are listed in the second part.
    pub fn from_entries(rows: impl IntoIterator<Item = Entry>) -> (Balances, Vec<String>) {
        let mut out = Balances::default();
        let mut bad = Vec::new();
        for (uuid, bytes) in rows {
            let n = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|t| t.trim().parse::<f64>().ok())
                .filter(|n| n.is_finite());
            match n {
                Some(n) if n > 0.0 && out.map.len() < MAX_ACCOUNTS => {
                    out.map.insert(uuid, n.min(MAX_BALANCE));
                }
                Some(_) => {}
                None => bad.push(uuid),
            }
        }
        (out, bad)
    }
}
