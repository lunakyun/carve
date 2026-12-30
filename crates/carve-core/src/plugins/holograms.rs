//! SimpleHolograms (<https://github.com/Rennex07/SimpleHolograms>, `src/ipc.rs`):
//! `get`, `upsert` and `remove`.
//!
//! `get` reads its own list, so a line waits for it. `upsert` and `remove`
//! spawn and remove entities: they are queued and run after the script code.

use std::collections::HashSet;

use serde_json::{Value as Json, json};

use super::{PCond, PEff, PExpr, PluginError, json_reply, lit, typed};
use crate::compile::Cond;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, Ty, parse_expr};
use crate::host::Host;
use crate::lexer::Tok;
use crate::list_literals::split_items;
use crate::value::Value;

pub const HOLOGRAMS: &str = "SimpleHolograms";
/// Most lines one hologram gets from a script.
const MAX_LINES: usize = 100;

#[derive(Debug, Default)]
pub(crate) struct State {
    /// Created by a script, and the queued message may not have run yet.
    created: HashSet<String>,
}

/// `lines of hologram %text%`, `text of hologram %text%`.
pub(super) fn parse_word(
    toks: &[Tok],
    pos: usize,
    env: &Env,
    lw: &str,
) -> Result<Option<(Expr, usize)>, String> {
    if !(lw == "lines" || lw == "text") || !lit(toks, pos, "of") || !lit(toks, pos + 1, "hologram") {
        return Ok(None);
    }
    let (name, end) = typed(toks, pos + 2, env, Ty::Text, "the hologram name")?;
    Ok(Some((Expr::Plugin(Box::new(PExpr::HologramLines(name))), end)))
}

fn text(toks: &[Tok], env: &Env) -> Result<Expr, String> {
    let e = parse_expr(toks, env)?;
    if !Ty::Text.accepts(e.ty(env)) {
        return Err(format!(
            "the hologram name must be text, got {}",
            e.ty(env).name()
        ));
    }
    Ok(e)
}

/// `[the] hologram %text% (exists|does not exist)`.
pub(super) fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let at = usize::from(lit(toks, 0, "the"));
    if !lit(toks, at, "hologram") {
        return None;
    }
    let mut rest = toks.get(at + 1..)?;
    let mut ends = |words: &[&str]| {
        let n = rest.len().checked_sub(words.len())?;
        let hit = rest.get(n..)?.iter().zip(words).all(|(t, w)| t.is_lit(w));
        hit.then(|| rest = rest.get(..n).unwrap_or_default())
    };
    let negate = if ends(&["does", "not", "exist"]).is_some() || ends(&["doesn't", "exist"]).is_some() {
        true
    } else if ends(&["exists"]).is_some() || ends(&["does", "exist"]).is_some() {
        false
    } else {
        return None;
    };
    let name = text(rest, env).ok()?;
    Some(Cond::Plugin(Box::new(PCond::HologramExists(name, negate))))
}

/// The first of `words` after which both sides read.
fn split<'a>(toks: &'a [Tok], words: &[&str]) -> impl Iterator<Item = (&'a [Tok], &'a [Tok])> {
    toks.iter()
        .enumerate()
        .filter(|(_, t)| words.iter().any(|w| t.is_lit(w)))
        .map(|(i, _)| {
            (
                toks.get(..i).unwrap_or_default(),
                toks.get(i + 1..).unwrap_or_default(),
            )
        })
}

fn location(toks: &[Tok], env: &Env) -> Result<Expr, String> {
    let e = parse_expr(toks, env)?;
    // A player stands for where they are.
    if !Ty::Location.accepts(e.ty(env)) && e.ty(env) != Ty::Player {
        return Err(format!("a hologram goes to a location, got {}", e.ty(env).name()));
    }
    Ok(e)
}

fn lines(toks: &[Tok], env: &Env) -> Result<Vec<Expr>, String> {
    split_items(toks, env).ok_or_else(|| "can't read the hologram lines".to_string())
}

