//! Conditions that need the whole line: lists of values (`x is set` for `a and
//! b`, `has permission "a" or "b"`), times of day, and the plain `true`.

use crate::compile::{Cond, Cx};
use crate::expr::{Expr, parse_expr};
use crate::lexer::Tok;

/// Longest condition and most `or` / `and` words that are tried as a list.
const MAX_TOKS: usize = 64;
const MAX_CUTS: usize = 20;

/// `true`, `false`, and `time in "world" is night`.
pub(crate) fn simple(cx: &Cx, toks: &[Tok]) -> Option<Cond> {
    if let [t] = toks {
        if t.is_lit("true") {
            return Some(Cond::All(Vec::new()));
        }
        if t.is_lit("false") {
            return Some(Cond::Any(Vec::new()));
        }
    }
    time_of_day(cx, toks)
}

/// `time [in <world>] is [not] day|dusk|night|dawn`, with Skript's periods.
fn time_of_day(cx: &Cx, toks: &[Tok]) -> Option<Cond> {
    if !toks.first()?.is_lit("time") {
        return None;
    }
    let (period, mut head) = toks.split_last()?;
    let (low, high) = [
        ("day", 0, 11999),
        ("dusk", 12000, 13799),
        ("night", 13800, 22199),
        ("dawn", 22200, 23999),
    ]
    .iter()
    .find(|p| period.is_lit(p.0))
    .map(|p| (f64::from(p.1), f64::from(p.2)))?;
    let negate = head.last()?.is_lit("not") || head.last()?.is_lit("isn't");
    if head.last()?.is_lit("not") {
        head = head.get(..head.len() - 1)?;
    }
    let (verb, value) = head.split_last()?;
    if !(verb.is_lit("is") || verb.is_lit("isn't")) {
        return None;
    }
    Some(Cond::Between {
        value: parse_expr(value, &cx.env).ok()?,
        low: Expr::Num(low),
        high: Expr::Num(high),
        negate,
    })
}

/// A condition written once for several values: `<before> a, b or c <after>`.
/// Negated, `a or b` means neither and `a and b` means not both, as in Skript;
/// `is set` is checked value by value.
pub(crate) fn list(cx: &Cx, toks: &[Tok]) -> Option<Cond> {
    if toks.len() > MAX_TOKS {
        return None;
    }
    let cuts = separators(toks);
    if cuts.is_empty() || cuts.len() > MAX_CUTS {
        return None;
    }
    // A run of separators `cuts[a..=b]` belongs to one list.
    for a in 0..cuts.len() {
        for b in (a..cuts.len()).rev() {
            let low = if a == 0 { 0 } else { cuts[a - 1].1 };
            let high = cuts.get(b + 1).map_or(toks.len(), |c| c.0);
            let run = &cuts[a..=b];
            if let Some(c) = list_at(cx, toks, run, low, high) {
                return Some(c);
            }
        }
    }
    None
}

/// Where each separator starts and ends (`, or` is one), and whether it is `or`.
fn separators(toks: &[Tok]) -> Vec<(usize, usize, bool)> {
    let mut depth = 0i32;
    let mut out: Vec<(usize, usize, bool)> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.is_lit("(") || t.is_lit("[") {
            depth += 1;
        } else if t.is_lit(")") || t.is_lit("]") {
            depth -= 1;
        } else if depth == 0 && (t.is_lit("or") || t.is_lit("and") || t.is_lit(",") || t.is_lit("nor")) {
            let or = t.is_lit("or") || t.is_lit("nor");
            match out.last_mut() {
                Some(last) if last.1 == i => {
                    last.1 = i + 1;
                    last.2 |= or;
                }
                _ => out.push((i, i + 1, or)),
            }
        }
    }
    out
}

fn list_at(cx: &Cx, toks: &[Tok], run: &[(usize, usize, bool)], low: usize, high: usize) -> Option<Cond> {
    let first_cut = run.first()?.0;
    let last_cut = run.last()?.1;
    let value = |t: &[Tok]| !t.is_empty() && parse_expr(t, &cx.env).is_ok();
    let mut middle = Vec::new();
    for pair in run.windows(2) {
        let part = toks.get(pair[0].1..pair[1].0)?;
        if !value(part) {
            return None;
        }
        middle.push(part);
    }
    let firsts: Vec<usize> = (low..first_cut).filter(|&s| value(&toks[s..first_cut])).collect();
    if firsts.is_empty() {
        return None;
    }
    let lasts: Vec<usize> = (last_cut + 1..=high)
        .filter(|&e| value(&toks[last_cut..e]))
        .collect();
    for &s in &firsts {
        for &e in &lasts {
            if s == 0 && e == toks.len() {
                continue;
            }
            let mut items = vec![&toks[s..first_cut]];
            items.extend(middle.iter().copied());
            items.push(&toks[last_cut..e]);
            let mut conds = Vec::new();
            for item in items {
                let mut line = toks[..s].to_vec();
                line.extend_from_slice(item);
                line.extend_from_slice(&toks[e..]);
                match cx.single_cond(&line) {
                    Some(c) => conds.push(c),
                    None => break,
                }
            }
            if conds.len() != run.len() + 1 {
                continue;
            }
            let mut any = run.iter().any(|c| c.2);
            let negated = toks[..s].iter().chain(&toks[e..]).any(|t| {
                ["not", "isn't", "doesn't", "don't", "aren't", "!="]
                    .iter()
                    .any(|w| t.is_lit(w))
            });
            if negated && !conds.iter().all(|c| matches!(c, Cond::IsSet(..))) {
                any = !any;
            }
            return Some(if any { Cond::Any(conds) } else { Cond::All(conds) });
        }
    }
    None
}
