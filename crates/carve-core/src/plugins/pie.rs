//! PumpkinPIE (<https://github.com/Rennex07/PumpkinPIE>, `docs/protocol.md`,
//! protocol 0): placeholders both ways.
//!
//! PumpkinPIE asks a plugin for its placeholders from inside its own message
//! handler. Asking it back from there stops the server for good, so while
//! Carve answers any request for placeholders it never asks PumpkinPIE, and it
//! never sends it a placeholder of its own.

use std::collections::{BTreeSet, HashSet};

use serde_json::{Value as Json, json};

use super::{PluginError, json_reply};
use crate::engine::Engine;
use crate::host::{Host, LogLevel};
use crate::placeholders::replace_all;
use crate::value::PlayerRef;

pub const PIE: &str = "PumpkinPIE";
/// PumpkinPIE's limit for one line of text.
const MAX_LINE: usize = 32 * 1024;
/// Ticks between two looks at whether PumpkinPIE still knows Carve.
const CHECK_TICKS: u64 = 200;

#[derive(Debug, Default)]
pub(crate) struct State {
    /// A request from another plugin is being answered.
    pub(super) answering: bool,
    /// Namespaces registered with PumpkinPIE.
    registered: BTreeSet<String>,
    next_check: u64,
    /// What was already logged.
    warned: HashSet<String>,
}

