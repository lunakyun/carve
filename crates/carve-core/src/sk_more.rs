//! More of the ways Skript scripts write an effect: `wait for 1 tick`,
//! `set {a} and {b} to 1`, an effect on a list of players, `format slot 3 of
//! player with ... to run ...`. Only tried when the line does not compile as
//! written, so nothing that already has a meaning changes.

use std::borrow::Cow;

use crate::blocks::Line;
use crate::compile::{Cond, Cx, Effect, Instr, LoopSrc};
use crate::list_ops::ListSrc;
use crate::gui::GuiFx;
use crate::expr::{BinOp, Env, Expr, P, LoopKind, Ty, parse_expr};
use crate::inventories::InvEff;
use crate::lexer::Tok;

/// Longest line that is tried in another way.
const MAX_TOKS: usize = 160;
/// The most variables of one `set {a}, {b} and {c} to x`.
const MAX_TARGETS: usize = 8;

fn lit(t: &[Tok], i: usize, w: &str) -> bool {
    t.get(i).is_some_and(|x| x.is_lit(w))
}

fn any(t: &[Tok], i: usize, ws: &[&str]) -> bool {
    ws.iter().any(|w| lit(t, i, w))
}

fn word(w: &str) -> Tok {
    Tok::Word(w.into())
}

fn words(ws: &str) -> Vec<Tok> {
    ws.split(' ').map(word).collect()
}

fn join(parts: &[&[Tok]]) -> Vec<Tok> {
    parts.iter().flat_map(|p| p.iter().cloned()).collect()
}

/// The first `w` outside brackets, from `from` on.
fn top(t: &[Tok], from: usize, ws: &[&str]) -> Option<usize> {
    let mut depth = 0i32;
    for (i, x) in t.iter().enumerate() {
        if x.is_lit("(") || x.is_lit("[") {
            depth += 1;
        } else if x.is_lit(")") || x.is_lit("]") {
            depth -= 1;
        } else if depth == 0 && i >= from && ws.iter().any(|w| x.is_lit(w)) {
            return Some(i);
        }
    }
    None
}

fn typed(t: &[Tok], env: &Env, want: &[Ty]) -> Option<Expr> {
    if t.is_empty() {
        return None;
    }
    let e = parse_expr(t, env).ok()?;
    (want.contains(&e.ty(env))).then_some(e)
}

/// Compile the line as these words. False (and nothing changed) if it fails.
fn try_line(cx: &mut Cx, num: usize, toks: Vec<Tok>) -> bool {
    let mark = cx.mark();
    cx.effect_line(num, "", toks);
    cx.keep_if_ok(mark)
}