/// `create [a] [new] hologram %text% at %location% [with (text|lines) %texts%]`,
/// `set (lines|text) of hologram %text% to %texts%`,
/// `move hologram %text% to %location%`, `(delete|remove) hologram %text%`.
pub(super) fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<PEff>, String> {
    let skip = |mut i: usize, words: &[&str]| {
        for w in words {
            i += usize::from(lit(toks, i, w));
        }
        i
    };
    let after = |i: usize| toks.get(i..).unwrap_or_default();
    let verb = |w: &str| lit(toks, 0, w);
    let mut error = "can't read this hologram line".to_string();
    if verb("create") {
        let at = skip(1, &["a", "new"]);
        if !lit(toks, at, "hologram") {
            return Ok(None);
        }
        for (name, rest) in split(after(at + 1), &["at"]) {
            let mut parts = split(rest, &["with"]);
            let (place, with) = match parts.next() {
                Some((place, with)) => {
                    let n = usize::from(with.first().is_some_and(|t| t.is_lit("text")))
                        + usize::from(with.first().is_some_and(|t| t.is_lit("lines")))
                        + usize::from(with.first().is_some_and(|t| t.is_lit("line")));
                    (place, Some(with.get(n..).unwrap_or_default()))
                }
                None => (rest, None),
            };
            let read = || {
                Ok::<_, String>(PEff::Hologram {
                    name: text(name, env)?,
                    at: Some(location(place, env)?),
                    lines: with.map(|w| lines(w, env)).transpose()?,
                    create: true,
                })
            };
            match read() {
                Ok(f) => return Ok(Some(f)),
                Err(e) => error = e,
            }
        }
        return Err(format!(
            "{error} (use: create hologram \"name\" at player with lines \"a\" and \"b\")"
        ));
    }
    if verb("move") {
        let at = skip(1, &["the"]);
        if !lit(toks, at, "hologram") {
            return Ok(None);
        }
        for (name, place) in split(after(at + 1), &["to"]) {
            match (text(name, env), location(place, env)) {
                (Ok(name), Ok(place)) => {
                    return Ok(Some(PEff::Hologram {
                        name,
                        at: Some(place),
                        lines: None,
                        create: false,
                    }));
                }
                (Err(e), _) | (_, Err(e)) => error = e,
            }
        }
        return Err(error);
    }
    if verb("set") {
        let at = skip(1, &["the"]);
        if !(lit(toks, at, "lines") || lit(toks, at, "text"))
            || !lit(toks, at + 1, "of")
            || !lit(toks, at + 2, "hologram")
        {
            return Ok(None);
        }
        for (name, value) in split(after(at + 3), &["to"]) {
            match (text(name, env), lines(value, env)) {
                (Ok(name), Ok(value)) => {
                    return Ok(Some(PEff::Hologram {
                        name,
                        at: None,
                        lines: Some(value),
                        create: false,
                    }));
                }
                (Err(e), _) | (_, Err(e)) => error = e,
            }
        }
        return Err(error);
    }
    if verb("delete") || verb("remove") {
        let at = skip(1, &["the"]);
        // `remove "hologram" from {list::*}` is not this.
        if !lit(toks, at, "hologram") || toks.iter().any(|t| t.is_lit("from")) {
            return Ok(None);
        }
        return Ok(Some(PEff::HologramRemove(text(after(at + 1), env)?)));
    }
    Ok(None)
}

impl Engine {
    /// The reply of `get`; `Err` when nobody can tell.
    fn hologram(&mut self, name: &str, ex: &Exec, host: &mut dyn Host) -> Result<Json, PluginError> {
        let request = json!({"op": "get", "name": name});
        let reply = self.plugin_ask(HOLOGRAMS, request.to_string().as_bytes(), host);
        let v = reply.and_then(|r| json_reply(&r).map_err(PluginError::Refused));
        if let Err(e @ PluginError::Refused(_)) = &v {
            self.plugin_failed(HOLOGRAMS, e, ex, host);
        }
        v
    }

