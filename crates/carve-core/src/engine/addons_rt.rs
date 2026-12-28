//! Running addon syntax and taking the addons' messages (see `addons`).

use serde_json::{Map, Value as Json, json};

use super::{Engine, EventCtx, Exec};
use crate::addons::{self, Call, Kind};
use crate::compile::{Effect, EventKind};
use crate::expr::Expr;
use crate::host::{AddonStart, Host, LogLevel};
use crate::value::{PlayerRef, Value};

/// What a message from an addon did.
#[derive(Debug, Default)]
pub struct AddonOutcome {
    /// The bytes to answer with.
    pub reply: Vec<u8>,
    /// The syntax changed: the scripts need a reload.
    pub reload: bool,
    pub log: Vec<(LogLevel, String)>,
}

impl Engine {
    /// The message for one use of addon syntax, as JSON bytes.
    fn addon_request(
        &mut self,
        verb: &str,
        call: &Call,
        value: Option<&Expr>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Vec<u8>, String> {
        let mut args = Vec::with_capacity(call.args.len());
        let mut named = Map::new();
        for (i, arg) in call.args.iter().enumerate() {
            let v = match arg {
                Some(e) => addons::to_json(&self.eval(e, ex, host)?),
                None => Json::Null,
            };
            if let Some(name) = call.names.get(i) {
                named.insert(name.clone(), v.clone());
            }
            args.push(v);
        }
        let player = ex.ctx.player.as_ref().map_or(Json::Null, addons::player_json);
        let event = ex.kind.map_or(Json::Null, |k| json!(format!("on {}", k.name())));
        let mut msg = json!({
            "carve": addons::PROTOCOL, "type": verb, "id": &*call.id, "pattern": call.pattern,
            "args": args, "named": named, "player": player, "event": event,
        });
        if let Some(e) = value {
            let v = addons::to_json(&self.eval(e, ex, host)?);
            if let Some(o) = msg.as_object_mut() {
                o.insert("value".into(), v);
            }
        }
        let bytes = msg.to_string().into_bytes();
        if bytes.len() > addons::MAX_MESSAGE_BYTES {
            return Err(format!(
                "too much data for addon {} (more than {} bytes)",
                call.addon,
                addons::MAX_MESSAGE_BYTES
            ));
        }
        Ok(bytes)
    }

    /// Ask an addon right now (expressions and conditions).
    fn addon_ask(
        &mut self,
        verb: &str,
        call: &Call,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        self.charge(ADDON_COST)?;
        let msg = self.addon_request(verb, call, None, ex, host)?;
        let reply = host.addon_call(&call.addon, &msg)?;
        addons::reply_value(&reply).map_err(|e| format!("addon {}: {e}", call.addon))
    }

    pub(super) fn addon_value(
        &mut self,
        call: &Call,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        self.addon_ask("get", call, ex, host)
    }

    pub(super) fn addon_check(
        &mut self,
        call: &Call,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<bool, String> {
        match self.addon_ask("check", call, ex, host)? {
            Value::Bool(b) => Ok(b),
            Value::None => Ok(false),
            other => Err(format!(
                "addon {}: the condition '{}' answered {} instead of true or false",
                call.addon,
                call.id,
                other.type_name()
            )),
        }
    }

    /// Run an effect (or a `set`). The host sends it after the script code has
    /// returned, so the addon may do anything, Carve events included. The run
    /// pauses and comes back to this line for the answer.
    pub(super) fn addon_effect(
        &mut self,
        e: &Effect,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<u64>, String> {
        let Effect::Addon(call, value) = e else {
            return Ok(None);
        };
        if let Some(ticket) = ex.addon_wait.take() {
            let reply = host
                .addon_result(ticket)
                .unwrap_or_else(|| Err(format!("addon {} did not answer", call.addon)))?;
            addons::reply_value(&reply).map_err(|e| format!("addon {}: {e}", call.addon))?;
            return Ok(None);
        }
        let verb = if value.is_some() { "set" } else { "run" };
        let msg = self.addon_request(verb, call, value.as_deref(), ex, host)?;
        // Inside a function used as a value the run can't pause.
        let can_wait = self.value_depth == 0;
        match host.addon_start(&call.addon, msg, can_wait) {
            AddonStart::Done(reply) => {
                addons::reply_value(&reply?).map_err(|e| format!("addon {}: {e}", call.addon))?;
            }
            AddonStart::Pending(ticket) if can_wait => {
                ex.addon_wait = Some(ticket);
                ex.pc -= 1;
            }
            AddonStart::Pending(_) => {}
        }
        Ok(None)
    }

    /// Run the triggers of an addon's event. True when a script cancelled it.
    pub fn fire_addon(
        &mut self,
        addon: &str,
        id: &str,
        values: Vec<(String, Value)>,
        host: &mut dyn Host,
    ) -> Result<bool, String> {
        let known = self
            .addons
            .get(addon)
            .is_some_and(|a| a.syntax.iter().any(|s| s.kind == Kind::Event && s.id == id));
        if !known {
            return Err(format!("addon {addon} has not registered an event '{id}'"));
        }
        let player = values.iter().find_map(|(k, v)| match v {
            Value::Player(p) if k == "player" => Some(PlayerRef::clone(p)),
            _ => None,
        });
        let mut ctx = player.map_or_else(EventCtx::console, EventCtx::player);
        ctx.addon_values = Some(Box::new(values));
        let kind = EventKind::Addon(addons::event_number(addon, id));
        Ok(self.fire(kind, ctx, host).cancelled)
    }

    /// Take a JSON message from the plugin `sender`.
    pub fn addon_message(
        &mut self,
        sender: &str,
        message: &[u8],
        host: &mut dyn Host,
    ) -> Result<AddonOutcome, String> {
        let (kind, msg) = addons::parse_message(message)?;
        let mut out = AddonOutcome::default();
        match kind.as_str() {
            "register" => {
                let r = self.addons.register(sender, &msg)?;
                out.reload = r.changed;
                if r.changed {
                    let a = self.addons.get(sender);
                    out.log.push((
                        LogLevel::Info,
                        format!(
                            "addon {sender} {} registered {} pieces of syntax; reloading scripts",
                            a.map_or("", |a| a.version.as_str()),
                            a.map_or(0, |a| a.count())
                        ),
                    ));
                }
                out.log
                    .extend(r.warnings.iter().map(|w| (LogLevel::Warn, w.clone())));
                out.reply = json!({"carve": addons::PROTOCOL, "ok": true, "warnings": r.warnings})
                    .to_string()
                    .into_bytes();
            }
            "fire" => {
                let id = msg
                    .get("event")
                    .and_then(Json::as_str)
                    .ok_or("a fire message needs 'event'")?;
                let values = addons::event_values(&msg)?;
                let cancelled = self.fire_addon(sender, id, values, host)?;
                out.reply = json!({"carve": addons::PROTOCOL, "ok": true, "cancelled": cancelled})
                    .to_string()
                    .into_bytes();
            }
            other => {
                return Err(format!(
                    "unknown message type '{other}', use 'register' or 'fire'"
                ));
            }
        }
        Ok(out)
    }

    /// The script files that use syntax of this addon.
    pub fn addon_users(&self, addon: &str) -> Vec<String> {
        self.addon_uses
            .iter()
            .filter(|(a, _)| a == addon)
            .map(|(_, f)| f.clone())
            .collect()
    }
}

/// Instructions one call into an addon costs.
pub(super) const ADDON_COST: usize = 20;