/// Whether PumpkinPIE lets a plugin register this namespace.
fn namespace_ok(s: &str) -> bool {
    !matches!(s, "" | "player" | "server" | "pie")
        && s.len() <= 128
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn namespace(id: &str) -> String {
    id.split_once('_').map_or(id, |(n, _)| n).to_ascii_lowercase()
}

impl Engine {
    /// `carve` and every prefix of an `on placeholder request for prefix`.
    fn own_namespaces(&self) -> BTreeSet<String> {
        let mut all = self.placeholder_prefixes();
        all.insert("carve".into());
        all.extend(self.plugins.pie.registered.iter().cloned());
        all
    }

    fn pie_warn(&mut self, text: String, host: &mut dyn Host) {
        if self.plugins.pie.warned.len() < 256 && self.plugins.pie.warned.insert(text.clone()) {
            host.log(LogLevel::Warn, &text);
        }
    }

    /// Whether a waiting `message` to PumpkinPIE would make it ask Carve back.
    pub(super) fn asks_carve_back(&self, message: &[u8]) -> bool {
        let Ok(m) = serde_json::from_slice::<Json>(message) else {
            return false;
        };
        let own = self.own_namespaces();
        if let Some(id) = m.get("id").and_then(Json::as_str)
            && own.contains(&namespace(id))
        {
            return true;
        }
        let lines = m.get("requests").and_then(Json::as_array);
        let texts = lines
            .into_iter()
            .flatten()
            .chain(std::iter::once(&m))
            .filter_map(|r| r.get("text").and_then(Json::as_str));
        let mut found = false;
        for text in texts {
            replace_all(text, |id| {
                found |= id.contains('_') && own.contains(&namespace(id));
                None
            });
        }
        found
    }

    fn pie_resolve(
        &mut self,
        text: &str,
        player: Option<&PlayerRef>,
        host: &mut dyn Host,
    ) -> Option<(String, bool)> {
        let mut request = json!({"op": "set_placeholders", "text": text});
        if let (Some(p), Some(o)) = (player, request.as_object_mut()) {
            // PumpkinPIE knows players by name only.
            o.insert("viewer".into(), p.name.clone().into());
        }
        let reply = self.plugin_ask(PIE, request.to_string().as_bytes(), host);
        match reply.and_then(|r| json_reply(&r).map_err(PluginError::Refused)) {
            Ok(v) => {
                let resolved = v.get("resolved")?;
                let out = resolved.get("text")?.as_str()?.to_string();
                let unresolved = resolved.get("unresolved").and_then(Json::as_array);
                Some((out, unresolved.is_some_and(|u| !u.is_empty())))
            }
            Err(PluginError::NotLoaded) => None,
            Err(PluginError::NoAnswer) => {
                self.pie_warn(format!("{PIE} did not answer in time"), host);
                None
            }
            Err(PluginError::Refused(why)) => {
                self.pie_warn(format!("{PIE}: {why}"), host);
                None
            }
        }
    }

    /// Ask PumpkinPIE for one placeholder Carve does not know.
    pub(crate) fn pie_value(
        &mut self,
        name: &str,
        player: Option<&PlayerRef>,
        host: &mut dyn Host,
    ) -> Option<String> {
        if self.plugins.pie.answering || !name.contains('_') || name.contains('%') || name.len() > 128 {
            return None;
        }
        if self.own_namespaces().contains(&namespace(name)) {
            return None;
        }
        let asked = format!("%{name}%");
        let (out, unresolved) = self.pie_resolve(&asked, player, host)?;
        (!unresolved && out != asked).then_some(out)
    }

    /// Fill what is left in `text` with one request to PumpkinPIE.
    pub(crate) fn pie_fill(
        &mut self,
        text: String,
        player: Option<&PlayerRef>,
        host: &mut dyn Host,
    ) -> String {
        if self.plugins.pie.answering || text.len() > MAX_LINE || !text.contains('%') {
            return text;
        }
        let own = self.own_namespaces();
        let mut foreign = false;
        // Carve's own stay out of the request, behind private use characters.
        let mut kept = Vec::new();
        let safe = replace_all(&text, |id| {
            if !id.contains('_') {
                return None;
            }
            if own.contains(&namespace(id)) {
                kept.push(format!("%{id}%"));
                return Some(format!("\u{E000}{}\u{E001}", kept.len() - 1));
            }
            foreign = true;
            None
        });
        if !foreign {
            return text;
        }
        let Some((mut out, _)) = self.pie_resolve(&safe, player, host) else {
            return text;
        };
        for (i, original) in kept.iter().enumerate() {
            out = out.replace(&format!("\u{E000}{i}\u{E001}"), original);
        }
        out
    }

    /// Tell PumpkinPIE which namespaces Carve answers. Called after every
    /// load of the scripts, and again when PumpkinPIE forgot them.
    pub fn pie_register(&mut self, host: &mut dyn Host) {
        self.plugins.missing.remove(PIE);
        // Drops what an earlier load registered.
        let reply = self.plugin_ask(PIE, br#"{"op":"unregister_expansion"}"#, host);
        self.plugins.pie.registered.clear();
        if reply == Err(PluginError::NotLoaded) {
            return;
        }
        let mut names = self.placeholder_prefixes();
        names.insert("carve".into());
        for ns in names {
            if !namespace_ok(&ns) {
                self.pie_warn(
                    format!(
                        "PumpkinPIE can't take the placeholder prefix \"{ns}\": only lower case \
                         letters and digits, not starting with a digit, and not player, server or pie"
                    ),
                    host,
                );
                continue;
            }
            // Listed so the check below can see that Carve is still known.
            let listed: &[&str] = if ns == "carve" { &["var"] } else { &[] };
            let request = json!({"op": "register_expansion", "namespace": ns, "placeholders": listed});
            let reply = self.plugin_ask(PIE, request.to_string().as_bytes(), host);
            match reply.and_then(|r| json_reply(&r).map_err(PluginError::Refused)) {
                Ok(_) => {
                    self.plugins.pie.registered.insert(ns);
                }
                Err(PluginError::NotLoaded) => return,
                Err(PluginError::NoAnswer) => return,
                Err(PluginError::Refused(why)) => self.pie_warn(format!("{PIE}: {why}"), host),
            }
        }
    }

    /// Call once per tick: registers again when PumpkinPIE started after Carve
    /// or was reloaded.
    pub fn pie_tick(&mut self, tick: u64, host: &mut dyn Host) {
        if tick < self.plugins.pie.next_check {
            return;
        }
        self.plugins.pie.next_check = tick + CHECK_TICKS;
        let request = br#"{"op":"get_registered_placeholders"}"#;
        let Ok(reply) = self.plugin_ask(PIE, request, host) else {
            return;
        };
        let Ok(v) = json_reply(&reply) else {
            return;
        };
        let list = v.pointer("/registered/placeholders").and_then(Json::as_array);
        let known = list.is_some_and(|l| {
            l.iter()
                .any(|p| p.get("namespace").and_then(Json::as_str) == Some("carve"))
        });
        if !known {
            self.pie_register(host);
        }
    }

    /// Carve is unloading.
    pub fn pie_unregister(&mut self, host: &mut dyn Host) {
        if !self.plugins.pie.registered.is_empty() {
            let _ = self.plugin_ask(PIE, br#"{"op":"unregister_expansion"}"#, host);
            self.plugins.pie.registered.clear();
        }
    }

    /// PumpkinPIE's `on_request`. `None`: the message is something else.
    pub fn pie_request(&mut self, message: &[u8], host: &mut dyn Host) -> Option<Vec<u8>> {
        let m: Json = serde_json::from_slice(message).ok()?;
        if m.get("op").and_then(Json::as_str) != Some("on_request") {
            return None;
        }
        let text = |k: &str| m.get(k).and_then(Json::as_str).unwrap_or_default();
        let (id, viewer) = (text("id"), text("viewer"));
        let player = (!viewer.is_empty())
            .then(|| {
                host.online_players()
                    .into_iter()
                    .find(|p| p.name.eq_ignore_ascii_case(viewer))
                    .or_else(|| {
                        self.known_players()
                            .iter()
                            .find(|p| p.name.eq_ignore_ascii_case(viewer))
                            .cloned()
                    })
            })
            .flatten();
        let value = if id.len() <= 512 && self.own_namespaces().contains(&namespace(id)) {
            let before = std::mem::replace(&mut self.plugins.pie.answering, true);
            let value = self.local_placeholder(id, player.as_ref(), host);
            self.plugins.pie.answering = before;
            value
        } else {
            None
        };
        let body = value.map_or_else(|| json!({}), |v| json!({"value": v}));
        Some(json!({"ok": true, "on_request": body}).to_string().into_bytes())
    }

    pub(crate) fn pie_answering(&self) -> bool {
        self.plugins.pie.answering
    }

    /// Run `f` as the answer to another plugin's request.
    pub(crate) fn answering<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.plugins.pie.answering, true);
        let r = f(self);
        self.plugins.pie.answering = before;
        r
    }
}
