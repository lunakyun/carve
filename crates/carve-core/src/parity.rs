//! Skript syntax that was marked "not built yet" on the parity page:
//! command block mode, repair, loot generation, beehive storage, item
//! despawning, egg hatching, fire resistance, books, lids, axolotls playing
//! dead, game effects, custom tags, dynamic `run`, display rotation,
//! firework effects, former and future states, furnace times, humidity and a
//! few more expressions.
//!
//! The compiler calls [`parse_effect`] before its other effect parsers, the
//! expression parser calls `P::parity_head`, `P::parity_poss` and
//! `P::parity_post`. Game work goes through the one `Host::parity` call.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::block_ops::BlockPos;
use crate::compile::Effect;
use crate::engine::{Engine, Exec};
use crate::events_game::Ev;
use crate::events_world_vehicles::ExtEvent as WorldEv;
use crate::expr::{Env, Expr, P, Ty, parse_expr};
use crate::host::{Host, LogLevel};
use crate::item_meta::ItemMeta;
use crate::lexer::Tok;
use crate::pattern::{Capture, Pattern};
use crate::potions_particles_queues::Obj;
use crate::skbee_nbt::{Compound, Tag};
use crate::value::{EntityRef, PlayerRef, Value};

// -------------------------------------------------------------------- host

