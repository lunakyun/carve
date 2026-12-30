//! Other word orders Skript and its common addons take for effects Carve has:
//! `send to {_p} "x"`, `message "a" and "b" to player and {_p}`,
//! `play sound "x" with volume 2 at player to {_p}`, `send {_p} title "x"`,
//! `damage player by 2 hearts`, `set tab header of player to "x"` and so on.
//!
//! [`parse_effect`] either builds the effect itself or hands back the line in
//! the order the older parsers read.

use crate::compile::{Effect, PlaySound};
use crate::expr::{Env, Expr, Ty, parse_expr};
use crate::lexer::Tok;

/// What a line turned into.
#[derive(Debug)]
pub(crate) enum Rewrite {
    Effects(Vec<Effect>),
    /// Run this line through the other parsers instead.
    Line(Vec<Tok>),
}

fn lit(t: &[Tok], i: usize, w: &str) -> bool {
    t.get(i).is_some_and(|x| x.is_lit(w))
}

fn word(w: &str) -> Tok {
    Tok::Word(w.into())
}

fn words(ws: &str) -> Vec<Tok> {
    ws.split(' ').map(word).collect()
}

fn expr(t: &[Tok], env: &Env) -> Option<Expr> {
    if t.is_empty() {
        return None;
    }
    parse_expr(t, env).ok()
}

/// The positions of `words` outside brackets.
fn top(t: &[Tok], words: &[&str]) -> Vec<usize> {
    let mut depth = 0i32;
    let mut out = Vec::new();
    for (i, x) in t.iter().enumerate() {
        if x.is_lit("(") {
            depth += 1;
        } else if x.is_lit(")") {
            depth -= 1;
        } else if depth == 0 && words.iter().any(|w| x.is_lit(w)) {
            out.push(i);
        }
    }
    out
}

/// One value, or `a, b and c` as one value each.
fn several(t: &[Tok], env: &Env) -> Option<Vec<Expr>> {
    if let Some(e) = expr(t, env) {
        return Some(vec![e]);
    }
    let parts = crate::popular_syntax::split_list(t);
    if parts.len() < 2 {
        return None;
    }
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| expr(p, env))
        .collect()
}

fn texts(t: &[Tok], env: &Env) -> Option<Vec<Expr>> {
    several(t, env).filter(|l| {
        l.iter()
            .all(|e| Ty::Text.accepts(e.ty(env)) && !matches!(e.ty(env), Ty::Player))
    })
}

fn receivers(t: &[Tok], env: &Env) -> Option<Vec<Expr>> {
    several(t, env).filter(|l| {
        l.iter()
            .all(|e| matches!(e.ty(env), Ty::Player | Ty::Object | Ty::List | Ty::Text))
    })
}

fn sends(text: Vec<Expr>, to: Option<Vec<Expr>>) -> Vec<Effect> {
    let mut out = Vec::new();
    match to {
        Some(to) => {
            for to in to {
                for text in &text {
                    out.push(Effect::Send {
                        text: text.clone(),
                        to: Some(to.clone()),
                    });
                }
            }
        }
        None => out.extend(text.into_iter().map(|text| Effect::Send { text, to: None })),
    }
    out
}

/// `send`/`message` with several texts or receivers, a list of receivers, or
/// the receiver written first.
fn send(t: &[Tok], env: &Env) -> Option<Vec<Effect>> {
    let mut body = t.get(1..)?;
    if (lit(body, 0, "message") || lit(body, 0, "messages")) && body.len() > 1 {
        body = body.get(1..)?;
    }
    if lit(body, 0, "title") || lit(body, 0, "subtitle") || lit(body, 0, "action") {
        return None;
    }
    // `send to {_p} "x"`
    if lit(body, 0, "to") {
        for split in (2..body.len()).rev() {
            if let Some(to) = receivers(body.get(1..split)?, env)
                && let Some(text) = texts(body.get(split..)?, env)
            {
                return Some(sends(text, Some(to)));
            }
        }
        return None;
    }
    for at in top(body, &["to"]).into_iter().rev() {
        if let Some(to) = receivers(body.get(at + 1..)?, env)
            && let Some(text) = texts(body.get(..at)?, env)
        {
            // One plain text to one player is the normal effect.
            let plain = lit(t, 0, "send")
                && text.len() == 1
                && to.len() == 1
                && to.iter().all(|e| matches!(e.ty(env), Ty::Player | Ty::Object));
            return (!plain).then(|| sends(text, Some(to)));
        }
    }
    let text = texts(body, env)?;
    (text.len() > 1).then(|| sends(text, None))
}