/// Other words for one line: `wait for 1 tick`, `make server execute command`.
fn reworded(t: &[Tok], env: &Env) -> Option<Vec<Tok>> {
    let first = t.first()?;
    let rest = |i: usize| t.get(i..).unwrap_or_default();
    if first.is_lit("wait") || first.is_lit("halt") {
        let mut i = 1 + usize::from(lit(t, 1, "for"));
        let mut out = words("wait");
        // `wait a tick`
        if any(t, i, &["a", "an"]) {
            out.push(Tok::Num(1.0));
            i += 1;
        }
        out.extend_from_slice(rest(i));
        return (out != t).then_some(out);
    }
    // `make server execute command "x"`
    if (first.is_lit("make") || first.is_lit("let"))
        && any(t, 1, &["server", "console"])
        && lit(t, 2, "execute")
    {
        let i = 3 + usize::from(lit(t, 3, "command"));
        return Some(join(&[&words("execute console command"), rest(i)]));
    }
    // `set action bar of player to "x"`
    if first.is_lit("set") {
        let to = top(t, 1, &["to"])?;
        let head = t.get(1..to)?;
        let h = usize::from(lit(head, 0, "the"));
        let bar = if lit(head, h, "actionbar") {
            Some(h + 1)
        } else if lit(head, h, "action") && lit(head, h + 1, "bar") {
            Some(h + 2)
        } else {
            None
        };
        if let Some(b) = bar
            && lit(head, b, "of")
        {
            return Some(join(&[
                &words("send action bar"),
                rest(to + 1),
                &words("to"),
                head.get(b + 1..)?,
            ]));
        }
        // `set world of player to {w}`: the same place in that world.
        if lit(head, h, "world") && lit(head, h + 1, "of") {
            let who = head.get(h + 2..)?;
            typed(who, env, &[Ty::Player])?;
            let mut out = join(&[&words("teleport"), who, &words("to location")]);
            out.push(Tok::Sym("("));
            for (i, axis) in ["x-coordinate", "y-coordinate", "z-coordinate"]
                .into_iter()
                .enumerate()
            {
                if i > 0 {
                    out.push(Tok::Sym(","));
                }
                out.extend(words(&format!("{axis} of")));
                out.extend_from_slice(who);
            }
            out.push(Tok::Sym(","));
            out.extend_from_slice(rest(to + 1));
            out.push(Tok::Sym(")"));
            return Some(out);
        }
        return None;
    }
    // `send message "x"`, `message command sender "x"`
    if first.is_lit("send") && any(t, 1, &["message", "messages"]) {
        return Some(join(&[&words("send"), rest(2)]));
    }
    if (first.is_lit("message") || first.is_lit("send")) && lit(t, 1, "command") && lit(t, 2, "sender") {
        return Some(join(&[&words("send"), rest(3), &words("to sender")]));
    }
    // `make arg 1 invincible`
    if first.is_lit("make") && any(t, t.len().saturating_sub(1), &["invincible", "vincible"]) {
        let last = if t.last()?.is_lit("invincible") {
            "invulnerable"
        } else {
            "vulnerable"
        };
        return Some(join(&[t.get(..t.len() - 1)?, &words(last)]));
    }
    // `damage player's tool by 3`: an item wears, it has no health.
    if first.is_lit("damage") {
        let by = top(t, 2, &["by"])?;
        let item = t.get(1..by)?;
        typed(item, env, &[Ty::Item])?;
        let mut out = join(&[&words("set damage of"), item, &words("to damage of"), item]);
        out.push(Tok::Sym("+"));
        out.push(Tok::Sym("("));
        out.extend_from_slice(rest(by + 1));
        out.push(Tok::Sym(")"));
        return Some(out);
    }
    // `delete event-entity`, `clear all slimes`: entities go without dying.
    if (first.is_lit("delete") || first.is_lit("clear")) && !matches!(t.get(1), Some(Tok::Var(_))) {
        return Some(join(&[&words("despawn"), rest(1)]));
    }
    None
}

/// `apply [potion of] speed 2 without particles to X for 10 seconds`: a potion
/// effect value made without particles, then applied.
fn hidden_potion(t: &[Tok]) -> Option<Vec<Tok>> {
    if !(lit(t, 0, "apply") || lit(t, 0, "add")) {
        return None;
    }
    let w = (1..t.len()).find(|i| lit(t, *i, "without"))?;
    let mut n = 1 + usize::from(lit(t, w + n_any(t, w + 1), "particles"));
    if !any(t, w + n, &["particles", "particle", "icon", "icons"]) {
        return None;
    }
    n += 1;
    let mut line = t.to_vec();
    line.drain(w..w + n);
    let to = top(&line, 1, &["to", "on"])?;
    let dur = top(&line, to + 1, &["for"]);
    let effect = line.get(1..to)?;
    let who = line.get(to + 1..dur.unwrap_or(line.len()))?;
    // Where the duration goes in the value: after the effect's name.
    let (effect, early) = match top(effect, 0, &["for"]) {
        Some(f) => (effect.get(..f)?, effect.get(f..)),
        None => (effect, None),
    };
    let time = early.or_else(|| dur.and_then(|d| line.get(d..)));
    let mut out = words("apply");
    out.push(Tok::Sym("("));
    let e = usize::from(any(effect, 0, &["a", "an", "the"]));
    let ambient = lit(effect, e, "ambient");
    if ambient {
        out.push(word("ambient"));
    }
    let name = effect.get(e + usize::from(ambient)..)?;
    let name = match name {
        [a, b, rest @ ..] if a.is_lit("potion") && b.is_lit("of") => rest,
        _ => name,
    };
    out.extend(words("potion of"));
    out.extend_from_slice(name);
    out.extend(words("without particles"));
    out.extend_from_slice(time.unwrap_or_default());
    out.push(Tok::Sym(")"));
    out.push(word("to"));
    out.extend_from_slice(who);
    Some(out)
}

