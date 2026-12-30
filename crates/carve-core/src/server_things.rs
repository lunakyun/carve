//! Values that live on the server: block entity data (banner patterns, command
//! block command, beehive flower and bee count, buried item), block drops,
//! scoreboard tags, display size, chat completions, input keys, the values of
//! a few events and the effects `charge`, `sleep` and `wake up`. One table of
//! names serves `<name> of x`, `x's <name>` and the change effects.

use crate::block_ops::BlockPos;
use crate::compile::{Cond, Effect};
use crate::conditions_mob_block_state::Q;
use crate::engine::{Engine, Exec};
use crate::events_blocks_players::ExtEvent;
use crate::events_game::{Ev, Slot};
use crate::events_world_vehicles::ExtEvent as WorldEv;
use crate::expr::{Env, Expr, P, Ty, parse_expr};
use crate::host::Host;
use crate::item_comps::Pattern;
use crate::lexer::Tok;
use crate::parity::{Change, HostOp};
use crate::skbee_nbt::{Compound, Tag};
use crate::vals::{VCond, VExpr, VFx};
use crate::value::{PlayerRef, Value};

/// Vanilla's (and Pumpkin's) room in a beehive.
const HIVE_ROOM: f64 = 3.0;
const HIVES: &[&str] = &["beehive", "bee_nest"];
const BRUSHABLE: &[&str] = &["suspicious_sand", "suspicious_gravel"];
/// Loom and command limits are far lower.
const MAX_LAYERS: usize = 64;
/// Where a changed command list goes in the event's outcome.
pub const COMMANDS_SLOT: u8 = 0;
const KEYS: [&str; 7] = ["forward", "backward", "left", "right", "jump", "sneak", "sprint"];

