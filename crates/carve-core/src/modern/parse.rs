//! Reading the syntax of this module. Effects are read before every other
//! effect parser, so `add server link ...` is not taken for a list change.

use super::{Check, Fx, KNOWN_LINKS, Label, ModernEv, Query, SkinSrc, Spawn, TickFlag};
use crate::compile::{Cond, Cx, Effect, Instr};
use crate::dialogs::{expr, find, literal, starts, valid_url};
use crate::expr::{Env, Expr};
use crate::lexer::Tok;

type Parsed = Result<Option<Fx>, String>;

const NO_LOCATOR: &str = "Pumpkin does not put players on the locator bar, so this would do nothing \
                          (waypoints work: show waypoint \"home\" at {_loc} to player)";
const NO_IMMOVABLE: &str = "the plugin API can't make a mannequin immovable";

/// The effect lines of this module. Returns true when the line was one.
pub(crate) fn effect(cx: &mut Cx, num: usize, toks: &[Tok]) -> bool {
    match parse(toks, &cx.env) {
        Ok(Some(fx)) => {
            cx.emit(Instr::Eff(Effect::Modern(Box::new(fx))), num);
        }
        Ok(None) => return false,
        Err(e) => cx.err(num, e),
    }
    true
}

fn skip<'a>(toks: &'a [Tok], words: &[&str]) -> &'a [Tok] {
    let n = toks
        .iter()
        .take_while(|t| words.iter().any(|w| t.is_lit(w)))
        .count();
    toks.get(n..).unwrap_or_default()
}

/// Split at the last of `words` outside brackets.
fn split_last<'a>(t: &'a [Tok], words: &[&str]) -> Option<(&'a [Tok], &'a [Tok])> {
    let at = words
        .iter()
        .filter_map(|w| {
            let mut from = 1;
            let mut last = None;
            while let Some(i) = find(t, from, &[w]) {
                last = Some(i);
                from = i + 1;
            }
            last
        })
        .max()?;
    Some((&t[..at], &t[at + 1..]))
}

