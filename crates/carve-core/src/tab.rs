//! Tab completion for script commands: a command's `suggestions:` section and
//! `on tab complete of "/name":`.
//!
//! While one of those runs, [`Engine::tab`](crate::engine::Engine) holds the
//! list being built for the argument the player is typing.

use crate::compile::Effect;
use crate::expr::{Env, Expr, parse_expr};
use crate::lexer::Tok;
use crate::value::Value;

/// Most suggestions sent for one request.
pub const MAX_VALUES: usize = 200;
/// Longest suggestion, in characters.
pub const MAX_LEN: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabChange {
    Set,
    Add,
    Remove,
    Clear,
    /// How the list is matched against what the player is typing.
    Filter(Filter),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    /// Keep the suggestions that start with the word (Skript's default).
    #[default]
    StartsWith,
    Contains,
    Off,
}

impl Filter {
    /// Keeps `value` while the player has typed `partial` (lowercase).
    #[must_use]
    pub fn keeps(self, value: &str, partial: &str) -> bool {
        match self {
            Filter::StartsWith => value.to_lowercase().starts_with(partial),
            Filter::Contains => value.to_lowercase().contains(partial),
            Filter::Off => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabEffect {
    pub change: TabChange,
    /// The argument it is about, from 1.
    pub position: u16,
    pub values: Vec<Expr>,
}

/// The list being built.
#[derive(Debug, Clone, Default)]
pub struct Tab {
    pub position: u16,
    /// Everything typed after the command's name (`current input`).
    pub input: String,
    pub values: Vec<String>,
    pub filter: Filter,
}

impl Tab {
    /// A change meant for argument `position`. A list for an earlier argument
    /// can hold several words (`"alone on"`): the ones that continue what is
    /// typed give their rest to the argument being typed.
    pub fn change(&mut self, position: u16, change: TabChange, values: &[Value]) {
        if position == self.position {
            self.apply(change, values);
            return;
        }
        if position == 0 || position > self.position || !matches!(change, TabChange::Set | TabChange::Add) {
            return;
        }
        let words: Vec<&str> = self.input.split(' ').collect();
        let (from, to) = (usize::from(position) - 1, usize::from(self.position) - 1);
        let Some(done) = words.get(from..to) else {
            return;
        };
        let done = format!("{} ", done.join(" ")).to_lowercase();
        let mut earlier = Tab::default();
        earlier.apply(TabChange::Add, values);
        let rest: Vec<Value> = earlier
            .values
            .iter()
            .filter(|v| v.to_lowercase().starts_with(&done))
            .filter_map(|v| v.get(done.len()..))
            .map(|v| Value::Text(v.to_string()))
            .collect();
        self.apply(TabChange::Add, &rest);
    }

    pub fn apply(&mut self, change: TabChange, values: &[Value]) {
        let texts = values.iter().flat_map(|v| match v {
            Value::List(l) => l.iter().map(ToString::to_string).collect(),
            Value::None => Vec::new(),
            v => vec![v.to_string()],
        });
        match change {
            TabChange::Set | TabChange::Clear => self.values.clear(),
            TabChange::Add => {}
            TabChange::Filter(f) => {
                self.filter = f;
                return;
            }
            TabChange::Remove => {
                let gone: Vec<String> = texts.collect();
                self.values.retain(|v| !gone.contains(v));
                return;
            }
        }
        if change == TabChange::Clear {
            return;
        }
        for t in texts {
            if self.values.len() >= MAX_VALUES {
                break;
            }
            let t: String = t.chars().take(MAX_LEN).collect();
            if !t.is_empty() && !self.values.contains(&t) {
                self.values.push(t);
            }
        }
    }
}

/// `arg-2`, `arg 2`, `argument 2`, `arg`: the number and the tokens used.
fn argument(toks: &[Tok]) -> Option<(u16, usize)> {
    let Some(Tok::Word(w)) = toks.first() else {
        return None;
    };
    let w = w.to_ascii_lowercase();
    if let Some(n) = w.strip_prefix("arg-") {
        return n.parse().ok().map(|n| (n, 1));
    }
    if w != "arg" && w != "argument" {
        return None;
    }
    match toks.get(1) {
        Some(Tok::Num(n)) if n.fract() == 0.0 && *n >= 1.0 && *n <= 100.0 => Some((*n as u16, 2)),
        _ => Some((1, 1)),
    }
}

fn lit(toks: &[Tok], i: usize, words: &[&str]) -> bool {
    toks.get(i).is_some_and(|t| words.iter().any(|w| t.is_lit(w)))
}

/// Which argument a change is about, or `None` when `toks` is something else.
fn target(toks: &[Tok]) -> Option<u16> {
    let mut i = usize::from(lit(toks, 0, &["the"]));
    // `arg-1's suggestions`
    if let Some((n, used)) = argument(toks.get(i..)?) {
        let mut j = i + used;
        if !lit(toks, j, &["'s", "'"]) {
            return None;
        }
        j += 1;
        if lit(toks, j, &["command"]) {
            j += 1;
        }
        let end = if lit(toks, j, &["suggestions"]) {
            j + 1
        } else if lit(toks, j, &["tab"]) && lit(toks, j + 1, &["completions"]) {
            j + 2
        } else {
            return None;
        };
        return (end == toks.len()).then_some(n);
    }
    let skbee = lit(toks, i, &["skbee"]);
    if skbee || lit(toks, i, &["command"]) {
        i += 1;
    }
    if lit(toks, i, &["suggestions"]) {
        i += 1;
    } else if lit(toks, i, &["tab"]) && lit(toks, i + 1, &["completions", "completion", "complete"]) {
        i += 2;
    } else {
        return None;
    }
    if i == toks.len() {
        return Some(1);
    }
    if !lit(toks, i, &["of", "for"]) {
        return None;
    }
    i += 1;
    if lit(toks, i, &["position"]) {
        return match (toks.get(i + 1), toks.len() == i + 2) {
            (Some(Tok::Num(n)), true) if n.fract() == 0.0 && *n >= 1.0 && *n <= 100.0 => Some(*n as u16),
            _ => None,
        };
    }
    let (n, used) = argument(toks.get(i..)?)?;
    (i + used == toks.len()).then_some(n)
}

/// `use contains filtering for tab completions`.
fn filtering(toks: &[Tok]) -> Option<(Filter, usize)> {
    let head: [(&[&str], Filter); 4] = [
        (&["use", "no", "filtering"], Filter::Off),
        (&["disable", "filtering"], Filter::Off),
        (&["use", "starts", "with", "filtering"], Filter::StartsWith),
        (&["use", "contains", "filtering"], Filter::Contains),
    ];
    head.into_iter().find_map(|(words, f)| {
        let n = words.len();
        let same = words.iter().enumerate().all(|(i, w)| lit(toks, i, &[w]));
        (same && lit(toks, n, &["for", "with"])).then_some((f, n + 1))
    })
}

/// A change to the suggestions. `None`: not one.
pub fn parse_effect(toks: &[Tok], env: &Env) -> Option<Result<Effect, String>> {
    let Some(Tok::Word(verb)) = toks.first() else {
        return None;
    };
    if let Some((f, at)) = filtering(toks) {
        return Some(Ok(Effect::Tab(Box::new(TabEffect {
            change: TabChange::Filter(f),
            position: target(toks.get(at..)?)?,
            values: Vec::new(),
        }))));
    }
    let (change, tgt, values) = match verb.to_ascii_lowercase().as_str() {
        "set" => {
            let to = toks.iter().position(|t| t.is_lit("to"))?;
            (TabChange::Set, toks.get(1..to)?, toks.get(to + 1..))
        }
        "add" => {
            let at = toks.iter().rposition(|t| t.is_lit("to"))?;
            (TabChange::Add, toks.get(at + 1..)?, toks.get(1..at))
        }
        "remove" => {
            let at = toks.iter().rposition(|t| t.is_lit("from"))?;
            (TabChange::Remove, toks.get(at + 1..)?, toks.get(1..at))
        }
        "clear" | "delete" | "reset" => (TabChange::Clear, toks.get(1..)?, None),
        _ => return None,
    };
    let position = target(tgt)?;
    let values = match values {
        None => Vec::new(),
        Some([]) => return Some(Err("missing the suggestions".into())),
        Some(v) => match crate::list_literals::split_items(v, env) {
            Some(items) => items,
            None => match parse_expr(v, env) {
                Ok(e) => vec![e],
                Err(m) => return Some(Err(m)),
            },
        },
    };
    Some(Ok(Effect::Tab(Box::new(TabEffect {
        change,
        position,
        values,
    }))))
}