fn broadcast(t: &[Tok], env: &Env) -> Option<Vec<Effect>> {
    let all = texts(t.get(1..)?, env)?;
    (all.len() > 1).then(|| all.into_iter().map(Effect::Broadcast).collect())
}

/// `play [raw] sound "x" ...` with the volume, pitch, place and listeners in
/// any order.
pub(crate) fn sound(t: &[Tok], env: &Env) -> Option<Effect> {
    let mut i = 1;
    for filler in ["the", "raw", "a"] {
        if lit(t, i, filler) {
            i += 1;
        }
    }
    if !(lit(t, i, "sound") || lit(t, i, "sounds")) {
        return None;
    }
    let body = t.get(i + 1..)?;
    let marks = top(
        body,
        &["to", "for", "at", "on", "with", "and", "volume", "pitch", "from"],
    );
    // The `and` of `sounds "a" and "b"` is not one.
    let first = marks.iter().copied().find(|m| {
        !lit(body, *m, "and")
            || ["at", "with", "volume", "pitch"]
                .iter()
                .any(|w| lit(body, m + 1, w))
    })?;
    let said = body.get(..first)?;
    let sound = match crate::list_literals::split_items(said, env) {
        Some(all) => all,
        None => vec![expr(said, env)?],
    };
    if !sound
        .iter()
        .all(|e| Ty::Text.accepts(e.ty(env)) || e.ty(env) == Ty::List)
    {
        return None;
    }
    let mut out = PlaySound {
        sound,
        volume: None,
        pitch: None,
        to: None,
        at: None,
        category: "master",
        seed: None,
    };
    let mut k = first;
    while k < body.len() {
        let t = body.get(k)?;
        // `with`, `at`, `and` in front of `volume` and `pitch`.
        if t.is_lit("with")
            || t.is_lit("and")
            || (t.is_lit("at") && (lit(body, k + 1, "volume") || lit(body, k + 1, "pitch")))
        {
            k += 1;
            continue;
        }
        let kind = if t.is_lit("volume") {
            0
        } else if t.is_lit("pitch") {
            1
        } else if t.is_lit("to") || t.is_lit("for") {
            2
        } else if t.is_lit("at") || t.is_lit("on") || t.is_lit("from") {
            3
        } else {
            return None;
        };
        // The longest value that ends at a marker or at the end of the line.
        let mut ends: Vec<usize> = marks.iter().copied().filter(|m| *m > k + 1).collect();
        ends.push(body.len());
        let (end, value) = ends
            .into_iter()
            .rev()
            .find_map(|end| Some((end, expr(body.get(k + 1..end)?, env)?)))?;
        let slot = match kind {
            0 => &mut out.volume,
            1 => &mut out.pitch,
            2 => &mut out.to,
            _ => &mut out.at,
        };
        let fits = match kind {
            0 | 1 => Ty::Number.accepts(value.ty(env)),
            2 => matches!(value.ty(env), Ty::Player | Ty::Object | Ty::List),
            _ => matches!(value.ty(env), Ty::Location | Ty::Player | Ty::Object | Ty::List),
        };
        if !fits || slot.replace(value).is_some() {
            return None;
        }
        k = end;
    }
    Some(Effect::PlaySound(Box::new(out)))
}

