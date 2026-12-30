//! PumpkinSkins (<https://github.com/Kuroizawa/PumpkinSkins>, `docs/API.md`,
//! api 1): read, set and reset a player's skin.
//!
//! The stored skin is read and written while the line waits: PumpkinSkins only
//! touches its own files for that. Showing it (`apply_skin`) changes the
//! player in the world, so that message is queued.

use serde_json::{Value as Json, json};

use super::{PEff, PExpr, PluginError, json_reply, lit};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, Ty, parse_expr, parse_sum_at};
use crate::host::Host;
use crate::lexer::Tok;
use crate::value::Value;

pub const SKINS: &str = "PumpkinSkins";

/// `skin of <player>`. Only for a player: `skin of <mannequin>` is Carve's own.
pub(super) fn parse_word(
    toks: &[Tok],
    pos: usize,
    env: &Env,
    lw: &str,
) -> Result<Option<(Expr, usize)>, String> {
    if lw != "skin" || !lit(toks, pos, "of") {
        return Ok(None);
    }
    let Ok((who, end)) = parse_sum_at(toks, pos + 1, env) else {
        return Ok(None);
    };
    if who.ty(env) != Ty::Player {
        return Ok(None);
    }
    Ok(Some((Expr::Plugin(Box::new(PExpr::Skin(who))), end)))
}

/// The player in `skin of <player>` or `<player>'s skin`.
fn owner(toks: &[Tok], env: &Env) -> Option<Expr> {
    let toks = match toks.first() {
        Some(t) if t.is_lit("the") => toks.get(1..)?,
        _ => toks,
    };
    let who = match toks {
        [skin, of, who @ ..] if skin.is_lit("skin") && of.is_lit("of") => who,
        [who @ .., s, skin] if s.is_lit("'s") && skin.is_lit("skin") => who,
        _ => return None,
    };
    let who = parse_expr(who, env).ok()?;
    (who.ty(env) == Ty::Player).then_some(who)
}

/// `set <player>'s skin to %text%`, `reset <player>'s skin`.
pub(super) fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<PEff>, String> {
    let Some((verb, rest)) = toks.split_first() else {
        return Ok(None);
    };
    if verb.is_lit("set") {
        let Some(to) = rest.iter().position(|t| t.is_lit("to")) else {
            return Ok(None);
        };
        let Some(who) = owner(rest.get(..to).unwrap_or_default(), env) else {
            return Ok(None);
        };
        let skin = parse_expr(rest.get(to + 1..).unwrap_or_default(), env)?;
        if !Ty::Text.accepts(skin.ty(env)) {
            return Err(format!("a skin is given as text, got {}", skin.ty(env).name()));
        }
        return Ok(Some(PEff::Skin(who, Some(skin))));
    }
    if verb.is_lit("reset") || verb.is_lit("delete") || verb.is_lit("clear") {
        return Ok(owner(rest, env).map(|who| PEff::Skin(who, None)));
    }
    Ok(None)
}

/// A UUID written with or without dashes, with dashes.
fn uuid(s: &str) -> Option<String> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) || !(s.len() == 32 || s.len() == 36) {
        return None;
    }
    let h = hex.to_ascii_lowercase();
    Some(format!(
        "{}-{}-{}-{}-{}",
        h.get(..8)?,
        h.get(8..12)?,
        h.get(12..16)?,
        h.get(16..20)?,
        h.get(20..)?
    ))
}

impl Engine {
    /// `Ok` with the reply; a missing plugin and a refusal are warned once.
    fn skins(&mut self, request: &Json, ex: &Exec, host: &mut dyn Host) -> Option<Json> {
        let reply = self.plugin_ask(SKINS, request.to_string().as_bytes(), host);
        match reply.and_then(|r| json_reply(&r).map_err(PluginError::Refused)) {
            Ok(v) => Some(v),
            Err(e) => {
                self.plugin_failed(SKINS, &e, ex, host);
                None
            }
        }
    }

