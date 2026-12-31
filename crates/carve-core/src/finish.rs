//! The missing halves of older properties: `'s` forms, changes and more kinds
//! of owners (last damage, time lived, passengers, potion effects, `from uuid`).
//! Reading stays with the module that had it; this one adds the rest.

use crate::block_looks::{Lines, lines_at};
use crate::block_ops::BlockPos;
use crate::compile::Effect;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, P, Part, Ty, parse_expr};
use crate::expr_item_damage_facts::{Fact, FactOp};
use crate::expr_item_world_facts::{ArmorSlot, WorldFact};
use crate::host::Host;
use crate::item_parts::{Part as ItemPart, Profile};
use crate::lexer::Tok;
use crate::parity::{Change, HostOp};
use crate::server_things::{SrvOp, split_change, words_at};
use crate::skbee_nbt::{Compound, Tag};
use crate::vals::{VExpr, VFx};
use crate::value::{EntityRef, PlayerRef, Value};
use crate::world_effects::FxPos;

const PROFESSIONS: [&str; 15] = [
    "none",
    "armorer",
    "butcher",
    "cartographer",
    "cleric",
    "farmer",
    "fisherman",
    "fletcher",
    "leatherworker",
    "librarian",
    "mason",
    "nitwit",
    "shepherd",
    "toolsmith",
    "weaponsmith",
];

/// Whether an entity is alive and in a world. A host that cannot tell says yes.
pub fn in_world(v: &Value, host: &mut dyn Host) -> bool {
    !matches!(
        host.server_op(SrvOp::Fin(FinOp::InWorld(v))),
        Some(Value::Bool(false))
    )
}