/// `send {_p} title "a" with subtitle "b" for 2 seconds`, `send subtitle "x"
/// to player`, `send the action bar "x" to player`: put into the order
/// `send title "a" with subtitle "b" to <who> for 2 seconds`.
fn title(t: &[Tok], env: &Env) -> Option<Vec<Tok>> {
    let mut i = 1;
    if lit(t, i, "the") {
        i += 1;
    }
    // Who comes before the word `title`.
    let mut who: Vec<Tok> = Vec::new();
    let is_head = |k: usize| {
        lit(t, k, "title")
            || lit(t, k, "subtitle")
            || lit(t, k, "actionbar")
            || (lit(t, k, "action") && lit(t, k + 1, "bar"))
    };
    if !is_head(i) {
        let at = (i + 1..t.len().min(i + 8)).find(|k| is_head(*k))?;
        who = t.get(i..at)?.to_vec();
        let possessive = who.last().is_some_and(|x| x.is_lit("'s"));
        if possessive {
            who.pop();
        }
        if !matches!(expr(&who, env)?.ty(env), Ty::Player | Ty::Object | Ty::List) {
            return None;
        }
        i = at;
    }
    if lit(t, i, "action") || lit(t, i, "actionbar") {
        let after = i + if lit(t, i, "action") { 2 } else { 1 };
        let mut out = words("send action bar");
        out.extend(t.get(after..)?.iter().cloned());
        if !who.is_empty() {
            out.push(word("to"));
            out.extend(who);
        } else if top(&out, &["to"]).is_empty() {
            out.extend(words("to player"));
        }
        return (out != t).then_some(out);
    }
    let subtitle_only = lit(t, i, "subtitle");
    let body = t.get(i + 1..)?;
    // Where the clauses after the texts start.
    let marks = top(body, &["to", "for", "with", "fadein", "fade"]);
    let clause_at = marks
        .iter()
        .copied()
        .find(|m| {
            !(lit(body, *m, "with") && lit(body, m + 1, "subtitle"))
                && expr(body.get(..*m).unwrap_or_default(), env).is_some()
                || (lit(body, *m, "for") || lit(body, *m, "to"))
        })
        .unwrap_or(body.len());
    let texts = body.get(..clause_at)?;
    let mut tail = body.get(clause_at..)?.to_vec();
    let mut out = words("send title");
    if subtitle_only {
        out.push(Tok::Str(String::new()));
        out.extend(words("with subtitle"));
    }
    out.extend(texts.iter().cloned());
    if top(&tail, &["to"]).is_empty() {
        out.push(word("to"));
        if who.is_empty() {
            out.push(word("player"));
        } else {
            out.append(&mut who);
        }
    } else if !who.is_empty() {
        return None;
    }
    out.append(&mut tail);
    (out != t).then_some(out)
}

/// `set tab header of player to "x"`, `set player's tab list footer to "x"`.
fn tab_list(t: &[Tok]) -> Option<Vec<Tok>> {
    let to = *top(t, &["to"]).last()?;
    let mut head = t.get(1..to)?.to_vec();
    let mut value = t.get(to..)?.to_vec();
    // `... to "x" for player`
    if let Some(f) = top(&value, &["for"]).last().copied() {
        head.extend(value.drain(f..));
    }
    // `"a" and "b"`: two lines.
    if let [_, Tok::Str(a), and, Tok::Str(b)] = value.as_slice()
        && and.is_lit("and")
    {
        let both = Tok::Str(format!("{a}%nl%{b}"));
        value.truncate(1);
        value.push(both);
    }
    let part = head
        .iter()
        .find_map(|x| ["header", "footer"].into_iter().find(|w| x.is_lit(w)))?;
    if !head.iter().any(|x| x.is_lit("tab") || x.is_lit("tablist")) {
        return None;
    }
    let who: Vec<Tok> = head
        .iter()
        .filter(|x| {
            ![
                "the", "tab", "tablist", "list", "header", "footer", "of", "for", "'s",
            ]
            .iter()
            .any(|w| x.is_lit(w))
        })
        .cloned()
        .collect();
    let mut out = words(&format!("set tab list {part} of"));
    if who.is_empty() {
        return None;
    }
    out.extend(who);
    out.extend(value);
    (out != t).then_some(out)
}

/// `damage player by 2 hearts`: amounts are in hearts already.
fn hearts(t: &[Tok]) -> Option<Vec<Tok>> {
    if !(t.last()?.is_lit("heart") || t.last()?.is_lit("hearts")) {
        return None;
    }
    let by = *top(t, &["by"]).last()?;
    let mut out = t.get(..=by)?.to_vec();
    if lit(&out, 1, "the") {
        out.remove(1);
    }
    let amount = t.get(by + 1..t.len() - 1)?;
    if amount.is_empty() {
        return None;
    }
    out.extend(amount.iter().cloned());
    Some(out)
}

