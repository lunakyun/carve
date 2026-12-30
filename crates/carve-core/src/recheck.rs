//! Syntax that Pumpkin 0.3.1 made possible: mob handedness, item pickup,
//! block updates, PvP, bells, game effects with data, rotating displays and
//! quaternions, scoreboard tags, furnace slots, interaction entities, item
//! display transforms, beacon effects, the hotbar slot, last damage and the
//! unknown command message.
//!
//! Lines are parsed by hand, like `gaps`. The compiler calls [`parse_effect`]
//! and [`parse_cond`], the expression parser `P::recheck_head` and
//! [`possessive`]. Everything the server does goes through [`Host::recheck`]
//! with a [`Call`].

use std::collections::HashSet;

use crate::compile::{Cond, Effect};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, P, Ty, VarRef, parse_expr};
use crate::host::{Host, LogLevel};
use crate::lexer::Tok;
use crate::quaternions_protocol::{rotate_quat, rotate_vec};
use crate::value::{EntityRef, PlayerRef, Value};

/// State the engine keeps for this module.
#[derive(Debug, Default)]
pub struct State {
    /// Entities (uuid) that are forbidden to pick up items.
    pub no_pickup: HashSet<String>,
    /// `set the unknown command message to ...` in the event that is running.
    pub unknown_message: Option<String>,
}

/// Entities a script can forbid at once.
const MAX_NO_PICKUP: usize = 4096;

/// A value of this module that can be read, and mostly changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prop {
    /// Furnace slot 0, 1 or 2 of a block.
    Slot(u8),
    /// Width (true) or height of an interaction entity.
    Interaction(bool),
    /// The item display transform of an item display.
    Transform,
    /// The last player to attack (0), interact with (1) or click (2) an
    /// interaction entity.
    LastClicker(u8),
    /// The reply to an unknown command, in its event.
    UnknownMessage,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub prop: Prop,
    pub of: Option<Expr>,
}

impl Node {
    pub fn ty(&self) -> Ty {
        match self.prop {
            Prop::Slot(_) => Ty::Item,
            Prop::Interaction(_) => Ty::Number,
            Prop::Transform => Ty::Object,
            Prop::LastClicker(_) => Ty::Player,
            Prop::UnknownMessage => Ty::Text,
        }
    }
}