    pub(super) fn hologram_lines(
        &mut self,
        name: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let name = self.text(name, ex, host)?;
        let lines = self.hologram(&name, ex, host).ok();
        let lines = lines.as_ref().and_then(|v| v.get("lines")?.as_array());
        Ok(Value::List(
            lines
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().map(|s| Value::Text(s.to_string())))
                .collect(),
        ))
    }

    pub(super) fn hologram_exists(
        &mut self,
        name: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<bool>, String> {
        let name = self.text(name, ex, host)?;
        let v = self.hologram(&name, ex, host).ok();
        Ok(v.and_then(|v| v.get("exists")?.as_bool()))
    }

    /// `false` when a line about an existing hologram has none to change. A
    /// missing plugin is warned here.
    fn hologram_there(&mut self, name: &str, ex: &Exec, host: &mut dyn Host) -> Option<bool> {
        match self.hologram(name, ex, host) {
            Ok(v) => {
                let exists = v.get("exists").and_then(Json::as_bool) == Some(true);
                let key = name.to_lowercase();
                if exists {
                    self.plugins.holograms.created.remove(&key);
                }
                Some(exists || self.plugins.holograms.created.contains(&key))
            }
            Err(e) => {
                if e == PluginError::NotLoaded {
                    self.plugin_failed(HOLOGRAMS, &e, ex, host);
                }
                None
            }
        }
    }

    pub(super) fn hologram_change(
        &mut self,
        name: &Expr,
        at: Option<&Expr>,
        lines: Option<&[Expr]>,
        create: bool,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let name = self.text(name, ex, host)?;
        let name = name.trim();
        if name.is_empty() {
            return Err("a hologram needs a name".into());
        }
        let mut message = json!({"op": "upsert", "name": name});
        let Some(o) = message.as_object_mut() else {
            return Ok(());
        };
        if let Some(at) = at {
            let (x, y, z, world, rot) = match self.eval(at, ex, host)? {
                Value::Location {
                    x, y, z, world, rot, ..
                } => (x, y, z, world, rot),
                Value::Player(p) => match host.player_location(&p) {
                    Some((x, y, z, w)) => (x, y, z, Some(w), None),
                    None => return Ok(()),
                },
                _ => return Ok(()),
            };
            let world = world
                .or_else(|| {
                    let p = ex.ctx.player.clone()?;
                    host.player_location(&p).map(|l| l.3)
                })
                .unwrap_or_else(|| "world".into());
            o.insert("world".into(), world.into());
            o.insert("x".into(), x.into());
            o.insert("y".into(), y.into());
            o.insert("z".into(), z.into());
            if let Some((yaw, pitch)) = rot {
                o.insert("yaw".into(), yaw.into());
                o.insert("pitch".into(), pitch.into());
            }
        }
        if let Some(lines) = lines {
            let mut out: Vec<Json> = Vec::new();
            for v in self.many(lines, ex, host)? {
                // A function or `lines of hologram` gives a list of its own.
                let items = match v {
                    Value::List(all) => all,
                    one => vec![one],
                };
                for item in items.into_iter().take(MAX_LINES.saturating_sub(out.len())) {
                    let mut s = String::new();
                    item.push_to(&mut s);
                    out.push(crate::colors::colorize(&s).into());
                }
            }
            o.insert("lines".into(), out.into());
        }
        let message = message.to_string().into_bytes();
        if let Err(e) = self.plugin_allowed(HOLOGRAMS, &message) {
            self.plugin_failed(HOLOGRAMS, &e, ex, host);
            return Ok(());
        }
        match self.hologram_there(name, ex, host) {
            None => {}
            Some(false) if !create => {
                self.plugin_warn(&format!("there is no hologram named '{name}'"), ex, host);
            }
            Some(_) => {
                if create && self.plugins.holograms.created.len() < 1024 {
                    self.plugins.holograms.created.insert(name.to_lowercase());
                }
                host.plugin_send(HOLOGRAMS, message);
            }
        }
        Ok(())
    }

    pub(super) fn hologram_remove(
        &mut self,
        name: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let name = self.text(name, ex, host)?;
        let name = name.trim();
        // Removing what isn't there is nothing, as `delete` is elsewhere.
        if self.hologram_there(name, ex, host) == Some(true) {
            self.plugins.holograms.created.remove(&name.to_lowercase());
            let message = json!({"op": "remove", "name": name});
            host.plugin_send(HOLOGRAMS, message.to_string().into_bytes());
        }
        Ok(())
    }
}