/// How many filler words (`any`) stand at `t[i..]`, counted from `without`.
fn n_any(t: &[Tok], i: usize) -> usize {
    1 + usize::from(lit(t, i, "any"))
}

/// `set {a}, {b} and {c} to 1`, `remove 1 from {a} and {b}`: one line each.
fn each_target(cx: &mut Cx, num: usize, t: &[Tok]) -> bool {
    let start = match t.first() {
        Some(f) if f.is_lit("set") => 1,
        Some(f) if f.is_lit("add") => match top(t, 1, &["to"]) {
            Some(i) => i + 1,
            None => return false,
        },
        Some(f) if f.is_lit("remove") => match top(t, 1, &["from"]) {
            Some(i) => i + 1,
            None => return false,
        },
        _ => return false,
    };
    let mut vars = Vec::new();
    let mut i = start;
    while let Some(v @ Tok::Var(_)) = t.get(i) {
        vars.push(v.clone());
        i += 1;
        let before = i;
        while any(t, i, &[",", "and"]) {
            i += 1;
        }
        if before == i {
            break;
        }
    }
    let ends = if start == 1 { lit(t, i, "to") } else { i == t.len() };
    if vars.len() < 2 || vars.len() > MAX_TARGETS || !ends {
        return false;
    }
    let mark = cx.mark();
    for v in vars {
        let line = join(&[t.get(..start).unwrap_or_default(), &[v], t.get(i..).unwrap_or_default()]);
        cx.effect_line(num, "", line);
    }
    cx.keep_if_ok(mark)
}

/// `remove 2 sticks from {_p}`: the variable holds a player or their inventory.
fn take_items(cx: &mut Cx, num: usize, t: &[Tok]) -> bool {
    if !lit(t, 0, "remove") {
        return false;
    }
    let Some(from) = top(t, 1, &["from"]) else {
        return false;
    };
    let Some(who @ [Tok::Var(_)]) = t.get(from + 1..) else {
        return false;
    };
    let item = t.get(1..from).and_then(|x| typed(x, &cx.env, &[Ty::Item]));
    let who = parse_expr(who, &cx.env).ok();
    let (Some(item), Some(who)) = (item, who) else {
        return false;
    };
    if matches!(&who, Expr::Var(v) if v.is_list()) {
        return false;
    }
    cx.emit(
        Instr::Eff(Effect::Inv(Box::new(InvEff::Remove { item, who }))),
        num,
    );
    true
}

/// Verbs whose effect on a list is the effect on each of its values.
const EACH: &[&str] = &[
    "apply", "clear", "close", "damage", "draw", "extinguish", "feed", "give", "heal", "hide", "ignite",
    "kick", "kill", "open", "play", "push", "reveal", "send", "show", "strike", "teleport",
];

/// `hide player from all players`, `give {_items::*} to player`: the effect
/// once for each value of the list.
fn each_value(cx: &mut Cx, num: usize, t: &[Tok]) -> bool {
    let Some(Tok::Word(first)) = t.first() else {
        return false;
    };
    let set = first.eq_ignore_ascii_case("set");
    if !(set || EACH.iter().any(|v| first.eq_ignore_ascii_case(v))) || t.iter().any(is_loop_word) {
        return false;
    }
    let players = |i: usize| {
        (lit(t, i, "all") && lit(t, i + 1, "players")) || (lit(t, i, "players") && any(t, i + 1, &["in", "where"]))
    };
    let mut found = None;
    for i in 1..t.len() {
        // `give argument to player` with a list argument.
        let argument = any(t, i, &["argument", "arguments", "arg", "args"]);
        // `set` only changes a property of players or several slots, never a
        // variable.
        let slots = set && lit(t, i, "integers") && i > 0 && lit(t, i - 1, "(");
        let start = slots || players(i) || (!set && (argument || lit(t, i, "all") || matches!(t.get(i), Some(Tok::Var(v)) if v.ends_with("::*"))));
        if !start {
            continue;
        }
        let span = (i + 1..=t.len()).rev().find_map(|j| {
            let part = t.get(i..j)?;
            // `all players where [...]` is read as a `loop` reads it.
            let src = if matches!(part, [a, p] if a.is_lit("all") && p.is_lit("players")) {
                LoopSrc::Players
            } else if crate::list_ops::looks_like_list_op(part, &cx.env) {
                LoopSrc::Items(crate::list_ops::parse_src_all(part, &cx.env, true).ok()?)
            } else {
                match typed(part, &cx.env, &[Ty::List])? {
                    Expr::Var(v) => LoopSrc::List(v),
                    e => LoopSrc::Items(ListSrc::One(e)),
                }
            };
            Some((i, j, src))
        });
        if span.is_some() {
            found = span;
            break;
        }
    }
    let Some((i, j, src)) = found else {
        return false;
    };
    if set && matches!(t.get(1), Some(Tok::Var(_))) {
        return false;
    }
    let line = join(&[
        t.get(..i).unwrap_or_default(),
        &words("loop-value"),
        t.get(j..).unwrap_or_default(),
    ]);
    let mark = cx.mark();
    cx.emit(Instr::LoopInit(src), num);
    let next = cx.emit(Instr::LoopNext(usize::MAX), num);
    cx.env.loops.push(LoopKind::List);
    cx.effect_line(num, "", line);
    cx.env.loops.pop();
    cx.emit(Instr::Jump(next), num);
    let end = cx.code.len();
    if let Some(Instr::LoopNext(to)) = cx.code.get_mut(next) {
        *to = end;
    }
    cx.keep_if_ok(mark)
}

