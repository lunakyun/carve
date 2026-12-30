//! Effects in Skript's full wording: `unequip`, `eject passengers of` any
//! entity, `ride` a new entity of a kind, `unzombify ... in 5 seconds`, and
//! sounds with a category, a seed or an entity they come from.

use crate::compile::{Effect, PlaySound};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, parse_expr};
use crate::finish::FinOp;
use crate::host::Host;
use crate::lexer::Tok;
use crate::server_things::SrvOp;
use crate::vals::VFx;
use crate::value::{EntityRef, PlayerRef, Value};
use crate::world_effects::FxPos;

#[derive(Debug, Clone, PartialEq)]
pub enum ActFx {
    /// `unequip <items> from <who>`; no items: all armour.
    Unequip(Option<Vec<Expr>>, Expr),
    /// `eject passengers of <who>`
    Eject(Expr),
    /// `make <who> ride a pig`
    RideKind {
        who: Expr,
        kind: &'static str,
        saddled: bool,
    },
    /// `unzombify <who> [in <timespan>]`
    Cure(Expr, Option<Expr>),
}

/// One sound for one player.
#[derive(Debug, Clone, Copy)]
pub struct SoundCall<'a> {
    pub to: &'a PlayerRef,
    pub sound: &'a str,
    pub volume: f64,
    pub pitch: f64,
    /// `None`: where the player is.
    pub at: Option<(f64, f64, f64)>,
    /// One of `effects_entity_commands::CATEGORIES`.
    pub category: &'a str,
    pub seed: Option<i64>,
    /// The entity the sound follows.
    pub from: Option<&'a Value>,
}

fn lit(t: Option<&Tok>, words: &[&str]) -> bool {
    t.is_some_and(|t| words.iter().any(|w| t.is_lit(w)))
}

fn done(f: ActFx) -> Effect {
    Effect::Vals(Box::new(VFx::Act(Box::new(f))))
}

fn some(toks: Option<&[Tok]>, env: &Env) -> Result<Expr, String> {
    parse_expr(toks.unwrap_or_default(), env)
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some(Tok::Word(first)) = toks.first() else {
        return Ok(None);
    };
    match first.to_ascii_lowercase().as_str() {
        "unequip" => unequip(toks, env).map(Some),
        "eject" | "dismount" => eject(toks, env),
        "make" | "let" | "force" => ride(toks, env),
        "unzombify" => cure(toks, env).map(Some),
        "play" => sound(toks, env),
        _ => Ok(None),
    }
}

fn unequip(toks: &[Tok], env: &Env) -> Result<Effect, String> {
    let n = toks.len();
    if lit(toks.last(), &["armor", "armour", "equipment"]) && lit(toks.get(n.wrapping_sub(2)), &["'s"]) {
        return Ok(done(ActFx::Unequip(None, some(toks.get(1..n - 2), env)?)));
    }
    let from = toks.iter().rposition(|t| t.is_lit("from"));
    let who = match from {
        Some(f) => some(toks.get(f + 1..), env)?,
        None => Expr::Player,
    };
    let said = toks.get(1..from.unwrap_or(n)).unwrap_or_default();
    let items = match crate::list_literals::split_items(said, env) {
        Some(all) => all,
        None => vec![parse_expr(said, env)?],
    };
    Ok(done(ActFx::Unequip(Some(items), who)))
}

fn eject(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let mut i = 1;
    if lit(toks.get(i), &["any", "the", "all"]) {
        i += 1;
    }
    if lit(toks.get(i), &["passenger", "passengers"]) && lit(toks.get(i + 1), &["of", "from"]) {
        let who = some(toks.get(i + 2..), env)?;
        // One player is the older effect's.
        let old = who.ty(env) == crate::expr::Ty::Player
            && lit(toks.first(), &["eject"])
            && lit(toks.get(1), &["passengers", "all"]);
        return Ok((!old).then(|| done(ActFx::Eject(who))));
    }
    Ok(None)
}

