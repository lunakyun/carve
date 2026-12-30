//! PumboAuth (<https://github.com/PumboMC/PumboAuth>, IPC name `pumboauth`):
//! whether a player has logged in. It answers from memory the question the
//! gate plugins ask each other (`holding`).

use serde_json::{Value as Json, json};

use super::{PCond, PluginError, json_reply};
use crate::compile::Cond;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, Ty, parse_expr};
use crate::host::Host;
use crate::lexer::Tok;

pub const AUTH: &str = "pumboauth";

/// `<player> (is|is not) logged in`.
pub(super) fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let [head @ .., logged, inn] = toks else {
        return None;
    };
    if !logged.is_lit("logged") || !inn.is_lit("in") {
        return None;
    }
    let (who, negate) = match head {
        [who @ .., is, not] if is.is_lit("is") && not.is_lit("not") => (who, true),
        [who @ .., a, not] if a.is_lit("are") && not.is_lit("not") => (who, true),
        [who @ .., isnt] if isnt.is_lit("isn't") || isnt.is_lit("aren't") => (who, true),
        [who @ .., is] if is.is_lit("is") || is.is_lit("are") => (who, false),
        _ => return None,
    };
    let who = parse_expr(who, env).ok()?;
    matches!(who.ty(env), Ty::Player | Ty::Object)
        .then(|| Cond::Plugin(Box::new(PCond::LoggedIn(who, negate))))
}

impl Engine {
    /// `None`: PumboAuth isn't there or gave no readable answer.
    pub(super) fn logged_in(
        &mut self,
        who: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<bool>, String> {
        let who = self.eval(who, ex, host)?;
        let Some(uuid) = self.affix_owner(&who, host) else {
            return Ok(None);
        };
        Ok(self.auth_state(&uuid, ex, host))
    }

    fn auth_state(&mut self, uuid: &str, ex: &Exec, host: &mut dyn Host) -> Option<bool> {
        let request = json!({"op": "holding", "uuid": uuid});
        let reply = self.plugin_ask(AUTH, request.to_string().as_bytes(), host);
        match reply.and_then(|r| json_reply(&r).map_err(PluginError::Refused)) {
            // `unknown` (not seen joining yet, or busy) is not logged in.
            Ok(v) => v.get("state").and_then(Json::as_str).map(|s| s == "free"),
            Err(PluginError::NotLoaded) => None,
            Err(e) => {
                self.plugin_failed(AUTH, &e, ex, host);
                None
            }
        }
    }
}