fn is_loop_word(t: &Tok) -> bool {
    matches!(t, Tok::Word(w) if w.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("loop-")))
}

/// `format slot 3 of player with stone named "x" to close then run [...]`,
/// SkQuery's way to put a button into the chest a player has open.
fn format_slot(cx: &mut Cx, num: usize, t: &[Tok]) -> bool {
    if !(lit(t, 0, "format") || lit(t, 0, "make")) {
        return false;
    }
    let mut i = 1 + usize::from(any(t, 1, &["a", "an", "the"]));
    i += usize::from(lit(t, i, "gui"));
    if !any(t, i, &["slot", "slots"]) {
        return false;
    }
    let Some(of) = top(t, i + 1, &["of", "for"]) else {
        return false;
    };
    let number = [Ty::Number, Ty::List, Ty::Object];
    let Some(slot) = t.get(i + 1..of).and_then(|x| typed(x, &cx.env, &number)) else {
        return false;
    };
    let mut at = of;
    let (who, with) = loop {
        let Some(w) = top(t, at + 1, &["with"]) else {
            return false;
        };
        let players = [Ty::Player, Ty::List, Ty::Object];
        if let Some(who) = t.get(of + 1..w).and_then(|x| typed(x, &cx.env, &players)) {
            break (who, w);
        }
        at = w;
    };
    // Loop values and arguments are read now, not when the slot is clicked.
    let mut line = t.to_vec();
    let mut kept = Vec::new();
    for (k, tok) in line.iter_mut().enumerate().skip(with) {
        let now = is_loop_word(tok) || matches!(tok, Tok::Word(w) if w.to_ascii_lowercase().starts_with("arg-"));
        if now {
            let var = Tok::Var(format!("_carve_format{k}"));
            kept.push(join(&[&words("set"), &[var.clone()], &words("to"), &[tok.clone()]]));
            *tok = var;
        }
    }
    let item_of = |x: &[Tok], env: &Env| typed(x, env, &[Ty::Item, Ty::Object]);
    // The last `to` that leaves an item before it and an action after it.
    let mut ends = vec![line.len()];
    ends.extend((with + 1..line.len()).rev().filter(|k| lit(&line, *k, "to")));
    for end in ends {
        let Some(item) = line.get(with + 1..end).and_then(|x| item_of(x, &cx.env)) else {
            continue;
        };
        let mut after = line.get(end + 1..).unwrap_or_default();
        let mut only = None;
        if let [rest @ .., with, Tok::Str(kind), click] = after
            && with.is_lit("with")
            && click.is_lit("click")
        {
            only = Some(kind.to_ascii_lowercase());
            after = rest;
        }
        let Some(action) = Action::parse(after, end == line.len()) else {
            continue;
        };
        let mark = cx.mark();
        for set in &kept {
            cx.effect_line(num, "", set.clone());
        }
        let fx = GuiFx::Format {
            slot: slot.clone(),
            who: who.clone(),
            item,
            removable: action.removable,
            close: action.close,
            click: only,
        };
        cx.emit(Instr::Eff(Effect::Gui(Box::new(fx))), num);
        let jump = cx.emit(Instr::Jump(usize::MAX), num);
        if !action.run.is_empty() {
            let body = crate::gui::body_env(&cx.env, true);
            let env = std::mem::replace(&mut cx.env, body);
            cx.effect_line(num, "", action.run);
            cx.env = env;
        }
        cx.emit(Instr::Stop, num);
        let past = cx.code.len();
        if let Some(Instr::Jump(to)) = cx.code.get_mut(jump) {
            *to = past;
        }
        if cx.keep_if_ok(mark) {
            return true;
        }
    }
    false
}

