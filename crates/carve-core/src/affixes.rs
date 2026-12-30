//! Player prefix and suffix: `set player's prefix to "&c[Admin] "`, kept in
//! carve.redb (the generic table, not a variable) under the player's UUID.

use crate::compile::Effect;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, parse_expr};
use crate::host::Host;
use crate::lexer::Tok;
use crate::value::Value;

/// Longest prefix or suffix, color codes included.
pub const MAX_AFFIX_CHARS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Affix {
    Prefix,
    Suffix,
}

impl Affix {
    /// Also the namespace in the saved data.
    pub fn name(self) -> &'static str {
        match self {
            Affix::Prefix => "prefix",
            Affix::Suffix => "suffix",
        }
    }

    fn of(t: Option<&Tok>) -> Option<Affix> {
        match t {
            Some(t) if t.is_lit("prefix") => Some(Affix::Prefix),
            Some(t) if t.is_lit("suffix") => Some(Affix::Suffix),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AffixFx {
    pub which: Affix,
    pub who: Expr,
    /// `None`: reset.
    pub value: Option<Expr>,
}

/// What is saved: colors stay, every other tag (click, hover, ...) is broken
/// so it shows as written, no line breaks, limited length.
pub fn clean(s: &str) -> String {
    let c: Vec<char> = s
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_AFFIX_CHARS)
        .collect();
    let mut out = String::with_capacity(c.len());
    for (i, &ch) in c.iter().enumerate() {
        if ch == '\\' {
            continue;
        }
        out.push(ch);
        if ch == '<' && crate::colors::next_change(&c, i).is_none() {
            out.push('\u{200B}');
        }
    }
    out
}

/// The default chat line of a player with a prefix or suffix, for when no
/// script sets the format: the name part to color (shown between `<` and
/// `>`), and the message to show as plain text. `None`: leave the chat line to the server.
pub fn default_chat(prefix: &str, name: &str, suffix: &str, message: &str) -> Option<(String, String)> {
    if prefix.is_empty() && suffix.is_empty() {
        return None;
    }
    let message: String = message.chars().filter(|c| *c != '§').collect();
    Some((format!("{prefix}{name}{suffix}"), message))
}

/// `set <player>'s prefix to <text>`, `set prefix of <player> to <text>` and
/// `reset` / `delete` / `clear` of either.
pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let set = match toks.first() {
        Some(t) if t.is_lit("set") => true,
        Some(t) if t.is_lit("reset") || t.is_lit("delete") || t.is_lit("clear") => false,
        _ => return Ok(None),
    };
    let end = if set {
        match toks.iter().position(|t| t.is_lit("to")) {
            Some(i) => i,
            None => return Ok(None),
        }
    } else {
        toks.len()
    };
    let Some(target) = toks.get(1..end) else {
        return Ok(None);
    };
    let mut head = 0;
    for w in ["the", "chat"] {
        if target.get(head).is_some_and(|t| t.is_lit(w)) {
            head += 1;
        }
    }
    let found = match Affix::of(target.get(head)) {
        // `prefix of <who>`
        Some(a) if target.get(head + 1).is_some_and(|t| t.is_lit("of")) => {
            let who = target.get(head + 2..).unwrap_or_default();
            (!who.first().is_some_and(|t| t.is_lit("team"))).then_some((a, who))
        }
        // `<who>'s prefix`
        _ => Affix::of(target.last()).and_then(|a| {
            let mut n = target.len() - 1;
            if n > 0 && target.get(n - 1).is_some_and(|t| t.is_lit("chat")) {
                n -= 1;
            }
            (n > 1 && target.get(n - 1).is_some_and(|t| t.is_lit("'s")))
                .then(|| (a, target.get(..n - 1).unwrap_or_default()))
        }),
    };
    let Some((which, who)) = found else {
        return Ok(None);
    };
    let who = parse_expr(who, env)?;
    let value = if set {
        Some(parse_expr(toks.get(end + 1..).unwrap_or_default(), env)?)
    } else {
        None
    };
    Ok(Some(Effect::Affix(Box::new(AffixFx { which, who, value }))))
}

impl Engine {
    /// The UUID of the player `v` means, online or not.
    pub(crate) fn affix_owner(&self, v: &Value, host: &mut dyn Host) -> Option<String> {
        match v {
            Value::Player(p) => Some(p.uuid.clone()),
            Value::Text(t) => host
                .online_players()
                .iter()
                .chain(self.known_players())
                .find(|p| p.name.eq_ignore_ascii_case(t) || p.uuid.eq_ignore_ascii_case(t))
                .map(|p| p.uuid.clone()),
            _ => None,
        }
    }

    #[cold]
    pub(crate) fn affix_effect(
        &mut self,
        f: &AffixFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        self.affix_locked(host)?;
        let who = self.eval(&f.who, ex, host)?;
        let text = match &f.value {
            Some(e) => clean(&self.text(e, ex, host)?),
            None => String::new(),
        };
        if let Some(uuid) = self.affix_owner(&who, host) {
            let value = (!text.is_empty()).then_some(text.as_str());
            host.saved_set(f.which.name(), &uuid, value);
        }
        Ok(())
    }
}