/// Work for `Host::parity`.
#[derive(Debug, Clone, PartialEq)]
pub enum HostOp {
    /// Set the `conditional` property of a command block.
    Conditional(BlockPos, bool),
    /// Replace a block entity's data (network NBT).
    BlockNbt(BlockPos, Vec<u8>),
    /// Show a container lid open or shut to the players nearby.
    Lid(BlockPos, bool),
    /// A world event (level event id and data) at a block.
    WorldEvent(BlockPos, i32, i32),
    /// An entity status, by name, for the players in the entity's world.
    Status(String, &'static str),
    /// Show an axolotl as playing dead (or not).
    PlayDead(String, bool),
    OpenBook(PlayerRef, Value),
    /// Open the book `.1` has in an equipment slot for player `.0`.
    OpenHeld(PlayerRef, PlayerRef, u8),
    /// Repair or (un)fireproof a stack in a player's equipment slot
    /// (0 main hand, 1 off hand, 2 helmet, 3 chestplate, 4 leggings, 5 boots).
    Slot(PlayerRef, u8, SlotEdit),
    /// Read (`None`) or set a display entity's left (true) or right rotation,
    /// as `x, y, z, w`. Reads answer a quaternion.
    Rotation(String, bool, Option<[f32; 4]>),
    /// When was this interaction entity clicked: 0 attacked, 1 used, 2 either.
    /// Answers a date.
    LastClick(String, u8),
    /// First (true) or last login of a player uuid. Answers a date.
    Login(String, bool),
    /// Who holds the leash of this entity uuid.
    LeashHolder(String),
    /// The leash of `.0` is now held by `.1`, or nothing.
    Leashed(String, Option<Value>),
    /// Add explosions to the firework rocket in an equipment slot.
    Fireworks(PlayerRef, u8, Vec<Firework>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotEdit {
    /// Take off this much damage, or all of it.
    Repair(Option<u32>),
    FireResistant(bool),
}

/// Set by the parser when a script reads click times, so the game only tracks
/// them when needed.
static USES_CLICKS: AtomicBool = AtomicBool::new(false);
/// The same for leash holders.
static USES_LEASH: AtomicBool = AtomicBool::new(false);
/// The same for login times.
static USES_LOGINS: AtomicBool = AtomicBool::new(false);

#[must_use]
pub fn uses_logins() -> bool {
    USES_LOGINS.load(Ordering::Relaxed)
}

#[must_use]
pub fn uses_clicks() -> bool {
    USES_CLICKS.load(Ordering::Relaxed)
}

#[must_use]
pub fn uses_leash() -> bool {
    USES_LEASH.load(Ordering::Relaxed)
}

// ------------------------------------------------------------------ syntax

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FurnaceTime {
    Cook,
    Total,
    Fuel,
}

impl FurnaceTime {
    fn key(self) -> &'static str {
        match self {
            FurnaceTime::Cook => "cooking_time_spent",
            FurnaceTime::Total => "cooking_total_time",
            FurnaceTime::Fuel => "lit_time_remaining",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XOp {
    /// Left (true) or right transformation rotation of a display.
    Rotation(bool),
    /// Firework effect: shape, flicker, trail, how many of the values are
    /// the main colors (the rest are fade colors).
    Firework(&'static str, bool, bool, u8),
    /// `<location> with yaw / pitch`: has yaw, has pitch.
    Facing(bool, bool),
    Furnace(FurnaceTime),
    Humidity,
    Initiator,
    LastClick(u8),
    Login(bool),
    LeashHolder,
    /// Block id at the event block's place (grow: the old block value).
    Former,
    Future,
    MovedBlocks,
    /// A player's equipment slot, only as the target of `repair` and
    /// `make ... fire resistant` (numbered as `HostOp::Slot`).
    Slot(u8),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PExpr {
    pub op: XOp,
    pub args: Vec<Expr>,
}

impl PExpr {
    pub fn ty(&self) -> Ty {
        match self.op {
            XOp::Facing(..) | XOp::Initiator => Ty::Location,
            XOp::Furnace(_) => Ty::Timespan,
            XOp::Humidity => Ty::Number,
            XOp::LastClick(_) | XOp::Login(_) => Ty::Date,
            XOp::Former | XOp::Future => Ty::Item,
            XOp::MovedBlocks => Ty::List,
            XOp::Rotation(_) | XOp::Firework(..) | XOp::LeashHolder => Ty::Object,
            XOp::Slot(_) => Ty::Item,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Set,
    Add,
    Remove,
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FOp {
    Conditional(bool),
    Repair,
    GenerateLoot,
    Hide,
    Store,
    Release,
    ClearStore,
    Despawn(bool),
    Hatch(bool),
    FireResistant(bool),
    OpenBook,
    Lid(bool),
    PlayDead(bool),
    /// World event id and data.
    Effect(i32, i32),
    EntityEffect(&'static str),
    Poison,
    Cure,
    RegisterTag(crate::skbee_raytrace_world::TagKind),
    Run,
    Change(Change),
    /// Add firework effects to the rocket in an equipment slot.
    AddFirework(u8),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PFx {
    pub op: FOp,
    pub args: Vec<Option<Expr>>,
}

const FURNACE_WORDS: &[(&str, FurnaceTime)] = &[
    ("cook time", FurnaceTime::Cook),
    ("cooking time", FurnaceTime::Cook),
    ("total cook time", FurnaceTime::Total),
    ("total cooking time", FurnaceTime::Total),
    ("fuel burn time", FurnaceTime::Fuel),
    ("fuel burning time", FurnaceTime::Fuel),
    ("burn time", FurnaceTime::Fuel),
];

// ----------------------------------------------------------- game effects

/// Skript-style game effect names and the world event they are.
const WORLD_EFFECTS: &[(&str, i32, i32)] = &[
    ("dispenser dispense sound", 1000, 0),
    ("click sound", 1000, 0),
    ("dispenser fail sound", 1001, 0),
    ("dispenser launch sound", 1002, 0),
    ("firework shoot sound", 1004, 0),
    ("extinguish sound", 1009, 0),
    ("ghast warning", 1015, 0),
    ("ghast shoot", 1016, 0),
    ("dragon fireball shoot", 1017, 0),
    ("blaze shoot", 1018, 0),
    ("zombie chew wooden door", 1019, 0),
    ("zombie chew iron door", 1020, 0),
    ("zombie break wooden door", 1021, 0),
    ("wither break block", 1022, 0),
    ("wither shoot", 1024, 0),
    ("bat takeoff", 1025, 0),
    ("zombie infect", 1026, 0),
    ("zombie converted", 1027, 0),
    ("anvil break", 1029, 0),
    ("anvil use", 1030, 0),
    ("anvil land", 1031, 0),
    ("portal travel", 1032, 0),
    ("chorus flower grow", 1033, 0),
    ("chorus flower death", 1034, 0),
    ("brewing stand brew", 1035, 0),
    ("end portal spawn", 1038, 0),
    ("phantom bite", 1039, 0),
    ("grindstone use", 1042, 0),
    ("page turn", 1043, 0),
    ("smithing table use", 1044, 0),
    ("composter fill", 1500, 0),
    ("lava extinguish", 1501, 0),
    ("redstone torch burnout", 1502, 0),
    ("end portal frame fill", 1503, 0),
    ("bone meal", 1505, 15),
    ("dispenser smoke", 2000, 1),
    ("shoot smoke", 2000, 1),
    ("block break", 2001, 1),
    ("potion break", 2002, 0x38_5D_C6),
    ("ender signal", 2003, 0),
    ("mobspawner flames", 2004, 0),
    ("instant potion break", 2007, 0x38_5D_C6),
    ("dragon breath break", 2006, 0),
    ("water evaporating", 2009, 0),
    ("white smoke", 2010, 1),
    ("wax on", 3003, 0),
    ("wax off", 3004, 0),
    ("copper scrape", 3005, 0),
    ("electric spark effect", 3002, -1),
    ("jukebox stop", 1011, 0),
];

/// Entity effect names and the entity status they are.
const ENTITY_EFFECTS: &[(&str, &str)] = &[
    ("death animation", "death"),
    ("love hearts", "in-love-hearts"),
    ("taming success", "taming-succeeded"),
    ("taming failure", "taming-failed"),
    ("totem resurrect", "protected-from-death"),
    ("wolf shake", "shake"),
    ("sheep eat grass", "eat-grass"),
    ("iron golem attack", "start-attacking"),
    ("iron golem offer flower", "offer-flower"),
    ("iron golem stop offering flower", "stop-offer-flower"),
    ("villager angry", "villager-angry"),
    ("villager happy", "villager-happy"),
    ("villager sweat", "villager-sweat"),
    ("villager heart", "love-hearts"),
    ("witch magic", "witch-hat-magic"),
    ("zombie villager cure", "zombie-converting"),
    ("firework explode", "fireworks-explode"),
    ("ravager roar", "ravager-roared"),
    ("ravager stunned", "ravager-stunned"),
    ("entity poof", "poof"),
    ("entity jump", "jump"),
];

/// The words for a player's equipment slots.
const EQUIPMENT: &[(&str, u8)] = &[
    ("tool", 0),
    ("held item", 0),
    ("item", 0),
    ("main hand item", 0),
    ("off hand item", 1),
    ("off hand tool", 1),
    ("offhand item", 1),
    ("offhand tool", 1),
    ("helmet", 2),
    ("chestplate", 3),
    ("leggings", 4),
    ("boots", 5),
];

// ---------------------------------------------------------------- patterns

fn raw() -> Vec<(&'static str, FOp)> {
    use FOp::*;
    vec![
        (
            "make [the] command block[s] [at] %object% conditional",
            Conditional(true),
        ),
        (
            "make [the] command block[s] [at] %object% unconditional",
            Conditional(false),
        ),
        (
            "make [the] command block[s] [at] %object% not conditional",
            Conditional(false),
        ),
        ("repair %object% [by %number%]", Repair),
        (
            "(add|insert) %object% [in] to [the] (stored entities|entity storage) of %location%",
            Store,
        ),
        (
            "(add|insert) %object% into [the] (stored entities|entity storage) of %location%",
            Store,
        ),
        (
            "(release|evict) [the] (stored entities|entity storage) of %location% [for %timespan%]",
            Release,
        ),
        (
            "(clear|empty) [the] (stored entities|entity storage) of %location%",
            ClearStore,
        ),
        (
            "(prevent|disallow) %object% from (naturally despawning|despawning naturally)",
            Despawn(false),
        ),
        ("allow natural despawning of %object%", Despawn(true)),
        (
            "allow %object% to (naturally despawn|despawn naturally)",
            Despawn(true),
        ),
        (
            "make %object% (fire resistant|resistant to fire)",
            FireResistant(true),
        ),
        (
            "make %object% not (fire resistant|resistant to fire)",
            FireResistant(false),
        ),
        ("open [the] lid[s] (of|for) %object%", Lid(true)),
        ("close [the] lid[s] (of|for) %object%", Lid(false)),
        ("open %object%'s lid[s]", Lid(true)),
        ("close %object%'s lid[s]", Lid(false)),
        ("make %object% (start playing|play) dead", PlayDead(true)),
        ("force %object% to (start playing|play) dead", PlayDead(true)),
        ("make %object% (stop playing|not play) dead", PlayDead(false)),
        ("force %object% to (stop playing|not play) dead", PlayDead(false)),
    ]
}

fn patterns() -> &'static [Pattern<FOp>] {
    static P: OnceLock<Vec<Pattern<FOp>>> = OnceLock::new();
    P.get_or_init(|| {
        let mut r = raw();
        r.sort_by_key(|(s, _)| std::cmp::Reverse(s.len()));
        r.into_iter()
            .filter_map(|(s, k)| Pattern::new(s, k).ok())
            .collect()
    })
}

/// Every pattern compiles (used by a test).
pub fn check_patterns() -> Result<usize, String> {
    let r = raw();
    for (s, k) in &r {
        Pattern::new(s, *k).map_err(|e| format!("{s}: {e}"))?;
    }
    Ok(r.len())
}

fn lit(t: Option<&Tok>, words: &[&str]) -> bool {
    t.is_some_and(|t| words.iter().any(|w| t.is_lit(w)))
}

/// The tokens spell exactly these words.
fn words_are(toks: &[Tok], words: &str) -> bool {
    let w: Vec<&str> = words.split(' ').collect();
    toks.len() == w.len() && toks.iter().zip(w).all(|(t, w)| t.is_lit(w))
}

fn fx(op: FOp, args: Vec<Option<Expr>>) -> Effect {
    Effect::Parity(Box::new(PFx { op, args }))
}

fn expr(toks: &[Tok], env: &Env) -> Result<Expr, String> {
    if toks.is_empty() {
        return Err("missing value".into());
    }
    parse_expr(toks, env)
}

/// An effect of this module. `Ok(None)`: not one of ours.
pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some(Tok::Word(first)) = toks.first() else {
        return Ok(None);
    };
    let first = first.to_ascii_lowercase();
    match first.as_str() {
        "hide" => return hide(toks, env),
        "make" if lit(toks.get(1), &["the", "egg"]) => {
            let at = if lit(toks.get(1), &["the"]) { 2 } else { 1 };
            let rest = toks.get(at..).unwrap_or_default();
            let hatch = if words_are(rest, "egg hatch") {
                Some(true)
            } else if words_are(rest, "egg not hatch") {
                Some(false)
            } else {
                None
            };
            if let Some(on) = hatch {
                if env.world_event != Some(WorldEv::EggThrow)
                    && env.ev_fields != crate::events_blocks_players::ExtEvent::EggThrow.fields()
                {
                    return Err("'make the egg hatch' only works in 'on egg throw'".into());
                }
                return Ok(Some(fx(FOp::Hatch(on), Vec::new())));
            }
        }
        "set" | "add" | "remove" | "reset" => {
            if let Some(e) = change(toks, env)? {
                return Ok(Some(e));
            }
        }
        "play" | "show" | "draw" => {
            if let Some(e) = game_effect(toks, env)? {
                return Ok(Some(e));
            }
        }
        "poison" | "cure" | "unpoison" => return Ok(poison(toks, env)),
        "register" => return register_tag(toks, env),
        "run" | "execute" => return run_function(toks, env),
        "generate" => return generate_loot(toks, env),
        _ => {}
    }
    if let Some(e) = equipment(toks, env)? {
        return Ok(Some(e));
    }
    for p in patterns() {
        let Ok(caps) = p.matches(toks, env) else {
            continue;
        };
        let args: Vec<Option<Expr>> = caps
            .into_iter()
            .map(|c| match c {
                Some(Capture::Expr(e)) => Some(e),
                _ => None,
            })
            .collect();
        return Ok(Some(fx(p.kind, args)));
    }
    Ok(None)
}

/// `repair player's helmet [by 5]`, `make player's tool [not] fire resistant`.
fn equipment(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let n = toks.len();
    if lit(toks.first(), &["open", "show"]) && lit(toks.get(1), &["book"]) {
        return open_book(toks, env);
    }
    let ends = |words: &str| {
        let k = words.split(' ').count();
        n.checked_sub(k)
            .filter(|&i| words_are(toks.get(i..).unwrap_or_default(), words))
    };
    let (op, end, amount) = if lit(toks.first(), &["repair"]) {
        match toks.iter().rposition(|t| t.is_lit("by")) {
            Some(by) => (
                FOp::Repair,
                by,
                Some(expr(toks.get(by + 1..).unwrap_or_default(), env)?),
            ),
            None => (FOp::Repair, n, None),
        }
    } else if lit(toks.first(), &["make"]) {
        let found = [
            ("not fire resistant", false),
            ("not resistant to fire", false),
            ("fire resistant", true),
            ("resistant to fire", true),
        ]
        .iter()
        .find_map(|(w, on)| ends(w).map(|i| (FOp::FireResistant(*on), i, None)));
        match found {
            Some(f) => f,
            None => return Ok(None),
        }
    } else {
        return Ok(None);
    };
    let target = toks.get(1..end).unwrap_or_default();
    let Some(s) = target.iter().position(|t| t.is_lit("'s")) else {
        return Ok(None);
    };
    let tail = target.get(s + 1..).unwrap_or_default();
    let Some((_, slot)) = EQUIPMENT.iter().find(|(w, _)| words_are(tail, w)) else {
        return Ok(None);
    };
    let who = expr(target.get(..s).unwrap_or_default(), env)?;
    let slot = node(XOp::Slot(*slot), vec![who]);
    Ok(Some(fx(op, vec![Some(slot), amount])))
}

/// `open book <book> to <player>`; the book may be `<player>'s tool`, which
/// keeps its title and pages.
fn open_book(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some(to) = toks.iter().rposition(|t| t.is_lit("to") || t.is_lit("for")) else {
        return Ok(None);
    };
    let mut book = toks.get(2..to).unwrap_or_default();
    if lit(book.first(), &["of"]) {
        book = book.get(1..).unwrap_or_default();
    }
    // `open book to player` and `open book in main hand to player` are the
    // older effect for the book the player holds.
    if book.is_empty() || lit(book.first(), &["in"]) {
        return Ok(None);
    }
    let held = book.iter().position(|t| t.is_lit("'s")).and_then(|s| {
        let tail = book.get(s + 1..)?;
        let slot = EQUIPMENT.iter().find(|(w, n)| *n < 2 && words_are(tail, w))?.1;
        Some((s, slot))
    });
    let book = match held {
        Some((s, slot)) => node(
            XOp::Slot(slot),
            vec![expr(book.get(..s).unwrap_or_default(), env)?],
        ),
        None => expr(book, env)?,
    };
    let to = expr(toks.get(to + 1..).unwrap_or_default(), env)?;
    Ok(Some(fx(FOp::OpenBook, vec![Some(book), Some(to)])))
}

fn hide(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let n = toks.len();
    let tail = |k: usize| n.checked_sub(k).and_then(|i| toks.get(i..));
    let end = [4, 3].into_iter().find(|&k| {
        tail(k).is_some_and(|t| {
            lit(t.first(), &["in", "on", "from"])
                && lit(t.last(), &["list"])
                && lit(t.get(t.len().wrapping_sub(2)), &["server"])
                && (k == 3 || lit(t.get(1), &["the"]))
        })
    });
    let Some(k) = end else {
        return Ok(None);
    };
    if env.world_event != Some(WorldEv::ServerListPing) {
        return Err("players can only be hidden from the server list in 'on server list ping'".into());
    }
    let mut who = toks.get(1..n - k).unwrap_or_default();
    if let Some(s) = who.iter().position(|t| t.is_lit("'s")) {
        if !lit(who.get(s + 1), &["info", "information"]) || who.len() != s + 2 {
            return Ok(None);
        }
        who = who.get(..s).unwrap_or_default();
    }
    Ok(Some(fx(FOp::Hide, vec![Some(expr(who, env)?)])))
}

/// `add <firework effect> to firework effects of <player>'s tool`.
fn add_firework(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let n = toks.len();
    let Some(to) = toks.iter().rposition(|t| t.is_lit("to")) else {
        return Ok(None);
    };
    let mut i = to + 1;
    i += usize::from(lit(toks.get(i), &["the"]));
    if !lit(toks.get(i), &["firework", "fireworks"]) {
        return Ok(None);
    }
    i += 1;
    i += usize::from(lit(toks.get(i), &["effect", "effects"]));
    if !lit(toks.get(i), &["of"]) {
        return Ok(None);
    }
    let owner = toks.get(i + 1..n).unwrap_or_default();
    let slot = owner.iter().position(|t| t.is_lit("'s")).and_then(|s| {
        let tail = owner.get(s + 1..)?;
        let slot = EQUIPMENT.iter().find(|(w, n)| *n < 2 && words_are(tail, w))?.1;
        Some((s, slot))
    });
    let Some((s, slot)) = slot else {
        return Err("firework effects can only be added to a player's tool or off hand item".into());
    };
    let who = expr(owner.get(..s).unwrap_or_default(), env)?;
    let what = expr(toks.get(1..to).unwrap_or_default(), env)?;
    Ok(Some(fx(FOp::AddFirework(slot), vec![Some(what), Some(who)])))
}

fn change(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    if lit(toks.first(), &["add"])
        && toks.iter().any(|t| t.is_lit("firework") || t.is_lit("fireworks"))
        && let Some(e) = add_firework(toks, env)?
    {
        return Ok(Some(e));
    }
    // Only lines that name a furnace time or a rotation are looked at.
    if !toks.iter().any(|t| t.is_lit("time") || t.is_lit("rotation")) {
        return Ok(None);
    }
    let (mode, target, value) = match toks.first() {
        Some(t) if t.is_lit("set") => {
            let Some(to) = toks.iter().rposition(|t| t.is_lit("to")) else {
                return Ok(None);
            };
            (Change::Set, toks.get(1..to), toks.get(to + 1..))
        }
        Some(t) if t.is_lit("add") => {
            let Some(to) = toks.iter().position(|t| t.is_lit("to")) else {
                return Ok(None);
            };
            (Change::Add, toks.get(to + 1..), toks.get(1..to))
        }
        Some(t) if t.is_lit("remove") => {
            let Some(at) = toks.iter().position(|t| t.is_lit("from")) else {
                return Ok(None);
            };
            (Change::Remove, toks.get(at + 1..), toks.get(1..at))
        }
        _ => (Change::Reset, toks.get(1..), None),
    };
    let target = target.unwrap_or_default();
    let target = match furnace_target(target, env)? {
        Some(t) => Box::new(t),
        None => match expr(target, env) {
            Ok(Expr::Parity(t)) => t,
            _ => return Ok(None),
        },
    };
    if !matches!(target.op, XOp::Furnace(_) | XOp::Rotation(_)) {
        return Ok(None);
    }
    if matches!(target.op, XOp::Rotation(_)) && matches!(mode, Change::Add | Change::Remove) {
        return Err("a rotation can only be set or reset".into());
    }
    let value = match value {
        Some(v) => Some(expr(v, env)?),
        None => None,
    };
    Ok(Some(fx(
        FOp::Change(mode),
        vec![Some(Expr::Parity(target)), value],
    )))
}

/// `[the] [furnace] cook time of %block%` or `%block%'s cook time`, as what
/// `set`, `add`, `remove` and `reset` change.
fn furnace_target(toks: &[Tok], env: &Env) -> Result<Option<PExpr>, String> {
    let toks = match toks.first() {
        Some(t) if t.is_lit("the") => toks.get(1..).unwrap_or_default(),
        _ => toks,
    };
    let strip = |w: &[Tok]| -> Option<FurnaceTime> {
        let w = match w.first() {
            Some(t) if t.is_lit("furnace") => w.get(1..).unwrap_or_default(),
            _ => w,
        };
        FURNACE_WORDS
            .iter()
            .find(|(words, _)| words_are(w, words))
            .map(|(_, t)| *t)
    };
    let found = match toks.iter().position(|t| t.is_lit("of")) {
        Some(of) => strip(toks.get(..of).unwrap_or_default()).map(|t| (t, toks.get(of + 1..))),
        None => None,
    };
    let found = found.or_else(|| {
        let s = toks.iter().rposition(|t| t.is_lit("'s"))?;
        strip(toks.get(s + 1..)?).map(|t| (t, toks.get(..s)))
    });
    let Some((time, at)) = found else {
        return Ok(None);
    };
    Ok(Some(PExpr {
        op: XOp::Furnace(time),
        args: vec![expr(at.unwrap_or_default(), env)?],
    }))
}

fn game_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let words = |a: usize, b: usize| -> Option<String> {
        let mut out = Vec::new();
        for t in toks.get(a..b)? {
            match t {
                Tok::Word(w) => out.push(w.to_ascii_lowercase()),
                _ => return None,
            }
        }
        Some(out.join(" "))
    };
    for split in 2..toks.len() {
        let sep = toks.get(split);
        if !lit(sep, &["at", "on"]) {
            continue;
        }
        let from = if lit(toks.get(1), &["a", "an", "the"]) {
            2
        } else {
            1
        };
        let Some(name) = words(from, split) else {
            continue;
        };
        let name = name
            .strip_suffix(" effect")
            .filter(|n| *n != "electric spark")
            .unwrap_or(&name);
        let target = toks.get(split + 1..).unwrap_or_default();
        if lit(sep, &["on"])
            && let Some((_, status)) = ENTITY_EFFECTS.iter().find(|(n, _)| *n == name)
        {
            return Ok(Some(fx(
                FOp::EntityEffect(status),
                vec![Some(expr(target, env)?)],
            )));
        }
        if let Some((_, id, data)) = WORLD_EFFECTS.iter().find(|(n, _, _)| *n == name) {
            return Ok(Some(fx(FOp::Effect(*id, *data), vec![Some(expr(target, env)?)])));
        }
    }
    Ok(None)
}

/// `poison <entity>` for things that are not typed as players; the older
/// pattern keeps the player lines.
fn poison(toks: &[Tok], env: &Env) -> Option<Effect> {
    let cure = !lit(toks.first(), &["poison"]);
    let (who, span) = if cure {
        let mut end = toks.len();
        if words_are(toks.get(end.saturating_sub(2)..).unwrap_or_default(), "of poison")
            || words_are(
                toks.get(end.saturating_sub(2)..).unwrap_or_default(),
                "from poison",
            )
        {
            end -= 2;
        }
        (toks.get(1..end)?, None)
    } else {
        match toks.iter().position(|t| t.is_lit("for")) {
            Some(i) => (toks.get(1..i)?, Some(toks.get(i + 1..)?)),
            None => (toks.get(1..)?, None),
        }
    };
    let who = expr(who, env).ok()?;
    if who.ty(env) != Ty::Object {
        return None;
    }
    let span = match span {
        Some(s) => Some(expr(s, env).ok()?),
        None => None,
    };
    Some(fx(
        if cure { FOp::Cure } else { FOp::Poison },
        vec![Some(who), span],
    ))
}

fn register_tag(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    use crate::skbee_raytrace_world::TagKind;
    let Some(tag) = toks.iter().position(|t| t.is_lit("tag")) else {
        return Ok(None);
    };
    let mut kind = TagKind::Any;
    for t in toks.get(1..tag).unwrap_or_default() {
        if t.is_lit("block") {
            kind = TagKind::Block;
        } else if t.is_lit("item") {
            kind = TagKind::Item;
        } else if !["a", "an", "new", "custom", "entity"].iter().any(|w| t.is_lit(w)) {
            return Ok(None);
        }
    }
    let usage = "expected 'register a custom item tag named \"name\" using diamond sword and stick'";
    if !lit(toks.get(tag + 1), &["named"]) {
        return Err(usage.into());
    }
    let with = toks
        .iter()
        .position(|t| t.is_lit("containing") || t.is_lit("using"))
        .ok_or(usage)?;
    let name = expr(toks.get(tag + 2..with).unwrap_or_default(), env)?;
    let rest = toks.get(with + 1..).unwrap_or_default();
    let items = match crate::list_literals::split_items(rest, env) {
        Some(items) => items,
        None => vec![expr(rest, env)?],
    };
    let mut args = vec![Some(name)];
    args.extend(items.into_iter().map(Some));
    Ok(Some(fx(FOp::RegisterTag(kind), args)))
}

fn run_function(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let mut i = 1;
    if lit(toks.get(i), &["the"]) {
        i += 1;
    }
    if !lit(toks.get(i), &["function"]) {
        return Ok(None);
    }
    i += 1;
    if lit(toks.get(i), &["named"]) {
        i += 1;
    }
    let with = toks.iter().position(|t| t.is_lit("with")).unwrap_or(toks.len());
    let name = expr(toks.get(i..with).unwrap_or_default(), env)?;
    let mut args = vec![Some(name)];
    if with < toks.len() {
        if !lit(toks.get(with + 1), &["args", "argument", "arguments", "arg"]) {
            return Err("expected 'run function \"name\" with arguments ...'".into());
        }
        let rest = toks.get(with + 2..).unwrap_or_default();
        let items = match crate::list_literals::split_items(rest, env) {
            Some(items) => items,
            None => vec![expr(rest, env)?],
        };
        args.extend(items.into_iter().map(Some));
    }
    Ok(Some(fx(FOp::Run, args)))
}

/// `generate loot of loot table "x" [using loot context at %location%] in %where%`.
fn generate_loot(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let mut i = 1;
    if lit(toks.get(i), &["the"]) {
        i += 1;
    }
    if !lit(toks.get(i), &["loot"]) {
        return Ok(None);
    }
    i += 1;
    let usage = "expected 'generate loot of loot table \"chests/simple_dungeon\" in <chest or player>'";
    if !lit(toks.get(i), &["of", "using"]) {
        return Err(usage.into());
    }
    i += 1;
    let into = toks.iter().rposition(|t| t.is_lit("in")).ok_or(usage)?;
    let context = toks
        .iter()
        .position(|t| t.is_lit("context"))
        .filter(|c| *c < into);
    let end = match context {
        Some(c) => toks
            .iter()
            .take(c)
            .rposition(|t| t.is_lit("using") || t.is_lit("with"))
            .filter(|p| *p > i)
            .ok_or(usage)?,
        None => into,
    };
    // `loot table "x"` or any value that names a table.
    let mut table = toks.get(i..end).unwrap_or_default();
    if lit(table.first(), &["the"]) && lit(table.get(1), &["loot"]) {
        table = table.get(1..).unwrap_or_default();
    }
    if lit(table.first(), &["loot"]) && lit(table.get(1), &["table"]) {
        table = table.get(2..).unwrap_or_default();
    }
    let table = expr(table, env)?;
    let mut place = toks.get(into + 1..).unwrap_or_default();
    // `player's inventory`, `{_block}'s inventory`, `inventory of player`.
    if lit(place.last(), &["inventory"]) && lit(place.get(place.len().wrapping_sub(2)), &["'s"]) {
        place = place.get(..place.len() - 2).unwrap_or_default();
    } else if lit(place.first(), &["inventory"]) && lit(place.get(1), &["of"]) {
        place = place.get(2..).unwrap_or_default();
    }
    Ok(Some(fx(
        FOp::GenerateLoot,
        vec![Some(table), Some(expr(place, env)?)],
    )))
}

// ------------------------------------------------------------- expressions

fn node(op: XOp, args: Vec<Expr>) -> Expr {
    Expr::Parity(Box::new(PExpr { op, args }))
}

/// Shapes of firework effects, by the words that name them.
const SHAPES: &[(&str, &str)] = &[
    ("small ball", "small_ball"),
    ("large ball", "large_ball"),
    ("ball", "small_ball"),
    ("star", "star"),
    ("burst", "burst"),
    ("creeper", "creeper"),
];

impl P<'_> {
    /// The words from `at` on spell `words`.
    fn par_words(&self, at: usize, words: &str) -> Option<usize> {
        let mut n = 0;
        for w in words.split(' ') {
            // The caller tries growing slices of a line: say when more may help.
            if at + n >= self.toks.len() {
                self.hit_end.set(true);
            }
            if !self.toks.get(at + n).is_some_and(|t| t.is_lit(w)) {
                return None;
            }
            n += 1;
        }
        Some(n)
    }

    /// `[the] [furnace] (cook|total cook|fuel burn) time` from `at`.
    fn par_furnace(&self, at: usize) -> Option<(FurnaceTime, usize)> {
        let skip = usize::from(self.par_words(at, "furnace").is_some());
        for (words, t) in FURNACE_WORDS {
            if let Some(n) = self.par_words(at + skip, words) {
                return Some((*t, skip + n));
            }
        }
        None
    }

    fn par_of(&mut self, op: XOp, what: &str) -> Result<Expr, String> {
        if self.par_words(self.pos, "of").is_none() {
            return Err(format!("expected 'of' after '{what}'"));
        }
        self.pos += 1;
        let e = self.primary()?;
        Ok(node(op, vec![e]))
    }

    fn par_firework(&mut self, start: usize) -> Result<Option<Expr>, String> {
        let (mut flicker, mut trail) = (false, false);
        let mut at = start;
        loop {
            if self.par_words(at, "flickering").is_some() {
                flicker = true;
            } else if self.par_words(at, "trailing").is_some() {
                trail = true;
            } else {
                break;
            }
            at += 1;
        }
        let Some((shape, n)) = SHAPES
            .iter()
            .find_map(|(w, s)| self.par_words(at, w).map(|n| (*s, n)))
        else {
            return Ok(None);
        };
        at += n;
        at += usize::from(self.par_words(at, "firework").is_some());
        at += usize::from(self.par_words(at, "effect").is_some());
        if self.par_words(at, "colored").is_none() && self.par_words(at, "coloured").is_none() {
            return Ok(None);
        }
        self.pos = at + 1;
        let mut args = self.par_colors()?;
        let main = args.len() as u8;
        let fade = ["fading", "fade"]
            .iter()
            .any(|w| self.par_words(self.pos, w).is_some());
        if fade {
            self.pos += 1;
            self.pos += usize::from(self.par_words(self.pos, "to").is_some());
            args.extend(self.par_colors()?);
        }
        Ok(Some(node(XOp::Firework(shape, flicker, trail, main), args)))
    }

    /// `red`, `red and blue`, `red, green and blue`.
    fn par_colors(&mut self) -> Result<Vec<Expr>, String> {
        let mut all = vec![self.primary()?];
        // `and` or `,` may follow.
        while self.par_words(self.pos, "and").is_some()
            || self.toks.get(self.pos).is_some_and(|t| t.is_lit(","))
        {
            let save = self.pos;
            self.pos += 1;
            match self.primary() {
                Ok(e) if !matches!(e, Expr::Text(_) | Expr::Num(_)) => all.push(e),
                _ => {
                    self.pos = save;
                    break;
                }
            }
        }
        Ok(all)
    }

    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn parity_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        // `cook time of`, `total cook time of` and `burn time of` are read by
        // `expr_item_world_facts`; only the longer spellings are ours.
        if !matches!(lw, "cook" | "total" | "burn")
            && let Some((t, n)) = self.par_furnace(start)
        {
            self.pos = start + n;
            return self.par_of(XOp::Furnace(t), "furnace time").map(Some);
        }
        match lw {
            "left" | "right" => {
                let skip = usize::from(self.par_words(self.pos, "transformation").is_some());
                if self.par_words(self.pos + skip, "rotation of").is_some() {
                    self.pos += skip + 1;
                    return self.par_of(XOp::Rotation(lw == "left"), "rotation").map(Some);
                }
            }
            "flickering" | "trailing" | "small" | "large" | "ball" | "star" | "burst" | "creeper" => {
                if let Some(e) = self.par_firework(start)? {
                    return Ok(Some(e));
                }
            }
            "humidity" | "humidities" => {
                return self.par_of(XOp::Humidity, "humidity").map(Some);
            }
            "initiator" | "event-initiator" => {
                if self.env.ext_event != Some(Ev::InvMove) {
                    return Err("'initiator inventory' only works in 'on inventory item move'".into());
                }
                self.pos += usize::from(
                    self.par_words(self.pos, "inventory").is_some()
                        || self.par_words(self.pos, "-inventory").is_some(),
                );
                return Ok(Some(node(XOp::Initiator, Vec::new())));
            }
            "event-initiator-inventory" | "initiator-inventory" => {
                if self.env.ext_event != Some(Ev::InvMove) {
                    return Err("'initiator inventory' only works in 'on inventory item move'".into());
                }
                return Ok(Some(node(XOp::Initiator, Vec::new())));
            }
            "leash" => {
                if self
                    .par_words(self.pos, "holder")
                    .or_else(|| self.par_words(self.pos, "holders"))
                    .is_some()
                    && self.par_words(self.pos + 1, "of").is_some()
                {
                    self.pos += 1;
                    USES_LEASH.store(true, Ordering::Relaxed);
                    return self.par_of(XOp::LeashHolder, "leash holder").map(Some);
                }
            }
            "moved" if self.par_words(self.pos, "blocks").is_some() => {
                if !self.env.ev_fields.iter().any(|(n, _)| *n == "event-blocks") {
                    return Err(
                        "'moved blocks' only works in 'on piston extend' and 'on piston retract'".into(),
                    );
                }
                self.pos += 1;
                return Ok(Some(node(XOp::MovedBlocks, Vec::new())));
            }
            "first" | "last" => {
                if self.par_words(self.pos, "login").is_some() {
                    self.pos += 1;
                    USES_LOGINS.store(true, Ordering::Relaxed);
                    return self.par_of(XOp::Login(lw == "first"), "login").map(Some);
                }
                if lw == "last"
                    && ["date", "time", "dates", "times"]
                        .iter()
                        .any(|w| self.par_words(self.pos, w).is_some())
                    && let Some(e) = self.par_last_click()?
                {
                    return Ok(Some(e));
                }
            }
            "former" | "past" | "old" | "future" | "new" | "to-be" => {
                let skip = usize::from(self.par_words(self.pos, "state").is_some());
                let skip = skip + usize::from(self.par_words(self.pos + skip, "of").is_some());
                let at = self.pos + skip;
                let at = at + usize::from(self.par_words(at, "the").is_some());
                let block = self.par_words(at, "event-block").is_some();
                let plain = self.par_words(at, "block").is_some();
                // `new block` and `old block` already name values of some events.
                if (block || (plain && skip > 0)) && self.par_block_event() {
                    self.pos = at + 1;
                    return self
                        .par_state(!matches!(lw, "future" | "new" | "to-be"))
                        .map(Some);
                }
            }
            "event-block" if self.par_block_event() => {
                let was = if self.par_words(self.pos, "before").is_some() {
                    Some(true)
                } else if self.par_words(self.pos, "after").is_some() {
                    Some(false)
                } else {
                    None
                };
                if let Some(was) = was {
                    self.pos += 1;
                    self.pos += usize::from(self.par_words(self.pos, "the").is_some());
                    self.pos += usize::from(self.par_words(self.pos, "event").is_some());
                    return self.par_state(was).map(Some);
                }
            }
            _ => {}
        }
        Ok(None)
    }

    fn par_block_event(&self) -> bool {
        !self.env.in_function
            && matches!(
                self.env.ext_event,
                Some(Ev::Grow | Ev::ChangeBlock | Ev::Fade | Ev::Form)
            )
    }

    fn par_state(&mut self, former: bool) -> Result<Expr, String> {
        if !former && matches!(self.env.ext_event, Some(Ev::Fade | Ev::Form)) {
            return Err(
                "the server does not say what a block fades or forms into; only the former state is known"
                    .into(),
            );
        }
        Ok(node(if former { XOp::Former } else { XOp::Future }, Vec::new()))
    }

    /// `last date [that|when] <entity> was (attacked|interacted with|clicked [on])`.
    fn par_last_click(&mut self) -> Result<Option<Expr>, String> {
        let save = self.pos;
        self.pos += 1;
        self.pos += usize::from(
            self.par_words(self.pos, "that").is_some() || self.par_words(self.pos, "when").is_some(),
        );
        let e = self.primary()?;
        if self.par_words(self.pos, "was").is_none() && self.par_words(self.pos, "were").is_none() {
            self.pos = save;
            return Ok(None);
        }
        self.pos += 1;
        let kind = if self.par_words(self.pos, "attacked").is_some() {
            self.pos += 1;
            0
        } else if self.par_words(self.pos, "interacted with").is_some() {
            self.pos += 2;
            1
        } else if self.par_words(self.pos, "clicked").is_some() {
            self.pos += 1;
            self.pos += usize::from(self.par_words(self.pos, "on").is_some());
            2
        } else {
            return Err("expected 'attacked', 'interacted with' or 'clicked'".into());
        };
        USES_CLICKS.store(true, Ordering::Relaxed);
        Ok(Some(node(XOp::LastClick(kind), vec![e])))
    }

    /// `x's humidity`, `x's cook time`, `x's left rotation`, `x's leash holder`, `x's last login`.
    /// Called with `'s` at the current position.
    pub(crate) fn parity_poss(&mut self, e: &Expr) -> Option<Expr> {
        let at = self.pos + 1;
        let (op, n) = if let Some((t, n)) = self.par_furnace(at) {
            (XOp::Furnace(t), n)
        } else if self.par_words(at, "humidity").is_some() {
            (XOp::Humidity, 1)
        } else if let Some(n) = self.par_words(at, "leash holder") {
            USES_LEASH.store(true, Ordering::Relaxed);
            (XOp::LeashHolder, n)
        } else if let Some((first, n)) = self
            .par_words(at, "first login")
            .map(|n| (true, n))
            .or_else(|| self.par_words(at, "last login").map(|n| (false, n)))
        {
            USES_LOGINS.store(true, Ordering::Relaxed);
            (XOp::Login(first), n)
        } else {
            let left = self.par_words(at, "left").is_some();
            if !left && self.par_words(at, "right").is_none() {
                return None;
            }
            let skip = usize::from(self.par_words(at + 1, "transformation").is_some());
            self.par_words(at + 1 + skip, "rotation")?;
            (XOp::Rotation(left), 2 + skip)
        };
        self.pos = at + n;
        Some(node(op, vec![e.clone()]))
    }

    /// `<location> with [a] yaw [of] n [and [a] pitch [of] n]`.
    pub(crate) fn parity_post(&mut self, e: Expr) -> Result<Expr, String> {
        if !matches!(e.ty(self.env), Ty::Location | Ty::Object) {
            return Ok(e);
        }
        let angle = |p: &Self, at: usize| {
            let a = usize::from(p.par_words(at, "a").is_some());
            if p.par_words(at + a, "yaw").is_some() {
                Some((true, a + 1))
            } else if p.par_words(at + a, "pitch").is_some() {
                Some((false, a + 1))
            } else {
                None
            }
        };
        if self.par_words(self.pos, "with").is_none() {
            return Ok(e);
        }
        let Some((yaw, n)) = angle(self, self.pos + 1) else {
            return Ok(e);
        };
        self.pos += 1 + n;
        self.pos += usize::from(self.par_words(self.pos, "of").is_some());
        let value = self.unary()?;
        let (mut y, mut p) = if yaw {
            (Some(value), None)
        } else {
            (None, Some(value))
        };
        if self.par_words(self.pos, "and").is_some()
            && let Some((yaw, n)) = angle(self, self.pos + 1)
        {
            self.pos += 1 + n;
            self.pos += usize::from(self.par_words(self.pos, "of").is_some());
            let value = self.unary()?;
            if yaw {
                y = Some(value);
            } else {
                p = Some(value);
            }
        }
        let op = XOp::Facing(y.is_some(), p.is_some());
        let mut args = vec![e];
        args.extend(y);
        args.extend(p);
        Ok(node(op, args))
    }
}

/// `at` turned by a yaw and maybe a pitch.
pub(crate) fn turned(at: Expr, rot: Vec<Expr>) -> Expr {
    if rot.is_empty() {
        return at;
    }
    let op = XOp::Facing(true, rot.len() > 1);
    let mut args = vec![at];
    args.extend(rot);
    node(op, args)
}

// ----------------------------------------------------------------- running

/// The server's biome downfall, which Skript calls humidity.
#[must_use]
pub fn humidity(biome: &str) -> f64 {
    let b = biome.strip_prefix("minecraft:").unwrap_or(biome);
    match b {
        "desert" | "savanna" | "savanna_plateau" | "badlands" | "eroded_badlands" | "wooded_badlands"
        | "nether_wastes" | "crimson_forest" | "warped_forest" | "basalt_deltas" | "soul_sand_valley" => 0.0,
        "mushroom_fields" => 1.0,
        "jungle" | "bamboo_jungle" | "swamp" | "mangrove_swamp" | "frozen_peaks" | "jagged_peaks"
        | "snowy_slopes" => 0.9,
        "forest"
        | "flower_forest"
        | "dark_forest"
        | "pale_garden"
        | "taiga"
        | "old_growth_pine_taiga"
        | "old_growth_spruce_taiga"
        | "sparse_jungle"
        | "cherry_grove"
        | "meadow"
        | "grove" => 0.8,
        "birch_forest" | "old_growth_birch_forest" => 0.6,
        "ice_spikes" | "snowy_plains" | "lush_caves" => 0.5,
        "snowy_taiga" | "beach" | "plains" | "sunflower_plains" | "deep_dark" | "dripstone_caves" => 0.4,
        "snowy_beach"
        | "stony_peaks"
        | "stony_shore"
        | "windswept_hills"
        | "windswept_forest"
        | "windswept_gravelly_hills"
        | "windswept_savanna" => 0.3,
        // Oceans, rivers, the End and the void.
        _ => 0.5,
    }
}

/// A firework effect value.
#[derive(Debug, Clone, PartialEq)]
pub struct Firework {
    pub shape: &'static str,
    pub colors: Vec<(u8, u8, u8)>,
    pub fade: Vec<(u8, u8, u8)>,
    pub flicker: bool,
    pub trail: bool,
}

impl Firework {
    pub fn push_to(&self, out: &mut String) {
        if self.flicker {
            out.push_str("flickering ");
        }
        if self.trail {
            out.push_str("trailing ");
        }
        out.push_str(&self.shape.replace('_', " "));
        out.push_str(" firework effect");
    }
}

fn each(v: Value) -> Vec<Value> {
    match v {
        Value::List(l) => l,
        Value::None => Vec::new(),
        v => vec![v],
    }
}

fn floor(n: f64) -> i32 {
    n.floor() as i32
}

fn color(v: &Value) -> Option<(u8, u8, u8)> {
    match v {
        Value::Color { r, g, b } => Some((*r, *g, *b)),
        _ => None,
    }
}

fn list_tag<'a>(c: &'a Compound, key: &str) -> Option<&'a Vec<Tag>> {
    match c.get(key) {
        Some(Tag::List(l)) => Some(l),
        _ => None,
    }
}

fn short(c: &Compound, key: &str) -> Option<i64> {
    match c.get(key) {
        Some(Tag::Short(n)) => Some(i64::from(*n)),
        Some(Tag::Int(n)) => Some(i64::from(*n)),
        _ => None,
    }
}

fn warn(host: &mut dyn Host, msg: &str) {
    host.log(LogLevel::Warn, msg);
}

impl Engine {
    pub(crate) fn par_block(&mut self, v: &Value, ex: &mut Exec, host: &mut dyn Host) -> Option<BlockPos> {
        let (x, y, z, world) = self.as_location(v, ex, host)?;
        let world = world.or_else(|| host.default_world());
        Some(BlockPos {
            x: floor(x),
            y: floor(y),
            z: floor(z),
            world,
        })
    }

    /// The block entity data at a block, when it is the kind `ids` names.
    fn par_nbt(&mut self, at: &BlockPos, ids: &[&str], host: &mut dyn Host) -> Option<Compound> {
        let id = host.block_type(at)?;
        if !ids.iter().any(|i| id == *i) {
            warn(
                host,
                &format!("there is no {} at {}, {}, {}", ids.join(" or "), at.x, at.y, at.z),
            );
            return None;
        }
        let world = at.world.clone().unwrap_or_default();
        let bytes = host.block_entity_nbt(&world, at.x, at.y, at.z)?;
        Compound::from_bytes(&bytes).ok()
    }

    fn par_write(at: BlockPos, nbt: &Compound, host: &mut dyn Host) -> Result<(), String> {
        let bytes = nbt.to_bytes()?;
        host.parity(HostOp::BlockNbt(at, bytes))?;
        Ok(())
    }

    fn par_eval(
        &mut self,
        args: &[Option<Expr>],
        i: usize,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        match args.get(i).and_then(Option::as_ref) {
            Some(e) => self.eval(e, ex, host),
            None => Ok(Value::None),
        }
    }

    #[inline(never)]
    pub(crate) fn parity_expr(
        &mut self,
        n: &PExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        if let XOp::Firework(shape, flicker, trail, main) = n.op {
            let mut colors = Vec::new();
            let mut fades = Vec::new();
            for (i, a) in n.args.iter().enumerate() {
                for v in each(self.eval(a, ex, host)?) {
                    let c = color(&v).ok_or_else(|| format!("'{v}' is not a color"))?;
                    if i >= usize::from(main) {
                        fades.push(c);
                    } else {
                        colors.push(c);
                    }
                }
            }
            return Ok(Value::Obj(Box::new(Obj::Firework(Firework {
                shape,
                colors,
                fade: fades,
                flicker,
                trail,
            }))));
        }
        let mut args = Vec::with_capacity(n.args.len());
        for a in &n.args {
            args.push(self.eval(a, ex, host)?);
        }
        let first = args.first().cloned().unwrap_or(Value::None);
        Ok(match n.op {
            XOp::Firework(..) => Value::None,
            XOp::Slot(_) => Value::None,
            XOp::Facing(has_yaw, has_pitch) => {
                let Some((x, y, z, world)) = self.as_location(&first, ex, host) else {
                    return Ok(Value::None);
                };
                let old = match &first {
                    Value::Location { rot: Some(r), .. } => *r,
                    _ => (0.0, 0.0),
                };
                let mut rest = args.iter().skip(1);
                let mut angle = |has: bool, old: f32| -> Result<f32, String> {
                    if !has {
                        return Ok(old);
                    }
                    let v = rest.next().cloned().unwrap_or(Value::None);
                    v.as_num()
                        .map(|n| n as f32)
                        .ok_or_else(|| format!("expected a number for yaw or pitch, got {v}"))
                };
                let yaw = angle(has_yaw, old.0)?;
                let pitch = angle(has_pitch, old.1)?;
                Value::Location {
                    x,
                    y,
                    z,
                    world,
                    rot: Some((yaw, pitch)),
                    block: false,
                }
            }
            XOp::Furnace(t) => {
                let Some(at) = self.par_block(&first, ex, host) else {
                    return Ok(Value::None);
                };
                let nbt = self.par_nbt(&at, &["furnace", "blast_furnace", "smoker"], host);
                nbt.and_then(|c| short(&c, t.key()))
                    .map_or(Value::None, |ticks| Value::Timespan { millis: ticks * 50 })
            }
            XOp::Humidity => {
                let Some(at) = self.par_block(&first, ex, host) else {
                    return Ok(Value::None);
                };
                let world = at.world.unwrap_or_default();
                host.biome_at(&world, at.x, at.y, at.z)
                    .map_or(Value::None, |b| Value::Num(humidity(&b)))
            }
            XOp::Initiator => {
                use crate::events_game::{Slot, read};
                let num = |i: u8| read(&ex.ctx, Slot::Num(i)).as_num().unwrap_or(0.0);
                let src = (num(0), num(1), num(2));
                let dst = (num(3), num(4), num(5));
                let world = host.default_world();
                let at = |p: (f64, f64, f64)| BlockPos {
                    x: floor(p.0),
                    y: floor(p.1),
                    z: floor(p.2),
                    world: world.clone(),
                };
                // A hopper that pulls is the target, right below the source.
                let pulls = dst.1 + 1.0 == src.1
                    && dst.0 == src.0
                    && dst.2 == src.2
                    && host.block_type(&at(dst)).as_deref() == Some("hopper")
                    && host.block_type(&at(src)).as_deref() != Some("hopper");
                let p = if pulls { dst } else { src };
                Value::Location {
                    x: p.0,
                    y: p.1,
                    z: p.2,
                    world,
                    rot: None,
                    block: false,
                }
            }
            XOp::LeashHolder => match &first {
                Value::Entity(e) => host.parity(HostOp::LeashHolder(e.uuid.clone()))?,
                _ => Value::None,
            },
            XOp::LastClick(kind) => match &first {
                Value::Entity(e) => host.parity(HostOp::LastClick(e.uuid.clone(), kind))?,
                _ => Value::None,
            },
            XOp::Login(is_first) => match &first {
                Value::Player(p) => host.parity(HostOp::Login(p.uuid.clone(), is_first))?,
                Value::Text(name) => match host.offline_player(name) {
                    Some(p) => host.parity(HostOp::Login(p.uuid, is_first))?,
                    None => Value::None,
                },
                _ => Value::None,
            },
            XOp::Rotation(left) => match &first {
                Value::Entity(e) => host.parity(HostOp::Rotation(e.uuid.clone(), left, None))?,
                _ => Value::None,
            },
            XOp::Former | XOp::Future => self.par_state_value(n.op == XOp::Former, ex, host),
            XOp::MovedBlocks => ex.ctx.ev.get(1).cloned().unwrap_or(Value::None),
        })
    }

    fn par_state_value(&mut self, former: bool, ex: &mut Exec, host: &mut dyn Host) -> Value {
        use crate::events_game::{Slot, read};
        let block = |id: Value| match id {
            Value::Text(t) => Value::Item {
                id: t,
                count: 1,
                meta: None,
            },
            other => other,
        };
        let Some(ev) = ex.kind.and_then(|k| match k {
            crate::compile::EventKind::Game(e) => Some(e),
            _ => None,
        }) else {
            return Value::None;
        };
        let at = |first: u8| {
            let num = |i: u8| read(&ex.ctx, Slot::Num(i)).as_num().unwrap_or(0.0);
            (floor(num(first)), floor(num(first + 1)), floor(num(first + 2)))
        };
        match ev {
            Ev::Grow => block(read(&ex.ctx, Slot::Text(u8::from(!former)))),
            Ev::ChangeBlock if !former => block(read(&ex.ctx, Slot::Text(0))),
            Ev::ChangeBlock | Ev::Fade | Ev::Form => {
                let (x, y, z) = at(u8::from(ev == Ev::ChangeBlock));
                let world = host.default_world();
                host.block_type(&BlockPos { x, y, z, world })
                    .map_or(Value::None, |t| block(Value::Text(t)))
            }
            _ => Value::None,
        }
    }

    #[inline(never)]
    pub(crate) fn parity_effect(
        &mut self,
        f: &PFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let a = &f.args;
        match f.op {
            FOp::Conditional(on) => {
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    if let Some(at) = self.par_block(&v, ex, host) {
                        host.parity(HostOp::Conditional(at, on))?;
                    }
                }
            }
            FOp::Repair => {
                let amount = self.par_eval(a, 1, ex, host)?.as_num().map(|n| n.max(0.0) as u32);
                self.par_item_edit(a, SlotEdit::Repair(amount), ex, host)?;
            }
            FOp::FireResistant(on) => self.par_item_edit(a, SlotEdit::FireResistant(on), ex, host)?,
            FOp::Hide => {
                let mut seen: Vec<String> = Vec::new();
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    if let Value::Player(p) = v
                        && !seen.contains(&p.uuid)
                    {
                        seen.push(p.uuid);
                    }
                }
                // Slot 2 of the ping event is the online count.
                if let Some(n) = ex.ctx.args.get_mut(2)
                    && let Some(now) = n.as_num()
                {
                    *n = Value::Num((now - seen.len() as f64).max(0.0));
                    let n = n.clone();
                    self.ext_out.push((2, n));
                }
            }
            FOp::Hatch(on) => {
                let slots = ex.ctx.args.first_mut().into_iter().chain(ex.ctx.ev.first_mut());
                for v in slots {
                    *v = Value::Bool(on);
                }
                self.ext_out.push((0, Value::Bool(on)));
            }
            FOp::GenerateLoot => {
                let table = self.par_eval(a, 0, ex, host)?.to_string();
                if table.is_empty() || table.contains(char::is_whitespace) {
                    return Err(format!("'{table}' is not a loot table key"));
                }
                for v in each(self.par_eval(a, 1, ex, host)?) {
                    match &v {
                        Value::Player(p) => {
                            host.execute_command(&format!("loot give {} loot {table}", p.name));
                        }
                        other => {
                            if let Some(at) = self.par_block(other, ex, host) {
                                host.execute_command(&format!(
                                    "loot insert {} {} {} loot {table}",
                                    at.x, at.y, at.z
                                ));
                            }
                        }
                    }
                }
            }
            FOp::Store => {
                let whom = each(self.par_eval(a, 0, ex, host)?);
                let block = self.par_eval(a, 1, ex, host)?;
                let Some(at) = self.par_block(&block, ex, host) else {
                    return Ok(());
                };
                let Some(mut nbt) = self.par_nbt(&at, &["beehive", "bee_nest"], host) else {
                    return Ok(());
                };
                let mut bees = list_tag(&nbt, "bees").cloned().unwrap_or_default();
                let mut gone: Vec<EntityRef> = Vec::new();
                for v in whom {
                    if let Value::Entity(e) = v
                        && e.kind == "bee"
                        && bees.len() < 3
                    {
                        let mut data = Compound::default();
                        data.insert("id".into(), Tag::Str("minecraft:bee".into()));
                        let mut bee = Compound::default();
                        bee.insert("entity_data".into(), Tag::Compound(data));
                        bee.insert("ticks_in_hive".into(), Tag::Int(0));
                        bee.insert("min_ticks_in_hive".into(), Tag::Int(600));
                        bees.push(Tag::Compound(bee));
                        gone.push(e);
                    }
                }
                if !gone.is_empty() {
                    nbt.insert("bees".into(), Tag::List(bees));
                    Self::par_write(at, &nbt, host)?;
                    for e in gone {
                        host.entity_remove(&e);
                    }
                }
            }
            FOp::Release | FOp::ClearStore => {
                let block = self.par_eval(a, 0, ex, host)?;
                let Some(at) = self.par_block(&block, ex, host) else {
                    return Ok(());
                };
                let Some(mut nbt) = self.par_nbt(&at, &["beehive", "bee_nest"], host) else {
                    return Ok(());
                };
                let count = list_tag(&nbt, "bees").map_or(0, Vec::len);
                if count == 0 {
                    return Ok(());
                }
                nbt.insert("bees".into(), Tag::List(Vec::new()));
                let (world, x, y, z) = (at.world.clone(), at.x, at.y, at.z);
                Self::par_write(at, &nbt, host)?;
                if f.op == FOp::Release {
                    for _ in 0..count {
                        let pos = crate::world_effects::FxPos {
                            x: f64::from(x) + 0.5,
                            y: f64::from(y) + 1.0,
                            z: f64::from(z) + 0.5,
                            world: world.clone(),
                        };
                        host.spawn_entity("bee", &pos);
                    }
                }
            }
            FOp::Despawn(allow) => {
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    if let Value::Entity(e) = v
                        && e.kind == "item"
                    {
                        // Age -32768 never counts up.
                        let age = if allow { 0 } else { -32768 };
                        host.execute_command(&format!("data merge entity {} {{Age:{age}s}}", e.uuid));
                    }
                }
            }
            FOp::OpenBook => {
                let to = each(self.par_eval(a, 1, ex, host)?);
                // A book a player holds is read from the hand, with its pages.
                if let Some(Expr::Parity(slot)) = a.first().and_then(Option::as_ref)
                    && let XOp::Slot(n) = slot.op
                    && let Some(who) = slot.args.first()
                {
                    let Value::Player(from) = self.eval(who, ex, host)? else {
                        return Err("expected the player who holds the book".into());
                    };
                    for v in to {
                        if let Value::Player(p) = v {
                            host.parity(HostOp::OpenHeld(p, from.clone(), n))?;
                        }
                    }
                    return Ok(());
                }
                let book = self.par_eval(a, 0, ex, host)?;
                let Value::Item { ref id, .. } = book else {
                    return Err(format!("expected a book, got {} ({book})", book.type_name()));
                };
                if id != "written_book" && id != "writable_book" {
                    return Err(format!("'{book}' is not a book"));
                }
                for v in to {
                    if let Value::Player(p) = v {
                        host.parity(HostOp::OpenBook(p, book.clone()))?;
                    }
                }
            }
            FOp::Lid(open) => {
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    if let Some(at) = self.par_block(&v, ex, host) {
                        host.parity(HostOp::Lid(at, open))?;
                    }
                }
            }
            FOp::PlayDead(on) => {
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    match v {
                        Value::Entity(e) if e.kind == "axolotl" => {
                            host.parity(HostOp::PlayDead(e.uuid, on))?;
                        }
                        other => warn(host, &format!("only axolotls play dead, not {other}")),
                    }
                }
            }
            FOp::Effect(id, data) => {
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    if let Some(at) = self.par_block(&v, ex, host) {
                        host.parity(HostOp::WorldEvent(at, id, data))?;
                    }
                }
            }
            FOp::EntityEffect(status) => {
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    match v {
                        Value::Entity(e) => host.parity(HostOp::Status(e.uuid, status))?,
                        Value::Player(p) => host.parity(HostOp::Status(p.uuid, status))?,
                        _ => continue,
                    };
                }
            }
            FOp::Poison | FOp::Cure => {
                let whom = each(self.par_eval(a, 0, ex, host)?);
                let secs = match self.par_eval(a, 1, ex, host)? {
                    Value::Timespan { millis } => ((millis.max(0) + 999) / 1000).max(1) as u64,
                    // Skript's default poison time.
                    _ => 15,
                };
                for v in whom {
                    match v {
                        Value::Player(p) => host.poison(&p, (f.op == FOp::Poison).then_some(secs)),
                        Value::Entity(e) if f.op == FOp::Poison => {
                            host.execute_command(&format!("effect give {} poison {secs}", e.uuid));
                        }
                        Value::Entity(e) => {
                            host.execute_command(&format!("effect clear {} poison", e.uuid));
                        }
                        _ => {}
                    }
                }
            }
            FOp::RegisterTag(kind) => {
                let name = self.par_eval(a, 0, ex, host)?.to_string();
                let name = name.to_ascii_lowercase();
                let ok = !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c));
                if !ok {
                    return Err(format!("'{name}' is not a tag name (a-z, 0-9, / . _ -)"));
                }
                let mut members = Vec::new();
                for i in 1..a.len() {
                    for v in each(self.par_eval(a, i, ex, host)?) {
                        let id = match v {
                            Value::Item { id, .. } | Value::Text(id) => id,
                            Value::Entity(e) => e.kind,
                            other => other.to_string(),
                        };
                        let id = id.to_ascii_lowercase().replace(' ', "_");
                        members.push(id.strip_prefix("minecraft:").unwrap_or(&id).to_string());
                    }
                }
                self.custom_tags.insert((kind, name), members);
            }
            FOp::Run => self.par_run(a, ex, host)?,
            FOp::AddFirework(slot) => {
                let mut all = Vec::new();
                for v in each(self.par_eval(a, 0, ex, host)?) {
                    match v {
                        Value::Obj(o) if matches!(*o, Obj::Firework(_)) => {
                            if let Obj::Firework(f) = *o {
                                all.push(f);
                            }
                        }
                        other => {
                            return Err(format!("expected a firework effect, got {}", other.type_name()));
                        }
                    }
                }
                for v in each(self.par_eval(a, 1, ex, host)?) {
                    if let Value::Player(p) = v {
                        host.parity(HostOp::Fireworks(p, slot, all.clone()))?;
                    }
                }
            }
            FOp::Change(mode) => {
                let Some(Expr::Parity(target)) = a.first().and_then(Option::as_ref) else {
                    return Ok(());
                };
                let value = self.par_eval(a, 1, ex, host)?;
                let subject = match target.args.first() {
                    Some(e) => self.eval(e, ex, host)?,
                    None => Value::None,
                };
                match target.op {
                    XOp::Rotation(left) => {
                        let q = match (mode, value) {
                            (Change::Reset, _) => [0.0, 0.0, 0.0, 1.0],
                            (_, Value::Quaternion { w, x, y, z }) => [x as f32, y as f32, z as f32, w as f32],
                            (_, other) => {
                                return Err(format!("expected a quaternion, got {}", other.type_name()));
                            }
                        };
                        for v in each(subject) {
                            if let Value::Entity(e) = v {
                                host.parity(HostOp::Rotation(e.uuid, left, Some(q)))?;
                            }
                        }
                    }
                    XOp::Furnace(t) => {
                        let ticks = match value {
                            Value::Timespan { millis } => millis / 50,
                            Value::None if mode == Change::Reset => 0,
                            other => {
                                return Err(format!("expected a timespan, got {}", other.type_name()));
                            }
                        };
                        for v in each(subject) {
                            let Some(at) = self.par_block(&v, ex, host) else {
                                continue;
                            };
                            let ids = ["furnace", "blast_furnace", "smoker"];
                            let Some(mut nbt) = self.par_nbt(&at, &ids, host) else {
                                continue;
                            };
                            let now = short(&nbt, t.key()).unwrap_or(0);
                            let new = match mode {
                                Change::Set | Change::Reset => ticks,
                                Change::Add => now + ticks,
                                Change::Remove => now - ticks,
                            };
                            let new = new.clamp(0, i64::from(i16::MAX)) as i16;
                            nbt.insert(t.key().into(), Tag::Short(new));
                            // A burning furnace needs a total for its flame.
                            if t == FurnaceTime::Fuel
                                && short(&nbt, "lit_total_time").unwrap_or(0) < i64::from(new)
                            {
                                nbt.insert("lit_total_time".into(), Tag::Short(new));
                            }
                            Self::par_write(at, &nbt, host)?;
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Repair or fireproof: the held item or armor of a player, or the item in a variable.
    fn par_item_edit(
        &mut self,
        a: &[Option<Expr>],
        edit: SlotEdit,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let Some(target) = a.first().and_then(Option::as_ref) else {
            return Ok(());
        };
        if let Expr::Var(var) = target {
            let value = self.eval(target, ex, host)?;
            let Value::Item { id, count, meta } = value else {
                return Err(format!("expected an item, got {}", value.type_name()));
            };
            let mut m = meta.map(|m| *m).unwrap_or_default();
            edit_meta(&mut m, edit);
            let item = Value::Item {
                id,
                count,
                meta: (!m.is_empty()).then(|| Box::new(m)),
            };
            let key = self.key(var, ex, host)?;
            self.store(var.local, &key, item, ex, host);
            return Ok(());
        }
        let Expr::Parity(slot) = target else {
            return Err("only the item in a variable, or a player's tool or armor, can be changed".into());
        };
        let XOp::Slot(n) = slot.op else {
            return Err("only the item in a variable, or a player's tool or armor, can be changed".into());
        };
        let Some(who) = slot.args.first() else {
            return Ok(());
        };
        for v in each(self.eval(who, ex, host)?) {
            if let Value::Player(p) = v {
                host.parity(HostOp::Slot(p, n, edit))?;
            }
        }
        Ok(())
    }

    fn par_run(&mut self, a: &[Option<Expr>], ex: &mut Exec, host: &mut dyn Host) -> Result<(), String> {
        let name = self.par_eval(a, 0, ex, host)?.to_string();
        let Some(id) = self.function_named(&name) else {
            return Err(format!("there is no function named '{name}'"));
        };
        let args: Vec<Expr> = a.iter().skip(1).filter_map(Clone::clone).collect();
        self.enter(id, &args, ex, host)
    }
}

fn varint(mut n: u32, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn read_varint(b: &[u8], at: &mut usize) -> Option<u32> {
    let mut n = 0u32;
    for i in 0..5 {
        let x = *b.get(*at)?;
        *at += 1;
        n |= u32::from(x & 0x7f) << (7 * i);
        if x & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

/// The `fireworks` component with `more` explosions after the ones in `old`
/// (flight 1 when there was none).
#[must_use]
pub fn fireworks_bytes(old: Option<&[u8]>, more: &[Firework]) -> Vec<u8> {
    let (mut flight, mut count, mut rest) = (1, 0, &[][..]);
    if let Some(old) = old {
        let mut at = 0;
        if let (Some(f), Some(n)) = (read_varint(old, &mut at), read_varint(old, &mut at)) {
            (flight, count, rest) = (f, n, old.get(at..).unwrap_or_default());
        }
    }
    let mut out = Vec::new();
    varint(flight, &mut out);
    varint(count.saturating_add(more.len() as u32), &mut out);
    out.extend_from_slice(rest);
    for f in more {
        varint(
            match f.shape {
                "large_ball" => 1,
                "star" => 2,
                "creeper" => 3,
                "burst" => 4,
                _ => 0,
            },
            &mut out,
        );
        for colors in [&f.colors, &f.fade] {
            varint(colors.len() as u32, &mut out);
            for (r, g, b) in colors {
                out.extend_from_slice(&[0, *r, *g, *b]);
            }
        }
        out.push(u8::from(f.trail));
        out.push(u8::from(f.flicker));
    }
    out
}

/// Repair or fireproof an item value.
pub fn edit_meta(m: &mut ItemMeta, edit: SlotEdit) {
    match edit {
        SlotEdit::Repair(by) => {
            let left = m.damage.unwrap_or(0).saturating_sub(by.unwrap_or(u32::MAX));
            m.damage = (left > 0).then_some(left);
        }
        SlotEdit::FireResistant(on) => {
            m.comps.retain(|(k, _)| k != "damage_resistant");
            // An empty list turns off what a netherite item has by default.
            let value = if on {
                "{types:\"#minecraft:is_fire\"}"
            } else {
                "{types:[]}"
            };
            m.comps.push(("damage_resistant".into(), value.into()));
        }
    }
}

/// Custom tags made with `register a custom tag`, by kind and name.
pub type CustomTags = HashMap<(crate::skbee_raytrace_world::TagKind, String), Vec<String>>;

/// The members of a custom tag (`skript:name` or `name`).
pub fn custom_tag<'a>(
    tags: &'a CustomTags,
    kind: crate::skbee_raytrace_world::TagKind,
    name: &str,
) -> Option<&'a Vec<String>> {
    use crate::skbee_raytrace_world::TagKind;
    if tags.is_empty() {
        return None;
    }
    let name = name.to_ascii_lowercase();
    let name = name.strip_prefix("skript:").unwrap_or(&name);
    let kinds: &[TagKind] = match kind {
        TagKind::Any => &[TagKind::Any, TagKind::Item, TagKind::Block],
        TagKind::Item => &[TagKind::Item, TagKind::Any],
        TagKind::Block => &[TagKind::Block, TagKind::Any],
    };
    kinds.iter().find_map(|k| tags.get(&(*k, name.to_string())))
}