/// What follows `to` in [`format_slot`].
struct Action {
    close: bool,
    removable: bool,
    run: Vec<Tok>,
}

impl Action {
    fn parse(t: &[Tok], none: bool) -> Option<Action> {
        let mut a = Action {
            close: false,
            removable: false,
            run: Vec::new(),
        };
        if none {
            return Some(a);
        }
        let text: Vec<String> = t
            .iter()
            .map(|x| match x {
                Tok::Word(w) => w.to_ascii_lowercase(),
                _ => String::new(),
            })
            .collect();
        match text.join(" ").as_str() {
            "be unstealable" | "be unmovable" | "do nothing" | "nothing" => return Some(a),
            "be stealable" | "be removable" | "be movable" | "allow stealing" => {
                a.removable = true;
                return Some(a);
            }
            _ => {}
        }
        let mut t = t;
        if lit(t, 0, "close") {
            a.close = true;
            t = t.get(1 + usize::from(lit(t, 1, "then"))..)?;
            if t.is_empty() {
                return Some(a);
            }
        }
        if !lit(t, 0, "run") {
            return None;
        }
        t = t.get(1..)?;
        t = t.get(usize::from(lit(t, 0, "function"))..)?;
        if t.first()?.is_lit("[") && t.last()?.is_lit("]") {
            t = t.get(1..t.len() - 1)?;
        }
        a.run = t.to_vec();
        (!a.run.is_empty()).then_some(a)
    }
}

/// `broadcast "x" to {_world}`, `broadcast "a" + arg-1`.
fn broadcast(t: &[Tok], env: &Env) -> Option<Vec<Tok>> {
    if !lit(t, 0, "broadcast") {
        return None;
    }
    let n = t.len();
    // The world a variable holds, by its name.
    if let [.., to, Tok::Var(v)] = t
        && to.is_lit("to")
        && !v.ends_with("::*")
    {
        let mut out = t.get(..n - 1)?.to_vec();
        out.push(word("world"));
        out.push(Tok::Str(format!("%{{{v}}}%")));
        return Some(out);
    }
    // Texts joined with `+`.
    let mut parts = Vec::new();
    let mut from = 1;
    while let Some(plus) = top(t, from, &["+"]) {
        parts.push(t.get(from..plus)?);
        from = plus + 1;
    }
    if parts.is_empty() || parts.len() > MAX_TARGETS {
        return None;
    }
    parts.push(t.get(from..)?);
    let text = [Ty::Text, Ty::Object];
    for p in &parts {
        typed(p, env, &text)?;
    }
    let mut out = words("broadcast concat");
    out.push(Tok::Sym("("));
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push(Tok::Sym(","));
        }
        out.extend_from_slice(p);
    }
    out.push(Tok::Sym(")"));
    Some(out)
}

/// An entity can't have its potion particles hidden: the effect is applied and
/// the line says what is different.
fn shown_potion(cx: &mut Cx, num: usize, t: &[Tok]) -> bool {
    if !(lit(t, 0, "apply")) {
        return false;
    }
    let Some(w) = top(t, 1, &["without"]) else {
        return false;
    };
    let n = 2 + usize::from(lit(t, w + 1, "any"));
    if !any(t, w + n - 1, &["particles", "particle"]) {
        return false;
    }
    let mut line = t.to_vec();
    line.drain(w..w + n);
    let name = 1 + usize::from(any(t, 1, &["a", "an", "the"]));
    let with_potion = !(lit(&line, name, "potion") || lit(&line, name, "ambient"));
    let mut tries = vec![line.clone()];
    if with_potion {
        let mut other = line;
        other.splice(name..name, words("potion of"));
        tries.push(other);
    }
    if tries.into_iter().any(|l| try_line(cx, num, l)) {
        cx.warn(num, "the particles of this potion effect are shown: only players' can be hidden");
        return true;
    }
    false
}