/// Only a kind of entity: a vehicle that exists is the older effect's.
fn ride(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some(at) = toks.iter().rposition(|t| t.is_lit("ride") || t.is_lit("mount")) else {
        return Ok(None);
    };
    let mut kind = toks.get(at + 1..).unwrap_or_default();
    if lit(kind.first(), &["in", "on"]) {
        kind = kind.get(1..).unwrap_or_default();
    }
    if !lit(kind.first(), &["a", "an"]) {
        return Ok(None);
    }
    let saddled = lit(kind.get(1), &["saddled"]);
    let mut name = String::new();
    for t in kind.get(1 + usize::from(saddled)..).unwrap_or_default() {
        let Tok::Word(w) = t else { return Ok(None) };
        if !name.is_empty() {
            name.push('_');
        }
        name.push_str(&w.to_ascii_lowercase());
    }
    let Some(kind) = crate::entities::kind_of(&name) else {
        return Ok(None);
    };
    let end = if at > 0 && lit(toks.get(at - 1), &["to"]) {
        at - 1
    } else {
        at
    };
    let who = some(toks.get(1..end), env)?;
    Ok(Some(done(ActFx::RideKind { who, kind, saddled })))
}

fn cure(toks: &[Tok], env: &Env) -> Result<Effect, String> {
    if let Some(i) = toks.iter().rposition(|t| t.is_lit("in") || t.is_lit("after"))
        && let Ok(who) = some(toks.get(1..i), env)
    {
        let span = some(toks.get(i + 1..), env)?;
        return Ok(done(ActFx::Cure(who, Some(span))));
    }
    Ok(done(ActFx::Cure(some(toks.get(1..), env)?, None)))
}

/// The sound category at `toks[at]` and how many words it has:
/// `jukebox category`, `the block category`, `players`.
fn category_at(toks: &[Tok], at: usize) -> Option<(&'static str, usize)> {
    let skip = usize::from(lit(toks.get(at), &["the"]));
    let Some(Tok::Word(w)) = toks.get(at + skip) else {
        return None;
    };
    let mut n = skip + 1;
    let named = lit(toks.get(at + n), &["category", "categories"]);
    if named {
        n += 1;
    }
    let cat = match w.to_ascii_lowercase().as_str() {
        "master" => "master",
        "music" => "music",
        "record" | "records" | "jukebox" => "record",
        "weather" => "weather",
        "block" | "blocks" => "block",
        "hostile" => "hostile",
        "neutral" => "neutral",
        "player" | "players" if named => "player",
        "ambient" | "environment" => "ambient",
        "voice" | "speech" => "voice",
        _ => return None,
    };
    Some((cat, n))
}

/// `play sound ... in jukebox category`, `... with seed 1`. Lines with neither
/// are the plain effect's.
fn sound(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    if !toks
        .iter()
        .take(4)
        .any(|t| t.is_lit("sound") || t.is_lit("sounds"))
    {
        return Ok(None);
    }
    let mut left = toks.to_vec();
    let mut category = None;
    for i in 2..left.len() {
        if lit(left.get(i), &["in", "from"])
            && let Some((cat, n)) = category_at(&left, i + 1)
        {
            left.drain(i..i + 1 + n);
            category = Some(cat);
            break;
        }
    }
    let mut seed = None;
    if let Some(i) = left.iter().rposition(|t| t.is_lit("seed"))
        && lit(left.get(i.wrapping_sub(1)), &["with"])
    {
        let ends = [
            "in", "from", "at", "on", "with", "and", "volume", "pitch", "to", "for",
        ];
        let end = left
            .iter()
            .enumerate()
            .skip(i + 2)
            .find(|(_, t)| ends.iter().any(|w| t.is_lit(w)))
            .map_or(left.len(), |(k, _)| k);
        seed = Some(some(left.get(i + 1..end), env)?);
        left.drain(i - 1..end);
    }
    if category.is_none() && seed.is_none() {
        return Ok(None);
    }
    match crate::sk_effects::sound(&left, env) {
        Some(Effect::PlaySound(mut p)) => {
            p.category = category.unwrap_or("master");
            p.seed = seed;
            Ok(Some(Effect::PlaySound(p)))
        }
        _ => Err("expected 'play sound \"id\" [with seed <number>] [in <category> category] [with volume <number>] [with pitch <number>] [at <place>] [to <players>]'".into()),
    }
}

