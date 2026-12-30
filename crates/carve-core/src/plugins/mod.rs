//! Other Pumpkin plugins, reached over plugin IPC: one file per plugin.
//!
//! A line that needs an answer waits for it, which is safe only for requests
//! the other plugin answers from its own data. Anything that may change the
//! world or fire events is queued ([`Host::plugin_send`]) and runs after the
//! script code has returned. A plugin that is not there is asked once and then
//! left alone for a few seconds.

pub mod auth;
mod general;
mod holograms;
pub mod perms;
mod pie;
mod skins;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value as Json;

use crate::compile::{Cond, Effect};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, Ty, parse_sum_at};
use crate::host::{Host, LogLevel};
use crate::lexer::Tok;
use crate::value::Value;

/// Largest message to or from a plugin, in bytes.
pub const MAX_MESSAGE: usize = 64 * 1024;
/// How long a plugin that did not answer at all is not asked again.
const MISSING_MS: u64 = 5_000;
/// How long a plugin that kept Carve waiting for nothing is not asked again:
/// every such wait stops the server for a moment.
const SILENT_MS: u64 = 30_000;
/// Most missing plugin names remembered (a script can make names up).
const MAX_MISSING: usize = 256;

/// Why a plugin gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginError {
    /// No plugin of that name is loaded.
    NotLoaded,
    /// It did not answer in time.
    NoAnswer,
    /// The plugin, or Carve, refused; the text says why.
    Refused(String),
}

#[derive(Debug, Default)]
pub(crate) struct State {
    /// Plugin name -> do not ask before this time.
    missing: HashMap<String, u64>,
    /// The same for plugins that did not answer in time.
    silent: HashMap<String, u64>,
    pie: pie::State,
    perms: perms::State,
    holograms: holograms::State,
    /// Script lines that already logged a warning.
    warned: HashSet<(Arc<str>, usize)>,
}