/// What the server is asked to do. The answer is `Value::None` when there is
/// nothing to say; effects answer `Value::Bool(false)` when nothing happened.
#[derive(Debug)]
pub enum Call<'a> {
    /// Make a mob left (true) or right handed.
    Handed(&'a EntityRef, bool),
    /// Does a player or entity have this scoreboard tag?
    HasTag(&'a Value, &'a str),
    /// Set the block at a place again, with or without neighbour updates.
    UpdateBlock {
        at: (f64, f64, f64, Option<&'a str>),
        block: &'a Value,
        physics: bool,
    },
    Pvp(Option<&'a str>, bool),
    /// Ring the bell at a place; `side` is north, south, east or west.
    Ring {
        at: (f64, f64, f64, Option<&'a str>),
        side: Option<&'a str>,
    },
    /// A world event (sound and particles) for some players, or everyone near.
    WorldEvent {
        at: (f64, f64, f64, Option<&'a str>),
        id: i32,
        data: &'a EventData,
        to: Option<&'a [PlayerRef]>,
    },
    SlotGet((f64, f64, f64, Option<&'a str>), u8),
    SlotSet((f64, f64, f64, Option<&'a str>), u8, Option<&'a Value>),
    InteractionGet(&'a EntityRef, bool),
    InteractionSet(&'a EntityRef, bool, f64),
    LastClicker(&'a EntityRef, u8),
    TransformGet(&'a EntityRef),
    TransformSet(&'a EntityRef, &'a str),
    /// The left rotation of a display, as a quaternion.
    RotationGet(&'a EntityRef),
    RotationSet(&'a EntityRef, &'a Value),
    BeaconSet {
        at: (f64, f64, f64, Option<&'a str>),
        primary: bool,
        effect: Option<&'a str>,
    },
    SetHotbar(&'a PlayerRef, u8),
    LastDamage(&'a EntityRef),
    SetLastDamage(&'a Value, f64),
    /// The `facing` property of the block at a place.
    BlockFacing((f64, f64, f64, Option<&'a str>)),
}

/// The data of a world event, worked out from what the script wrote.
#[derive(Debug, Clone, PartialEq)]
pub enum EventData {
    Num(i32),
    /// The state id of this block.
    Block(String),
}

// ---- game effects ----

/// What the data of a game effect comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Data {
    Fixed(i32),
    /// A block written before the words.
    Block,
    /// A color written before the words.
    Color,
    /// A direction written after the words.
    Direction,
    /// `[with|using N particles]` after the words.
    Count(i32),
}

/// `words`, world event id, data. Longer phrases come first.
const GAME_EFFECTS: &[(&str, i32, Data)] = &[
    ("dispenser black smoke effect", 2000, Data::Direction),
    ("dispenser white smoke effect", 2010, Data::Direction),
    ("black smoke effect", 2000, Data::Direction),
    ("white smoke effect", 2010, Data::Direction),
    ("destroy effect with sound", 2001, Data::Block),
    ("break effect with sound", 2001, Data::Block),
    ("destroy effect", 2014, Data::Block),
    ("break effect", 2014, Data::Block),
    ("instant splash potion break effect", 2007, Data::Color),
    ("instant potion break effect", 2007, Data::Color),
    ("splash potion break effect", 2002, Data::Color),
    ("potion break effect", 2002, Data::Color),
    ("composter fill success sound effect", 1500, Data::Fixed(1)),
    ("composter fill success sound", 1500, Data::Fixed(1)),
    ("composter fill failure sound effect", 1500, Data::Fixed(0)),
    ("composter fill failure sound", 1500, Data::Fixed(0)),
    ("fake bone meal effect", 1505, Data::Count(15)),
    ("bone meal effect", 1505, Data::Count(15)),
    ("electric spark effect", 3002, Data::Fixed(-1)),
    ("lightning rod spark effect", 3002, Data::Fixed(-1)),
    ("copper spark effect", 3002, Data::Fixed(-1)),
    ("ominous trial spawner detect", 3019, Data::Count(1)),
    ("trial spawner detect", 3013, Data::Count(1)),
    ("bee growth effect", 2011, Data::Count(15)),
    ("place turtle egg effect", 2012, Data::Count(15)),
    ("mace smash attack effect", 2013, Data::Count(750)),
    ("smash attack effect", 2013, Data::Count(750)),
    ("ominous trial vault activate effect", 3015, Data::Fixed(1)),
    ("trial vault activate effect", 3015, Data::Fixed(0)),
    ("ominous vault activate effect", 3015, Data::Fixed(1)),
    ("vault activate effect", 3015, Data::Fixed(0)),
    ("ominous vault deactivate effect", 3016, Data::Fixed(1)),
    ("vault deactivate effect", 3016, Data::Fixed(0)),
    ("trial spawner becoming not ominous effect", 3020, Data::Fixed(0)),
    ("trial spawner becoming ominous effect", 3020, Data::Fixed(1)),
    ("trial spawner become not ominous effect", 3020, Data::Fixed(0)),
    ("trial spawner become ominous effect", 3020, Data::Fixed(1)),
    ("ominous trial spawner spawning item effect", 3021, Data::Fixed(1)),
    ("trial spawner spawning item effect", 3021, Data::Fixed(0)),
    ("brushing effect", 3008, Data::Block),
    ("brush effect", 3008, Data::Block),
];

/// Vanilla direction ids of world events.
fn direction_id(word: &str) -> Option<i32> {
    ["down", "up", "north", "south", "west", "east"]
        .iter()
        .position(|d| word.eq_ignore_ascii_case(d))
        .map(|i| i as i32)
}

// ---- syntax ----

#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    /// Around the x (0), y (1) or z (2) axis.
    Axis(u8, Expr),
    Around(Expr, Expr),
    Xyz(Expr, Expr, Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Rotated {
    Var(VarRef),
    Value(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RcEff {
    Handed {
        who: Expr,
        left: bool,
    },
    Pickup {
        who: Expr,
        allow: bool,
    },
    Update {
        at: Expr,
        block: Expr,
        physics: bool,
    },
    Pvp {
        world: Option<Expr>,
        on: bool,
    },
    Ring {
        at: Expr,
        side: Option<String>,
    },
    Game {
        id: i32,
        data: Data,
        /// The block, color, direction or count.
        arg: Option<Expr>,
        at: Expr,
        to: Option<Expr>,
    },
    Rotate {
        target: Rotated,
        turn: Turn,
        local: bool,
    },
    /// `set <value> to x`, `delete <value>` (None).
    Set {
        target: Expr,
        value: Option<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct RcCond {
    pub who: Expr,
    pub tags: Vec<Expr>,
    pub negate: bool,
}

fn eff(e: RcEff) -> Effect {
    Effect::Recheck(Box::new(e))
}

fn is(t: Option<&Tok>, w: &str) -> bool {
    t.is_some_and(|t| t.is_lit(w))
}

/// How many tokens the space separated `words` take at `at`. A word with `-`
/// may also be written as separate tokens (`x-axis`, `x - axis`).
fn words(toks: &[Tok], at: usize, phrase: &str) -> Option<usize> {
    let mut i = at;
    for w in phrase.split(' ') {
        if is(toks.get(i), w) {
            i += 1;
            continue;
        }
        let (a, b) = w.split_once('-')?;
        if !is(toks.get(i), a) {
            return None;
        }
        i += 1;
        if is(toks.get(i), "-") {
            i += 1;
        }
        if !is(toks.get(i), b) {
            return None;
        }
        i += 1;
    }
    Some(i - at)
}

fn any_words(toks: &[Tok], at: usize, phrases: &[&str]) -> Option<usize> {
    phrases.iter().find_map(|p| words(toks, at, p))
}

fn find(toks: &[Tok], from: usize, word: &str) -> Option<usize> {
    (from..toks.len()).find(|&i| is(toks.get(i), word))
}

fn sub(toks: &[Tok], a: usize, b: usize, env: &Env) -> Option<Expr> {
    let t = toks.get(a..b)?;
    if t.is_empty() {
        return None;
    }
    parse_expr(t, env).ok()
}

fn need(toks: &[Tok], a: usize, b: usize, env: &Env, usage: &str) -> Result<Expr, String> {
    sub(toks, a, b, env).ok_or_else(|| format!("use: {usage}"))
}

fn side_word(t: Option<&Tok>) -> Option<String> {
    ["north", "south", "east", "west"]
        .iter()
        .find(|w| is(t, w))
        .map(|w| w.to_string())
}

/// `ring <block> [from [the]] [<direction>]`.
fn ring(toks: &[Tok], from: usize, env: &Env) -> Result<Option<Effect>, String> {
    let mut end = toks.len();
    let side = side_word(toks.last());
    if side.is_some() {
        end -= 1;
        for w in ["the", "from"] {
            if end > from && is(toks.get(end - 1), w) {
                end -= 1;
            }
        }
    }
    let at = need(toks, from, end, env, "ring <bell block> [from the north]")?;
    Ok(Some(eff(RcEff::Ring { at, side })))
}

/// The pickup effects (`allow x to pick up items`).
fn pickup(toks: &[Tok], env: &Env) -> Option<Effect> {
    let n = toks.len();
    let allow = is(toks.first(), "allow");
    if !(allow || is(toks.first(), "forbid") || is(toks.first(), "disallow")) {
        return None;
    }
    let tails: &[&str] = if allow {
        &["to pickup items", "to pick up items", "to pick items up"]
    } else {
        &[
            "from picking up items",
            "from picking items up",
            "from pickup items",
            "from pick up items",
            "to pickup items",
            "to pick up items",
            "to pick items up",
            "from picking items",
        ]
    };
    let at = (2..n).find(|&i| any_words(toks, i, tails).is_some_and(|len| i + len == n))?;
    let who = sub(toks, 1, at, env)?;
    Some(eff(RcEff::Pickup { who, allow }))
}

/// `play <effect with data> [at <place>] [to <players>]`.
fn game_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    if !(is(toks.first(), "play") || is(toks.first(), "show")) {
        return Ok(None);
    }
    let found = (1..toks.len()).find_map(|i| {
        GAME_EFFECTS
            .iter()
            .find_map(|(p, id, data)| words(toks, i, p).map(|len| (i, i + len, *id, *data)))
    });
    let progress = found.is_none();
    let found = found.or_else(|| {
        (1..toks.len()).find_map(|i| {
            let start = words(toks, i, "destroy progress effect on the")?;
            let dir = i + start;
            let mut end = dir + 1;
            if is(toks.get(end), "side") || is(toks.get(end), "face") {
                end += 1;
            }
            let (id, end) = match words(toks, end, "with sound") {
                Some(l) => (2020, end + l),
                None => (2019, end),
            };
            Some((i, end, id, Data::Direction))
        })
    });
    let Some((start, mut end, id, data)) = found else {
        return Ok(None);
    };
    let usage = "play <game effect> at <location> [to <players>]";
    let mut arg = None;
    let before = |a: usize| {
        let a = a + usize::from(is(toks.get(a), "a") || is(toks.get(a), "the"));
        need(toks, a, start, env, usage)
    };
    match data {
        Data::Fixed(_) => {}
        Data::Block | Data::Color => {
            arg = Some(before(1)?);
        }
        Data::Direction if progress => {
            let at = (start..end).find(|&i| direction_id_tok(toks.get(i)).is_some());
            let d = at
                .and_then(|i| direction_id_tok(toks.get(i)))
                .ok_or("use a direction: down, up, north, south, west or east")?;
            arg = Some(Expr::Num(f64::from(d)));
        }
        Data::Direction => {
            let mut at = end;
            for w in ["in", "with", "using", "the", "direction"] {
                if is(toks.get(at), w) {
                    at += 1;
                }
            }
            if let Some(d) = direction_id_tok(toks.get(at)) {
                arg = Some(Expr::Num(f64::from(d)));
                end = at + 1;
            }
        }
        Data::Count(_) => {
            // `... with 20 particles`, `... detects 2 players effect`.
            while is(toks.get(end), "s") || is(toks.get(end), "ing") {
                end += 1;
            }
            let at = end + usize::from(is(toks.get(end), "with") || is(toks.get(end), "using"));
            if let Some(Tok::Num(n)) = toks.get(at) {
                arg = Some(Expr::Num(*n));
                end = at + 1;
            }
            for w in ["particles", "players", "player", "effect"] {
                if is(toks.get(end), w) {
                    end += 1;
                }
            }
        }
    }
    let to_at = (end..toks.len()).rev().find(|&i| is(toks.get(i), "to"));
    let at_end = to_at.unwrap_or(toks.len());
    let mut a = end;
    for w in ["at", "on", "in"] {
        if a == end && is(toks.get(a), w) {
            a += 1;
        }
    }
    // `play ... effect to player` shows it at the player.
    let (at, to) = match (sub(toks, a, at_end, env), to_at) {
        (Some(at), Some(t)) => (at, Some(need(toks, t + 1, toks.len(), env, usage)?)),
        (Some(at), None) => (at, None),
        (None, Some(t)) if t == end => {
            let who = need(toks, t + 1, toks.len(), env, usage)?;
            (who.clone(), Some(who))
        }
        _ => return Err(format!("use: {usage}")),
    };
    Ok(Some(eff(RcEff::Game {
        id,
        data,
        arg,
        at,
        to,
    })))
}

fn direction_id_tok(t: Option<&Tok>) -> Option<i32> {
    match t {
        Some(Tok::Word(w)) => direction_id(w),
        _ => None,
    }
}

/// The rotations the older `rotate` lines don't cover: displays, quaternions
/// named by anything but a variable, local axes and `by x, y, z`.
fn rotate(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    if !is(toks.first(), "rotate") {
        return Ok(None);
    }
    let usage = "rotate <vector, quaternion or display> around [the] [local] x-axis by <degrees>";
    let target = |a: usize, b: usize| -> Option<Rotated> {
        match toks.get(a..b)? {
            [Tok::Var(raw)] => crate::expr::parse_varref(raw, env).ok().map(Rotated::Var),
            _ => sub(toks, a, b, env).map(Rotated::Value),
        }
    };
    let n = toks.len();
    // `rotate {q} by x 10, y 20 and z 30`
    if let Some(by) = (2..n).find(|&i| words(toks, i, "by x").is_some())
        && let Some(y) = find(toks, by + 2, "y")
        && let Some(z) = find(toks, y + 1, "z")
    {
        let trim = |mut b: usize| {
            while b > 0 && (is(toks.get(b - 1), "and") || is(toks.get(b - 1), ",")) {
                b -= 1;
            }
            b
        };
        let turn = Turn::Xyz(
            need(toks, by + 2, trim(y), env, usage)?,
            need(toks, y + 1, trim(z), env, usage)?,
            need(toks, z + 1, n, env, usage)?,
        );
        return Ok(target(1, by).map(|target| {
            eff(RcEff::Rotate {
                target,
                turn,
                local: true,
            })
        }));
    }
    let Some(around) = find(toks, 2, "around") else {
        return Ok(None);
    };
    let Some(by) = (around + 1..n).rev().find(|&i| is(toks.get(i), "by")) else {
        return Ok(None);
    };
    let mut at = around + 1;
    let mut local = false;
    for w in ["the", "its", "their", "global", "local"] {
        if is(toks.get(at), w) {
            local |= w == "local";
            at += 1;
        }
    }
    let axis = ["x", "y", "z"].iter().enumerate().find_map(|(i, a)| {
        ["axis", "axes", "axises"]
            .iter()
            .find_map(|w| words(toks, at, &format!("{a}-{w}")))
            .map(|len| (i as u8, at + len))
    });
    let deg = need(toks, by + 1, n, env, usage)?;
    let is_var = matches!(toks.get(1..around), Some([Tok::Var(_)]));
    let turn = match axis {
        Some((i, end)) if end == by => Turn::Axis(i, deg),
        _ => Turn::Around(need(toks, at, by, env, usage)?, deg),
    };
    // A variable with a global axis is the older effect, which also turns
    // quaternions and displays.
    if is_var && !local {
        return Ok(None);
    }
    Ok(target(1, around).map(|target| eff(RcEff::Rotate { target, turn, local })))
}

/// Values `set`, `delete`, `clear` and `reset` can change here.
fn settable(e: &Expr) -> bool {
    use crate::expr_item_damage_facts::FactOp;
    match e {
        Expr::Recheck(n) => !matches!(n.prop, Prop::LastClicker(_)),
        Expr::MobsItems(n) => matches!(n.op, crate::conditions_mobs_items::Op::Beacon(_)),
        Expr::Ext(crate::expr_player_state::ExtFn::Stat(s), _) => {
            *s == crate::expr_player_state::PStat::HotbarSlot
        }
        Expr::ItemDamageFacts(f) => f.op == FactOp::LastDamage,
        _ => false,
    }
}

fn change(toks: &[Tok], env: &Env) -> Option<Effect> {
    const HINTS: &[&str] = &[
        "slot",
        "slots",
        "effect",
        "width",
        "height",
        "widths",
        "heights",
        "transform",
        "damage",
        "message",
    ];
    let set = is(toks.first(), "set");
    let drop = is(toks.first(), "delete") || is(toks.first(), "clear") || is(toks.first(), "reset");
    if !(set || drop) || !toks.iter().any(|t| HINTS.iter().any(|h| t.is_lit(h))) {
        return None;
    }
    let (end, value) = if set {
        // The last `to`: the target itself may hold one.
        let to = (2..toks.len()).rev().find(|&i| is(toks.get(i), "to"))?;
        (to, Some(sub(toks, to + 1, toks.len(), env)?))
    } else {
        (toks.len(), None)
    };
    let target = sub(toks, 1, end, env)?;
    settable(&target).then(|| eff(RcEff::Set { target, value }))
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let n = toks.len();
    if n < 2 {
        return Ok(None);
    }
    if let Some(e) = change(toks, env).or_else(|| pickup(toks, env)) {
        return Ok(Some(e));
    }
    if let Some(e) = rotate(toks, env)? {
        return Ok(Some(e));
    }
    if let Some(e) = game_effect(toks, env)? {
        return Ok(Some(e));
    }
    if is(toks.first(), "make") {
        // `make x left handed`, `make x right-handed`.
        let hand = |i: usize| {
            [
                ("left handed", true),
                ("left-handed", true),
                ("right handed", false),
                ("right-handed", false),
            ]
            .iter()
            .find_map(|(p, left)| words(toks, i, p).filter(|l| i + l == n).map(|_| *left))
        };
        if let Some((i, left)) = (2..n).find_map(|i| hand(i).map(|l| (i, l))) {
            let who = need(toks, 1, i, env, "make <mobs> left handed")?;
            return Ok(Some(eff(RcEff::Handed { who, left })));
        }
        if let Some(r) = find(toks, 2, "ring") {
            return ring(toks, r + 1, env);
        }
    }
    if is(toks.first(), "let")
        && let Some(r) = find(toks, 2, "ring")
    {
        return ring(toks, r + 1, env);
    }
    if is(toks.first(), "ring") {
        return ring(toks, 1, env);
    }
    if (is(toks.first(), "enable") || is(toks.first(), "disable")) && is(toks.get(1), "pvp") {
        let on = is(toks.first(), "enable");
        let world = if n == 2 {
            None
        } else if is(toks.get(2), "in") {
            if is(toks.get(3), "all") && is(toks.get(4), "worlds") && n == 5 {
                None
            } else {
                Some(need(toks, 3, n, env, "enable pvp in <world>")?)
            }
        } else {
            return Ok(None);
        };
        return Ok(Some(eff(RcEff::Pvp { world, on })));
    }
    if is(toks.first(), "update") {
        let split = find(toks, 2, "as")
            .map(|i| (i, i + 1))
            .or_else(|| (2..n).find_map(|i| words(toks, i, "to be").map(|l| (i, i + l))));
        let Some((a, b)) = split else {
            return Ok(None);
        };
        let without = find(toks, b, "without");
        let usage = "update <location> as <block> [without physics updates]";
        return Ok(Some(eff(RcEff::Update {
            at: need(toks, 1, a, env, usage)?,
            block: need(toks, b, without.unwrap_or(n), env, usage)?,
            physics: without.is_none(),
        })));
    }
    Ok(None)
}

/// `<entities> has [the] scoreboard tag[s] <texts>`.
pub fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let n = toks.len();
    let (at, after) = (1..n).find_map(|i| {
        any_words(
            toks,
            i,
            &[
                "scoreboard tag",
                "scoreboard tags",
                "score board tag",
                "score board tags",
            ],
        )
        .map(|l| (i, i + l))
    })?;
    let mut end = at;
    if is(toks.get(end.checked_sub(1)?), "the") {
        end -= 1;
    }
    let verbs: &[(&str, bool)] = &[
        ("doesn't have", true),
        ("does not have", true),
        ("do not have", true),
        ("don't have", true),
        ("has", false),
        ("have", false),
    ];
    let (who_end, negate) = verbs.iter().find_map(|(v, neg)| {
        let len = v.split(' ').count();
        let start = end.checked_sub(len)?;
        words(toks, start, v).map(|_| (start, *neg))
    })?;
    Some(Cond::Recheck(Box::new(RcCond {
        who: sub(toks, 0, who_end, env)?,
        // `tags "a" and "b"`: every one of them.
        tags: toks
            .get(after..n)?
            .split(|t| t.is_lit("and") || t.is_lit(","))
            .filter(|part| !part.is_empty())
            .map(|part| parse_expr(part, env).ok())
            .collect::<Option<Vec<_>>>()?,
        negate,
    })))
}

// ---- expressions ----

/// `<words> of <x>` and `<x>'s <words>`, longest first.
const OF_NAMES: &[(&str, Prop)] = &[
    ("item display transforms", Prop::Transform),
    ("item display transform", Prop::Transform),
    ("item transform", Prop::Transform),
    ("interaction widths", Prop::Interaction(true)),
    ("interaction width", Prop::Interaction(true)),
    ("interaction heights", Prop::Interaction(false)),
    ("interaction height", Prop::Interaction(false)),
    ("ore slots", Prop::Slot(0)),
    ("ore slot", Prop::Slot(0)),
    ("input slots", Prop::Slot(0)),
    ("input slot", Prop::Slot(0)),
    ("fuel slots", Prop::Slot(1)),
    ("fuel slot", Prop::Slot(1)),
    ("result slots", Prop::Slot(2)),
    ("result slot", Prop::Slot(2)),
    ("output slots", Prop::Slot(2)),
    ("output slot", Prop::Slot(2)),
];

fn of_name(toks: &[Tok], i: usize) -> Option<(Prop, usize)> {
    OF_NAMES
        .iter()
        .find_map(|(p, prop)| words(toks, i, p).map(|l| (*prop, l)))
}

fn node(prop: Prop, of: Option<Expr>) -> Expr {
    Expr::Recheck(Box::new(Node { prop, of }))
}

/// `<e>'s <words>`: the expression and the position after it.
pub(crate) fn possessive(toks: &[Tok], at: usize, e: &Expr) -> Option<(Expr, usize)> {
    of_name(toks, at).map(|(prop, len)| (node(prop, Some(e.clone())), at + len))
}

impl P<'_> {
    /// Expression heads of this module. `self.pos` is after the first word.
    pub(crate) fn recheck_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        let toks = self.toks;
        if let Some((prop, len)) = of_name(toks, start) {
            if !is(toks.get(start + len), "of") {
                return Ok(None);
            }
            self.pos = start + len + 1;
            let of = self.primary()?;
            return Ok(Some(node(prop, Some(of))));
        }
        if lw == "unknown"
            && let Some(len) = words(toks, start, "unknown command message")
        {
            self.pos = start + len;
            return Ok(Some(node(Prop::UnknownMessage, None)));
        }
        if lw == "affected"
            && self.env.world_event == Some(crate::events_world_vehicles::ExtEvent::AreaCloudEffect)
            && is(toks.get(start + 1), "entities")
            && let Some(i) =
                crate::events_world_vehicles::ExtEvent::AreaCloudEffect.slot_index("affected-entities")
        {
            self.pos = start + 2;
            return Ok(Some(Expr::WorldEventVal(i as u8)));
        }
        if lw == "last" {
            let mut at = start + 1;
            if !(is(toks.get(at), "player") || is(toks.get(at), "players")) {
                return Ok(None);
            }
            at += 1;
            let verbs: &[(&str, u8)] = &[
                ("to attack", 0),
                ("to interact with", 1),
                ("to click on", 2),
                ("to click", 2),
                ("who attacked", 0),
                ("that attacked", 0),
                ("who interacted with", 1),
                ("that interacted with", 1),
                ("who clicked on", 2),
                ("that clicked on", 2),
                ("who clicked", 2),
                ("that clicked", 2),
            ];
            let Some((len, kind)) = verbs
                .iter()
                .find_map(|(v, k)| words(toks, at, v).map(|l| (l, *k)))
            else {
                return Ok(None);
            };
            self.pos = at + len;
            let of = self.primary()?;
            return Ok(Some(node(Prop::LastClicker(kind), Some(of))));
        }
        Ok(None)
    }
}

// ---- running ----

fn list_of(v: Value) -> Vec<Value> {
    match v {
        Value::List(l) => l,
        Value::None => Vec::new(),
        other => vec![other],
    }
}

/// A player or a mob as the host takes it for potion effects: a mob is its
/// uuid with no name, and the host looks up the entity.
pub(crate) fn living_ref(
    v: &Value,
    seen: &mut Vec<(String, Option<String>)>,
    host: &mut dyn Host,
) -> Option<PlayerRef> {
    match v {
        Value::Entity(e) => Some(PlayerRef {
            uuid: e.uuid.clone(),
            name: String::new(),
        }),
        other => crate::engine::online(other, seen, host),
    }
}

/// An item display transform as the server names it.
fn transform_name(v: &Value) -> Option<&'static str> {
    let s: String = v
        .to_string()
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let s = s.replace("handed", "hand");
    if s == "notransform" || s == "reset" {
        return Some("none");
    }
    [
        "none",
        "thirdperson_lefthand",
        "thirdperson_righthand",
        "firstperson_lefthand",
        "firstperson_righthand",
        "head",
        "gui",
        "ground",
        "fixed",
    ]
    .into_iter()
    .find(|n| n.replace('_', "") == s)
}

/// An item name in a text is one of that item.
fn named_item(v: Value) -> Value {
    match (&v, crate::conditions_flags_metadata::item_id(&v)) {
        (Value::Text(_), Some(id)) => Value::Item {
            id,
            count: 1,
            meta: Default::default(),
        },
        _ => v,
    }
}

fn borrowed(at: &(f64, f64, f64, Option<String>)) -> (f64, f64, f64, Option<&str>) {
    (at.0, at.1, at.2, at.3.as_deref())
}

/// One rotation worked out from the script.
enum Rot {
    Axis((f64, f64, f64), f64),
    Xyz(f64, f64, f64),
}

const AXES: [(f64, f64, f64); 3] = [(1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0)];

/// `q` turned by `rot`: around the world's axes, or (`local`) its own.
fn turned(q: (f64, f64, f64, f64), rot: &Rot, local: bool) -> (f64, f64, f64, f64) {
    match *rot {
        Rot::Axis(axis, deg) if local => rotate_quat(q, axis, deg),
        Rot::Axis(axis, deg) => {
            // `r * q`, written as `r` turned by `q`.
            let r = rotate_quat((1.0, 0.0, 0.0, 0.0), axis, deg);
            mul(r, q)
        }
        Rot::Xyz(x, y, z) => [x, y, z]
            .into_iter()
            .zip(AXES)
            .fold(q, |q, (deg, axis)| rotate_quat(q, axis, deg)),
    }
}

fn mul(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let (aw, ax, ay, az) = a;
    let (bw, bx, by, bz) = b;
    (
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    )
}

fn quat_value((w, x, y, z): (f64, f64, f64, f64)) -> Value {
    Value::Quaternion { w, x, y, z }
}

/// Turn a value: `Some` is the new value to store. A display is turned in the
/// world and answers `None`.
fn turn_value(v: &Value, rot: &Rot, local: bool, host: &mut dyn Host) -> Option<Value> {
    match v {
        Value::Vector { x, y, z } => match *rot {
            Rot::Axis(axis, deg) if !local => {
                let (x, y, z) = rotate_vec((*x, *y, *z), axis, deg);
                Some(Value::Vector { x, y, z })
            }
            _ => None,
        },
        Value::Quaternion { w, x, y, z } => Some(quat_value(turned((*w, *x, *y, *z), rot, local))),
        Value::Entity(e) => {
            if let Value::Quaternion { w, x, y, z } = host.recheck(Call::RotationGet(e)) {
                let q = quat_value(turned((w, x, y, z), rot, local));
                host.recheck(Call::RotationSet(e, &q));
            }
            None
        }
        _ => None,
    }
}

impl Engine {
    /// A vector, quaternion or display in a variable turned around a global
    /// axis (the older `rotate` lines). `Some` is the value to store.
    pub(crate) fn rc_turn_stored(
        &mut self,
        v: &Value,
        axis: (f64, f64, f64),
        deg: f64,
        host: &mut dyn Host,
    ) -> Option<Value> {
        turn_value(v, &Rot::Axis(axis, deg), false, host)
    }

    fn rc_places(
        &mut self,
        e: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Vec<(f64, f64, f64, Option<String>)>, String> {
        let v = self.eval(e, ex, host)?;
        Ok(list_of(v)
            .iter()
            .filter_map(|v| self.as_location(v, ex, host))
            .collect())
    }

    fn rc_entities(
        &mut self,
        e: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Vec<EntityRef>, String> {
        let v = self.eval(e, ex, host)?;
        Ok(list_of(v)
            .into_iter()
            .filter_map(|v| match v {
                Value::Entity(e) => Some(e),
                _ => None,
            })
            .collect())
    }

    /// Players and entities of `e`, players as they are online.
    fn rc_bodies(&mut self, e: &Expr, ex: &mut Exec, host: &mut dyn Host) -> Result<Vec<Value>, String> {
        let v = self.eval(e, ex, host)?;
        Ok(list_of(v)
            .into_iter()
            .filter_map(|v| match v {
                Value::Entity(_) => Some(v),
                other => crate::engine::online(&other, &mut ex.seen, host).map(Value::Player),
            })
            .collect())
    }

    #[inline(never)]
    pub(crate) fn recheck_cond(
        &mut self,
        c: &RcCond,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<bool, String> {
        let who = self.rc_bodies(&c.who, ex, host)?;
        let mut tags = Vec::new();
        for t in &c.tags {
            tags.extend(list_of(self.eval(t, ex, host)?));
        }
        let all = !who.is_empty()
            && !tags.is_empty()
            && who.iter().all(|w| {
                tags.iter()
                    .all(|t| host.recheck(Call::HasTag(w, &t.to_string())) == Value::Bool(true))
            });
        Ok(all != c.negate)
    }

    #[inline(never)]
    pub(crate) fn recheck_expr(
        &mut self,
        n: &Node,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        if n.prop == Prop::UnknownMessage {
            return Ok(self
                .recheck
                .unknown_message
                .clone()
                .map_or(Value::None, Value::Text));
        }
        let Some(of) = &n.of else {
            return Ok(Value::None);
        };
        let v = self.eval(of, ex, host)?;
        let entity = match &v {
            Value::Entity(e) => Some(e.clone()),
            _ => None,
        };
        Ok(match (n.prop, entity) {
            (Prop::Slot(slot), _) => match self.as_location(&v, ex, host) {
                Some(at) => host.recheck(Call::SlotGet(borrowed(&at), slot)),
                None => Value::None,
            },
            (Prop::Interaction(width), Some(e)) => host.recheck(Call::InteractionGet(&e, width)),
            (Prop::LastClicker(kind), Some(e)) => host.recheck(Call::LastClicker(&e, kind)),
            (Prop::Transform, Some(e)) => match host.recheck(Call::TransformGet(&e)) {
                Value::Text(t) => match crate::named_types::ty_from_name("item display transform") {
                    Some(Ty::T1(id)) => crate::named_types::parse_text(id, &t),
                    _ => Value::Text(t),
                },
                other => other,
            },
            _ => Value::None,
        })
    }

    fn recheck_set(
        &mut self,
        target: &Expr,
        value: Option<&Expr>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let value = match value {
            Some(e) => Some(self.eval(e, ex, host)?),
            None => None,
        };
        let number = || match &value {
            Some(Value::Num(n)) if n.is_finite() => Ok(Some(*n)),
            Some(other) => Err(format!("expected a number, got {} ({other})", other.type_name())),
            None => Ok(None),
        };
        match target {
            Expr::Recheck(n) => {
                if n.prop == Prop::UnknownMessage {
                    self.recheck.unknown_message = value.map(|v| v.to_string());
                    return Ok(());
                }
                let Some(of) = &n.of else {
                    return Ok(());
                };
                match n.prop {
                    Prop::Slot(slot) => {
                        let item = match value {
                            None => None,
                            Some(v) => match crate::gaps::slot_item(named_item(v))? {
                                Value::None => None,
                                item => Some(item),
                            },
                        };
                        for at in self.rc_places(of, ex, host)? {
                            host.recheck(Call::SlotSet(borrowed(&at), slot, item.as_ref()));
                        }
                    }
                    Prop::Interaction(width) => {
                        // Vanilla's default size is 1.
                        let size = number()?.unwrap_or(1.0).clamp(0.0, 64.0);
                        for e in self.rc_entities(of, ex, host)? {
                            host.recheck(Call::InteractionSet(&e, width, size));
                        }
                    }
                    Prop::Transform => {
                        let name = match &value {
                            None => "none",
                            Some(v) => transform_name(v)
                                .ok_or_else(|| format!("'{v}' is not an item display transform"))?,
                        };
                        for e in self.rc_entities(of, ex, host)? {
                            host.recheck(Call::TransformSet(&e, name));
                        }
                    }
                    Prop::LastClicker(_) | Prop::UnknownMessage => {}
                }
            }
            Expr::MobsItems(n) => {
                let crate::conditions_mobs_items::Op::Beacon(primary) = n.op else {
                    return Ok(());
                };
                let Some(of) = n.args.first() else {
                    return Ok(());
                };
                let effect = match &value {
                    None => None,
                    Some(v) => {
                        let words = v.to_string().replace("minecraft:", "").replace('_', " ");
                        Some(
                            crate::world_effects::effect_id(&words.to_ascii_lowercase())
                                .ok_or_else(|| format!("unknown potion effect '{v}'"))?,
                        )
                    }
                };
                for at in self.rc_places(of, ex, host)? {
                    host.recheck(Call::BeaconSet {
                        at: borrowed(&at),
                        primary,
                        effect,
                    });
                }
            }
            Expr::Ext(_, args) => {
                let (Some(who), Some(n)) = (args.first(), number()?) else {
                    return Ok(());
                };
                if !(0.0..9.0).contains(&n) {
                    return Err(format!("hotbar slot {n} is out of range, it is 0 to 8"));
                }
                if let Some(p) = self.player(who, ex, host)? {
                    host.recheck(Call::SetHotbar(&p, n as u8));
                }
            }
            Expr::ItemDamageFacts(f) => {
                let Some(who) = f.args.first() else {
                    return Ok(());
                };
                let n = (number()?.unwrap_or(0.0) * crate::health_food::HEART).clamp(0.0, 1e9);
                for body in self.rc_bodies(who, ex, host)? {
                    if host.recheck(Call::SetLastDamage(&body, n)) == Value::Bool(false) {
                        host.log(LogLevel::Warn, "could not set the last damage");
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn recheck_effect(
        &mut self,
        e: &RcEff,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match e {
            RcEff::Handed { who, left } => {
                // Players choose their main hand in their own settings.
                for e in self.rc_entities(who, ex, host)? {
                    host.recheck(Call::Handed(&e, *left));
                }
            }
            RcEff::Pickup { who, allow } => {
                for v in self.rc_bodies(who, ex, host)? {
                    let uuid = match v {
                        Value::Player(p) => p.uuid,
                        Value::Entity(e) => e.uuid,
                        _ => continue,
                    };
                    if *allow {
                        self.recheck.no_pickup.remove(&uuid);
                    } else if self.recheck.no_pickup.len() < MAX_NO_PICKUP {
                        self.recheck.no_pickup.insert(uuid);
                    }
                }
            }
            RcEff::Update { at, block, physics } => {
                let block = self.eval(block, ex, host)?;
                for at in self.rc_places(at, ex, host)? {
                    self.charge(1)?;
                    if host.recheck(Call::UpdateBlock {
                        at: borrowed(&at),
                        block: &block,
                        physics: *physics,
                    }) == Value::Bool(false)
                    {
                        return Err(format!("can't update the block as {block}"));
                    }
                }
            }
            RcEff::Pvp { world, on } => {
                let worlds = match world {
                    Some(w) => list_of(self.eval(w, ex, host)?)
                        .iter()
                        .map(|v| Some(v.to_string()))
                        .collect(),
                    None => vec![None],
                };
                for w in worlds {
                    host.recheck(Call::Pvp(w.as_deref(), *on));
                }
            }
            RcEff::Ring { at, side } => {
                for at in self.rc_places(at, ex, host)? {
                    host.recheck(Call::Ring {
                        at: borrowed(&at),
                        side: side.as_deref(),
                    });
                }
            }
            RcEff::Game {
                id,
                data,
                arg,
                at,
                to,
            } => {
                let v = match arg {
                    Some(a) => Some(self.eval(a, ex, host)?),
                    None => None,
                };
                let data = match (data, v) {
                    (Data::Fixed(n), _) => EventData::Num(*n),
                    (Data::Count(_), Some(Value::Num(n))) => EventData::Num(n.clamp(0.0, 10_000.0) as i32),
                    (Data::Count(n), _) => EventData::Num(*n),
                    (Data::Direction, Some(Value::Num(n))) => EventData::Num(n as i32),
                    // Vanilla smoke goes up without a direction.
                    (Data::Direction, _) => EventData::Num(1),
                    (Data::Block, Some(v)) => EventData::Block(match v {
                        Value::Item { id, .. } => id,
                        other => other.to_string(),
                    }),
                    (Data::Color, Some(v)) => {
                        let rgb = match &v {
                            Value::Color { r, g, b } => Some((*r, *g, *b)),
                            other => crate::named_types::parse_color(&other.to_string()),
                        };
                        let (r, g, b) = rgb.ok_or_else(|| format!("'{v}' is not a color"))?;
                        EventData::Num(i32::from(r) << 16 | i32::from(g) << 8 | i32::from(b))
                    }
                    _ => return Err("the game effect needs a value".into()),
                };
                let to = match to {
                    Some(t) => Some(
                        list_of(self.eval(t, ex, host)?)
                            .iter()
                            .filter_map(|v| crate::engine::online(v, &mut ex.seen, host))
                            .collect::<Vec<_>>(),
                    ),
                    None => None,
                };
                for at in self.rc_places(at, ex, host)? {
                    if host.recheck(Call::WorldEvent {
                        at: borrowed(&at),
                        id: *id,
                        data: &data,
                        to: to.as_deref(),
                    }) == Value::Bool(false)
                    {
                        return Err("could not play the game effect (is it a block?)".into());
                    }
                }
            }
            RcEff::Rotate { target, turn, local } => {
                let rot = match turn {
                    Turn::Axis(a, deg) => Rot::Axis(AXES[usize::from(*a).min(2)], self.num(deg, ex, host)?),
                    Turn::Around(axis, deg) => match self.eval(axis, ex, host)? {
                        Value::Vector { x, y, z } => Rot::Axis((x, y, z), self.num(deg, ex, host)?),
                        other => {
                            return Err(format!(
                                "can't rotate around {} ({other}), expected a vector",
                                other.type_name()
                            ));
                        }
                    },
                    Turn::Xyz(x, y, z) => Rot::Xyz(
                        self.num(x, ex, host)?,
                        self.num(y, ex, host)?,
                        self.num(z, ex, host)?,
                    ),
                };
                match target {
                    Rotated::Value(e) => {
                        for v in list_of(self.eval(e, ex, host)?) {
                            turn_value(&v, &rot, *local, host);
                        }
                    }
                    Rotated::Var(var) if !var.list => {
                        let k = self.key(var, ex, host)?.into_owned();
                        let cur = if var.local {
                            ex.locals.get(&k).cloned()
                        } else {
                            self.vars.get_ref(&k).cloned()
                        };
                        if let Some(new) = cur.and_then(|c| turn_value(&c, &rot, *local, host)) {
                            self.store(var.local, &k, new, ex, host);
                        }
                    }
                    Rotated::Var(var) => {
                        let items = self.list_items(var, ex, host)?;
                        let prefix = self.key(var, ex, host)?.trim_end_matches('*').to_string();
                        for (k, v) in items {
                            self.charge(1)?;
                            if let Some(new) = turn_value(&v, &rot, *local, host) {
                                self.store(var.local, &format!("{prefix}{k}"), new, ex, host);
                            }
                        }
                    }
                }
            }
            RcEff::Set { target, value } => self.recheck_set(target, value.as_ref(), ex, host)?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_names() {
        let t = |s: &str| transform_name(&Value::Text(s.into()));
        assert_eq!(t("first person left handed"), Some("firstperson_lefthand"));
        assert_eq!(t("thirdperson_righthand"), Some("thirdperson_righthand"));
        assert_eq!(t("no transform"), Some("none"));
        assert_eq!(t("sideways"), None);
    }

    #[test]
    fn global_and_local_turns_differ() {
        let quarter = Rot::Axis((0.0, 1.0, 0.0), 90.0);
        let q = turned((1.0, 0.0, 0.0, 0.0), &Rot::Axis((1.0, 0.0, 0.0), 90.0), false);
        let (a, b) = (turned(q, &quarter, false), turned(q, &quarter, true));
        assert!((a.3 - b.3).abs() > 0.5, "{a:?} {b:?}");
        // Without a turn yet, both are the same.
        let one = (1.0, 0.0, 0.0, 0.0);
        assert_eq!(turned(one, &quarter, true), turned(one, &quarter, false));
    }
}