fn label(t: &[Tok], env: &Env) -> Result<Label, String> {
    let t = skip(t, &["the", "a"]);
    let words: Option<Vec<String>> = t
        .iter()
        .map(|t| match t {
            Tok::Word(w) => Some(w.to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    if let Some(w) = words
        && let Some(i) = KNOWN_LINKS.iter().position(|k| *k == w.join(" "))
    {
        return Ok(Label::Known(i));
    }
    expr(t, env, "the link's name").map(Label::Text)
}

fn link_url(t: &[Tok], env: &Env) -> Result<Expr, String> {
    let url = expr(t, env, "the link")?;
    if let Some(u) = literal(&url)
        && !valid_url(&u)
    {
        return Err("a link must start with http:// or https:// and have no spaces".into());
    }
    Ok(url)
}

fn links(toks: &[Tok], env: &Env) -> Parsed {
    let after = |words: &[&str]| starts(toks, words).then(|| &toks[words.len()..]);
    if let Some(t) = after(&["add", "server", "link"]) {
        let at = find(t, 1, &["to"]).ok_or("use: add server link \"Name\" to \"https://...\"")?;
        let rest = &t[at + 1..];
        let (url, to) = match split_last(rest, &["for"]) {
            Some((u, p)) => (u, Some(expr(p, env, "the player")?)),
            None => (rest, None),
        };
        return Ok(Some(Fx::LinkAdd {
            label: label(&t[..at], env)?,
            url: link_url(url, env)?,
            to,
        }));
    }
    if let Some(t) = after(&["remove", "server", "link"]) {
        let (name, to) = match split_last(t, &["for", "from"]) {
            Some((n, p)) => (n, Some(expr(p, env, "the player")?)),
            None => (t, None),
        };
        return Ok(Some(Fx::LinkRemove {
            label: label(name, env)?,
            to,
        }));
    }
    for head in [
        &["clear", "all", "server", "links"][..],
        &["clear", "server", "links"],
    ] {
        if let Some(t) = after(head) {
            let to = match t.first() {
                None => None,
                Some(w) if w.is_lit("for") || w.is_lit("of") => Some(expr(&t[1..], env, "the player")?),
                Some(_) => return Err("use: clear server links [for player]".into()),
            };
            return Ok(Some(Fx::LinkClear(to)));
        }
    }
    Ok(None)
}

/// `red`, `dark blue` or a text.
fn color(t: &[Tok], env: &Env) -> Result<Expr, String> {
    let words: Option<Vec<&str>> = t
        .iter()
        .map(|t| match t {
            Tok::Word(w) => Some(w.as_str()),
            _ => None,
        })
        .collect();
    if let Some(w) = words {
        let name = w.join(" ");
        if crate::colors::name_rgb(&name).is_some() {
            return Ok(Expr::Text(vec![crate::expr::Part::Lit(name)]));
        }
    }
    let e = expr(t, env, "the color")?;
    if let Some(s) = literal(&e)
        && crate::colors::name_rgb(&s).is_none()
    {
        return Err(format!("'{s}' is not a color (use a color name or \"#rrggbb\")"));
    }
    Ok(e)
}

fn waypoints(toks: &[Tok], env: &Env) -> Parsed {
    if starts(toks, &["show", "waypoint"]) {
        let t = &toks[2..];
        let usage = "use: show waypoint \"home\" at {_loc} to player";
        let at = find(t, 1, &["at"]).ok_or(usage)?;
        let to = find(t, at + 2, &["to"])
            .or_else(|| find(t, at + 2, &["for"]))
            .ok_or(usage)?;
        let mut who = &t[to + 1..];
        let mut style = None;
        if let Some(i) = find(who, 1, &["with", "icon"]).or_else(|| find(who, 1, &["with", "style"])) {
            style = Some(expr(&who[i + 2..], env, "the icon")?);
            who = &who[..i];
        }
        let mut colour = None;
        let words = ["coloured", "colored"];
        if let Some((i, len)) = words
            .iter()
            .find_map(|w| find(who, 1, &[w]).map(|i| (i, 1)))
            .or_else(|| find(who, 1, &["with", "color"]).map(|i| (i, 2)))
            .or_else(|| find(who, 1, &["with", "colour"]).map(|i| (i, 2)))
        {
            colour = Some(color(&who[i + len..], env)?);
            who = &who[..i];
        }
        return Ok(Some(Fx::WaypointShow {
            name: expr(&t[..at], env, "the waypoint's name")?,
            at: expr(&t[at + 1..to], env, "the location")?,
            to: expr(who, env, "the player")?,
            color: colour,
            style,
        }));
    }
    if starts(toks, &["remove", "waypoint"]) {
        let (name, from) =
            split_last(&toks[2..], &["from", "for"]).ok_or("use: remove waypoint \"home\" from player")?;
        return Ok(Some(Fx::WaypointRemove {
            name: expr(name, env, "the waypoint's name")?,
            from: expr(from, env, "the player")?,
        }));
    }
    for head in [&["clear", "all", "waypoints"][..], &["clear", "waypoints"]] {
        if starts(toks, head) {
            let t = &toks[head.len()..];
            if !t.first().is_some_and(|w| w.is_lit("of") || w.is_lit("for")) {
                return Err("use: clear waypoints of player".into());
            }
            return Ok(Some(Fx::WaypointClear(expr(&t[1..], env, "the player")?)));
        }
    }
    Ok(None)
}

/// `with skin of x` and `skin of x` stand for x.
fn skin_value(t: &[Tok], env: &Env) -> Result<Expr, String> {
    let t = if starts(t, &["skin", "of"]) { &t[2..] } else { t };
    expr(t, env, "whose skin")
}

fn spawn(toks: &[Tok], env: &Env) -> Parsed {
    if !starts(toks, &["spawn"]) {
        return Ok(None);
    }
    let t = skip(&toks[1..], &["a", "an", "1"]);
    if !t.first().is_some_and(|w| w.is_lit("mannequin")) {
        return Ok(None);
    }
    let t = &t[1..];
    if t.iter().any(|w| w.is_lit("immovable")) {
        return Err(NO_IMMOVABLE.into());
    }
    // The clauses may come in any order.
    let clauses: [(&[&str], usize); 9] = [
        (&["named"], 0),
        (&["called"], 0),
        (&["with", "skin", "of"], 1),
        (&["with", "the", "skin", "of"], 1),
        (&["with", "description"], 2),
        (&["with", "pose"], 3),
        (&["at"], 4),
        (&["on"], 4),
        (&["above"], 4),
    ];
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for (words, slot) in clauses {
        if let Some(i) = find(t, 0, words) {
            found.push((i, words.len(), slot));
        }
    }
    // Nothing special: the plain spawn effect does it.
    if found.iter().all(|f| f.2 == 4) {
        return Ok(None);
    }
    found.sort_unstable();
    if found.first().is_some_and(|f| f.0 != 0) {
        return Err("use: spawn mannequin [named \"Shop\"] [with skin of \"Notch\"] at location".into());
    }
    let mut parts: [Option<&[Tok]>; 5] = [None; 5];
    for (n, &(i, len, slot)) in found.iter().enumerate() {
        let end = found.get(n + 1).map_or(t.len(), |f| f.0);
        if let Some(p) = parts.get_mut(slot) {
            *p = Some(t.get(i + len..end).unwrap_or_default());
        }
    }
    let opt = |p: Option<&[Tok]>, what: &str| p.map(|p| expr(p, env, what)).transpose();
    let at = match parts[4] {
        Some(a) => expr(a, env, "the location")?,
        None if env.no_player || env.in_function => {
            return Err("spawn needs 'at <location>' here, there is no player".into());
        }
        None => Expr::Player,
    };
    Ok(Some(Fx::Spawn(Spawn {
        name: opt(parts[0], "the name")?,
        skin: parts[1].map(|p| skin_value(p, env)).transpose()?,
        description: opt(parts[2], "the description")?,
        pose: parts[3].map(|p| pose(p, env)).transpose()?,
        at,
    })))
}

const POSES: [&str; 5] = ["standing", "crouching", "swimming", "fall_flying", "sleeping"];

/// A pose as a word or a text.
fn pose(t: &[Tok], env: &Env) -> Result<Expr, String> {
    let e = match t {
        [Tok::Word(w)] => Expr::Text(vec![crate::expr::Part::Lit(w.to_ascii_lowercase())]),
        [a, b] if a.is_lit("fall") && b.is_lit("flying") => {
            Expr::Text(vec![crate::expr::Part::Lit("fall_flying".into())])
        }
        _ => expr(t, env, "the pose")?,
    };
    if let Some(p) = literal(&e)
        && !POSES.contains(&p.as_str())
    {
        return Err(format!("'{p}' is not a mannequin pose ({})", POSES.join(", ")));
    }
    Ok(e)
}

/// `<property> of <entity>` or `<entity>'s <property>`.
fn property<'a>(t: &'a [Tok], names: &[&[&str]]) -> Option<(usize, &'a [Tok])> {
    for (n, name) in names.iter().enumerate() {
        let len = name.len();
        if starts(t, name) && t.get(len).is_some_and(|w| w.is_lit("of")) {
            return Some((n, &t[len + 1..]));
        }
        if t.len() > len + 1 && starts(&t[t.len() - len..], name) && t[t.len() - len - 1].is_lit("'s") {
            return Some((n, &t[..t.len() - len - 1]));
        }
    }
    None
}

const PROPS: [&[&str]; 6] = [
    &["skin"],
    &["mannequin", "description"],
    &["mannequin", "pose"],
    &["pose"],
    &["immovable"],
    &["locator", "bar", "range"],
];

fn changes(toks: &[Tok], env: &Env) -> Parsed {
    let (set, t) = if starts(toks, &["set"]) {
        (true, &toks[1..])
    } else if starts(toks, &["reset"]) {
        (false, &toks[1..])
    } else {
        return Ok(None);
    };
    let t = skip(t, &["the"]);
    let (target, value) = if set {
        match find(t, 1, &["to"]) {
            Some(i) => (&t[..i], Some(&t[i + 1..])),
            None => return Ok(None),
        }
    } else {
        (t, None)
    };
    let tick: [&[&str]; 5] = [
        &["server", "tick", "rate"],
        &["server", "'s", "tick", "rate"],
        &["tick", "rate", "of", "server"],
        &["tick", "rate", "of", "the", "server"],
        &["server", "tickrate"],
    ];
    if tick.iter().any(|w| w.len() == target.len() && starts(target, w)) {
        let rate = value.map(|v| expr(v, env, "the tick rate")).transpose()?;
        return Ok(Some(Fx::TickRate(rate)));
    }
    let Some((prop, of)) = property(target, &PROPS) else {
        return Ok(None);
    };
    match prop {
        4 => return Err(NO_IMMOVABLE.into()),
        5 => return Err(NO_LOCATOR.into()),
        _ => {}
    }
    let of = expr(of, env, "the mannequin")?;
    Ok(Some(match prop {
        0 => Fx::Skin {
            of,
            skin: match value {
                Some(v) => SkinSrc::From(skin_value(v, env)?),
                None => SkinSrc::Reset,
            },
        },
        1 => Fx::Description {
            of,
            text: value.map(|v| expr(v, env, "the description")).transpose()?,
        },
        _ => {
            let standing = [Tok::Word("standing".into())];
            Fx::Pose {
                of,
                pose: pose(value.unwrap_or(&standing), env)?,
            }
        }
    }))
}

fn server_state(toks: &[Tok]) -> Parsed {
    let Some(first) = toks.first() else {
        return Ok(None);
    };
    let rest = skip(&toks[1..], &["the"]);
    let is_server = rest.first().is_some_and(|t| t.is_lit("server"))
        && (rest.len() == 1 || (rest.len() == 2 && rest[1].is_lit("ticks")));
    if !is_server {
        return Ok(None);
    }
    if first.is_lit("freeze") {
        Ok(Some(Fx::Freeze(true)))
    } else if first.is_lit("unfreeze") {
        Ok(Some(Fx::Freeze(false)))
    } else if first.is_lit("step") || first.is_lit("sprint") {
        Err("the plugin API can't step or sprint the server".into())
    } else {
        Ok(None)
    }
}

fn cookies(toks: &[Tok], env: &Env) -> Parsed {
    if starts(toks, &["set", "cookie"]) {
        let t = &toks[2..];
        let usage = "use: set cookie \"key\" of player to \"value\"";
        let of = find(t, 1, &["of"]).ok_or(usage)?;
        let to = find(t, of + 2, &["to"]).ok_or(usage)?;
        return Ok(Some(Fx::CookieSet {
            key: expr(&t[..of], env, "the cookie key")?,
            who: expr(&t[of + 1..to], env, "the player")?,
            value: expr(&t[to + 1..], env, "the value")?,
        }));
    }
    if starts(toks, &["request", "cookie"]) {
        let (key, who) =
            split_last(&toks[2..], &["from", "of"]).ok_or("use: request cookie \"key\" from player")?;
        return Ok(Some(Fx::CookieRequest {
            key: expr(key, env, "the cookie key")?,
            who: expr(who, env, "the player")?,
        }));
    }
    Ok(None)
}

fn locator(toks: &[Tok]) -> Parsed {
    let hide_show = toks.first().is_some_and(|t| t.is_lit("hide") || t.is_lit("show"));
    if hide_show && find(toks, 1, &["locator", "bar"]).is_some() && !starts(toks, &["show", "waypoint"]) {
        return Err(NO_LOCATOR.into());
    }
    Ok(None)
}

fn parse(toks: &[Tok], env: &Env) -> Parsed {
    let Some(Tok::Word(first)) = toks.first() else {
        return Ok(None);
    };
    match first.to_ascii_lowercase().as_str() {
        "add" => links(toks, env),
        "remove" => Ok(links(toks, env)?.map_or_else(|| waypoints(toks, env), |f| Ok(Some(f)))?),
        "clear" => Ok(links(toks, env)?.map_or_else(|| waypoints(toks, env), |f| Ok(Some(f)))?),
        "show" => Ok(waypoints(toks, env)?.map_or_else(|| locator(toks), |f| Ok(Some(f)))?),
        "hide" => locator(toks),
        "spawn" => spawn(toks, env),
        "set" => Ok(cookies(toks, env)?.map_or_else(|| changes(toks, env), |f| Ok(Some(f)))?),
        "reset" => changes(toks, env),
        "request" => cookies(toks, env),
        "freeze" | "unfreeze" | "step" | "sprint" => server_state(toks),
        _ => Ok(None),
    }
}

/// `server is frozen`, `server isn't sprinting`.
pub(crate) fn parse_cond(toks: &[Tok]) -> Option<Cond> {
    let t = skip(toks, &["the"]);
    if !t.first()?.is_lit("server") {
        return None;
    }
    let (negate, at) = if t.get(1)?.is_lit("isn't") {
        (true, 2)
    } else if t.get(1)?.is_lit("is") {
        let not = t.get(2)?.is_lit("not");
        (not, 2 + usize::from(not))
    } else {
        return None;
    };
    if t.len() != at + 1 {
        return None;
    }
    let w = &t[at];
    let flag = if w.is_lit("frozen") {
        TickFlag::Frozen
    } else if w.is_lit("sprinting") {
        TickFlag::Sprinting
    } else if w.is_lit("stepping") {
        TickFlag::Stepping
    } else {
        return None;
    };
    Some(Cond::Modern(Box::new(Check { flag, negate })))
}

/// Conditions people will type that can't work, with the reason.
pub(crate) fn unsupported_cond(toks: &[Tok]) -> Option<&'static str> {
    if toks.iter().any(|t| t.is_lit("transferred")) {
        return Some("the plugin API can't tell whether a player came from a transfer");
    }
    find(toks, 0, &["locator", "bar"]).map(|_| NO_LOCATOR)
}

/// Is `word` (lowercase), followed by `rest`, an expression of this module?
pub(crate) fn is_expr_start(word: &str, rest: &[Tok], env: &Env) -> bool {
    let next = |w: &str| rest.first().is_some_and(|t| t.is_lit(w));
    match word {
        "head" | "skin" => next("of"),
        "clicked" => env.trigger_name == "'on entity click'" && next("mannequin"),
        "server" => {
            (next("tick") && rest.get(1).is_some_and(|t| t.is_lit("rate")))
                || next("tickrate")
                || (next("'s") && rest.get(1).is_some_and(|t| t.is_lit("tick")))
        }
        "tick" => starts(rest, &["rate", "of"]),
        "mannequin" => next("description"),
        "transfer" => env.modern == Some(ModernEv::Transfer) && (next("host") || next("port")),
        "cookie" => env.modern == Some(ModernEv::Cookie) && (next("key") || next("value")),
        "locator" => starts(rest, &["bar", "range"]),
        _ => false,
    }
}

/// The expression after `word`: how many more tokens it used, or a query that
/// takes one operand (`Err` of the inner result).
pub(crate) enum Head {
    /// A whole expression using this many tokens after the word.
    Whole(Query, usize),
    /// Skip this many tokens, then read one operand.
    Of(fn(Expr) -> Query, usize),
}

pub(crate) fn parse_expr_at(word: &str, rest: &[Tok]) -> Result<Head, String> {
    let next = |w: &str| rest.first().is_some_and(|t| t.is_lit(w));
    Ok(match word {
        "head" => Head::Of(Query::Head, 1),
        "clicked" => Head::Whole(Query::Clicked, 1),
        "skin" => Head::Of(Query::Skin, 1),
        "mannequin" => {
            if !rest.get(1).is_some_and(|t| t.is_lit("of")) {
                return Err("use 'mannequin description of <mannequin>'".into());
            }
            Head::Of(Query::Description, 2)
        }
        "server" => Head::Whole(
            Query::TickRate,
            if next("tickrate") {
                1
            } else if next("'s") {
                3
            } else {
                2
            },
        ),
        "tick" => {
            let n = if rest.get(2).is_some_and(|t| t.is_lit("the")) {
                4
            } else {
                3
            };
            if !rest.get(n - 1).is_some_and(|t| t.is_lit("server")) {
                return Err("use 'tick rate of server'".into());
            }
            Head::Whole(Query::TickRate, n)
        }
        "transfer" => Head::Whole(
            if next("port") {
                Query::TransferPort
            } else {
                Query::TransferHost
            },
            1,
        ),
        "cookie" => Head::Whole(
            if next("key") {
                Query::CookieKey
            } else {
                Query::CookieValue
            },
            1,
        ),
        _ => return Err(NO_LOCATOR.into()),
    })
}