/// The armour or hand slot (of a player's inventory) an item goes in.
pub fn slot_for(id: &str, player: bool) -> Option<i64> {
    Some(match crate::effects_player_visibility::equip_slot(id) {
        "armor.head" => 39,
        "armor.chest" => 38,
        "armor.legs" => 37,
        "armor.feet" => 36,
        "weapon.offhand" => 40,
        _ if player => return None,
        _ if id == "saddle" => 42,
        _ if id.ends_with("_horse_armor") || id.ends_with("_nautilus_armor") => 41,
        _ if id == "wolf_armor" || id.ends_with("_carpet") || id.ends_with("_harness") => 41,
        _ => return None,
    })
}

fn put(v: &Value, slot: i64, item: &Value, host: &mut dyn Host) -> bool {
    match v {
        Value::Player(p) => {
            host.inv_set_item(p, false, slot, item);
            true
        }
        v => host
            .server_op(SrvOp::Fin(FinOp::Gear(v, slot, Some(item))))
            .is_some(),
    }
}

/// Put an item where it is worn, with its name and other data. `false`: it
/// goes in no such slot, or this host can't.
pub fn wear(v: &Value, item: &Value, host: &mut dyn Host) -> bool {
    let Value::Item { id, meta, .. } = item else {
        return false;
    };
    let player = matches!(v, Value::Player(_));
    // A plain item on a player has its own host call.
    if player && meta.is_none() {
        return false;
    }
    slot_for(id, player).is_some_and(|slot| put(v, slot, item, host))
}

impl Engine {
    pub(crate) fn act_effect(&mut self, f: &ActFx, ex: &mut Exec, host: &mut dyn Host) -> Result<(), String> {
        match f {
            ActFx::Unequip(items, who) => {
                let items = match items {
                    Some(i) => Some(self.things_all(i, ex, host)?),
                    None => None,
                };
                for v in self.things_values(Some(who), ex, host)? {
                    let player = matches!(v, Value::Player(_));
                    let Some(items) = &items else {
                        let extra: &[i64] = if player { &[] } else { &[41, 42] };
                        for slot in crate::finish::ARMOR.iter().chain(extra) {
                            put(&v, *slot, &crate::finish::air(), host);
                        }
                        continue;
                    };
                    for item in items {
                        let item = self.as_item(item.clone(), ex, host);
                        let Value::Item { id, .. } = &item else {
                            return Err(format!("{item} is not an item"));
                        };
                        if let Some(slot) = slot_for(id, player)
                            && crate::finish::gear(&v, slot, host).is_some_and(|worn| worn.loose_eq(&item))
                        {
                            put(&v, slot, &crate::finish::air(), host);
                        }
                    }
                }
                Ok(())
            }
            ActFx::Eject(who) => {
                for v in self.things_values(Some(who), ex, host)? {
                    self.fin_passengers(crate::parity::Change::Reset, &v, &[], ex, host)?;
                }
                Ok(())
            }
            ActFx::RideKind { who, kind, saddled } => {
                for rider in self.things_values(Some(who), ex, host)? {
                    let Some((x, y, z, world)) = self.as_location(&rider, ex, host) else {
                        continue;
                    };
                    self.charge(crate::engine::SPAWN_COST)?;
                    let Some(e) = host.spawn_entity(kind, &FxPos { x, y, z, world }) else {
                        return Err(format!("could not spawn a {kind}"));
                    };
                    if *saddled && plain(&e.uuid) {
                        // It can't be looked up yet, the command runs once it can.
                        host.execute_command(&format!(
                            "item replace entity {} saddle with minecraft:saddle",
                            e.uuid
                        ));
                    }
                    host.server_op(SrvOp::Fin(FinOp::Passenger(
                        &Value::Entity(e.clone()),
                        &rider,
                        true,
                    )));
                    ex.last_entity = Some(Box::new(e));
                }
                Ok(())
            }
            ActFx::Cure(who, span) => {
                let ticks = match span {
                    None => 1,
                    Some(s) => match self.eval(s, ex, host)? {
                        Value::Timespan { millis } => (millis / 50).clamp(1, i64::from(i32::MAX)),
                        other => return Err(format!("expected a timespan, got {}", other.type_name())),
                    },
                };
                for v in self.things_values(Some(who), ex, host)? {
                    if let Value::Entity(e) = &v
                        && e.kind == "zombie_villager"
                        && plain(&e.uuid)
                    {
                        // The game's own cure, which keeps name, profession and trades.
                        host.execute_command(&format!(
                            "data merge entity {} {{ConversionTime:{ticks}}}",
                            e.uuid
                        ));
                    }
                }
                Ok(())
            }
        }
    }