/// `event-item` of a click is the tool.
fn click_item(t: &[Tok], env: &Env) -> Option<Vec<Tok>> {
    let click = env.trigger_name.contains("click") && !env.trigger_name.contains("inventory");
    if !click || !t.iter().any(|x| x.is_lit("event-item")) {
        return None;
    }
    let tool = |x: &Tok| if x.is_lit("event-item") { word("tool") } else { x.clone() };
    Some(t.iter().map(tool).collect())
}

/// Words for the click types Carve gives.
fn click_name(t: &[Tok]) -> Option<&'static str> {
    let text: Vec<String> = t
        .iter()
        .map(|x| match x {
            Tok::Word(w) => w.to_ascii_lowercase(),
            Tok::Sym(s) => (*s).to_string(),
            _ => "?".into(),
        })
        .collect();
    Some(match text.join(" ").replace(" + ", " ").trim() {
        "lmb" | "left mouse button" | "left mouse" => "left",
        "rmb" | "right mouse button" | "right mouse" => "right",
        "shift lmb" | "shift left mouse button" => "shift left",
        "shift rmb" | "shift right mouse button" => "shift right",
        "mmb" | "middle mouse button" => "middle",
        _ => return None,
    })
}

const DIRECTIONS: &[&str] = &["north", "south", "east", "west", "up", "down"];

/// `click action is lmb`, `player's facing is east or west`.
fn compared(t: &[Tok]) -> Option<Vec<Tok>> {
    let is = top(t, 1, &["is", "isn't", "="])?;
    let not = lit(t, is + 1, "not");
    let head = t.get(..is)?;
    let value = t.get(is + 1 + usize::from(not)..)?;
    let verb = join(&[t.get(is..=is + usize::from(not))?]);
    if let [a, b] = head
        && a.is_lit("click")
        && (b.is_lit("action") || b.is_lit("type"))
    {
        let kind = Tok::Str(click_name(value)?.to_string());
        return Some(join(&[&words("click type"), &verb, &[kind]]));
    }
    if !head.iter().any(|x| x.is_lit("facing")) {
        return None;
    }
    let mut out = words("concat");
    out.push(Tok::Sym("("));
    out.extend_from_slice(head);
    out.push(Tok::Sym(")"));
    out.extend(verb);
    for (i, v) in value.iter().enumerate() {
        match v {
            Tok::Word(w) if i % 2 == 0 && DIRECTIONS.contains(&w.to_ascii_lowercase().as_str()) => {
                out.push(Tok::Str(w.to_ascii_lowercase()));
            }
            v if i % 2 == 1 && v.is_lit("or") => out.push(v.clone()),
            _ => return None,
        }
    }
    Some(out)
}

/// `block 2 blocks below event-block` is `block 2 below location of
/// event-block`; `clicked entity` is `event-entity`.
fn places(t: &[Tok], env: &Env) -> Option<Vec<Tok>> {
    let mut out = Vec::with_capacity(t.len());
    let mut i = 0;
    while let Some(x) = t.get(i) {
        if any(t, i, &["blocks", "block"])
            && i > 0
            && matches!(t.get(i - 1), Some(Tok::Num(_)))
            && any(t, i + 1, &["above", "below", "under", "infront", "in", "behind"])
        {
            i += 1;
            continue;
        }
        // `custom name of x` is its name.
        if x.is_lit("custom") && lit(t, i + 1, "name") && lit(t, i + 2, "of") {
            i += 1;
            continue;
        }
        if x.is_lit("head") && lit(t, i + 1, "of") && i > 0 && lit(t, i - 1, "with") {
            out.push(word("skull"));
        } else if x.is_lit("event-block") && i > 0 && any(t, i - 1, &["above", "below", "under", "infront", "behind", "of"])
            && i > 1
            && (matches!(t.get(i - 2), Some(Tok::Num(_))) || any(t, i - 2, &["block", "location", "infront"]))
        {
            out.extend(words("location of event-block"));
        } else if x.is_lit("clicked") && lit(t, i + 1, "entity") && env.trigger_name.contains("click") {
            out.push(word("event-entity"));
            i += 1;
        } else {
            out.push(x.clone());
        }
        i += 1;
    }
    (out != t).then_some(out)
}

