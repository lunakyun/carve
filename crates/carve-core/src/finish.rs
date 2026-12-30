//! The missing halves of older properties: `'s` forms, changes and more kinds
//! of owners (last damage, time lived, passengers, potion effects, `from uuid`).
//! Reading stays with the module that had it; this one adds the rest.

use crate::block_ops::BlockPos;
use crate::compile::Effect;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, P, Part, Ty, parse_expr};
use crate::expr_item_damage_facts::{Fact, FactOp};
use crate::host::Host;
use crate::item_parts::{Part as ItemPart, Profile};
use crate::lexer::Tok;
use crate::parity::{Change, HostOp};
use crate::server_things::{SrvOp, split_change, words_at};
use crate::skbee_nbt::{Compound, Tag};
use crate::vals::{VExpr, VFx};
use crate::value::{EntityRef, PlayerRef, Value};
use crate::world_effects::FxPos;

/// Game work of this module, sent as `SrvOp::Fin`.
#[derive(Debug, Clone, Copy)]
pub enum FinOp<'a> {
    /// What last hurt an entity: a list of the damage type and the attacker.
    LastHit(&'a Value),
    /// Change the remembered damage type; `None` forgets the hit.
    SetCause(&'a Value, Option<&'a str>),
    /// Read or set the ticks an entity has lived.
    Lived(&'a Value, Option<i32>),
    /// Ticks until an entity freezes.
    MaxFreeze(&'a Value),
    /// Put the second on the first, or take it off (false).
    Passenger(&'a Value, &'a Value, bool),
    /// The data scripts stored on an entity, one JSON object: read or replace.
    Data(&'a Value, Option<&'a str>),
    WorldUuid(&'a str),
    WorldOfUuid(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prop {
    Attacker,
    Cause,
    Damage,
    Lived,
    MaxFreeze,
    Passengers,
    Effects,
    /// One effect type.
    Effect(&'static str),
    LootTable,
    LootSeed,
    SkullOwner,
    SkullTexture,
}

const NAMES: &[(&str, Prop)] = &[
    ("last attacker", Prop::Attacker),
    ("last damage cause", Prop::Cause),
    ("last damage reason", Prop::Cause),
    ("last damage type", Prop::Cause),
    ("last damage", Prop::Damage),
    ("time lived", Prop::Lived),
    ("time alive", Prop::Lived),
    ("max freeze time", Prop::MaxFreeze),
    ("maximum freeze time", Prop::MaxFreeze),
    ("passengers", Prop::Passengers),
    ("passenger", Prop::Passengers),
    ("potion effects", Prop::Effects),
    ("active potion effects", Prop::Effects),
    ("loot table", Prop::LootTable),
    ("loot table seed", Prop::LootSeed),
    ("seed of loot table", Prop::LootSeed),
    ("skull owner", Prop::SkullOwner),
    ("head owner", Prop::SkullOwner),
    ("skull texture", Prop::SkullTexture),
    ("head texture", Prop::SkullTexture),
];

#[derive(Debug, Clone, PartialEq)]
pub enum FinExpr {
    /// `time lived of x`
    Lived(Expr),
    /// `loot table of x`: a block's own table, or the table of a text.
    LootTable(Expr),
    /// `world from uuid x`
    WorldOfUuid(Expr),
    /// `offline player from uuid x`
    Offline(Expr),
}

impl FinExpr {
    pub fn ty(&self) -> Ty {
        match self {
            FinExpr::Lived(_) => Ty::Timespan,
            FinExpr::LootTable(_) => Ty::Object,
            FinExpr::WorldOfUuid(_) => Ty::World,
            FinExpr::Offline(_) => Ty::Player,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FinFx {
    pub prop: Prop,
    pub of: Expr,
    pub change: Change,
    pub value: Vec<Expr>,
}

fn node(e: FinExpr) -> Expr {
    Expr::Vals(Box::new(VExpr::Fin(Box::new(e))))
}

fn fact(op: FactOp, of: Expr) -> Expr {
    if matches!(op, FactOp::LastAttacker | FactOp::LastDamageCause) {
        HITS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Expr::ItemDamageFacts(Box::new(Fact { op, args: vec![of] }))
}

static HITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Does a script ask what last hurt an entity? Only then hits are remembered.
pub fn hits_used() -> bool {
    HITS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The expression that reads `prop` of `of`.
fn read(prop: Prop, of: Expr) -> Expr {
    match prop {
        Prop::Attacker => fact(FactOp::LastAttacker, of),
        Prop::Cause => fact(FactOp::LastDamageCause, of),
        Prop::Damage => fact(FactOp::LastDamage, of),
        Prop::MaxFreeze => fact(FactOp::MaxFreeze, of),
        Prop::Lived => node(FinExpr::Lived(of)),
        Prop::Passengers => crate::quaternions_protocol::passengers_of(of),
        Prop::Effects => crate::potions_particles_queues::effects_of(of),
        Prop::Effect(id) => crate::potions_particles_queues::one_effect_of(id, of),
        Prop::LootTable => node(FinExpr::LootTable(of)),
        Prop::LootSeed => crate::quaternions_protocol::loot_seed_of(of),
        Prop::SkullOwner => crate::quaternions_protocol::skull_of(of, true),
        Prop::SkullTexture => crate::quaternions_protocol::skull_of(of, false),
    }
}

/// The longest name at `toks[at]`, and its length.
fn name_at(toks: &[Tok], at: usize) -> Option<(Prop, usize)> {
    NAMES
        .iter()
        .filter_map(|(w, p)| words_at(toks, at, w).map(|n| (*p, n)))
        .max_by_key(|(_, n)| *n)
        .or_else(|| {
            let (id, n) = crate::potions_particles_queues::effect_name_at(toks, at)?;
            Some((Prop::Effect(id), n))
        })
}

/// The same property on an item.
fn item_part(prop: Prop) -> Option<ItemPart> {
    Some(match prop {
        Prop::Effects => ItemPart::Effects,
        Prop::Effect(id) => ItemPart::Effect(id),
        Prop::SkullOwner => ItemPart::Owner,
        Prop::SkullTexture => ItemPart::Texture,
        _ => return None,
    })
}

/// Properties items share with entities or blocks: their words at `toks[at]`.
pub(crate) fn item_part_at(toks: &[Tok], at: usize) -> Option<(ItemPart, usize)> {
    let (prop, n) = name_at(toks, at)?;
    Some((item_part(prop)?, n))
}

/// Can `of` have the property?
fn fits(prop: Prop, of: &Expr, env: &Env) -> bool {
    let ty = of.ty(env);
    match prop {
        Prop::LootTable | Prop::LootSeed => matches!(ty, Ty::Object | Ty::Location),
        Prop::SkullOwner | Prop::SkullTexture => matches!(ty, Ty::Object | Ty::Location | Ty::Item),
        // Items have potion effects too.
        Prop::Effects | Prop::Effect(_) => !matches!(ty, Ty::Location | Ty::World),
        _ => matches!(ty, Ty::Object | Ty::Player),
    }
}

/// `[the] <name> of x` or `x's <name>` filling `toks`.
fn target(toks: &[Tok], env: &Env) -> Result<Option<(Prop, Expr)>, String> {
    let mut i = 0;
    for skip in ["all", "of", "the"] {
        i += usize::from(toks.get(i).is_some_and(|t| t.is_lit(skip)));
    }
    let toks = toks.get(i..).unwrap_or_default();
    if let Some((prop, n)) = name_at(toks, 0)
        && toks.get(n).is_some_and(|t| t.is_lit("of"))
    {
        let of = parse_expr(toks.get(n + 1..).unwrap_or_default(), env)?;
        return Ok(fits(prop, &of, env).then_some((prop, of)));
    }
    let Some(s) = toks.iter().rposition(|t| t.is_lit("'s")) else {
        return Ok(None);
    };
    match name_at(toks, s + 1) {
        Some((prop, n)) if s + 1 + n == toks.len() => {
            let of = parse_expr(toks.get(..s).unwrap_or_default(), env)?;
            Ok(fits(prop, &of, env).then_some((prop, of)))
        }
        _ => Ok(None),
    }
}

fn text(s: &str) -> Expr {
    Expr::Text(vec![Part::Lit(s.to_string())])
}

/// Plain words as a text with `_` between them, for names like `fire tick`.
fn plain_words(toks: &[Tok]) -> Option<Expr> {
    let mut out = String::new();
    for t in toks {
        let Tok::Word(w) = t else { return None };
        if !out.is_empty() {
            out.push('_');
        }
        out.push_str(&w.to_ascii_lowercase());
    }
    (!out.is_empty()).then(|| text(&out))
}

/// `a cow and a zombie`, `all pigs`, `{_a} and {_b}`.
fn entities(toks: &[Tok], env: &Env) -> Result<Vec<Expr>, String> {
    let mut out = Vec::new();
    for part in crate::popular_syntax::split_list(toks) {
        let mut p = part;
        while let [f, rest @ ..] = p
            && ["a", "an", "all"].iter().any(|w| f.is_lit(w))
        {
            p = rest;
        }
        match crate::entities::kind_words(p) {
            // `player` is the event's player, not a kind that can be spawned.
            Some(k) if k != "player" => out.push(text(k)),
            _ => out.push(parse_expr(part, env)?),
        }
    }
    Ok(out)
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some((change, head, value)) = split_change(toks) else {
        return Ok(None);
    };
    let Some((prop, of)) = target(head, env)? else {
        return Ok(None);
    };
    let value = match (prop, value) {
        (_, None) => Vec::new(),
        (Prop::Cause, Some(v)) => match plain_words(v) {
            Some(e) => vec![e],
            None => vec![parse_expr(v, env)?],
        },
        (Prop::Passengers, Some(v)) => entities(v, env)?,
        (_, Some(v)) => match crate::list_literals::split_items(v, env) {
            Some(items) => items,
            None => vec![parse_expr(v, env)?],
        },
    };
    let ok = match prop {
        Prop::Attacker => return Err("the last attacker can't be changed".into()),
        Prop::MaxFreeze => return Err("the max freeze time can't be changed".into()),
        Prop::Cause => matches!(change, Change::Set | Change::Reset),
        Prop::Damage => change != Change::Reset,
        Prop::SkullOwner => change == Change::Set,
        Prop::LootTable | Prop::LootSeed | Prop::SkullTexture => {
            matches!(change, Change::Set | Change::Reset)
        }
        Prop::Effect(_) => change != Change::Set,
        Prop::Lived | Prop::Passengers | Prop::Effects => true,
    };
    if !ok {
        return Err("that can't be changed this way".into());
    }
    if prop == Prop::Cause {
        HITS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(Some(Effect::Vals(Box::new(VFx::Fin(Box::new(FinFx {
        prop,
        of,
        change,
        value,
    }))))))
}

impl P<'_> {
    fn fin_word(&self, at: usize, w: &str) -> bool {
        self.toks.get(at).is_some_and(|t| t.is_lit(w))
    }

    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn fin_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        if let Some(e) = self.from_uuid(start, lw)? {
            return Ok(Some(e));
        }
        // Without `active` the potion module reads `speed effect of x`.
        if !NAMES.iter().any(|(w, _)| w.starts_with(lw)) {
            return Ok(None);
        }
        if self.pos + 3 > self.toks.len() {
            self.hit_end.set(true);
        }
        let Some((prop, n)) = name_at(self.toks, start) else {
            return Ok(None);
        };
        if !self.fin_word(start + n, "of") {
            return Ok(None);
        }
        self.pos = start + n + 1;
        let of = self.primary()?;
        if fits(prop, &of, self.env) {
            return Ok(Some(read(prop, of)));
        }
        self.pos = start + 1;
        Ok(None)
    }

    /// `[offline] player[s]|entity|world[s] from [uuid] x`. Without `uuid` only
    /// when nothing else is on the line's side: `remove player from {x}` is
    /// not a lookup.
    fn from_uuid(&mut self, start: usize, lw: &str) -> Result<Option<Expr>, String> {
        let offline = lw == "offline";
        if !(offline
            || matches!(
                lw,
                "player" | "players" | "entity" | "entities" | "world" | "worlds"
            ))
        {
            return Ok(None);
        }
        let at = start + usize::from(offline);
        if offline && !(self.fin_word(at, "player") || self.fin_word(at, "players")) {
            return Ok(None);
        }
        if !self.fin_word(at + 1, "from") {
            return Ok(None);
        }
        let named = self.fin_word(at + 2, "uuid") || self.fin_word(at + 2, "uuids");
        let alone = start == 0
            && at + 3 == self.toks.len()
            && matches!(self.toks.get(at + 2), Some(Tok::Var(_) | Tok::Str(_)));
        if !named && !alone {
            return Ok(None);
        }
        self.pos = at + 2 + usize::from(named);
        let id = self.primary()?;
        if !matches!(id.ty(self.env), Ty::Text | Ty::Object) {
            return Err(format!("'{lw} from uuid' needs the UUID as text"));
        }
        use crate::expr_player_state::ExtFn;
        Ok(Some(match lw {
            "offline" => node(FinExpr::Offline(id)),
            "world" | "worlds" => node(FinExpr::WorldOfUuid(id)),
            "player" | "players" => Expr::Ext(ExtFn::PlayerFromUuid, vec![id]),
            _ => Expr::Ext(ExtFn::EntityFromUuid, vec![id]),
        }))
    }

    /// `x's <name>` with the position on `'s`.
    pub(crate) fn fin_poss(&mut self, e: &Expr) -> Option<Expr> {
        let (prop, n) = name_at(self.toks, self.pos + 1)?;
        if !fits(prop, e, self.env) {
            return None;
        }
        self.pos += 1 + n;
        Some(read(prop, e.clone()))
    }
}

/// The block entity id of a block this module changes.
fn data_id(block: &str) -> Option<&'static str> {
    let b = block.strip_prefix("minecraft:").unwrap_or(block);
    Some(match b {
        "chest" => "chest",
        "trapped_chest" => "trapped_chest",
        "barrel" => "barrel",
        "dispenser" => "dispenser",
        "dropper" => "dropper",
        "hopper" => "hopper",
        "decorated_pot" => "decorated_pot",
        "suspicious_sand" | "suspicious_gravel" => "brushable_block",
        "spawner" => "mob_spawner",
        _ if b.ends_with("shulker_box") => "shulker_box",
        _ if b.ends_with("hanging_sign") => "hanging_sign",
        _ if b.ends_with("sign") => "sign",
        _ if b.ends_with("_head") && b != "piston_head" || b.ends_with("_skull") => "skull",
        _ => return None,
    })
}

/// Does the line start with a list of this module (`{_e}'s passengers`)?
pub fn is_list_expr(toks: &[Tok]) -> bool {
    toks.iter()
        .take(6)
        .position(|t| t.is_lit("'s"))
        .is_some_and(|s| matches!(name_at(toks, s + 1), Some((Prop::Passengers | Prop::Effects, _))))
}

type Data = serde_json::Map<String, serde_json::Value>;

/// Every persistent value on an entity.
fn entity_data(v: &Value, host: &mut dyn Host) -> Data {
    match host.server_op(SrvOp::Fin(FinOp::Data(v, None))) {
        Some(Value::Text(t)) => serde_json::from_str(&t).unwrap_or_default(),
        _ => Data::new(),
    }
}

/// The names of an entity's persistent values, sorted.
pub(crate) fn data_keys(v: &Value, host: &mut dyn Host) -> Vec<String> {
    let mut keys: Vec<String> = entity_data(v, host).keys().cloned().collect();
    keys.sort();
    keys
}

pub(crate) fn data_get(v: &Value, key: &str, host: &mut dyn Host) -> Value {
    entity_data(v, host)
        .remove(&key.to_ascii_lowercase())
        .and_then(crate::vars::json_value)
        .unwrap_or(Value::None)
}

/// Set (or remove, with `None`) a persistent value on an entity.
pub(crate) fn data_set(v: &Value, key: &str, new: Option<&Value>, host: &mut dyn Host) -> Result<(), String> {
    let mut all = entity_data(v, host);
    let key = key.to_ascii_lowercase();
    match new {
        Some(n) => {
            let j = crate::vars::value_json(n).ok_or_else(|| format!("{n} can't be saved"))?;
            all.insert(key, j);
        }
        None => {
            all.remove(&key);
        }
    }
    let text = serde_json::Value::Object(all).to_string();
    host.server_op(SrvOp::Fin(FinOp::Data(v, Some(&text))));
    Ok(())
}

fn hit(v: &Value, host: &mut dyn Host) -> Option<(Value, Value)> {
    match host.server_op(SrvOp::Fin(FinOp::LastHit(v)))? {
        Value::List(l) => {
            let mut l = l.into_iter();
            Some((l.next()?, l.next().unwrap_or(Value::None)))
        }
        _ => None,
    }
}

/// `last attacker of x`
pub(crate) fn last_attacker(v: &Value, host: &mut dyn Host) -> Value {
    if let Some((_, by)) = hit(v, host) {
        return by;
    }
    match v {
        Value::Player(p) => host
            .last_damage(p)
            .and_then(|d| d.attacker)
            .map_or(Value::None, Value::Player),
        _ => Value::None,
    }
}

/// `last damage cause of x`
pub(crate) fn last_cause(v: &Value, host: &mut dyn Host) -> Value {
    if let Some((cause, _)) = hit(v, host) {
        return cause;
    }
    match v {
        Value::Player(p) => host.last_damage(p).map_or(Value::None, |d| Value::Text(d.cause)),
        _ => Value::None,
    }
}

/// `max freeze time of x`: vanilla's 7 seconds where the host can't tell.
pub(crate) fn max_freeze(v: &Value, host: &mut dyn Host) -> Value {
    if !matches!(v, Value::Player(_) | Value::Entity(_)) {
        return Value::None;
    }
    let ticks = host
        .server_op(SrvOp::Fin(FinOp::MaxFreeze(v)))
        .and_then(|v| v.as_num())
        .unwrap_or(140.0);
    span(ticks)
}

fn span(ticks: f64) -> Value {
    Value::Timespan {
        millis: (ticks * 50.0).round() as i64,
    }
}

/// `uuid of <world>`
pub(crate) fn world_uuid(name: &str, host: &mut dyn Host) -> Value {
    host.server_op(SrvOp::Fin(FinOp::WorldUuid(name)))
        .unwrap_or(Value::None)
}

fn body(v: &Value) -> Option<PlayerRef> {
    match v {
        Value::Player(p) => Some(p.clone()),
        Value::Entity(e) => Some(PlayerRef {
            uuid: e.uuid.clone(),
            name: String::new(),
        }),
        _ => None,
    }
}

fn number(v: Option<&Value>) -> Result<f64, String> {
    let v = v.unwrap_or(&Value::None);
    v.as_num()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{v} is not a number"))
}

impl Engine {
    pub(crate) fn fin_eval(
        &mut self,
        e: &FinExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match e {
            FinExpr::Lived(of) => {
                let v = self.eval(of, ex, host)?;
                match host.server_op(SrvOp::Fin(FinOp::Lived(&v, None))) {
                    Some(Value::Num(n)) => span(n),
                    _ => Value::None,
                }
            }
            FinExpr::LootTable(of) => {
                let v = self.eval(of, ex, host)?;
                if !matches!(v, Value::Location { .. }) {
                    return Ok(crate::parsing_loot_components::table(&v));
                }
                match self
                    .fin_block(&v, ex, host)
                    .and_then(|(_, n)| n.get("LootTable").cloned())
                {
                    Some(Tag::Str(key)) => crate::parsing_loot_components::table(&Value::Text(key)),
                    _ => Value::None,
                }
            }
            FinExpr::WorldOfUuid(id) => {
                let id = self.eval(id, ex, host)?.to_string();
                host.server_op(SrvOp::Fin(FinOp::WorldOfUuid(id.trim())))
                    .unwrap_or(Value::None)
            }
            FinExpr::Offline(id) => {
                let id = self.eval(id, ex, host)?.to_string();
                let id = id.trim();
                if let Some(name) = host.resolve_player(id) {
                    return Ok(Value::Player(PlayerRef {
                        uuid: id.to_ascii_lowercase(),
                        name,
                    }));
                }
                host.offline_players()
                    .into_iter()
                    .find(|p| p.uuid.eq_ignore_ascii_case(id))
                    .map_or(Value::None, Value::Player)
            }
        })
    }

    pub(crate) fn fin_effect(&mut self, f: &FinFx, ex: &mut Exec, host: &mut dyn Host) -> Result<(), String> {
        let values = self.things_all(&f.value, ex, host)?;
        if let (Some(part), Expr::Var(var)) = (item_part(f.prop), &f.of)
            && !var.list
            && let Value::Item { id, count, meta } = self.eval(&f.of, ex, host)?
        {
            let mut m = meta.map(|m| *m).unwrap_or_default();
            crate::item_parts::change(part, f.change, &values, &id, &mut m)?;
            let meta = (!m.is_empty()).then(|| Box::new(m));
            let k = self.key(var, ex, host)?;
            self.store(var.local, &k, Value::Item { id, count, meta }, ex, host);
            return Ok(());
        }
        let of = self.things_values(Some(&f.of), ex, host)?;
        for v in &of {
            self.fin_change(f.prop, f.change, v, &values, ex, host)?;
        }
        Ok(())
    }

    fn fin_change(
        &mut self,
        prop: Prop,
        change: Change,
        v: &Value,
        values: &[Value],
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match prop {
            Prop::Cause => {
                let cause = values
                    .first()
                    .map(|c| c.to_string().trim().to_ascii_lowercase().replace(' ', "_"));
                host.server_op(SrvOp::Fin(FinOp::SetCause(v, cause.as_deref())));
            }
            Prop::Damage => {
                let n = number(values.first())?;
                let mut old = || {
                    crate::expr_item_damage_facts::apply(FactOp::LastDamage, std::slice::from_ref(v), host)
                        .as_num()
                        .unwrap_or(0.0)
                };
                let new = match change {
                    Change::Add => old() + n,
                    Change::Remove => old() - n,
                    _ => n,
                };
                let points = new.max(0.0) * crate::health_food::HEART;
                host.recheck(crate::recheck::Call::SetLastDamage(v, points));
            }
            Prop::Lived => {
                let ticks = match values.first() {
                    Some(Value::Timespan { millis }) => (*millis as f64 / 50.0).round(),
                    Some(o) => return Err(format!("{o} is not a time span")),
                    // Skript counts from 1.
                    None => 1.0,
                };
                let old = match host.server_op(SrvOp::Fin(FinOp::Lived(v, None))) {
                    Some(Value::Num(n)) => n,
                    _ => return Ok(()),
                };
                let new = match change {
                    Change::Add => old + ticks,
                    Change::Remove => old - ticks,
                    Change::Set | Change::Reset => ticks,
                };
                let new = new.clamp(1.0, f64::from(i32::MAX)) as i32;
                host.server_op(SrvOp::Fin(FinOp::Lived(v, Some(new))));
            }
            Prop::Passengers => self.fin_passengers(change, v, values, ex, host)?,
            Prop::Effects => {
                let Some(who) = body(v) else { return Ok(()) };
                if matches!(change, Change::Set | Change::Reset) {
                    host.clear_effects(&who, None);
                }
                for e in values {
                    match change {
                        Change::Remove => {
                            let id = crate::potions_particles_queues::effect_key(e)
                                .ok_or_else(|| format!("'{e}' is not a potion effect"))?;
                            host.clear_effects(&who, Some(&id));
                        }
                        _ => crate::potions_particles_queues::give(e, v, host)?,
                    }
                }
            }
            Prop::Effect(id) => {
                let ticks = match (change, values.first()) {
                    (Change::Reset, _) | (_, None) => None,
                    (how, Some(Value::Timespan { millis })) => {
                        Some(millis / 50 * if how == Change::Remove { -1 } else { 1 })
                    }
                    (_, Some(o)) => return Err(format!("{o} is not a time span")),
                };
                crate::potions_particles_queues::change_time(id, v, ticks, host);
            }
            Prop::LootTable | Prop::LootSeed => {
                let Some((at, mut nbt)) = self.fin_block(v, ex, host) else {
                    return Ok(());
                };
                match (prop, values.first()) {
                    (Prop::LootTable, Some(t)) => {
                        let key = crate::parsing_loot_components::table_key(t)
                            .ok_or_else(|| format!("{t} is not a loot table"))?;
                        nbt.insert("LootTable".into(), Tag::Str(key));
                    }
                    (Prop::LootTable, None) => {
                        nbt.remove("LootTable");
                        nbt.remove("LootTableSeed");
                    }
                    (_, seed) => {
                        let n = seed.map_or(Ok(0.0), |s| number(Some(s)))?;
                        nbt.insert("LootTableSeed".into(), Tag::Long(n as i64));
                    }
                }
                host.parity(HostOp::BlockNbt(at, nbt.to_bytes()?))?;
            }
            Prop::SkullOwner | Prop::SkullTexture => {
                let Some((at, mut nbt)) = self.fin_block(v, ex, host) else {
                    return Ok(());
                };
                let new = match (prop, values.first()) {
                    (Prop::SkullOwner, Some(who)) => Profile::of(who)?,
                    (_, t) => Profile {
                        texture: t.map(ToString::to_string),
                        ..Profile::default()
                    },
                };
                if new.is_empty() {
                    nbt.remove("profile");
                } else {
                    nbt.insert("profile".into(), new.to_tag());
                }
                host.parity(HostOp::BlockNbt(at, nbt.to_bytes()?))?;
            }
            Prop::Attacker | Prop::MaxFreeze => {}
        }
        Ok(())
    }

    /// The data of a block that has some, ready to change and write back.
    pub(crate) fn fin_block(
        &mut self,
        v: &Value,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Option<(BlockPos, Compound)> {
        let at = self.par_block(v, ex, host)?;
        let id = data_id(&host.block_type(&at)?)?;
        let world = match &at.world {
            Some(w) => w.clone(),
            None => host.default_world()?,
        };
        let mut nbt = host
            .block_entity_nbt(&world, at.x, at.y, at.z)
            .and_then(|b| Compound::from_bytes(&b).ok())
            .unwrap_or_default();
        nbt.insert("id".into(), Tag::Str(format!("minecraft:{id}")));
        Some((at, nbt))
    }

    /// Entities ride; a kind (`a cow`) is spawned first, or names who gets off.
    fn fin_passengers(
        &mut self,
        change: Change,
        vehicle: &Value,
        values: &[Value],
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let handle = match vehicle {
            Value::Entity(e) => e.clone(),
            Value::Player(p) => EntityRef {
                uuid: p.uuid.clone(),
                kind: "player".into(),
            },
            _ => return Ok(()),
        };
        let riding = match host.protocol_get(crate::quaternions_protocol::Get::Passengers(&handle)) {
            Some(Value::List(l)) => l,
            _ => Vec::new(),
        };
        if change != Change::Add {
            for r in &riding {
                let off = change != Change::Remove
                    || values.iter().any(|v| match (v, r) {
                        (Value::Text(k), Value::Entity(e)) => {
                            crate::entities::kind_of(&k.replace(' ', "_")) == Some(e.kind.as_str())
                        }
                        (v, r) => v.loose_eq(r),
                    });
                if off {
                    host.server_op(SrvOp::Fin(FinOp::Passenger(vehicle, r, false)));
                }
            }
        }
        if !matches!(change, Change::Add | Change::Set) {
            return Ok(());
        }
        for v in values {
            let rider = match v {
                Value::Text(k) => {
                    let kind = crate::entities::kind_of(&k.trim().replace(' ', "_"))
                        .ok_or_else(|| format!("'{k}' is not an entity type"))?;
                    let Some((x, y, z, world)) = self.as_location(vehicle, ex, host) else {
                        return Ok(());
                    };
                    match host.spawn_entity(kind, &FxPos { x, y, z, world }) {
                        Some(e) => Value::Entity(e),
                        None => return Err(format!("could not spawn a {kind}")),
                    }
                }
                v @ (Value::Entity(_) | Value::Player(_)) => v.clone(),
                v => return Err(format!("{v} is not an entity")),
            };
            host.server_op(SrvOp::Fin(FinOp::Passenger(vehicle, &rider, true)));
        }
        Ok(())
    }
}
