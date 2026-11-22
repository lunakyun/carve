//! What the plugin keeps between runs, and how it was kept before.
//!
//! The plugin saves everything in one store (`carve.redb`, see the plugin's
//! `store` module). The core only decides what changed ([`Changes`]) and reads
//! the three files older versions wrote (`variables.json`, `bounds.json`,
//! `first_join.txt`) so they can be moved into the store once ([`read_legacy`]).

use crate::skbee_bound::Bounds;
use crate::vars::{Change, Entry, Variables};

/// Keys that changed since the last write, ready for one transaction.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changes {
    /// Variable name and its new value (`None`: deleted).
    pub vars: Vec<Change>,
    /// Lower-case bound id and the bound (`None`: deleted).
    pub bounds: Vec<Change>,
    /// Player uuid and the new balance as number text (`None`: back to 0).
    pub balances: Vec<Change>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.vars.is_empty() && self.bounds.is_empty() && self.balances.is_empty()
    }
}

/// A row of the store's `seen_players` table: a player who joined at least once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub uuid: String,
    /// First join, wall clock ms.
    pub first_ms: u64,
    /// The name of their last join. `None` for rows older versions wrote.
    pub name: Option<String>,
}

impl Seen {
    /// The row's value: `<first ms> <name>`, or only the time without a name.
    pub fn value(&self) -> Vec<u8> {
        match &self.name {
            Some(n) if !n.is_empty() => format!("{} {n}", self.first_ms).into_bytes(),
            _ => self.first_ms.to_string().into_bytes(),
        }
    }

    /// Read a row. A value that doesn't parse keeps the uuid with time 0 and no name.
    pub fn from_row(uuid: String, bytes: &[u8]) -> Seen {
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim();
        let (ms, name) = match text.split_once(' ') {
            Some((ms, name)) => (ms, Some(name.trim().to_string()).filter(|n| !n.is_empty())),
            None => (text, None),
        };
        Seen {
            uuid,
            first_ms: ms.parse().unwrap_or(0),
            name,
        }
    }
}

/// The old files' content, turned into store rows.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Legacy {
    pub vars: Vec<Entry>,
    pub bounds: Vec<Entry>,
    /// Uuids from `first_join.txt`.
    pub seen: Vec<String>,
    /// Files that were there but could not be read, as `(file name, why)`.
    pub broken: Vec<(&'static str, String)>,
}

impl Legacy {
    pub fn is_empty(&self) -> bool {
        self.vars.is_empty() && self.bounds.is_empty() && self.seen.is_empty()
    }
}

/// Read the text of the old files (`None`: the file is not there).
pub fn read_legacy(vars: Option<&str>, bounds: Option<&str>, seen: Option<&str>) -> Legacy {
    let mut out = Legacy::default();
    if let Some(text) = vars {
        match Variables::from_json(text) {
            Ok(v) => out.vars = v.entries(),
            Err(e) => out.broken.push(("variables.json", e)),
        }
    }
    if let Some(text) = bounds {
        match Bounds::from_json(text) {
            Ok(b) => out.bounds = b.entries(),
            Err(e) => out.broken.push(("bounds.json", e)),
        }
    }
    if let Some(text) = seen {
        out.seen = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
    }
    out
}