/// SkBee's order: `register shaped recipe for X using ... with id "y"`.
fn recipe(t: &[Tok]) -> Option<Vec<Tok>> {
    if !lit(t, 0, "register") {
        return None;
    }
    let start = 1 + usize::from(lit(t, 1, "new"));
    let recipe = top(t, start, &["recipe"])?;
    if !lit(t, recipe + 1, "for") {
        return None;
    }
    let with = (recipe + 2..t.len()).find(|i| {
        lit(t, *i, "with") && lit(t, i + 1, "id") && matches!(t.get(i + 2), Some(Tok::Str(_)))
    })?;
    let mut out = join(&[
        &words("register"),
        t.get(start..=recipe)?,
        t.get(with + 2..=with + 2)?,
        t.get(recipe + 1..with)?,
        t.get(with + 3..)?,
    ]);
    for x in &mut out {
        if x.is_lit("cook") {
            *x = word("cooking");
        }
    }
    Some(out)
}

/// `play "x" to player` without the word `sound`.
fn play(t: &[Tok]) -> Option<Vec<Tok>> {
    (lit(t, 0, "play") && matches!(t.get(1), Some(Tok::Str(_))))
        .then(|| join(&[&words("play sound"), t.get(1..).unwrap_or_default()]))
}

/// The line in another way. False when none of them compiles.
pub(crate) fn effect(cx: &mut Cx, num: usize, toks: &[Tok]) -> bool {
    if toks.len() > MAX_TOKS {
        return false;
    }
    if let Some(line) = reworded(toks, &cx.env)
        && try_line(cx, num, line)
    {
        return true;
    }
    if let Some(line) = hidden_potion(toks)
        && try_line(cx, num, line)
    {
        return true;
    }
    if let Some(line) = broadcast(toks, &cx.env)
        && try_line(cx, num, line)
    {
        return true;
    }
    let others = [
        click_item(toks, &cx.env),
        places(toks, &cx.env),
        recipe(toks),
        play(toks),
    ];
    for line in others.into_iter().flatten() {
        if try_line(cx, num, line) {
            return true;
        }
    }
    if shown_potion(cx, num, toks) {
        return true;
    }
    format_slot(cx, num, toks) || each_target(cx, num, toks) || take_items(cx, num, toks) || each_value(cx, num, toks)
}

/// `x is in {list::*}`, `executor is not a op`: a condition in other words.
pub(crate) fn condition(cx: &Cx, t: &[Tok]) -> Option<Cond> {
    if t.len() > MAX_TOKS {
        return None;
    }
    // `"a" is in {list::*}` is `{list::*} contains "a"`.
    for i in 1..t.len() {
        if !lit(t, i, "in") || !matches!(t.get(i + 1..), Some([Tok::Var(v)]) if v.ends_with("::*")) {
            continue;
        }
        let (end, verb) = if lit(t, i - 1, "is") {
            (i - 1, "contains")
        } else if lit(t, i - 1, "isn't") {
            (i - 1, "doesn't contain")
        } else if i > 1 && lit(t, i - 1, "not") && lit(t, i - 2, "is") {
            (i - 2, "doesn't contain")
        } else {
            continue;
        };
        let line = join(&[t.get(i + 1..)?, &words(verb), t.get(..end)?]);
        return cx.parse_cond(&line);
    }
    if let Some(line) = click_item(t, &cx.env) {
        return cx.parse_cond(&line);
    }
    for line in [compared(t), places(t, &cx.env)].into_iter().flatten() {
        if let Some(c) = cx.parse_cond(&line) {
            return Some(c);
        }
    }
    // `player has enough space for x` is `player can hold x`.
    if let Some(f) = top(t, 2, &["for"])
        && lit(t, f - 1, "space")
    {
        let mut verb = f - 1 - usize::from(lit(t, f - 2, "enough"));
        if verb > 0 && any(t, verb - 1, &["has", "have"]) {
            verb -= 1;
            let negated = if lit(t, verb.wrapping_sub(1), "not") {
                Some(verb.wrapping_sub(2))
            } else {
                any(t, verb.wrapping_sub(1), &["doesn't", "don't"]).then(|| verb - 1)
            };
            let can = if negated.is_some() { "can't hold" } else { "can hold" };
            let line = join(&[t.get(..negated.unwrap_or(verb))?, &words(can), t.get(f + 1..)?]);
            return cx.parse_cond(&line);
        }
    }
    // `chat message` is `message`.
    if let Some(i) = (1..t.len()).find(|i| lit(t, *i, "message") && lit(t, i - 1, "chat")) {
        let mut line = t.to_vec();
        line.remove(i - 1);
        return cx.parse_cond(&line);
    }
    // `(wheat or carrots) contains event-block` is `event-block is wheat or carrots`.
    if lit(t, 0, "(")
        && let Some(c) = top(t, 1, &["contains", "contain"])
        && c > 2
        && lit(t, c - 1, ")")
    {
        let line = join(&[t.get(c + 1..)?, &words("is"), t.get(1..c - 1)?]);
        return cx.parse_cond(&line);
    }
    // `executor is not a op`
    let op = t.len().checked_sub(1)?;
    if lit(t, op, "op") && op > 0 && lit(t, op - 1, "a") {
        let mut line = t.to_vec();
        line.remove(op - 1);
        return cx.parse_cond(&line);
    }
    None
}