/// Game work of this module, for `Host::server_op`.
#[derive(Debug, Clone, Copy)]
pub enum SrvOp<'a> {
    /// The scoreboard tags of an entity: a list of texts.
    Tags(&'a Value),
    /// Add (true) or remove a scoreboard tag.
    Tag(&'a Value, &'a str, bool),
    /// What the block drops, mined with the tool by the entity.
    Drops(&'a BlockPos, Option<&'a Value>, Option<&'a Value>),
    /// Read or set a display's width (true) or height.
    DisplaySize(&'a Value, bool, Option<f32>),
    /// Make a creeper charged or not.
    Charge(&'a Value, bool),
    /// Put a player to sleep in the bed at a position, or wake them.
    Sleep(&'a PlayerRef, Option<&'a BlockPos>),
    /// Change a player's custom chat completions.
    Completions(&'a PlayerRef, Change, &'a [String]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prop {
    /// `banner patterns of <block>`.
    Patterns,
    /// `[command[ ]block] command of <command block>`.
    CommandText,
    /// `target flower of <beehive>`.
    Flower,
    /// `[stored] entity count of <beehive>`; true: the maximum.
    EntityCount(bool),
    /// `(brushable|buried) item of <block>`.
    Brushable,
    /// `scoreboard tags of <entities>`.
    Tags,
    /// `display width` (true) or `height` of a display entity.
    DisplaySize(bool),
    /// `[custom] chat completions of <players>`.
    Completions,
    /// `[current] input keys of <player>`.
    InputKeys,
}

const NAMES: &[(&str, Prop)] = &[
    ("banner patterns", Prop::Patterns),
    ("banner pattern", Prop::Patterns),
    ("command block command", Prop::CommandText),
    ("commandblock command", Prop::CommandText),
    ("command", Prop::CommandText),
    ("target flower", Prop::Flower),
    ("stored entity count", Prop::EntityCount(false)),
    ("entity count", Prop::EntityCount(false)),
    ("max stored entity count", Prop::EntityCount(true)),
    ("maximum stored entity count", Prop::EntityCount(true)),
    ("max entity count", Prop::EntityCount(true)),
    ("maximum entity count", Prop::EntityCount(true)),
    ("brushable item", Prop::Brushable),
    ("buried item", Prop::Brushable),
    ("scoreboard tags", Prop::Tags),
    ("score board tags", Prop::Tags),
    ("display width", Prop::DisplaySize(true)),
    ("display height", Prop::DisplaySize(false)),
    ("chat completions", Prop::Completions),
    ("chat completion", Prop::Completions),
    ("custom chat completions", Prop::Completions),
    ("custom chat completion", Prop::Completions),
    ("input keys", Prop::InputKeys),
    ("inputs", Prop::InputKeys),
    ("current input keys", Prop::InputKeys),
    ("current inputs", Prop::InputKeys),
];

/// `[sent] [server] command[s] list` in `on send command list`.
const COMMAND_LIST: &[&str] = &[
    "command list",
    "commands list",
    "sent command list",
    "sent commands list",
    "server command list",
    "server commands list",
    "sent server command list",
    "sent server commands list",
];

#[derive(Debug, Clone, PartialEq)]
pub enum SrvExpr {
    Get(Prop, Expr),
    /// `1st banner pattern of x`: the number and the banner.
    Nth(Expr, Expr),
    /// `drops of x [using tool [as entity]]`.
    Drops(Expr, Option<Expr>, Option<Expr>),
    /// `breeding mother`, `father`, `offspring`: a value slot of `on breed`.
    Relative(u8),
    /// `the egg` in `on egg throw`.
    Egg,
    /// The sent command list.
    Commands,
}

impl SrvExpr {
    pub fn ty(&self) -> Ty {
        match self {
            SrvExpr::Get(Prop::Patterns, _) => Ty::List,
            SrvExpr::Get(Prop::CommandText, _) => Ty::Text,
            SrvExpr::Get(Prop::Flower, _) => Ty::Location,
            SrvExpr::Get(Prop::EntityCount(_), _) => Ty::Number,
            SrvExpr::Get(Prop::Brushable, _) => Ty::Item,
            SrvExpr::Get(Prop::DisplaySize(_), _) => Ty::Number,
            SrvExpr::Get(Prop::Tags | Prop::Completions | Prop::InputKeys, _)
            | SrvExpr::Drops(..)
            | SrvExpr::Commands => Ty::List,
            SrvExpr::Nth(..) | SrvExpr::Relative(_) | SrvExpr::Egg => Ty::Object,
        }
    }
}

/// `x has [not] the scoreboard tag(s) y`.
#[derive(Debug, Clone, PartialEq)]
pub struct SrvCond {
    who: Expr,
    tags: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SrvFx {
    Change(Box<SrvChange>),
    Charge(Expr, bool),
    /// Who, and the bed to sleep in; `None`: where they are.
    Sleep(Expr, Option<Expr>),
    Wake(Expr),
    /// The sent command list.
    Commands(Change, Vec<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SrvChange {
    pub prop: Prop,
    /// The layer number of `set 2nd banner pattern of x`.
    pub nth: Option<Expr>,
    pub of: Expr,
    pub change: Change,
    /// Several for `"a" and "b"`.
    pub value: Vec<Expr>,
}

fn expr(s: SrvExpr) -> Expr {
    Expr::Vals(Box::new(VExpr::Server(Box::new(s))))
}

fn words_at(toks: &[Tok], at: usize, words: &str) -> Option<usize> {
    let mut n = 0;
    for w in words.split(' ') {
        if !toks.get(at + n).is_some_and(|t| t.is_lit(w)) {
            return None;
        }
        n += 1;
    }
    Some(n)
}

/// The name at `toks[at]`, the longest one that fits, and its length.
fn name_at(toks: &[Tok], at: usize) -> Option<(Prop, usize)> {
    NAMES
        .iter()
        .filter_map(|(w, p)| words_at(toks, at, w).map(|n| (*p, n)))
        .max_by_key(|(_, n)| *n)
}

/// `1st`, `2nd`, ... as two tokens: a number and the ending.
fn ordinal(toks: &[Tok], at: usize) -> bool {
    ["st", "nd", "rd", "th"]
        .iter()
        .any(|w| toks.get(at).is_some_and(|t| t.is_lit(w)))
}

/// `[banner] pattern` at `toks[at]`, and its length.
fn layer_word(toks: &[Tok], at: usize) -> Option<usize> {
    words_at(toks, at, "banner pattern").or_else(|| words_at(toks, at, "pattern"))
}

/// Can `of` be what `prop` belongs to? Others have a `command` of their own.
fn fits(prop: Prop, of: &Expr, env: &Env) -> bool {
    let blockish = matches!(of, Expr::Var(v) if !v.list)
        || matches!(of, Expr::Blk(_) | Expr::ClickedBlock)
        || of.ty(env) == Ty::Location;
    match prop {
        Prop::Patterns | Prop::CommandText | Prop::Flower | Prop::EntityCount(_) | Prop::Brushable => {
            blockish
        }
        Prop::Tags | Prop::DisplaySize(_) | Prop::Completions | Prop::InputKeys => {
            !matches!(of, Expr::Blk(_) | Expr::ClickedBlock) && !matches!(of.ty(env), Ty::Location | Ty::Item)
        }
    }
}

/// `[all [of] [the]|the] <name> of x` or `x's <name>` as an effect's target.
fn target(toks: &[Tok], env: &Env) -> Result<Option<(Prop, Option<Expr>, Expr)>, String> {
    let mut i = 0;
    for skip in ["all", "of", "the"] {
        i += usize::from(toks.get(i).is_some_and(|t| t.is_lit(skip)));
    }
    let toks = toks.get(i..).unwrap_or_default();
    // `2nd [banner] pattern of x`
    if matches!(toks.first(), Some(Tok::Num(_))) && ordinal(toks, 1) {
        if let Some(n) = layer_word(toks, 2)
            && toks.get(2 + n).is_some_and(|t| t.is_lit("of"))
        {
            let Some(Tok::Num(at)) = toks.first() else {
                return Ok(None);
            };
            let of = parse_expr(toks.get(3 + n..).unwrap_or_default(), env)?;
            if fits(Prop::Patterns, &of, env) {
                return Ok(Some((Prop::Patterns, Some(Expr::Num(*at)), of)));
            }
        }
        return Ok(None);
    }
    if let Some((prop, n)) = name_at(toks, 0)
        && toks.get(n).is_some_and(|t| t.is_lit("of"))
    {
        let of = parse_expr(toks.get(n + 1..).unwrap_or_default(), env)?;
        return Ok(fits(prop, &of, env).then_some((prop, None, of)));
    }
    let Some(s) = toks.iter().rposition(|t| t.is_lit("'s")) else {
        return Ok(None);
    };
    match name_at(toks, s + 1) {
        Some((prop, n)) if s + 1 + n == toks.len() => {
            let of = parse_expr(toks.get(..s).unwrap_or_default(), env)?;
            Ok(fits(prop, &of, env).then_some((prop, None, of)))
        }
        _ => Ok(None),
    }
}

fn srv_fx(f: SrvFx) -> Option<Effect> {
    Some(Effect::Vals(Box::new(VFx::Server(Box::new(f)))))
}

fn word(toks: &[Tok], i: usize, w: &str) -> bool {
    toks.get(i).is_some_and(|t| t.is_lit(w))
}

/// Where `words` start when the line ends with them.
fn ends(toks: &[Tok], words: &str) -> Option<usize> {
    let at = toks.len().checked_sub(words.split(' ').count())?;
    words_at(toks, at, words).map(|_| at)
}

/// `make x (start sleeping|[go to] sleep) [at bed]`, `wake up`, `charge`.
fn action(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let part = |a: usize, b: usize| {
        let t = toks.get(a..b).filter(|t| !t.is_empty()).ok_or("missing value")?;
        parse_expr(t, env)
    };
    if ["charge", "power", "uncharge", "unpower"]
        .iter()
        .any(|w| word(toks, 0, w))
        && toks.len() > 1
    {
        let on = word(toks, 0, "charge") || word(toks, 0, "power");
        return Ok(srv_fx(SrvFx::Charge(part(1, toks.len())?, on)));
    }
    if !(word(toks, 0, "make") || word(toks, 0, "force")) {
        return Ok(None);
    }
    for (tail, on) in [
        ("not charged", false),
        ("not powered", false),
        ("uncharged", false),
        ("unpowered", false),
        ("charged", true),
        ("powered", true),
    ] {
        if let Some(at) = ends(toks, tail) {
            return Ok(srv_fx(SrvFx::Charge(part(1, at)?, on)));
        }
    }
    let skip = usize::from(word(toks, 0, "force"));
    let subject_end = |at: usize| at - usize::from(skip == 1 && at > 0 && word(toks, at - 1, "to"));
    for tail in [
        "stop sleeping without spawn location update",
        "wake up without spawn location update",
        "stop sleeping without spawn update",
        "wake up without spawn update",
        "stop sleeping",
        "wake up",
    ] {
        if let Some(at) = ends(toks, tail) {
            return Ok(srv_fx(SrvFx::Wake(part(1, subject_end(at))?)));
        }
    }
    for words in ["start sleeping", "go to sleep", "sleep"] {
        let Some((at, n)) = (2..toks.len()).find_map(|i| words_at(toks, i, words).map(|n| (i, n))) else {
            continue;
        };
        let mut rest = at + n;
        rest += usize::from(word(toks, rest, "at"));
        let mut end = toks.len();
        if let Some(f) = ends(toks, "with force") {
            end = f;
        }
        let bed = if rest < end { Some(part(rest, end)?) } else { None };
        return Ok(srv_fx(SrvFx::Sleep(part(1, subject_end(at))?, bed)));
    }
    Ok(None)
}

/// `(set|add|remove|reset|clear|delete) <property> ...` and the actions.
pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    if let Some(e) = action(toks, env)? {
        return Ok(Some(e));
    }
    let Some(verb) = toks.first() else {
        return Ok(None);
    };
    let change = if verb.is_lit("set") {
        Change::Set
    } else if verb.is_lit("add") {
        Change::Add
    } else if verb.is_lit("remove") {
        Change::Remove
    } else if ["reset", "clear", "delete"].iter().any(|w| verb.is_lit(w)) {
        Change::Reset
    } else {
        return Ok(None);
    };
    let (head, value) = match change {
        Change::Reset => (toks.get(1..), None),
        Change::Set => match toks.iter().position(|t| t.is_lit("to")) {
            Some(p) => (toks.get(1..p), toks.get(p + 1..)),
            None => return Ok(None),
        },
        Change::Add | Change::Remove => {
            let joint = if change == Change::Add { "to" } else { "from" };
            match toks.iter().rposition(|t| t.is_lit(joint)) {
                Some(p) => (toks.get(p + 1..), toks.get(1..p)),
                None => return Ok(None),
            }
        }
    };
    let value = |env: &Env| -> Result<Vec<Expr>, String> {
        let Some(v) = value else {
            return Ok(Vec::new());
        };
        match crate::list_literals::split_items(v, env) {
            Some(items) => Ok(items),
            None => Ok(vec![parse_expr(v, env)?]),
        }
    };
    if env.trigger_name == "'on send command list'"
        && let Some(h) = head
    {
        let h = h.get(usize::from(word(h, 0, "the"))..).unwrap_or_default();
        if COMMAND_LIST.iter().any(|w| words_at(h, 0, w) == Some(h.len())) {
            return Ok(srv_fx(SrvFx::Commands(change, value(env)?)));
        }
    }
    let Some((prop, nth, of)) = (match head {
        Some(h) => target(h, env)?,
        None => None,
    }) else {
        return Ok(None);
    };
    let many = (prop == Prop::Patterns && nth.is_none()) || matches!(prop, Prop::Tags | Prop::Completions);
    if matches!(change, Change::Add | Change::Remove) && !many && !matches!(prop, Prop::DisplaySize(_)) {
        return Err("that can only be set or reset".into());
    }
    if matches!(prop, Prop::EntityCount(_)) {
        return Err("the entity count of a beehive can't be changed on Pumpkin".into());
    }
    if prop == Prop::InputKeys {
        return Err("input keys can't be changed".into());
    }
    Ok(srv_fx(SrvFx::Change(Box::new(SrvChange {
        prop,
        nth,
        of,
        change,
        value: value(env)?,
    }))))
}

/// `x (has|have) [the] score[ ]board tag[s] y` and the negations.
pub fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let tag = (0..toks.len())
        .find(|&i| word(toks, i, "scoreboard") || words_at(toks, i, "score board").is_some())?;
    let after = tag + if word(toks, tag, "scoreboard") { 1 } else { 2 };
    if !(word(toks, after, "tag") || word(toks, after, "tags")) {
        return None;
    }
    let mut at = tag;
    at -= usize::from(at > 0 && word(toks, at - 1, "the"));
    at = at.checked_sub(1)?;
    if !(word(toks, at, "has") || word(toks, at, "have")) {
        return None;
    }
    let mut negate = false;
    let prev = at.checked_sub(1)?;
    if word(toks, prev, "doesn't") || word(toks, prev, "don't") {
        negate = true;
        at = prev;
    } else if word(toks, prev, "not") {
        negate = true;
        at = prev.checked_sub(1)?;
    }
    let who = parse_expr(toks.get(..at).filter(|t| !t.is_empty())?, env).ok()?;
    let tags = parse_expr(toks.get(after + 1..).filter(|t| !t.is_empty())?, env).ok()?;
    Some(Cond::Vals(Box::new((
        VCond::Server(Box::new(SrvCond { who, tags })),
        negate,
    ))))
}

impl P<'_> {
    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn things_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        if let Some(e) = self.things_event(start)? {
            return Ok(Some(e));
        }
        if let Some(e) = self.drops_head(start)? {
            return Ok(Some(e));
        }
        if NAMES.iter().any(|(w, _)| w.starts_with(lw)) && self.pos + 3 > self.toks.len() {
            self.hit_end.set(true);
        }
        let Some((prop, n)) = name_at(self.toks, start) else {
            return Ok(None);
        };
        if !self.toks.get(start + n).is_some_and(|t| t.is_lit("of")) {
            return Ok(None);
        }
        self.pos = start + n + 1;
        let of = self.primary()?;
        if fits(prop, &of, self.env) {
            if prop == Prop::InputKeys {
                crate::conditions_mob_block_state::use_keys();
            }
            return Ok(Some(expr(SrvExpr::Get(prop, of))));
        }
        self.pos = start + 1;
        Ok(None)
    }

    /// Values of one event each.
    fn things_event(&mut self, start: usize) -> Result<Option<Expr>, String> {
        let toks = self.toks;
        let take = |words: &str| words_at(toks, start, words);
        let env = self.env;
        if env.in_function {
            return Ok(None);
        }
        let found = if env.trigger_name == "'on unleash'" {
            ["unleash reason", "unleashing reason"]
                .iter()
                .find_map(|w| take(w))
                .map(|n| (Expr::Message, n))
        } else if env.ext_event == Some(Ev::Breed) {
            [
                ("breeding mother", 1),
                ("breeding father", 0),
                ("bred offspring", 2),
                ("bred child", 2),
                ("offspring", 2),
                ("breeding child", 2),
            ]
            .iter()
            .find_map(|(w, i)| take(w).map(|n| (expr(SrvExpr::Relative(*i)), n)))
        } else if env.world_event == Some(WorldEv::EggThrow) || env.ev_fields == ExtEvent::EggThrow.fields() {
            ["thrown egg", "egg"]
                .iter()
                .find_map(|w| take(w))
                .map(|n| (expr(SrvExpr::Egg), n))
        } else if env.ev_fields == ExtEvent::PickItem(0).fields() {
            ["picked block", "picked item", "picked entity"]
                .iter()
                .zip([0, 0, 2])
                .find_map(|(w, i)| take(w).map(|n| (Expr::ExtVal(i), n)))
        } else if env.trigger_name == "'on send command list'" {
            COMMAND_LIST
                .iter()
                .find_map(|w| take(w))
                .map(|n| (expr(SrvExpr::Commands), n))
        } else {
            None
        };
        Ok(found.map(|(e, n)| {
            self.pos = start + n;
            e
        }))
    }

    /// `[all [of] [the]] drops of x [(using|with) tool [as entity]]`.
    fn drops_head(&mut self, start: usize) -> Result<Option<Expr>, String> {
        let mut at = start;
        for w in ["all", "of", "the"] {
            at += usize::from(self.toks.get(at).is_some_and(|t| t.is_lit(w)));
        }
        let Some(n) = words_at(self.toks, at, "drops of") else {
            return Ok(None);
        };
        self.pos = at + n;
        let of = self.primary()?;
        if !fits(Prop::Patterns, &of, self.env) {
            self.pos = start + 1;
            return Ok(None);
        }
        let mut tool = None;
        let mut entity = None;
        if self
            .toks
            .get(self.pos)
            .is_some_and(|t| t.is_lit("using") || t.is_lit("with"))
        {
            self.pos += 1;
            tool = Some(self.primary()?);
            if self.toks.get(self.pos).is_some_and(|t| t.is_lit("as")) {
                self.pos += 1;
                entity = Some(self.primary()?);
            }
        }
        Ok(Some(expr(SrvExpr::Drops(of, tool, entity))))
    }

    /// `x's <name>` and `1st [banner] pattern of x`. `true`: consumed.
    pub(crate) fn things_post(&mut self, e: &mut Expr) -> Result<bool, String> {
        if matches!(e, Expr::Num(_)) && ordinal(self.toks, self.pos) {
            let Some(n) = layer_word(self.toks, self.pos + 1) else {
                return Ok(false);
            };
            if !self.toks.get(self.pos + 1 + n).is_some_and(|t| t.is_lit("of")) {
                return Ok(false);
            }
            self.pos += 2 + n;
            let of = self.primary()?;
            *e = expr(SrvExpr::Nth(e.clone(), of));
            return Ok(true);
        }
        if !self.toks.get(self.pos).is_some_and(|t| t.is_lit("'s")) {
            return Ok(false);
        }
        let Some((prop, n)) = name_at(self.toks, self.pos + 1) else {
            return Ok(false);
        };
        if !fits(prop, e, self.env) {
            return Ok(false);
        }
        self.pos += 1 + n;
        if prop == Prop::InputKeys {
            crate::conditions_mob_block_state::use_keys();
        }
        *e = expr(SrvExpr::Get(prop, e.clone()));
        Ok(true)
    }
}

fn layers(nbt: &Compound) -> Vec<Pattern> {
    let Some(Tag::List(list)) = nbt.get("patterns") else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|t| match t {
            Tag::Compound(c) => match (c.get("pattern"), c.get("color")) {
                (Some(Tag::Str(p)), Some(Tag::Str(col))) => Pattern::new(p, col),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn layers_tag(all: &[Pattern]) -> Tag {
    Tag::List(
        all.iter()
            .map(|p| {
                Tag::Compound(Compound(vec![
                    ("pattern".into(), Tag::Str(format!("minecraft:{}", p.kind_name()))),
                    ("color".into(), Tag::Str(p.color_name().into())),
                ]))
            })
            .collect(),
    )
}

fn is_banner(id: &str) -> bool {
    id.ends_with("_banner")
}

fn is_command_block(id: &str) -> bool {
    matches!(
        id,
        "command_block" | "chain_command_block" | "repeating_command_block"
    )
}

/// The block entity id of a block with the data of `prop`, if it has it.
fn entity_of(prop: Prop, block: &str) -> Option<&'static str> {
    match prop {
        Prop::Patterns if is_banner(block) => Some("minecraft:banner"),
        Prop::CommandText if is_command_block(block) => Some("minecraft:command_block"),
        Prop::Flower | Prop::EntityCount(_) if HIVES.contains(&block) => Some("minecraft:beehive"),
        Prop::Brushable if BRUSHABLE.contains(&block) => Some("minecraft:brushable_block"),
        _ => None,
    }
}

fn number(v: &Value) -> Result<usize, String> {
    v.as_num()
        .filter(|n| *n >= 1.0 && *n <= MAX_LAYERS as f64)
        .map(|n| n as usize)
        .ok_or_else(|| format!("{v} is not a pattern number"))
}

impl Engine {
    /// The block `v` is, with the data its block entity has (empty when the
    /// server made none yet). `None` when it is another kind of block.
    pub(crate) fn srv_block(
        &mut self,
        prop: Prop,
        v: &Value,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Option<(BlockPos, Compound)> {
        let at = self.par_block(v, ex, host)?;
        let block = host.block_type(&at)?;
        let id = entity_of(prop, &block)?;
        let world = at.world.clone().unwrap_or_default();
        let mut nbt = host
            .block_entity_nbt(&world, at.x, at.y, at.z)
            .and_then(|b| Compound::from_bytes(&b).ok())
            .unwrap_or_default();
        nbt.insert("id".into(), Tag::Str(id.into()));
        Some((at, nbt))
    }

    fn srv_read(&mut self, prop: Prop, nbt: &Compound, at: &BlockPos) -> Value {
        match prop {
            Prop::Patterns => Value::List(layers(nbt).into_iter().map(Pattern::value).collect()),
            Prop::CommandText => match nbt.get("Command") {
                Some(Tag::Str(s)) if !s.is_empty() => Value::Text(s.clone()),
                _ => Value::None,
            },
            Prop::Flower => match nbt.get("flower_pos") {
                Some(Tag::IntArray(a)) => match a.as_slice() {
                    [x, y, z] => Value::Location {
                        x: f64::from(*x),
                        y: f64::from(*y),
                        z: f64::from(*z),
                        world: at.world.clone(),
                        rot: None,
                        block: false,
                    },
                    _ => Value::None,
                },
                _ => Value::None,
            },
            Prop::Tags | Prop::DisplaySize(_) | Prop::Completions | Prop::InputKeys => Value::None,
            Prop::EntityCount(true) => Value::Num(HIVE_ROOM),
            Prop::EntityCount(false) => Value::Num(match nbt.get("bees") {
                Some(Tag::List(l)) => l.len() as f64,
                _ => 0.0,
            }),
            Prop::Brushable => match nbt.get("item") {
                Some(Tag::Compound(c)) => match c.get("id") {
                    Some(Tag::Str(id)) => Value::Item {
                        id: id.strip_prefix("minecraft:").unwrap_or(id).to_string(),
                        count: match c.get("count") {
                            Some(Tag::Int(n)) => u32::try_from(*n).unwrap_or(1),
                            Some(Tag::Byte(n)) => u32::try_from(*n).unwrap_or(1),
                            _ => 1,
                        },
                        meta: None,
                    },
                    _ => Value::None,
                },
                _ => Value::None,
            },
        }
    }

    pub(crate) fn things_eval(
        &mut self,
        s: &SrvExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match s {
            SrvExpr::Get(Prop::Tags, of) => {
                let v = self.eval(of, ex, host)?;
                host.server_op(SrvOp::Tags(&v)).unwrap_or(Value::List(Vec::new()))
            }
            SrvExpr::Get(Prop::DisplaySize(width), of) => {
                let v = self.eval(of, ex, host)?;
                host.server_op(SrvOp::DisplaySize(&v, *width, None))
                    .unwrap_or(Value::None)
            }
            SrvExpr::Get(Prop::InputKeys, of) => {
                let v = self.eval(of, ex, host)?;
                let Some(p) = crate::engine::online(&v, &mut ex.seen, host) else {
                    return Ok(Value::None);
                };
                let mut held = Vec::new();
                for (i, key) in KEYS.iter().enumerate() {
                    if host.mob_block_check(Q::Key(&p, 1 << i)) == Some(Value::Bool(true)) {
                        held.push(Value::Text((*key).into()));
                    }
                }
                Value::List(held)
            }
            // Pumpkin can't tell a plugin what it sent before.
            SrvExpr::Get(Prop::Completions, _) => Value::None,
            SrvExpr::Drops(of, tool, entity) => {
                let of = self.eval(of, ex, host)?;
                let Some(at) = self.par_block(&of, ex, host) else {
                    return Ok(Value::None);
                };
                let tool = match tool {
                    Some(e) => Some(self.eval(e, ex, host)?),
                    None => None,
                };
                let entity = match entity {
                    Some(e) => Some(self.eval(e, ex, host)?),
                    None => None,
                };
                host.server_op(SrvOp::Drops(&at, tool.as_ref(), entity.as_ref()))
                    .unwrap_or(Value::List(Vec::new()))
            }
            SrvExpr::Relative(slot) => match crate::events_game::read(&ex.ctx, Slot::Num(*slot)) {
                Value::Num(id) => host.entity_by_id(id as i32).map_or(Value::None, Value::Entity),
                _ => Value::None,
            },
            // Slot 3 of either of the two egg throw events.
            SrvExpr::Egg => [&ex.ctx.args, &ex.ctx.ev]
                .iter()
                .find_map(|v| v.get(3).filter(|v| matches!(v, Value::Entity(_))).cloned())
                .unwrap_or(Value::None),
            SrvExpr::Commands => Value::List(
                ex.ctx
                    .message
                    .as_deref()
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(|w| Value::Text(w.into()))
                    .collect(),
            ),
            SrvExpr::Get(prop, of) => {
                let v = self.eval(of, ex, host)?;
                match v {
                    // Item values keep their patterns themselves.
                    Value::Item { meta, .. } if *prop == Prop::Patterns => {
                        crate::item_comps::patterns_value(meta.as_deref())
                    }
                    v => match self.srv_block(*prop, &v, ex, host) {
                        Some((at, nbt)) => self.srv_read(*prop, &nbt, &at),
                        None => Value::None,
                    },
                }
            }
            SrvExpr::Nth(n, of) => {
                let n = self.eval(n, ex, host)?;
                let n = number(&n)?;
                let all = match self.eval(of, ex, host)? {
                    Value::Item { meta, .. } => crate::item_comps::patterns_value(meta.as_deref()),
                    v => match self.srv_block(Prop::Patterns, &v, ex, host) {
                        Some((_, nbt)) => Value::List(layers(&nbt).into_iter().map(Pattern::value).collect()),
                        None => Value::None,
                    },
                };
                match all {
                    Value::List(mut l) if n <= l.len() => l.swap_remove(n - 1),
                    _ => Value::None,
                }
            }
        })
    }

    fn things_all(
        &mut self,
        values: &[Expr],
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        for v in values {
            out.extend(self.things_values(Some(v), ex, host)?);
        }
        Ok(out)
    }

    fn things_values(
        &mut self,
        value: Option<&Expr>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Vec<Value>, String> {
        Ok(match value {
            Some(Expr::Var(v)) if v.list => self
                .list_items(v, ex, host)?
                .into_iter()
                .map(|(_, x)| x)
                .collect(),
            Some(e) => match self.eval(e, ex, host)? {
                Value::List(l) => l,
                Value::None => Vec::new(),
                v => vec![v],
            },
            None => Vec::new(),
        })
    }

    pub(crate) fn things_cond(
        &mut self,
        c: &SrvCond,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<bool>, String> {
        let who = self.things_values(Some(&c.who), ex, host)?;
        let tags = self.things_values(Some(&c.tags), ex, host)?;
        if who.is_empty() || tags.is_empty() {
            return Ok(Some(false));
        }
        Ok(Some(who.iter().all(|w| {
            let has = match host.server_op(SrvOp::Tags(w)) {
                Some(Value::List(l)) => l,
                _ => Vec::new(),
            };
            tags.iter()
                .all(|t| has.iter().any(|h| h.to_string() == t.to_string()))
        })))
    }

    pub(crate) fn things_effect(
        &mut self,
        f: &SrvFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match f {
            SrvFx::Change(c) => self.things_change(c, ex, host),
            SrvFx::Charge(who, on) => {
                for v in self.things_values(Some(who), ex, host)? {
                    host.server_op(SrvOp::Charge(&v, *on));
                }
                Ok(())
            }
            SrvFx::Sleep(who, bed) => {
                let bed = match bed {
                    Some(e) => {
                        let v = self.eval(e, ex, host)?;
                        Some(self.par_block(&v, ex, host).ok_or("the bed needs a location")?)
                    }
                    None => None,
                };
                for v in self.things_values(Some(who), ex, host)? {
                    if let Some(p) = crate::engine::online(&v, &mut ex.seen, host) {
                        let here = match &bed {
                            Some(b) => Some(b.clone()),
                            None => self.par_block(&Value::Player(p.clone()), ex, host),
                        };
                        host.server_op(SrvOp::Sleep(&p, here.as_ref()));
                    }
                }
                Ok(())
            }
            SrvFx::Wake(who) => {
                for v in self.things_values(Some(who), ex, host)? {
                    if let Some(p) = crate::engine::online(&v, &mut ex.seen, host) {
                        host.server_op(SrvOp::Sleep(&p, None));
                    }
                }
                Ok(())
            }
            SrvFx::Commands(change, value) => {
                let new: Vec<String> = self
                    .things_all(value, ex, host)?
                    .iter()
                    .map(|v| v.to_string().trim_start_matches('/').to_string())
                    .collect();
                let mut all: Vec<String> = ex
                    .ctx
                    .message
                    .as_deref()
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(String::from)
                    .collect();
                change_texts(&mut all, *change, &new);
                ex.ctx.message = Some(all.join(" "));
                let list = Value::List(all.into_iter().map(Value::Text).collect());
                self.ext_out.push((COMMANDS_SLOT, list));
                Ok(())
            }
        }
    }

    fn things_change(&mut self, f: &SrvChange, ex: &mut Exec, host: &mut dyn Host) -> Result<(), String> {
        let values = self.things_all(&f.value, ex, host)?;
        match f.prop {
            Prop::Tags => {
                let new: Vec<String> = values.iter().map(Value::to_string).collect();
                for who in self.things_values(Some(&f.of), ex, host)? {
                    let old: Vec<String> = match host.server_op(SrvOp::Tags(&who)) {
                        Some(Value::List(l)) => l.iter().map(Value::to_string).collect(),
                        _ => Vec::new(),
                    };
                    if matches!(f.change, Change::Set | Change::Reset) {
                        for t in &old {
                            host.server_op(SrvOp::Tag(&who, t, false));
                        }
                    }
                    for t in &new {
                        host.server_op(SrvOp::Tag(&who, t, f.change != Change::Remove));
                    }
                }
                return Ok(());
            }
            Prop::Completions => {
                let new: Vec<String> = values.iter().map(Value::to_string).collect();
                for who in self.things_values(Some(&f.of), ex, host)? {
                    if let Some(p) = crate::engine::online(&who, &mut ex.seen, host) {
                        host.server_op(SrvOp::Completions(&p, f.change, &new));
                    }
                }
                return Ok(());
            }
            Prop::DisplaySize(width) => {
                for who in self.things_values(Some(&f.of), ex, host)? {
                    let n = match values.first() {
                        Some(v) => v.as_num().ok_or_else(|| format!("{v} is not a number"))?,
                        None => 0.0,
                    };
                    let old = host
                        .server_op(SrvOp::DisplaySize(&who, width, None))
                        .and_then(|v| v.as_num())
                        .unwrap_or(0.0);
                    let new = match f.change {
                        Change::Set => n,
                        Change::Add => old + n,
                        Change::Remove => old - n,
                        Change::Reset => 0.0,
                    };
                    host.server_op(SrvOp::DisplaySize(&who, width, Some(new.max(0.0) as f32)));
                }
                return Ok(());
            }
            _ => {}
        }
        let nth = match &f.nth {
            Some(e) => {
                let v = self.eval(e, ex, host)?;
                Some(number(&v)?)
            }
            None => None,
        };
        let v = self.eval(&f.of, ex, host)?;
        // A variable may hold a banner item rather than a banner block.
        if let (Prop::Patterns, Value::Item { id, count, meta }, Expr::Var(var)) = (f.prop, &v, &f.of) {
            let mut m = meta.clone().map(|m| *m).unwrap_or_default();
            let mut all = crate::item_comps::patterns_of(Some(&m));
            change_layers(&mut all, f.change, nth, &values)?;
            crate::item_comps::set_patterns(&mut m, &all);
            let meta = (m != Default::default()).then(|| Box::new(m));
            let item = Value::Item {
                id: id.clone(),
                count: *count,
                meta,
            };
            let k = self.key(var, ex, host)?;
            self.store(var.local, &k, item, ex, host);
            return Ok(());
        }
        let Some((at, mut nbt)) = self.srv_block(f.prop, &v, ex, host) else {
            return Ok(());
        };
        let one = values.first();
        match f.prop {
            Prop::Patterns => {
                let mut all = layers(&nbt);
                change_layers(&mut all, f.change, nth, &values)?;
                nbt.remove("patterns");
                if !all.is_empty() {
                    nbt.insert("patterns".into(), layers_tag(&all));
                }
            }
            Prop::CommandText => {
                let text = one.map(Value::to_string).unwrap_or_default();
                let text = text.strip_prefix('/').unwrap_or(&text);
                nbt.insert("Command".into(), Tag::Str(text.to_string()));
            }
            Prop::Flower => match one {
                Some(v) => {
                    let Some((x, y, z, _)) = self.as_location(v, ex, host) else {
                        return Err(format!("{v} is not a location"));
                    };
                    let at = [x, y, z].map(|n| n.floor() as i32).to_vec();
                    nbt.insert("flower_pos".into(), Tag::IntArray(at));
                }
                None => {
                    nbt.remove("flower_pos");
                }
            },
            Prop::Brushable => {
                nbt.remove("LootTable");
                nbt.remove("LootTableSeed");
                match one {
                    Some(Value::Item { id, count, .. }) => {
                        nbt.insert(
                            "item".into(),
                            Tag::Compound(Compound(vec![
                                ("id".into(), Tag::Str(format!("minecraft:{id}"))),
                                ("count".into(), Tag::Int(i32::try_from(*count).unwrap_or(1))),
                            ])),
                        );
                    }
                    Some(v) => return Err(format!("{v} is not an item")),
                    None => {
                        nbt.remove("item");
                    }
                }
            }
            Prop::EntityCount(_)
            | Prop::Tags
            | Prop::DisplaySize(_)
            | Prop::Completions
            | Prop::InputKeys => {}
        }
        host.parity(HostOp::BlockNbt(at, nbt.to_bytes()?))?;
        Ok(())
    }
}

fn change_texts(all: &mut Vec<String>, change: Change, new: &[String]) {
    match change {
        Change::Set => *all = new.to_vec(),
        Change::Add => {
            for n in new {
                if !all.contains(n) {
                    all.push(n.clone());
                }
            }
        }
        Change::Remove => all.retain(|c| !new.contains(c)),
        Change::Reset => all.clear(),
    }
}

fn change_layers(
    all: &mut Vec<Pattern>,
    change: Change,
    nth: Option<usize>,
    values: &[Value],
) -> Result<(), String> {
    let new = values.iter().map(Pattern::of).collect::<Result<Vec<_>, _>>()?;
    match (change, nth) {
        (Change::Add, _) => all.extend(new),
        (Change::Remove, _) => all.retain(|p| !new.contains(p)),
        (Change::Set, None) => *all = new,
        (Change::Reset, None) => all.clear(),
        (Change::Set, Some(n)) => {
            let Some(one) = new.first().copied() else {
                return Ok(());
            };
            // Like Skript, the layers below are filled with plain ones.
            while all.len() < n {
                all.extend(Pattern::new("base", "gray"));
            }
            if let Some(slot) = all.get_mut(n - 1) {
                *slot = one;
            }
        }
        (Change::Reset, Some(n)) => {
            if n <= all.len() {
                all.remove(n - 1);
            }
        }
    }
    if all.len() > MAX_LAYERS {
        return Err("too many banner patterns".into());
    }
    Ok(())
}