impl State {
    /// The scripts were loaded again.
    pub(crate) fn loaded(&mut self) {
        self.warned.clear();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PExpr {
    /// `reply of plugin %text% to %text%`
    Reply(Expr, Expr),
    /// `primary group of %player%`, or with `true` `groups of %player%`.
    Groups(Expr, bool),
    /// `lines of hologram %text%`
    HologramLines(Expr),
    /// `skin of %player%`
    Skin(Expr),
}

impl PExpr {
    pub fn ty(&self) -> Ty {
        match self {
            PExpr::Reply(..) | PExpr::Groups(_, false) | PExpr::Skin(_) => Ty::Text,
            PExpr::Groups(_, true) | PExpr::HologramLines(_) => Ty::List,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PCond {
    /// `%player% is in group %text%`; `true` when negated.
    InGroup(Expr, Expr, bool),
    /// `hologram %text% exists`
    HologramExists(Expr, bool),
    /// `%player% is logged in`
    LoggedIn(Expr, bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PEff {
    /// `send plugin message %text% to %text%`
    Send(Expr, Expr),
    /// Create, move or change the lines of a hologram.
    Hologram {
        name: Expr,
        at: Option<Expr>,
        lines: Option<Vec<Expr>>,
        create: bool,
    },
    HologramRemove(Expr),
    /// Set a player's skin, or reset it with `None`.
    Skin(Expr, Option<Expr>),
}

/// `%player%'s skin`.
pub(crate) fn skin(who: Expr) -> Expr {
    Expr::Plugin(Box::new(PExpr::Skin(who)))
}

/// `%player%'s group`, `%player%'s groups`.
pub(crate) fn groups(who: Expr, list: bool) -> Expr {
    Expr::Plugin(Box::new(PExpr::Groups(who, list)))
}

fn lit(toks: &[Tok], i: usize, w: &str) -> bool {
    toks.get(i).is_some_and(|t| t.is_lit(w))
}

/// Words that start one of these expressions. `pos` is the index after the
/// word `lw` (already lowercase). `None` when the words are not ours.
pub(crate) fn parse_word(
    toks: &[Tok],
    pos: usize,
    env: &Env,
    lw: &str,
) -> Result<Option<(Expr, usize)>, String> {
    if let Some(found) = general::parse_word(toks, pos, env, lw)? {
        return Ok(Some(found));
    }
    if let Some(found) = perms::parse_word(toks, pos, env, lw)? {
        return Ok(Some(found));
    }
    if let Some(found) = holograms::parse_word(toks, pos, env, lw)? {
        return Ok(Some(found));
    }
    skins::parse_word(toks, pos, env, lw)
}

pub(crate) fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    perms::parse_cond(toks, env)
        .or_else(|| holograms::parse_cond(toks, env))
        .or_else(|| auth::parse_cond(toks, env))
}

pub(crate) fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let found = match general::parse_effect(toks, env)? {
        Some(f) => Some(f),
        None => match holograms::parse_effect(toks, env)? {
            Some(f) => Some(f),
            None => skins::parse_effect(toks, env)?,
        },
    };
    Ok(found.map(|f| Effect::Plugin(Box::new(f))))
}

/// An expression of `ty` starting at `pos`.
fn typed(toks: &[Tok], pos: usize, env: &Env, ty: Ty, what: &str) -> Result<(Expr, usize), String> {
    let (e, end) = parse_sum_at(toks, pos, env)?;
    if !ty.accepts(e.ty(env)) {
        return Err(format!("{what} must be {}, got {}", ty.name(), e.ty(env).name()));
    }
    Ok((e, end))
}

/// A reply as a JSON object. `ok: false` and unreadable replies are errors.
pub(crate) fn json_reply(bytes: &[u8]) -> Result<Json, String> {
    let v: Json = serde_json::from_slice(bytes).map_err(|_| "unreadable reply".to_string())?;
    if !v.is_object() {
        return Err("unreadable reply".into());
    }
    if v.get("ok").and_then(Json::as_bool) == Some(false) {
        let why = v.get("error").and_then(Json::as_str).unwrap_or("refused");
        return Err(why.chars().take(200).collect());
    }
    Ok(v)
}

/// The error text of a `{"ok":false,"error":...}` reply.
pub fn refusal(bytes: &[u8]) -> Option<String> {
    let v: Json = serde_json::from_slice(bytes).ok()?;
    if v.get("ok").and_then(Json::as_bool) != Some(false) {
        return None;
    }
    let why = v.get("error").and_then(Json::as_str).unwrap_or("refused");
    Some(why.chars().filter(|c| !c.is_control()).take(200).collect())
}

impl Engine {
    /// Send `message` to `plugin` and wait for the answer.
    pub(crate) fn plugin_ask(
        &mut self,
        plugin: &str,
        message: &[u8],
        host: &mut dyn Host,
    ) -> Result<Vec<u8>, PluginError> {
        self.plugin_allowed(plugin, message)?;
        let now = host.wall_clock_millis().max(0) as u64;
        if self.plugins.missing.get(plugin).is_some_and(|until| now < *until) {
            return Err(PluginError::NotLoaded);
        }
        if self.plugins.silent.get(plugin).is_some_and(|until| now < *until) {
            return Err(PluginError::NoAnswer);
        }
        let reply = host.plugin_message(plugin, message);
        if reply == Err(PluginError::NoAnswer) {
            self.plugins.silent.insert(plugin.to_string(), now + SILENT_MS);
        } else {
            self.plugins.silent.remove(plugin);
        }
        match &reply {
            Err(PluginError::NotLoaded) => {
                if self.plugins.missing.len() >= MAX_MISSING {
                    self.plugins.missing.clear();
                }
                self.plugins.missing.insert(plugin.to_string(), now + MISSING_MS);
            }
            _ => {
                self.plugins.missing.remove(plugin);
            }
        }
        match reply {
            Ok(r) if r.len() > MAX_MESSAGE => {
                Err(PluginError::Refused("the reply is larger than 64 KiB".into()))
            }
            other => other,
        }
    }

    /// What may not be sent at all.
    fn plugin_allowed(&self, plugin: &str, message: &[u8]) -> Result<(), PluginError> {
        if plugin.eq_ignore_ascii_case("carve") {
            return Err(PluginError::Refused("Carve can't send messages to itself".into()));
        }
        if message.len() > MAX_MESSAGE {
            return Err(PluginError::Refused("the message is larger than 64 KiB".into()));
        }
        if plugin == pie::PIE && self.plugins.pie.answering {
            return Err(PluginError::Refused(
                "it can't be asked while Carve answers a request for placeholders".into(),
            ));
        }
        Ok(())
    }

    /// Log `text` once for the script line that is running.
    pub(crate) fn plugin_warn(&mut self, text: &str, ex: &Exec, host: &mut dyn Host) {
        let (file, line) = ex.at();
        if self.plugins.warned.len() < 4096 && self.plugins.warned.insert((file.clone(), line)) {
            host.log(LogLevel::Warn, &format!("{file}:{line}: {text}"));
        }
    }

    /// The warning for a request to `plugin` that failed.
    pub(crate) fn plugin_failed(&mut self, plugin: &str, e: &PluginError, ex: &Exec, host: &mut dyn Host) {
        let text = match e {
            PluginError::NotLoaded => format!("the plugin {plugin} is not loaded"),
            PluginError::NoAnswer => {
                format!(
                    "{plugin} did not answer in time; it is asked again in {} seconds",
                    SILENT_MS / 1000
                )
            }
            PluginError::Refused(why) => format!("{plugin}: {why}"),
        };
        self.plugin_warn(&text, ex, host);
    }

    pub(crate) fn plugin_value(
        &mut self,
        e: &PExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        self.charge(crate::engine::PLUGIN_COST)?;
        match e {
            PExpr::Reply(plugin, text) => self.general_reply(plugin, text, ex, host),
            PExpr::Groups(who, list) => self.perms_groups(who, *list, ex, host),
            PExpr::HologramLines(name) => self.hologram_lines(name, ex, host),
            PExpr::Skin(who) => self.skin_value(who, ex, host),
        }
    }

    pub(crate) fn plugin_check(
        &mut self,
        c: &PCond,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<bool, String> {
        self.charge(crate::engine::PLUGIN_COST)?;
        let (hit, negate) = match c {
            PCond::InGroup(who, group, negate) => (self.perms_in_group(who, group, ex, host)?, *negate),
            PCond::HologramExists(name, negate) => (self.hologram_exists(name, ex, host)?, *negate),
            PCond::LoggedIn(who, negate) => (self.logged_in(who, ex, host)?, *negate),
        };
        // A question nobody can answer is false, negated or not.
        Ok(hit.is_some_and(|h| h != negate))
    }

    pub(crate) fn plugin_effect(
        &mut self,
        f: &PEff,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        self.charge(crate::engine::PLUGIN_COST)?;
        match f {
            PEff::Send(message, plugin) => self.general_send(message, plugin, ex, host),
            PEff::Hologram {
                name,
                at,
                lines,
                create,
            } => self.hologram_change(name, at.as_ref(), lines.as_deref(), *create, ex, host),
            PEff::HologramRemove(name) => self.hologram_remove(name, ex, host),
            PEff::Skin(who, skin) => self.skin_change(who, skin.as_ref(), ex, host),
        }
    }
}