    pub(super) fn skin_value(
        &mut self,
        who: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let who = self.eval(who, ex, host)?;
        let Some(uuid) = self.affix_owner(&who, host) else {
            return Ok(Value::None);
        };
        let request = json!({"op": "get_skin_id_of_player", "uuid": uuid});
        let reply = self.plugin_ask(SKINS, request.to_string().as_bytes(), host);
        match reply.and_then(|r| json_reply(&r).map_err(PluginError::Refused)) {
            Ok(v) => Ok(v
                .pointer("/skin/identifier")
                .and_then(Json::as_str)
                .map_or(Value::None, |s| Value::Text(s.to_string()))),
            Err(PluginError::NotLoaded) => Ok(Value::None),
            Err(e) => {
                self.plugin_failed(SKINS, &e, ex, host);
                Ok(Value::None)
            }
        }
    }

    /// Have PumpkinSkins look a skin up. Only its command does that.
    fn fetch_skin(&mut self, player: &str, skin: &str, ex: &Exec, host: &mut dyn Host) -> Result<(), String> {
        if self.plugin_ask(SKINS, br#"{"op":"version"}"#, host) == Err(PluginError::NotLoaded) {
            self.plugin_failed(SKINS, &PluginError::NotLoaded, ex, host);
            return Ok(());
        }
        // Both become words of a console command.
        let word =
            |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_graphic() && !"\"'\\@".contains(c));
        if !word(skin) {
            return Err(format!(
                "PumpkinSkins has no saved skin '{skin}', and it is not a player name, a UUID or a web address"
            ));
        }
        let name = host
            .online_players()
            .into_iter()
            .find(|p| p.uuid == player)
            .map(|p| p.name);
        match name {
            Some(name) if word(&name) => host.execute_command(&format!("skin set {skin} {name}")),
            _ => self.plugin_warn(
                &format!("PumpkinSkins can only look up the skin '{skin}' for a player who is online"),
                ex,
                host,
            ),
        }
        Ok(())
    }

    pub(super) fn skin_change(
        &mut self,
        who: &Expr,
        skin: Option<&Expr>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let who = self.eval(who, ex, host)?;
        let skin = match skin {
            Some(e) => Some(self.text(e, ex, host)?.trim().to_string()),
            None => None,
        };
        let Some(player) = self.affix_owner(&who, host) else {
            return Ok(());
        };
        let request = match skin {
            None => json!({"op": "remove_skin_id_of_player", "uuid": player}),
            Some(s) if s.is_empty() || s.len() > 2048 => {
                return Err("a skin is a name, a UUID or a web address".into());
            }
            Some(s) => {
                let lower = s.to_ascii_lowercase();
                let web = lower.starts_with("https://") || lower.starts_with("http://");
                let known = match uuid(&s) {
                    _ if web => None,
                    Some(id) => Some(json!({"identifier": id, "type": "PLAYER"})),
                    None => match self.affix_owner(&Value::Text(s.clone()), host) {
                        Some(id) => Some(json!({"identifier": id, "type": "PLAYER"})),
                        None => Some(json!({"identifier": s, "type": "CUSTOM"})),
                    },
                };
                // Its messages only know skins it has saved: setting any other
                // one would leave the player with an empty skin.
                let mut saved = None;
                if let Some(id) = known {
                    let find = json!({"op": "get_skin_data_by_identifier", "skin": id});
                    let Some(v) = self.skins(&find, ex, host) else {
                        return Ok(());
                    };
                    if v.get("property").is_some_and(|p| !p.is_null()) {
                        saved = Some(id);
                    }
                }
                match saved {
                    Some(id) => json!({"op": "set_skin_id_of_player", "uuid": player, "skin": id}),
                    None => return self.fetch_skin(&player, &s, ex, host),
                }
            }
        };
        if self.skins(&request, ex, host).is_some() {
            let apply = json!({"op": "apply_skin", "uuid": player});
            host.plugin_send(SKINS, apply.to_string().into_bytes());
        }
        Ok(())
    }
}