/// `replace all "a" and "b" with "c" in {x}`, `replace every ... in message`.
fn replace(t: &[Tok], env: &Env) -> Result<Option<Rewrite>, String> {
    let mut i = 1;
    let all = !lit(t, i, "first");
    if lit(t, i, "all") || lit(t, i, "every") || lit(t, i, "first") {
        i += 1;
    }
    let (Some(w), Some(n)) = (
        top(t, &["with"]).first().copied(),
        top(t, &["in"]).last().copied(),
    ) else {
        return Ok(None);
    };
    // `replace all A with B in C` or `replace all A in C with B`.
    let (needles, with, target) = if w < n {
        (t.get(i..w), t.get(w + 1..n), t.get(n + 1..))
    } else {
        (t.get(i..n), t.get(w + 1..), t.get(n + 1..w))
    };
    let (Some(needles), Some(with), Some(mut target)) = (needles, with, target) else {
        return Ok(None);
    };
    if lit(needles, 0, "regex") {
        return Ok(None);
    }
    let many: Vec<Vec<Tok>> = if expr(needles, env).is_some() {
        vec![needles.to_vec()]
    } else {
        needles
            .split(|x| x.is_lit("or") || x.is_lit("and") || x.is_lit(","))
            .filter(|p| !p.is_empty())
            .map(<[Tok]>::to_vec)
            .collect()
    };
    if lit(target, 0, "the") {
        target = target.get(1..).unwrap_or_default();
    }
    let message = matches!(target, [m] if m.is_lit("message"));
    let new_word = !lit(t, 1, "all") && !lit(t, 1, "first");
    if !message && many.len() < 2 && !new_word {
        return Ok(None);
    }
    if message {
        // The message of a chat event: set it to the changed text.
        let mut value = vec![word("message")];
        for needle in &many {
            let mut next = vec![Tok::Sym("(")];
            next.append(&mut value);
            next.extend(words(if all { "with all" } else { "with first" }));
            next.extend(needle.iter().cloned());
            next.extend(words("replaced with"));
            next.extend(with.iter().cloned());
            next.push(Tok::Sym(")"));
            value = next;
        }
        let mut line = words("set message to");
        line.append(&mut value);
        return Ok(Some(Rewrite::Line(line)));
    }
    let [Tok::Var(raw)] = target else {
        return Ok(None);
    };
    let var = crate::expr::parse_varref(raw, env)?;
    let mut out = Vec::new();
    for needle in &many {
        let (Some(from), Some(to)) = (expr(needle, env), expr(with, env)) else {
            return Ok(None);
        };
        out.push(Effect::Replace(var.clone(), from, to, all));
    }
    Ok(Some(Rewrite::Effects(out)))
}

/// `set player's metadata tag "a" to 1`, `delete metadata "a" of {_p}`: into
/// `metadata value "a" of <target>`.
fn metadata(t: &[Tok]) -> Option<Vec<Tok>> {
    let m = t.iter().position(|x| x.is_lit("metadata"))?;
    let tagged = lit(t, m + 1, "value") || lit(t, m + 1, "tag");
    let k = m + 1 + usize::from(tagged);
    let key = t.get(k).filter(|x| matches!(x, Tok::Str(_) | Tok::Var(_)))?;
    let named = |key: &Tok, target: &[Tok]| {
        let mut v = words("metadata value");
        v.push(key.clone());
        v.push(word("of"));
        v.extend(target.iter().cloned());
        v
    };
    let mut out;
    if m >= 2 && lit(t, m - 1, "'s") {
        // `<verb> <target>'s metadata "k" ...`
        out = t.get(..1)?.to_vec();
        out.extend(named(key, t.get(1..m - 1)?));
        out.extend(t.get(k + 1..)?.iter().cloned());
    } else if lit(t, k + 1, "of") {
        out = t.get(..m)?.to_vec();
        let end = (k + 2..t.len()).find(|i| lit(t, *i, "to")).unwrap_or(t.len());
        out.extend(named(key, t.get(k + 2..end)?));
        out.extend(t.get(end..)?.iter().cloned());
    } else {
        return None;
    }
    (out != t).then_some(out)
}

/// `set {_p}'s maximum health to 40` in the order `set max health of {_p} to 40`.
fn max_health(t: &[Tok]) -> Option<Vec<Tok>> {
    // `set maximum health of x to 40`
    if let Some(m) = (0..t.len()).find(|i| lit(t, *i, "maximum") && lit(t, i + 1, "health")) {
        let mut out = t.to_vec();
        *out.get_mut(m)? = word("max");
        return Some(max_health(&out).unwrap_or(out));
    }
    let h = t.windows(3).position(|w| {
        w[0].is_lit("'s") && (w[1].is_lit("max") || w[1].is_lit("maximum")) && w[2].is_lit("health")
    })?;
    let to = (h + 3..t.len()).find(|i| lit(t, *i, "to"))?;
    if to != h + 3 {
        return None;
    }
    let mut out = words("set max health of");
    out.extend(t.get(1..h)?.iter().cloned());
    out.extend(t.get(to..)?.iter().cloned());
    Some(out)
}