/// Event lines Skript writes in other ways. `None`: keep the trigger as it is.
fn trigger_heads(head: &str) -> Option<Vec<String>> {
    let lower = head.to_ascii_lowercase();
    if let Some(ev) = lower.strip_prefix("on ") {
        return matches!(ev.trim(), "player eat" | "player eating" | "eating")
            .then(|| vec!["on consume".to_string()]);
    }
    // The main world is the one whose time `at` and `every` watch.
    let (lower, main) = match [" in \"world\"", " in world \"world\""]
        .iter()
        .find_map(|w| lower.strip_suffix(w))
    {
        Some(l) => (l.to_string(), true),
        None => (lower, false),
    };
    if main && lower.starts_with("every ") {
        return Some(vec![lower]);
    }
    let rest = lower.strip_prefix("at ")?;
    let (times, real) = match rest.strip_suffix(" in real time") {
        Some(t) => (t, " in real time"),
        None => (rest, ""),
    };
    let times: Vec<&str> = times.split(" and ").collect();
    ((main || times.len() > 1) && times.len() <= MAX_TARGETS)
        .then(|| times.iter().map(|t| format!("at {}{real}", t.trim())).collect())
}

/// The triggers of a file with such lines rewritten; one with several times is
/// one trigger for each.
pub(crate) fn triggers(tree: &[Line]) -> Cow<'_, [Line]> {
    if tree.iter().all(|l| !l.opens_block() || trigger_heads(l.head()).is_none()) {
        return Cow::Borrowed(tree);
    }
    let mut out = Vec::new();
    for line in tree {
        match trigger_heads(line.head()).filter(|_| line.opens_block()) {
            Some(heads) => out.extend(heads.into_iter().map(|h| Line {
                num: line.num,
                text: format!("{h}:"),
                children: line.children.clone(),
            })),
            None => out.push(line.clone()),
        }
    }
    Cow::Owned(out)
}

impl P<'_> {
    /// `PI radians` as degrees, which the trigonometry functions take. Only
    /// where the sum goes on, so `rotate ... by 2 radians` keeps its words.
    pub(crate) fn angle_post(&mut self, e: Expr) -> Expr {
        let here = self.toks.get(self.pos).is_some_and(|t| t.is_lit("radians"));
        let goes_on = self
            .toks
            .get(self.pos + 1)
            .is_some_and(|t| [")", "*", "/", "+", "-"].iter().any(|s| t.is_lit(s)));
        if !here || !goes_on || e.ty(self.env) != Ty::Number {
            return e;
        }
        self.pos += 1;
        let degrees = Expr::Num(180.0 / std::f64::consts::PI);
        Expr::Bin(Box::new(e), BinOp::Mul, Box::new(degrees))
    }
}
