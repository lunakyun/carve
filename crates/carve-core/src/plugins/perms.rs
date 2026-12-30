//! PumboPerms (<https://github.com/PumboMC/PumboPerms>, IPC name
//! `pumboperms`, protocol 1): groups, prefix and suffix, read only. Its
//! permissions need nothing here: `has permission` asks the server, which asks
//! PumboPerms.

use std::collections::HashMap;

use serde_json::{Value as Json, json};

use super::{PCond, PExpr, PluginError, json_reply, lit};
use crate::affixes::Affix;
use crate::compile::Cond;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, Ty, parse_expr, parse_sum_at};
use crate::host::Host;
use crate::lexer::Tok;
use crate::value::Value;

pub const PERMS: &str = "pumboperms";
/// How long an answer about a player is used again.
const CACHE_MS: u64 = 1_000;
const MAX_CACHED: usize = 512;

/// Where `player's prefix` comes from: the `prefixes:` line of `config.sk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrefixMode {
    #[default]
    Carve,
    PumboPerms,
    /// PumboPerms when it is installed, else Carve's own.
    Auto,
}

#[derive(Debug, Clone, Default)]
struct Info {
    rank: String,
    prefix: String,
    suffix: String,
    groups: Vec<String>,
}

impl Info {
    fn from(v: &Json) -> Info {
        let text = |k: &str| v.get(k).and_then(Json::as_str).unwrap_or_default().to_string();
        let groups = v.get("groups").and_then(Json::as_array);
        Info {
            rank: text("rank"),
            prefix: text("prefix"),
            suffix: text("suffix"),
            groups: groups
                .into_iter()
                .flatten()
                .filter_map(|g| g.as_str().map(str::to_string))
                .take(1000)
                .collect(),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct State {
    prefixes: PrefixMode,
    /// (uuid, world) -> (good until, answer)
    cache: HashMap<(String, String), (u64, Info)>,
}

/// `group of <player>`, `primary group of <player>`, `groups of <player>`.
pub(super) fn parse_word(
    toks: &[Tok],
    pos: usize,
    env: &Env,
    lw: &str,
) -> Result<Option<(Expr, usize)>, String> {
    let (at, list) = match lw {
        "group" => (pos, false),
        "groups" => (pos, true),
        "primary" if lit(toks, pos, "group") => (pos + 1, false),
        _ => return Ok(None),
    };
    if !lit(toks, at, "of") {
        return Ok(None);
    }
    let Ok((who, end)) = parse_sum_at(toks, at + 1, env) else {
        return Ok(None);
    };
    if !matches!(who.ty(env), Ty::Player | Ty::Object) {
        return Ok(None);
    }
    Ok(Some((Expr::Plugin(Box::new(PExpr::Groups(who, list))), end)))
}

/// `<player> (is|is not) in [the] [permission] group "name"`.
pub(super) fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let g = toks.iter().rposition(|t| t.is_lit("group"))?;
    let mut head = toks.get(..g)?;
    let mut drop_last = |w: &str| match head.split_last() {
        Some((last, rest)) if last.is_lit(w) => {
            head = rest;
            true
        }
        _ => false,
    };
    drop_last("permission");
    drop_last("the");
    if !drop_last("in") {
        return None;
    }
    let mut negate = drop_last("not");
    if drop_last("isn't") || drop_last("aren't") {
        negate = true;
    } else if !(drop_last("is") || drop_last("are")) {
        return None;
    }
    let who = parse_expr(head, env).ok()?;
    let group = parse_expr(toks.get(g + 1..)?, env).ok()?;
    if !matches!(who.ty(env), Ty::Player | Ty::Object) || !Ty::Text.accepts(group.ty(env)) {
        return None;
    }
    Some(Cond::Plugin(Box::new(PCond::InGroup(who, group, negate))))
}

impl Engine {
    /// The `prefixes:` setting of `config.sk`.
    pub fn set_prefix_mode(&mut self, mode: PrefixMode) {
        self.plugins.perms.prefixes = mode;
    }

    /// Whether Carve's own prefixes and suffixes are the ones players see.
    pub fn carve_affixes(&mut self, host: &mut dyn Host) -> bool {
        match self.plugins.perms.prefixes {
            PrefixMode::Carve => true,
            PrefixMode::PumboPerms => false,
            PrefixMode::Auto => self.perms_missing(host),
        }
    }

    fn perms_missing(&mut self, host: &mut dyn Host) -> bool {
        self.plugin_ask(PERMS, br#"{"op":"hello"}"#, host) == Err(PluginError::NotLoaded)
    }

    /// What PumboPerms says about a player. `Err` when it is not there; it
    /// refusing is warned once per line.
    fn perms_info(
        &mut self,
        uuid: &str,
        ex: &Exec,
        host: &mut dyn Host,
    ) -> Result<Option<Info>, PluginError> {
        let world = host
            .online_players()
            .into_iter()
            .find(|p| p.uuid == uuid)
            .and_then(|p| host.player_location(&p))
            .map_or_else(String::new, |l| l.3);
        let now = host.wall_clock_millis().max(0) as u64;
        let key = (uuid.to_string(), world);
        if let Some((until, info)) = self.plugins.perms.cache.get(&key)
            && now < *until
        {
            return Ok(Some(info.clone()));
        }
        let request = json!({"op": "info", "uuid": key.0, "world": key.1});
        let reply = self.plugin_ask(PERMS, request.to_string().as_bytes(), host);
        match reply.and_then(|r| json_reply(&r).map_err(PluginError::Refused)) {
            Ok(v) => {
                let info = Info::from(&v);
                let cache = &mut self.plugins.perms.cache;
                if cache.len() >= MAX_CACHED {
                    cache.clear();
                }
                cache.insert(key, (now + CACHE_MS, info.clone()));
                Ok(Some(info))
            }
            Err(PluginError::NotLoaded) => Err(PluginError::NotLoaded),
            Err(e) => {
                self.plugin_failed(PERMS, &e, ex, host);
                Ok(None)
            }
        }
    }

    /// The prefix or suffix from PumboPerms. `None`: Carve's own count.
    pub(crate) fn perms_affix(
        &mut self,
        which: Affix,
        uuid: &str,
        ex: &Exec,
        host: &mut dyn Host,
    ) -> Option<Value> {
        let mode = self.plugins.perms.prefixes;
        if mode == PrefixMode::Carve {
            return None;
        }
        match self.perms_info(uuid, ex, host) {
            Ok(Some(info)) => Some(Value::Text(match which {
                Affix::Prefix => info.prefix,
                Affix::Suffix => info.suffix,
            })),
            Ok(None) => Some(Value::None),
            Err(_) if mode == PrefixMode::Auto => None,
            Err(_) => Some(Value::None),
        }
    }

    /// Why a script can't set a prefix or suffix now.
    pub(crate) fn affix_locked(&mut self, host: &mut dyn Host) -> Result<(), String> {
        if self.carve_affixes(host) {
            return Ok(());
        }
        Err(
            "prefixes and suffixes come from PumboPerms here (config.sk, prefixes:), so a script \
             can only read them: change them with /pp"
                .into(),
        )
    }

    pub(super) fn perms_groups(
        &mut self,
        who: &Expr,
        list: bool,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let who = self.eval(who, ex, host)?;
        let info = match self.affix_owner(&who, host) {
            Some(uuid) => self.perms_info(&uuid, ex, host).ok().flatten(),
            None => None,
        };
        Ok(match info {
            Some(i) if list => Value::List(i.groups.into_iter().map(Value::Text).collect()),
            Some(i) if !i.rank.is_empty() => Value::Text(i.rank),
            _ if list => Value::List(Vec::new()),
            _ => Value::None,
        })
    }

    /// `None`: nobody can tell, so the condition is false either way.
    pub(super) fn perms_in_group(
        &mut self,
        who: &Expr,
        group: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<bool>, String> {
        let who = self.eval(who, ex, host)?;
        let group = self.text(group, ex, host)?;
        let Some(uuid) = self.affix_owner(&who, host) else {
            return Ok(None);
        };
        Ok(self.perms_info(&uuid, ex, host).ok().flatten().map(|i| {
            std::iter::once(&i.rank)
                .chain(&i.groups)
                .any(|g| g.eq_ignore_ascii_case(group.trim()))
        }))
    }
}
