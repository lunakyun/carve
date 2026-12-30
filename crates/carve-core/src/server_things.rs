//! Properties of blocks, entities and players that live on the server: block
//! entity data (banner patterns, command block command, beehive flower and bee
//! count, buried item). One table of names serves `<name> of x`, `x's <name>`
//! and the change effects.

use crate::block_ops::BlockPos;
use crate::compile::Effect;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, P, Ty, parse_expr};
use crate::host::Host;
use crate::item_comps::Pattern;
use crate::lexer::Tok;
use crate::parity::{Change, HostOp};
use crate::skbee_nbt::{Compound, Tag};
use crate::vals::{VExpr, VFx};
use crate::value::Value;

/// Vanilla's (and Pumpkin's) room in a beehive.
const HIVE_ROOM: f64 = 3.0;
const HIVES: &[&str] = &["beehive", "bee_nest"];
const BRUSHABLE: &[&str] = &["suspicious_sand", "suspicious_gravel"];
/// Loom and command limits are far lower.
const MAX_LAYERS: usize = 64;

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
];

#[derive(Debug, Clone, PartialEq)]
pub enum SrvExpr {
    Get(Prop, Expr),
    /// `1st banner pattern of x`: the number and the banner.
    Nth(Expr, Expr),
}

impl SrvExpr {
    pub fn ty(&self) -> Ty {
        match self {
            SrvExpr::Get(Prop::Patterns, _) => Ty::List,
            SrvExpr::Get(Prop::CommandText, _) => Ty::Text,
            SrvExpr::Get(Prop::Flower, _) => Ty::Location,
            SrvExpr::Get(Prop::EntityCount(_), _) => Ty::Number,
            SrvExpr::Get(Prop::Brushable, _) => Ty::Item,
            SrvExpr::Nth(..) => Ty::Object,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SrvFx {
    pub prop: Prop,
    /// The layer number of `set 2nd banner pattern of x`.
    pub nth: Option<Expr>,
    pub of: Expr,
    pub change: Change,
    pub value: Option<Expr>,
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

/// `(set|add|remove|reset|clear|delete) <property> ...`.
pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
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
    let Some((prop, nth, of)) = (match head {
        Some(h) => target(h, env)?,
        None => None,
    }) else {
        return Ok(None);
    };
    let many = prop == Prop::Patterns && nth.is_none();
    if matches!(change, Change::Add | Change::Remove) && !many {
        return Err("that can only be set or reset".into());
    }
    if matches!(prop, Prop::EntityCount(_)) {
        return Err("the entity count of a beehive can't be changed on Pumpkin".into());
    }
    let value = match value {
        Some(v) => Some(parse_expr(v, env)?),
        None => None,
    };
    Ok(Some(Effect::Vals(Box::new(VFx::Server(Box::new(SrvFx {
        prop,
        nth,
        of,
        change,
        value,
    }))))))
}

impl P<'_> {
    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn things_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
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
            return Ok(Some(expr(SrvExpr::Get(prop, of))));
        }
        self.pos = start + 1;
        Ok(None)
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

    pub(crate) fn things_effect(
        &mut self,
        f: &SrvFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let values = match &f.value {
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
        };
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
            Prop::EntityCount(_) => {}
        }
        host.parity(HostOp::BlockNbt(at, nbt.to_bytes()?))?;
        Ok(())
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
