//! Any plugin: text in, text out.

use super::{PEff, PExpr, PluginError, lit, typed};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, Ty, parse_expr};
use crate::host::Host;
use crate::lexer::Tok;
use crate::value::Value;

/// `reply of plugin "X" to "text"` (also `reply from plugin`).
pub(super) fn parse_word(
    toks: &[Tok],
    pos: usize,
    env: &Env,
    lw: &str,
) -> Result<Option<(Expr, usize)>, String> {
    if lw != "reply" || !(lit(toks, pos, "of") || lit(toks, pos, "from")) || !lit(toks, pos + 1, "plugin") {
        return Ok(None);
    }
    let (plugin, p) = typed(toks, pos + 2, env, Ty::Text, "the plugin name")?;
    if !lit(toks, p, "to") {
        return Err("use: reply of plugin \"Name\" to \"message\"".into());
    }
    let (text, end) = typed(toks, p + 1, env, Ty::Text, "the message")?;
    Ok(Some((Expr::Plugin(Box::new(PExpr::Reply(plugin, text))), end)))
}

/// `send [a] plugin message %text% to %text%`.
pub(super) fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<PEff>, String> {
    if !lit(toks, 0, "send") {
        return Ok(None);
    }
    let at = 1 + usize::from(lit(toks, 1, "a") || lit(toks, 1, "the"));
    if !lit(toks, at, "plugin") || !lit(toks, at + 1, "message") {
        return Ok(None);
    }
    let rest = toks.get(at + 2..).unwrap_or_default();
    let text = |t: &[Tok]| {
        let e = parse_expr(t, env)?;
        if !Ty::Text.accepts(e.ty(env)) {
            return Err(format!("this must be text, got {}", e.ty(env).name()));
        }
        Ok(e)
    };
    // The first `to` with readable text on both sides.
    let mut error = None;
    for (i, t) in rest.iter().enumerate() {
        if !t.is_lit("to") {
            continue;
        }
        match (
            text(rest.get(..i).unwrap_or_default()),
            text(rest.get(i + 1..).unwrap_or_default()),
        ) {
            (Ok(message), Ok(plugin)) => return Ok(Some(PEff::Send(message, plugin))),
            (Err(e), _) | (_, Err(e)) => error = Some(e),
        }
    }
    Err(error.unwrap_or_else(|| "use: send plugin message \"text\" to \"PluginName\"".into()))
}

impl Engine {
    pub(super) fn general_reply(
        &mut self,
        plugin: &Expr,
        text: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let plugin = self.text(plugin, ex, host)?;
        let message = self.text(text, ex, host)?;
        // Waiting for this would stop the server.
        let reply = if plugin.trim() == super::pie::PIE && self.asks_carve_back(message.as_bytes()) {
            Err(PluginError::Refused(
                "Carve's own placeholders can't be read through it, use placeholder or parse placeholders"
                    .into(),
            ))
        } else {
            self.plugin_ask(plugin.trim(), message.as_bytes(), host)
        };
        Ok(match reply {
            Ok(reply) => String::from_utf8(reply).map_or(Value::None, Value::Text),
            Err(PluginError::NotLoaded) => Value::None,
            Err(e) => {
                self.plugin_failed(plugin.trim(), &e, ex, host);
                Value::None
            }
        })
    }

    pub(super) fn general_send(
        &mut self,
        message: &Expr,
        plugin: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let message = self.text(message, ex, host)?.into_bytes();
        let plugin = self.text(plugin, ex, host)?;
        let plugin = plugin.trim();
        match self.plugin_allowed(plugin, &message) {
            Ok(()) => host.plugin_send(plugin, message),
            Err(e) => self.plugin_failed(plugin, &e, ex, host),
        }
        Ok(())
    }
}