    /// Play one sound to every listener.
    pub(crate) fn act_sound(
        &mut self,
        ps: &PlaySound,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let mut sounds = Vec::new();
        for s in self.things_all(&ps.sound, ex, host)? {
            sounds.push(crate::sounds::clean_id(&s.to_string())?);
        }
        let volume = match &ps.volume {
            Some(v) => self.num(v, ex, host)?,
            None => 1.0,
        };
        let pitch = match &ps.pitch {
            Some(v) => self.num(v, ex, host)?,
            None => 1.0,
        };
        let seed = match &ps.seed {
            Some(s) => Some(self.num(s, ex, host)? as i64),
            None => None,
        };
        let mut places = Vec::new();
        if let Some(l) = &ps.at {
            for l in self.things_values(Some(l), ex, host)? {
                let Some((x, y, z, _)) = self.as_location(&l, ex, host) else {
                    return Err(format!("expected a location, got {} ({l})", l.type_name()));
                };
                let from = matches!(l, Value::Entity(_) | Value::Player(_)).then_some(l);
                places.push((Some((x, y, z)), from));
            }
            if places.is_empty() {
                return Err("expected a location, got none".into());
            }
        } else {
            places.push((None, None));
        }
        let to = match &ps.to {
            Some(t) => {
                let all = self.things_values(Some(t), ex, host)?;
                all.iter()
                    .filter_map(|v| crate::engine::online(v, &mut ex.seen, host))
                    .collect()
            }
            // A place with no listener: everyone online hears it.
            None if ps.at.is_some() => host.online_players(),
            None => self
                .player(&Expr::Player, ex, host)?
                .into_iter()
                .collect::<Vec<_>>(),
        };
        for p in &to {
            for sound in &sounds {
                for (at, from) in &places {
                    let call = SoundCall {
                        to: p,
                        sound,
                        volume,
                        pitch,
                        at: *at,
                        category: ps.category,
                        seed,
                        from: from.as_ref(),
                    };
                    let plain = ps.category == "master" && seed.is_none() && from.is_none();
                    if plain || host.server_op(SrvOp::Sound(&call)).is_none() {
                        host.play_sound(p, sound, volume, pitch, *at);
                    }
                }
            }
        }
        Ok(())
    }
}

/// Safe to put in a command.
fn plain(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Projectiles that keep who shot them.
const OWNED: &[&str] = &[
    "arrow",
    "spectral_arrow",
    "trident",
    "snowball",
    "egg",
    "ender_pearl",
    "experience_bottle",
    "splash_potion",
    "lingering_potion",
    "fireball",
    "small_fireball",
    "dragon_fireball",
    "wither_skull",
    "wind_charge",
    "llama_spit",
];

/// Make `shooter` the owner of a projectile, so its hits count as theirs.
/// The API has no call for it; the console command runs once it exists.
pub fn own(shot: &EntityRef, shooter: &str, host: &mut dyn Host) {
    if OWNED.contains(&shot.kind.as_str()) {
        set_owner(shot, shooter, host);
    }
}

/// Write the `Owner` of an entity.
pub fn set_owner(e: &EntityRef, owner: &str, host: &mut dyn Host) {
    if !plain(&e.uuid) {
        return;
    }
    let hex: String = owner.chars().filter(|c| *c != '-').collect();
    let part = |i: usize| {
        let word = hex.get(i * 8..i * 8 + 8)?;
        u32::from_str_radix(word, 16).ok().map(|n| n as i32)
    };
    if let (32, Some(a), Some(b), Some(c), Some(d)) = (hex.len(), part(0), part(1), part(2), part(3)) {
        host.execute_command(&format!(
            "data merge entity {} {{Owner:[I;{a},{b},{c},{d}]}}",
            e.uuid
        ));
    }
}