/// Game work of this module, sent as `SrvOp::Fin`.
#[derive(Debug, Clone, Copy)]
pub enum FinOp<'a> {
    /// What last hurt an entity: a list of the damage type and the attacker.
    LastHit(&'a Value),
    /// Change the remembered damage type; `None` forgets the hit.
    SetCause(&'a Value, Option<&'a str>),
    /// Read or set the ticks an entity has lived.
    Lived(&'a Value, Option<i32>),
    /// Whether an entity is still in a world and alive.
    InWorld(&'a Value),
    /// Ticks until an entity freezes.
    MaxFreeze(&'a Value),
    /// Put the second on the first, or take it off (false).
    Passenger(&'a Value, &'a Value, bool),
    /// The data scripts stored on an entity, one JSON object: read or replace.
    Data(&'a Value, Option<&'a str>),
    /// What a mob wears in a player inventory slot (36 boots to 39 helmet, 40
    /// off hand, 41 body armour, 42 saddle): read or set, air to empty it.
    Gear(&'a Value, i64, Option<&'a Value>),
    /// Read, or change, a part of a mob's own data.
    Mob(&'a Value, MobPart, Option<&'a Value>),
    /// The loaded chunks of a world.
    Loaded(&'a str),
    WorldUuid(&'a str),
    WorldOfUuid(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobPart {
    Level,
    Experience,
    /// Text like `librarian`.
    Profession,
    /// The dye of a sheep or shulker as text, or a text display's background.
    Color,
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
    Villager(MobPart),
    Spawner,
    /// All four pieces of armour.
    Armor,
    Color,
    /// One line of a sign (true: of its back); the first value is its number.
    SignLine(bool),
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
    ("villager level", Prop::Villager(MobPart::Level)),
    ("villager experience", Prop::Villager(MobPart::Experience)),
    ("villager xp", Prop::Villager(MobPart::Experience)),
    ("villager profession", Prop::Villager(MobPart::Profession)),
    ("spawner type", Prop::Spawner),
    ("armor", Prop::Armor),
    ("armour", Prop::Armor),
    ("armors", Prop::Armor),
    ("armours", Prop::Armor),
    ("color", Prop::Color),
    ("colour", Prop::Color),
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
    /// `colour of` a mob or a block.
    Color(Expr),
    /// `armour of x`
    Armor(Expr),
    /// Lines of a sign.
    Lines(Lines, Expr),
}

impl FinExpr {
    pub fn ty(&self) -> Ty {
        match self {
            FinExpr::Lived(_) => Ty::Timespan,
            FinExpr::LootTable(_) | FinExpr::Color(_) => Ty::Object,
            FinExpr::Armor(_) => Ty::List,
            FinExpr::Lines(l, _) if l.line.is_none() => Ty::List,
            FinExpr::Lines(..) => Ty::Text,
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
        Prop::Villager(p) => crate::quaternions_protocol::villager_of(p, of),
        Prop::Spawner => crate::quaternions_protocol::spawner_of(of),
        Prop::Color => node(FinExpr::Color(of)),
        Prop::Armor => node(FinExpr::Armor(of)),
        // Lines are read by `lines_head`.
        Prop::SignLine(_) => of,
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
        Prop::LootTable | Prop::LootSeed | Prop::Spawner | Prop::SignLine(_) => {
            matches!(ty, Ty::Object | Ty::Location)
        }
        // Variables may hold items: `item_comps` has them.
        Prop::Color => {
            ty == Ty::Location
                || ty == Ty::Object && !matches!(of, Expr::Var(_) | Expr::Sb(_) | Expr::Vals(_))
        }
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
        let of = match parse_expr(toks.get(n + 1..).unwrap_or_default(), env) {
            Ok(of) => of,
            // Teams and boss bars have a colour too, in their own modules.
            Err(_) if prop == Prop::Color => return Ok(None),
            Err(e) => return Err(e),
        };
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
    if let Some(f) = line_effect(change, head, value, env)? {
        return Ok(Some(fx(f)));
    }
    let Some((prop, of)) = target(head, env)? else {
        return Ok(None);
    };
    let value = match (prop, value) {
        (_, None) => Vec::new(),
        (Prop::Cause, Some(v)) => match plain_words(v) {
            Some(e) => vec![e],
            None => vec![parse_expr(v, env)?],
        },
        (Prop::Passengers | Prop::Spawner, Some(v)) => entities(v, env)?,
        (Prop::Villager(MobPart::Profession), Some([Tok::Word(w), rest @ ..]))
            if matches!(rest, [] | [Tok::Word(_)]) && rest.iter().all(|t| t.is_lit("profession")) =>
        {
            vec![text(&w.to_ascii_lowercase())]
        }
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
        Prop::Spawner | Prop::Armor | Prop::Color | Prop::Villager(MobPart::Profession) => {
            matches!(change, Change::Set | Change::Reset)
        }
        Prop::SignLine(_) | Prop::Villager(_) => true,
        Prop::Lived | Prop::Passengers | Prop::Effects => true,
    };
    if !ok {
        return Err("that can't be changed this way".into());
    }
    if prop == Prop::Cause {
        HITS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(Some(fx(FinFx {
        prop,
        of,
        change,
        value,
    })))
}

fn fx(f: FinFx) -> Effect {
    Effect::Vals(Box::new(VFx::Fin(Box::new(f))))
}

/// Changes of one line of a sign.
fn line_effect(
    change: Change,
    head: &[Tok],
    value: Option<&[Tok]>,
    env: &Env,
) -> Result<Option<FinFx>, String> {
    let Some((lines, at)) = lines_at(head, 0, env) else {
        return Ok(None);
    };
    let of = match parse_expr(head.get(at..).unwrap_or_default(), env) {
        Ok(of) if line_fits(&lines, &of, env) => of,
        _ => return Ok(None),
    };
    let Some(line) = lines.line else {
        return Err("change one line of a sign at a time, like 'line 1 of {_sign}'".into());
    };
    if !matches!(change, Change::Set | Change::Reset) {
        return Err("a sign line can only be set or cleared".into());
    }
    let mut values = vec![line];
    if let Some(v) = value {
        values.push(parse_expr(v, env)?);
    }
    Ok(Some(FinFx {
        prop: Prop::SignLine(lines.back),
        of,
        change,
        value: values,
    }))
}

/// Is this a sign's block? `line 1 of` other things stays theirs.
fn line_fits(lines: &Lines, of: &Expr, env: &Env) -> bool {
    let ty = of.ty(env);
    ty == Ty::Location
        || matches!(of, Expr::Blk(_) | Expr::ClickedBlock)
        || ty == Ty::Object && (lines.side || lines.line.is_some() && matches!(of, Expr::Var(v) if !v.list))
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
        if matches!(
            lw,
            "line" | "lines" | "all" | "the" | "first" | "second" | "third" | "fourth"
        ) {
            if self.pos + 8 > self.toks.len() {
                self.hit_end.set(true);
            }
            if let Some(e) = self.sign_lines(start) {
                return Ok(Some(e));
            }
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

    /// `line 2 of the back side of x` starting at `start`.
    fn sign_lines(&mut self, start: usize) -> Option<Expr> {
        let (lines, at) = lines_at(self.toks, start, self.env)?;
        // The plain front lines have their own expression.
        if lines.line.is_none() && !lines.back {
            return None;
        }
        let save = self.pos;
        self.pos = at;
        match self.primary() {
            Ok(of) if line_fits(&lines, &of, self.env) => Some(node(FinExpr::Lines(lines, of))),
            _ => {
                self.pos = save;
                None
            }
        }
    }

    /// `1st line of x` with the number read. `true`: consumed.
    pub(crate) fn sign_ordinal(&mut self, e: &mut Expr) -> bool {
        if !matches!(e, Expr::Num(_))
            || !["st", "nd", "rd", "th"]
                .iter()
                .any(|w| self.fin_word(self.pos, w))
        {
            return false;
        }
        match self.sign_lines(self.pos.saturating_sub(1)) {
            Some(new) => {
                *e = new;
                true
            }
            None => false,
        }
    }

    /// `x's <name>` with the position on `'s`.
    pub(crate) fn fin_poss(&mut self, e: &Expr) -> Option<Expr> {
        if self.fin_word(self.pos + 1, "body")
            && (self.fin_word(self.pos + 2, "armor") || self.fin_word(self.pos + 2, "armour"))
            && matches!(e.ty(self.env), Ty::Player | Ty::Object)
        {
            self.pos += 3;
            return Some(Expr::ItemWorldFacts(Box::new(WorldFact::Armor(
                ArmorSlot::Body,
                e.clone(),
            ))));
        }
        if let Some(Tok::Word(w)) = self.toks.get(self.pos + 1)
            && let Some(slot) = ArmorSlot::from_word(&w.to_ascii_lowercase())
            && matches!(e.ty(self.env), Ty::Player | Ty::Object)
        {
            self.pos += 2;
            return Some(Expr::ItemWorldFacts(Box::new(WorldFact::Armor(slot, e.clone()))));
        }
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

/// Helmet to boots, as slots of a player's inventory.
pub(crate) const ARMOR: [i64; 4] = [39, 38, 37, 36];

pub(crate) fn air() -> Value {
    Value::Item {
        id: "air".into(),
        count: 1,
        meta: None,
    }
}

/// What a player or a mob wears in a slot, air when empty.
pub(crate) fn gear(v: &Value, slot: i64, host: &mut dyn Host) -> Option<Value> {
    match v {
        Value::Player(p) => Some(host.inv_item(p, false, slot).unwrap_or_else(air)),
        Value::Entity(_) => host.server_op(SrvOp::Fin(FinOp::Gear(v, slot, None))),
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
            FinExpr::Armor(of) => {
                let v = self.eval(of, ex, host)?;
                let mut all = Vec::new();
                for slot in ARMOR {
                    match gear(&v, slot, host) {
                        Some(item) => all.push(item),
                        None => return Ok(Value::None),
                    }
                }
                Value::List(all)
            }
            FinExpr::Color(of) => {
                let v = self.eval(of, ex, host)?;
                self.fin_color(&v, ex, host)
            }
            FinExpr::Lines(l, of) => {
                let v = self.eval(of, ex, host)?;
                let line = match &l.line {
                    Some(n) => Some(self.num(n, ex, host)?),
                    None => None,
                };
                let all = self
                    .fin_block(&v, ex, host)
                    .and_then(|(_, n)| crate::block_looks::sign_lines(&n, l.back));
                match (all, line) {
                    (None, _) => Value::None,
                    (Some(all), None) => Value::List(all.into_iter().map(Value::Text).collect()),
                    (Some(all), Some(n)) if n >= 1.0 => all
                        .into_iter()
                        .nth(n as usize - 1)
                        .map_or(Value::None, Value::Text),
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
            Prop::Villager(part) => {
                let new = match (part, values.first()) {
                    (MobPart::Profession, p) => {
                        let name = p.map_or_else(|| "none".into(), |p| p.to_string());
                        let name = name.trim().to_ascii_lowercase().replace(' ', "_");
                        if !PROFESSIONS.contains(&name.as_str()) {
                            return Err(format!("'{name}' is not a villager profession"));
                        }
                        Value::Text(name)
                    }
                    (_, n) => {
                        let (min, max) = if part == MobPart::Level {
                            (1.0, 5.0)
                        } else {
                            (0.0, f64::from(i32::MAX))
                        };
                        let Some(old) = host
                            .server_op(SrvOp::Fin(FinOp::Mob(v, part, None)))
                            .and_then(|v| v.as_num())
                        else {
                            return Ok(());
                        };
                        let new = match change {
                            Change::Add => old + number(n)?,
                            Change::Remove => old - number(n)?,
                            Change::Set => number(n)?,
                            Change::Reset => min,
                        };
                        Value::Num(new.floor().clamp(min, max))
                    }
                };
                host.server_op(SrvOp::Fin(FinOp::Mob(v, part, Some(&new))));
            }
            Prop::Color => self.fin_paint(v, values.first(), ex, host)?,
            Prop::Armor => {
                let item = match values.first() {
                    Some(i) => self.as_item(i.clone(), ex, host),
                    None => air(),
                };
                if !matches!(item, Value::Item { .. }) {
                    return Err(format!("{item} is not an item"));
                }
                for slot in ARMOR {
                    match v {
                        Value::Player(p) => host.inv_set_item(p, false, slot, &item),
                        v => {
                            host.server_op(SrvOp::Fin(FinOp::Gear(v, slot, Some(&item))));
                        }
                    }
                }
            }
            Prop::Spawner | Prop::SignLine(_) => {
                let Some((at, mut nbt)) = self.fin_block(v, ex, host) else {
                    return Ok(());
                };
                if let Prop::SignLine(back) = prop {
                    let line = number(values.first())?;
                    let text = values.get(1).map(ToString::to_string).unwrap_or_default();
                    crate::block_looks::set_line(&mut nbt, back, line, &text)?;
                } else {
                    let kind = match values.first() {
                        Some(Value::Entity(e)) => e.kind.clone(),
                        Some(k) => crate::entities::kind_of(&k.to_string().trim().replace(' ', "_"))
                            .ok_or_else(|| format!("'{k}' is not an entity type"))?
                            .to_string(),
                        None => "pig".into(),
                    };
                    crate::block_looks::set_spawner(&mut nbt, &kind);
                }
                host.parity(HostOp::BlockNbt(at, nbt.to_bytes()?))?;
            }
            Prop::Attacker | Prop::MaxFreeze => {}
        }
        Ok(())
    }

    /// The mob whose equipment `slot` of a player inventory means.
    pub(crate) fn mob_slot(
        &mut self,
        who: &Expr,
        slot: i64,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<Value>, String> {
        if !(36..=42).contains(&slot) || !matches!(who, Expr::Var(_)) {
            return Ok(None);
        }
        let v = self.eval(who, ex, host)?;
        Ok(matches!(v, Value::Entity(_)).then_some(v))
    }

    /// The colour of a mob, a text display or a dyed block.
    pub(crate) fn fin_color(&mut self, v: &Value, ex: &mut Exec, host: &mut dyn Host) -> Value {
        if matches!(v, Value::Entity(_)) {
            return match host.server_op(SrvOp::Fin(FinOp::Mob(v, MobPart::Color, None))) {
                Some(Value::Text(dye)) => crate::block_looks::dye_color(&dye),
                Some(c) => c,
                None => Value::None,
            };
        }
        match self.par_block(v, ex, host) {
            Some(at) => crate::block_looks::block_color(&at, host),
            None => Value::None,
        }
    }

    /// Change it; `None` resets a text display.
    pub(crate) fn fin_paint(
        &mut self,
        v: &Value,
        color: Option<&Value>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        if let Value::Entity(e) = v {
            let new = match color {
                // A text display takes any colour.
                Some(c) if e.kind == "text_display" => crate::item_comps::rgb_value(c)?,
                Some(c) => Value::Text(crate::item_comps::dye_value(c)?.into()),
                None => Value::None,
            };
            host.server_op(SrvOp::Fin(FinOp::Mob(v, MobPart::Color, Some(&new))));
            return Ok(());
        }
        match (self.par_block(v, ex, host), color) {
            (Some(at), Some(c)) => crate::block_looks::paint_block(&at, c, host),
            _ => Ok(()),
        }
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
    pub(crate) fn fin_passengers(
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