/// `teleport <who> to <player or entity>`.
fn teleport_to_player(t: &[Tok], env: &Env) -> Option<Effect> {
    let to = *top(t, &["to"]).first()?;
    // `executor` is the sender of the command, who may be the console.
    let who = expr(t.get(1..to)?, env).filter(|e| matches!(e.ty(env), Ty::Player | Ty::Object))?;
    let at = expr(t.get(to + 1..)?, env).filter(|e| e.ty(env) == Ty::Player)?;
    Some(Effect::TeleportTo(who, at))
}

/// `set the spawn point of <world> to x` as `set spawn of <world> to x`.
fn world_spawn(t: &[Tok], env: &Env) -> Option<Vec<Tok>> {
    let mut i = 1 + usize::from(lit(t, 1, "the"));
    if !lit(t, i, "spawn") {
        return None;
    }
    i += 1;
    let point = lit(t, i, "point") || lit(t, i, "location");
    i += usize::from(point);
    if !lit(t, i, "of") {
        return None;
    }
    // A player's spawn is the respawn location, not this.
    let to = *top(t, &["to"]).first()?;
    let world = expr(t.get(i + 1..to)?, env)?;
    if matches!(world.ty(env), Ty::Player | Ty::Number) {
        return None;
    }
    let mut out = words("set spawn");
    out.extend(t.get(i..)?.iter().cloned());
    (out != t).then_some(out)
}

pub(crate) fn parse_effect(t: &[Tok], env: &Env) -> Result<Option<Rewrite>, String> {
    let Some(Tok::Word(first)) = t.first() else {
        return Ok(None);
    };
    let first = first.to_ascii_lowercase();
    if matches!(
        first.as_str(),
        "set" | "delete" | "clear" | "reset" | "kill" | "add" | "remove"
    ) && let Some(line) = metadata(t)
    {
        return Ok(Some(Rewrite::Line(line)));
    }
    // `delete all dropped items`: the item entities.
    if matches!(first.as_str(), "delete" | "remove" | "kill")
        && let Some(d) = (1..t.len()).find(|i| lit(t, *i, "dropped") && lit(t, i + 1, "items"))
    {
        let mut line = t.to_vec();
        line.remove(d);
        return Ok(Some(Rewrite::Line(line)));
    }
    Ok(match first.as_str() {
        "add" | "remove" if max_health(t).is_some() => max_health(t).map(Rewrite::Line),
        "teleport" => teleport_to_player(t, env).map(|e| Rewrite::Effects(vec![e])),
        "send" => match title(t, env) {
            Some(line) => Some(Rewrite::Line(line)),
            None => send(t, env).map(Rewrite::Effects),
        },
        "message" => send(t, env).map(Rewrite::Effects),
        "broadcast" => broadcast(t, env).map(Rewrite::Effects),
        "play" => sound(t, env).map(|e| Rewrite::Effects(vec![e])),
        "damage" | "heal" => hearts(t).map(Rewrite::Line),
        "replace" => replace(t, env)?,
        "set" => {
            if let Some(line) = tab_list(t)
                .or_else(|| max_health(t))
                .or_else(|| world_spawn(t, env))
            {
                Some(Rewrite::Line(line))
            } else if lit(t, 1, "loop-block") && lit(t, 2, "to") {
                let mut line = words("set block at");
                line.extend(t.get(1..).unwrap_or_default().iter().cloned());
                Some(Rewrite::Line(line))
            } else {
                None
            }
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn line(s: &str) -> String {
        match parse_effect(&lex(s).unwrap(), &Env::default()).unwrap() {
            Some(Rewrite::Line(l)) => l
                .iter()
                .map(|t| match t {
                    Tok::Word(w) => w.clone(),
                    Tok::Str(s) => format!("\"{s}\""),
                    Tok::Num(n) => n.to_string(),
                    Tok::Sym(s) => (*s).into(),
                    Tok::Var(v) => format!("{{{v}}}"),
                })
                .collect::<Vec<_>>()
                .join(" "),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn title_orders() {
        assert_eq!(
            line("send {_p} title \"a\" with subtitle \"b\" for 2 seconds"),
            "send title \"a\" with subtitle \"b\" to {_p} for 2 seconds"
        );
        assert_eq!(
            line("send subtitle \"x\" to player"),
            "send title \"\" with subtitle \"x\" to player"
        );
        assert_eq!(
            line("send the action bar \"x\" to player"),
            "send action bar \"x\" to player"
        );
        assert_eq!(line("send title \"a\" to player"), "None");
    }

    #[test]
    fn hearts_word_is_optional() {
        assert_eq!(line("damage the player by 0.5 heart"), "damage player by 0.5");
    }
}
