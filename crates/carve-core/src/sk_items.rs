//! The ways Skript writes an item and the places an item can be in:
//! `{_n} of {_item}`, `random item out of a, b and c`, `unbreakable <item>`,
//! `player's helmet`, `off hand item of player`, and changing the name, lore,
//! amount, damage or enchantments of an item in a variable, a slot or a piece
//! of equipment.
//!
//! A change reads the place, makes the new item value and writes it back with
//! the normal effect for that place, so it needs no code of its own in a host.

use crate::compile::Effect;
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, P, Ty, parse_expr, parse_varref};
use crate::gaps::{GapEff, GapExpr};
use crate::host::Host;
use crate::inventories::{InvEff, InvExpr, InvTarget};
use crate::item_meta::ItemMeta;
use crate::lexer::Tok;
use crate::value::Value;

/// The most items one `random item out of` may name.
const MAX_CHOICES: usize = 500;

#[derive(Debug, Clone, PartialEq)]
pub enum SkExpr {
    /// `{_n} of {_item}`
    Count(Expr, Expr),
    /// `random item out of stone, dirt and sand`
    OneOf(Vec<Expr>),
    /// `water bottle`
    WaterBottle,
    /// `custom model data of` any item, such as one in a slot.
    ModelDataOf(Expr),
    /// `unbreakable diamond sword` (true), `breakable {_i}`
    Unbreakable(Expr, bool),
    /// The item after one change.
    Change(Expr, ItemProp, ChangeOp, Vec<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemProp {
    Name,
    Lore,
    /// One line of the lore; the first value is its number.
    LoreLine,
    ModelData,
    /// Used-up durability.
    Damage,
    /// What is left of the durability.
    Durability,
    Amount,
    Enchants,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeOp {
    Set,
    Add,
    Remove,
    Delete,
}

impl SkExpr {
    pub fn ty(&self) -> Ty {
        match self {
            SkExpr::ModelDataOf(_) => Ty::Number,
            _ => Ty::Item,
        }
    }
}

fn node(e: SkExpr) -> Expr {
    Expr::Sk(Box::new(e))
}

// ---------------------------------------------------------------- equipment

/// Words for a piece of equipment and its player inventory slot; `None` is
/// the main hand (whatever hotbar slot is selected).
const EQUIPMENT: &[(&[&str], Option<u8>)] = &[
    (&["off", "hand", "item"], Some(40)),
    (&["off", "hand", "tool"], Some(40)),
    (&["offhand", "item"], Some(40)),
    (&["offhand", "tool"], Some(40)),
    (&["item", "in", "off", "hand"], Some(40)),
    (&["item", "in", "the", "off", "hand"], Some(40)),
    (&["off", "hand"], Some(40)),
    (&["offhand"], Some(40)),
    (&["helmet"], Some(39)),
    (&["chestplate"], Some(38)),
    (&["leggings"], Some(37)),
    (&["boots"], Some(36)),
    // Mobs only: players have no such slots.
    (&["body", "armor"], Some(41)),
    (&["body", "armour"], Some(41)),
    (&["saddle"], Some(42)),
    (&["main", "hand", "item"], None),
    (&["main", "hand", "tool"], None),
    (&["item", "in", "hand"], None),
    (&["item", "in", "main", "hand"], None),
    (&["item", "in", "the", "main", "hand"], None),
    (&["held", "item"], None),
    (&["tool"], None),
];

/// The equipment words that start at `toks[at]`, longest first.
fn equipment_at(toks: &[Tok], at: usize) -> Option<(Option<u8>, usize)> {
    EQUIPMENT
        .iter()
        .filter(|(words, _)| {
            words
                .iter()
                .enumerate()
                .all(|(i, w)| toks.get(at + i).is_some_and(|t| t.is_lit(w)))
        })
        .max_by_key(|(words, _)| words.len())
        .map(|(words, slot)| (*slot, words.len()))
}

fn player_like(e: &Expr, env: &Env) -> bool {
    // An unknown value only counts when it is a variable: `nbt of player` is not one.
    e.ty(env) == Ty::Player || matches!(e, Expr::Var(_)) && e.ty(env) == Ty::Object
}

fn own_slot(who: Expr, slot: Expr) -> (InvTarget, Expr) {
    (InvTarget { who, current: false }, slot)
}

fn selected_slot(who: &Expr) -> Expr {
    Expr::Ext(
        crate::expr_player_state::ExtFn::Stat(crate::expr_player_state::PStat::HotbarSlot),
        vec![who.clone()],
    )
}

fn air() -> Expr {
    Expr::Item {
        id: "air".into(),
        count: 1,
    }
}

/// The item a player wears or holds; air when the slot is empty.
pub(crate) fn equipment_expr(who: Expr, slot: Option<u8>) -> Expr {
    let slot = match slot {
        Some(s) => Expr::Num(f64::from(s)),
        None => return Expr::Prop(crate::expr::Prop::Tool, Box::new(who)),
    };
    let (inv, slot) = own_slot(who, slot);
    Expr::Default(
        Box::new(Expr::Inv(Box::new(InvExpr::Slot { slot, inv }))),
        Box::new(air()),
    )
}

// ------------------------------------------------------------------ places

/// Where an item is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Place {
    Var(crate::expr::VarRef),
    /// A slot of a player's inventory or open menu.
    Slot(InvTarget, Expr),
    /// A slot of a chest inventory or GUI held in a value.
    GuiSlot(Expr, Expr),
    /// Equipment of a player; `None` is the main hand.
    Equip(Expr, Option<u8>),
}

impl Place {
    pub(crate) fn read(&self) -> Expr {
        match self {
            Place::Var(v) => Expr::Var(v.clone()),
            Place::Slot(inv, slot) => Expr::Inv(Box::new(InvExpr::Slot {
                slot: slot.clone(),
                inv: inv.clone(),
            })),
            Place::GuiSlot(inv, slot) => Expr::Gap(Box::new(GapExpr::Slot {
                slot: slot.clone(),
                inv: inv.clone(),
            })),
            Place::Equip(who, slot) => equipment_expr(who.clone(), *slot),
        }
    }

    pub(crate) fn write(&self, value: Expr) -> Effect {
        let slot = |inv: InvTarget, slot: Expr, item: Expr| {
            Effect::Inv(Box::new(InvEff::SetSlot { slot, inv, item }))
        };
        match self {
            Place::Var(v) => Effect::Set(v.clone(), value),
            Place::Slot(inv, s) => slot(inv.clone(), s.clone(), value),
            Place::GuiSlot(inv, s) => Effect::Gap(Box::new(GapEff::SetSlot {
                slot: s.clone(),
                inv: inv.clone(),
                item: value,
            })),
            Place::Equip(who, s) => {
                let n = s.map_or_else(|| selected_slot(who), |s| Expr::Num(f64::from(s)));
                let (inv, n) = own_slot(who.clone(), n);
                slot(inv, n, value)
            }
        }
    }
}

fn strip_the(t: &[Tok]) -> &[Tok] {
    match t {
        [f, rest @ ..] if f.is_lit("the") => rest,
        t => t,
    }
}

fn expr_all(toks: &[Tok], env: &Env) -> Option<Expr> {
    if toks.is_empty() {
        return None;
    }
    parse_expr(toks, env).ok()
}

/// `player's helmet`, `helmet of player`, `item in player's off hand`.
fn equipment_place(t: &[Tok], env: &Env) -> Option<(Expr, Option<u8>)> {
    // `<words> of <player>`
    if let Some((slot, n)) = equipment_at(t, 0)
        && t.get(n).is_some_and(|x| x.is_lit("of"))
        && let Some(who) = expr_all(t.get(n + 1..)?, env).filter(|w| player_like(w, env))
    {
        return Some((who, slot));
    }
    let s = t.iter().rposition(|x| x.is_lit("'s"))?;
    // `item in <player>'s off hand`
    if t.first().is_some_and(|x| x.is_lit("item")) && t.get(1).is_some_and(|x| x.is_lit("in")) {
        let who = expr_all(t.get(2..s)?, env).filter(|w| player_like(w, env))?;
        let slot = match t.get(s + 1..)? {
            [a, b] if a.is_lit("off") && b.is_lit("hand") => Some(40),
            [a] if a.is_lit("offhand") => Some(40),
            [a] if a.is_lit("hand") => None,
            [a, b] if a.is_lit("main") && b.is_lit("hand") => None,
            _ => return None,
        };
        return Some((who, slot));
    }
    let (slot, n) = equipment_at(t, s + 1)?;
    if s + 1 + n != t.len() {
        return None;
    }
    let who = expr_all(t.get(..s)?, env).filter(|w| player_like(w, env))?;
    Some((who, slot))
}

/// An inventory: a player's (`player's inventory`, `inventory of player`,
/// `player`) or a value that holds one (`{_gui}`, `event-inventory`).
fn slot_in(slot: Expr, inv: &[Tok], env: &Env) -> Option<Place> {
    if let Some(t) = crate::inventories::inv_target(inv, env) {
        return Some(Place::Slot(t, slot));
    }
    if let Some(v) = crate::gaps::inv_value(inv, env) {
        return Some(Place::GuiSlot(v, slot));
    }
    let who = expr_all(inv, env).filter(|w| player_like(w, env))?;
    Some(Place::Slot(InvTarget { who, current: false }, slot))
}

/// The whole token list as a place an item can be.
pub(crate) fn place(toks: &[Tok], env: &Env) -> Option<Place> {
    let t = strip_the(toks);
    if let [Tok::Var(raw)] = t {
        let v = parse_varref(raw, env).ok()?;
        return (!v.list).then_some(Place::Var(v));
    }
    // `slot 4 of {_gui}`
    if t.first().is_some_and(|x| x.is_lit("slot")) {
        let of = t.iter().position(|x| x.is_lit("of"))?;
        let slot = expr_all(t.get(1..of)?, env)?;
        return slot_in(slot, t.get(of + 1..)?, env);
    }
    // `{_gui}'s slot 4`
    if let Some(s) = t
        .windows(2)
        .position(|w| w[0].is_lit("'s") && w[1].is_lit("slot"))
    {
        let slot = expr_all(t.get(s + 2..)?, env)?;
        return slot_in(slot, t.get(..s)?, env);
    }
    let (who, slot) = equipment_place(t, env)?;
    Some(Place::Equip(who, slot))
}

// ----------------------------------------------------------------- changes

fn prop_words(t: &[Tok]) -> Option<(ItemProp, usize)> {
    let lit = |i: usize, w: &str| t.get(i).is_some_and(|x| x.is_lit(w));
    let pairs: &[(&[&str], ItemProp)] = &[
        (&["display", "name"], ItemProp::Name),
        (&["custom", "name"], ItemProp::Name),
        (&["displayname"], ItemProp::Name),
        (&["name"], ItemProp::Name),
        (&["lore"], ItemProp::Lore),
        (&["custom", "model", "data"], ItemProp::ModelData),
        (&["damage", "value"], ItemProp::Damage),
        (&["data", "value"], ItemProp::Damage),
        (&["damage"], ItemProp::Damage),
        (&["durability"], ItemProp::Durability),
        (&["item", "amount"], ItemProp::Amount),
        (&["stack", "size"], ItemProp::Amount),
        (&["size"], ItemProp::Amount),
        (&["amount"], ItemProp::Amount),
    ];
    pairs
        .iter()
        .find(|(words, _)| words.iter().enumerate().all(|(i, w)| lit(i, w)))
        .map(|(words, p)| (*p, words.len()))
}

/// `1st line`, `line 2`, `first line`.
pub(crate) fn line_words(t: &[Tok], env: &Env) -> Option<(Expr, usize)> {
    let ordinal = |w: &str| {
        ["first", "second", "third", "fourth", "fifth"]
            .iter()
            .position(|o| w.eq_ignore_ascii_case(o))
            .map(|i| Expr::Num(i as f64 + 1.0))
    };
    match t {
        [Tok::Num(n), Tok::Word(s), l, ..] if matches!(s.as_str(), "st" | "nd" | "rd" | "th") => {
            l.is_lit("line").then(|| (Expr::Num(*n), 3))
        }
        [Tok::Word(w), l, ..] if l.is_lit("line") => Some((ordinal(w)?, 2)),
        [l, n @ (Tok::Num(_) | Tok::Var(_)), ..] if l.is_lit("line") => {
            Some((parse_expr(std::slice::from_ref(n), env).ok()?, 2))
        }
        _ => None,
    }
}

/// `<prop> of <place>` or `<place>'s <prop>`; `line 2 of lore of <place>`,
/// `line 2 of <place>'s lore`. Gives the line number too.
fn prop_of_place(toks: &[Tok], env: &Env) -> Option<(ItemProp, Option<Expr>, Place)> {
    let mut t = strip_the(toks);
    if let Some((line, n)) = line_words(t, env)
        && t.get(n).is_some_and(|x| x.is_lit("of"))
    {
        let (prop, _, place) = prop_of_place(t.get(n + 1..)?, env)?;
        return (prop == ItemProp::Lore).then_some((ItemProp::LoreLine, Some(line), place));
    }
    t = strip_the(t);
    if let Some((prop, n)) = prop_words(t)
        && t.get(n).is_some_and(|x| x.is_lit("of"))
        && let Some(p) = place(t.get(n + 1..)?, env)
    {
        return Some((prop, None, p));
    }
    for s in (1..t.len()).rev() {
        if !t.get(s).is_some_and(|x| x.is_lit("'s")) {
            continue;
        }
        let tail = t.get(s + 1..)?;
        let Some((prop, n)) = prop_words(tail) else {
            continue;
        };
        if n != tail.len() {
            continue;
        }
        let mut body = t.get(..s)?;
        while let [f, mid @ .., l] = body
            && f.is_lit("(")
            && l.is_lit(")")
        {
            body = mid;
        }
        return Some((prop, None, place(body, env)?));
    }
    None
}

/// The held item's name, lore and enchantments have their own effect, which
/// keeps everything else on the stack.
fn held_has_own(prop: ItemProp, p: &Place) -> bool {
    matches!(p, Place::Equip(_, None))
        && matches!(
            prop,
            ItemProp::Name | ItemProp::Lore | ItemProp::LoreLine | ItemProp::Enchants
        )
}

fn change(p: &Place, prop: ItemProp, op: ChangeOp, args: Vec<Expr>) -> Effect {
    p.write(node(SkExpr::Change(p.read(), prop, op, args)))
}

/// `"a", "b" and "c"` as one value each.
fn values(toks: &[Tok], env: &Env) -> Option<Vec<Expr>> {
    if let Some(e) = expr_all(toks, env) {
        return Some(vec![e]);
    }
    crate::popular_syntax::split_list(toks)
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| expr_all(p, env))
        .collect()
}

fn check_value(prop: ItemProp, v: &[Expr], env: &Env) -> Result<(), String> {
    let want = match prop {
        ItemProp::ModelData | ItemProp::Damage | ItemProp::Durability | ItemProp::Amount => Ty::Number,
        _ => return Ok(()),
    };
    match v {
        [e] if want.accepts(e.ty(env)) || e.ty(env) == Ty::Object => Ok(()),
        _ => Err("expected a number after 'to'".into()),
    }
}

/// Effects on item places. `Ok(None)`: not one of these.
pub(crate) fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some(Tok::Word(first)) = toks.first() else {
        return Ok(None);
    };
    let first = first.to_ascii_lowercase();
    let body = toks.get(1..).unwrap_or_default();
    match first.as_str() {
        "set" => {
            let Some(to) = body.iter().position(|t| t.is_lit("to")) else {
                return Ok(None);
            };
            let target = body.get(..to).unwrap_or_default();
            let rest = body.get(to + 1..).unwrap_or_default();
            if let Some((prop, line, p)) = prop_of_place(target, env) {
                // `set name of {_x}` also names an entity held in a variable.
                if held_has_own(prop, &p) {
                    return Ok(None);
                }
                if prop == ItemProp::Name && matches!(p, Place::Var(_)) {
                    // `{_x}'s name` is `name of {_x}`, which also names entities.
                    let var = match target {
                        [v @ Tok::Var(_), s, ..] if s.is_lit("'s") => v.clone(),
                        _ => return Ok(None),
                    };
                    let mut line = vec![
                        Tok::Word("set".into()),
                        Tok::Word("name".into()),
                        Tok::Word("of".into()),
                        var,
                    ];
                    line.extend(toks.get(to + 1..).unwrap_or_default().iter().cloned());
                    return crate::entities::parse_effect(&line, env);
                }
                // `set size of {_slime}` is not an item amount.
                if matches!(p, Place::Var(_)) && target.iter().any(|t| t.is_lit("size")) {
                    if !target.iter().any(|t| t.is_lit("stack")) {
                        return Ok(None);
                    }
                }
                let Some(mut args) = values(rest, env) else {
                    return Ok(None);
                };
                check_value(prop, &args, env)?;
                if let Some(line) = line {
                    args.insert(0, line);
                }
                return Ok(Some(change(&p, prop, ChangeOp::Set, args)));
            }
            // `set player's helmet to diamond helmet`, `set {_gui}'s slot 4 to stone`
            let Some(p) = place(target, env) else {
                return Ok(None);
            };
            let writes_slot = match &p {
                Place::Equip(..) => true,
                Place::Slot(..) | Place::GuiSlot(..) => !target.first().is_some_and(|t| t.is_lit("slot")),
                Place::Var(_) => false,
            };
            if !writes_slot {
                return Ok(None);
            }
            let item = expr_all(rest, env).ok_or("expected an item after 'to'")?;
            if !matches!(item.ty(env), Ty::Item | Ty::Object) {
                return Err("expected an item after 'to'".into());
            }
            Ok(Some(p.write(item)))
        }
        "add" | "remove" => {
            let link = if first == "add" { "to" } else { "from" };
            let Some(at) = body.iter().rposition(|t| t.is_lit(link)) else {
                return Ok(None);
            };
            let target = body.get(at + 1..).unwrap_or_default();
            let Some((prop, None, p)) = prop_of_place(target, env) else {
                return Ok(None);
            };
            if held_has_own(prop, &p) {
                return Ok(None);
            }
            let Some(args) = values(body.get(..at).unwrap_or_default(), env) else {
                return Ok(None);
            };
            check_value(prop, &args, env)?;
            let op = if first == "add" {
                ChangeOp::Add
            } else {
                ChangeOp::Remove
            };
            Ok(Some(change(&p, prop, op, args)))
        }
        "delete" | "clear" | "reset" => {
            if let Some((prop, None, p)) = prop_of_place(body, env) {
                if held_has_own(prop, &p) || (prop == ItemProp::Name && matches!(p, Place::Var(_))) {
                    return Ok(None);
                }
                return Ok(Some(change(&p, prop, ChangeOp::Delete, Vec::new())));
            }
            Ok(match place(body, env) {
                Some(p @ Place::Equip(..)) => Some(p.write(air())),
                Some(p @ (Place::Slot(..) | Place::GuiSlot(..))) if first != "reset" => Some(p.write(air())),
                _ => None,
            })
        }
        "enchant" => {
            let Some(with) = body.iter().position(|t| t.is_lit("with")) else {
                return Ok(None);
            };
            let Some(p) = place(body.get(..with).unwrap_or_default(), env) else {
                return Ok(None);
            };
            let mut rest = body.get(with + 1..).unwrap_or_default();
            // `with sharpness at level 3`
            let mut level = None;
            if let Some(at) = rest
                .windows(2)
                .position(|w| w[0].is_lit("at") && w[1].is_lit("level"))
            {
                level = expr_all(rest.get(at + 2..).unwrap_or_default(), env);
                if level.is_none() {
                    return Err("expected a number after 'at level'".into());
                }
                rest = rest.get(..at).unwrap_or_default();
            } else if let [head @ .., l @ Tok::Var(_)] = rest
                && !head.is_empty()
                && !head.last().is_some_and(|t| t.is_lit("and") || t.is_lit(","))
            {
                level = parse_expr(std::slice::from_ref(l), env).ok();
                rest = head;
            }
            if level.is_none() && held_has_own(ItemProp::Enchants, &p) {
                return Ok(None);
            }
            let mut args = values(rest, env).ok_or("expected an enchantment like 'sharpness 5'")?;
            if let Some(level) = level {
                if args.len() != 1 {
                    return Err("'at level' takes one enchantment".into());
                }
                args.push(level);
                return Ok(Some(change(&p, ItemProp::Enchants, ChangeOp::Add, args)));
            }
            Ok(Some(change(&p, ItemProp::Enchants, ChangeOp::Set, args)))
        }
        "disenchant" => Ok(place(body, env)
            .filter(|p| !held_has_own(ItemProp::Enchants, p))
            .map(|p| change(&p, ItemProp::Enchants, ChangeOp::Delete, Vec::new()))),
        _ => Ok(None),
    }
}

// ------------------------------------------------------------- expressions

impl P<'_> {
    fn sk_lit(&self, at: usize, w: &str) -> bool {
        self.toks.get(self.pos + at).is_some_and(|t| t.is_lit(w))
    }

    /// Item forms that start with `lw` (already read).
    pub(crate) fn sk_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        // A span that stops inside one of these forms may still grow into it.
        if matches!(lw, "random" | "item" | "off" | "offhand" | "main" | "held")
            && self.toks.len() < start + 7
        {
            self.hit_end.set(true);
        }
        match lw {
            "random" => {
                let mut n = 0;
                if !(self.sk_lit(0, "item") || self.sk_lit(0, "element") || self.sk_lit(0, "items")) {
                    return Ok(None);
                }
                n += 1;
                if self.sk_lit(n, "out") {
                    n += 1;
                }
                if !self.sk_lit(n, "of") {
                    return Ok(None);
                }
                let save = self.pos;
                self.pos += n + 1;
                let mut all = vec![self.sum()?];
                while (self.sk_lit(0, ",") || self.sk_lit(0, "and") || self.sk_lit(0, "or"))
                    && all.len() < MAX_CHOICES
                {
                    if self.pos + 1 >= self.toks.len() {
                        self.hit_end.set(true);
                    }
                    self.pos += if self.sk_lit(1, "and") { 2 } else { 1 };
                    all.push(self.sum()?);
                }
                // One source is a list: the list expressions have it.
                if all.len() < 2 && !matches!(all.first().map(|e| e.ty(self.env)), Some(Ty::Item)) {
                    self.pos = save;
                    return Ok(None);
                }
                if self.pos >= self.toks.len() {
                    self.hit_end.set(true);
                }
                Ok(Some(node(SkExpr::OneOf(all))))
            }
            "unbreakable" | "breakable" => {
                if self.pos >= self.toks.len() {
                    self.hit_end.set(true);
                    return Ok(None);
                }
                let save = self.pos;
                match self.primary() {
                    Ok(e) if matches!(e.ty(self.env), Ty::Item | Ty::Object) => Ok(Some(node(
                        SkExpr::Unbreakable(crate::expr::as_item(e), lw == "unbreakable"),
                    ))),
                    _ => {
                        self.pos = save;
                        Ok(None)
                    }
                }
            }
            "custom" => {
                if !(self.sk_lit(0, "model") && self.sk_lit(1, "data") && self.sk_lit(2, "of")) {
                    return Ok(None);
                }
                let save = self.pos;
                self.pos += 3;
                if self.pos >= self.toks.len() {
                    self.hit_end.set(true);
                }
                match self.primary() {
                    // `of player's tool` is the NBT expression's.
                    Ok(e)
                        if !matches!(e, Expr::Prop(crate::expr::Prop::Tool, _))
                            && matches!(e.ty(self.env), Ty::Item | Ty::Object) =>
                    {
                        Ok(Some(node(SkExpr::ModelDataOf(e))))
                    }
                    _ => {
                        self.pos = save;
                        Ok(None)
                    }
                }
            }
            // `any pickaxe`, `any sign`: the kind of item.
            "any" => {
                if matches!(self.toks.get(self.pos), Some(t) if t.is_lit("of")) {
                    return Ok(None);
                }
                if self.pos >= self.toks.len() {
                    self.hit_end.set(true);
                    return Ok(None);
                }
                let Some(Tok::Word(w)) = self.toks.get(self.pos).cloned() else {
                    return Ok(None);
                };
                let save = self.pos;
                self.pos += 1;
                match self.item_after_article(&w) {
                    Some(item) => Ok(Some(item)),
                    None => {
                        self.pos = save;
                        Ok(None)
                    }
                }
            }
            "water" => {
                if !(self.sk_lit(0, "bottle") || self.sk_lit(0, "bottles")) {
                    if self.pos >= self.toks.len() {
                        self.hit_end.set(true);
                    }
                    return Ok(None);
                }
                self.pos += 1;
                Ok(Some(node(SkExpr::WaterBottle)))
            }
            // `helmet of player` and the like are `expr_item_world_facts`'s.
            "item" | "off" | "offhand" | "main" | "held" => Ok(self.sk_equipment_head(start)),
            _ => Ok(None),
        }
    }

    /// `helmet of player`, `off hand item of player`, `item in player's off hand`.
    fn sk_equipment_head(&mut self, start: usize) -> Option<Expr> {
        let save = self.pos;
        let lit = |i: usize, w: &str| self.toks.get(i).is_some_and(|t| t.is_lit(w));
        if lit(start, "item") && lit(start + 1, "in") {
            // `item in [the] [off|main] hand of <player>` or `item in <player>'s off hand`
            let mut i = start + 2;
            if lit(i, "the") {
                i += 1;
            }
            let off = lit(i, "off");
            let main = lit(i, "main");
            let hand = i + usize::from(off || main);
            if lit(hand, "hand") && lit(hand + 1, "of") {
                self.pos = hand + 2;
                let who = self.primary().ok().filter(|w| player_like(w, self.env));
                if let Some(who) = who {
                    return Some(equipment_expr(who, off.then_some(40)));
                }
                self.pos = save;
                return None;
            }
            self.pos = start + 2;
            // The player is one token before `'s`.
            let mut end = self.pos;
            while end < self.toks.len() && !lit(end, "'s") {
                end += 1;
            }
            let who = expr_all(self.toks.get(start + 2..end)?, self.env).filter(|w| player_like(w, self.env));
            let tail: (Option<Option<u8>>, usize) = if lit(end + 1, "off") && lit(end + 2, "hand") {
                (Some(Some(40)), 3)
            } else if lit(end + 1, "offhand") {
                (Some(Some(40)), 2)
            } else if lit(end + 1, "main") && lit(end + 2, "hand") {
                (Some(None), 3)
            } else if lit(end + 1, "hand") {
                (Some(None), 2)
            } else {
                (None, 0)
            };
            if let (Some(who), (Some(slot), n)) = (who, tail) {
                self.pos = end + n;
                return Some(equipment_expr(who, slot));
            }
            if end >= self.toks.len() {
                self.hit_end.set(true);
            }
            self.pos = save;
            return None;
        }
        let (slot, n) = equipment_at(self.toks, start)?;
        if !lit(start + n, "of") {
            if start + n >= self.toks.len() {
                self.hit_end.set(true);
            }
            return None;
        }
        self.pos = start + n + 1;
        match self.primary() {
            Ok(who) if player_like(&who, self.env) => Some(equipment_expr(who, slot)),
            _ => {
                self.pos = save;
                None
            }
        }
    }

    /// `<player>'s helmet` and friends, with the position on `'s`.
    pub(crate) fn sk_possessive(&mut self, e: &Expr) -> Option<Expr> {
        if !matches!(e.ty(self.env), Ty::Player) {
            return None;
        }
        let (slot, n) = equipment_at(self.toks, self.pos + 1)?;
        // `player's tool` is the property the older code reads.
        if slot.is_none() && n == 1 {
            return None;
        }
        self.pos += 1 + n;
        Some(equipment_expr(e.clone(), slot))
    }

    /// `<number> of <item>`.
    pub(crate) fn sk_post(&mut self, e: Expr) -> Result<Expr, String> {
        if !matches!(e, Expr::Var(_) | Expr::Num(_) | Expr::Bin(..) | Expr::Arg(_)) {
            return Ok(e);
        }
        if !self.sk_lit(0, "of") {
            if self.pos >= self.toks.len() {
                self.hit_end.set(true);
            }
            return Ok(e);
        }
        if let Expr::Var(v) = &e
            && v.is_list()
        {
            return Ok(e);
        }
        if !Ty::Number.accepts(e.ty(self.env)) && e.ty(self.env) != Ty::Object {
            return Ok(e);
        }
        let save = self.pos;
        self.pos += 1;
        if self.pos >= self.toks.len() {
            self.hit_end.set(true);
        }
        match self.primary() {
            Ok(item) if matches!(item.ty(self.env), Ty::Item) || matches!(item, Expr::Var(_)) => {
                Ok(node(SkExpr::Count(e, item)))
            }
            _ => {
                self.pos = save;
                Ok(e)
            }
        }
    }
}

// -------------------------------------------------------------------- run

/// Change one item value. Anything that is not an item stays as it is.
pub fn changed(item: Value, prop: ItemProp, op: ChangeOp, args: &[Value]) -> Result<Value, String> {
    let Value::Item { id, mut count, meta } = item else {
        return Ok(item);
    };
    if id == "air" {
        return Ok(Value::Item { id, count, meta });
    }
    let mut m: ItemMeta = meta.map(|b| *b).unwrap_or_default();
    let number = || args.first().and_then(Value::as_num).filter(|n| n.is_finite());
    let lines = |from: &[Value]| {
        let mut out = Vec::new();
        for v in from {
            match v {
                Value::List(l) => out.extend(l.iter().map(ToString::to_string)),
                Value::None => {}
                v => out.push(v.to_string()),
            }
        }
        out.truncate(256);
        out
    };
    match (prop, op) {
        (ItemProp::Name, ChangeOp::Set) => {
            m.name = args
                .first()
                .filter(|v| !matches!(v, Value::None))
                .map(ToString::to_string);
        }
        (ItemProp::Name, ChangeOp::Delete) => m.name = None,
        (ItemProp::Lore, ChangeOp::Set) => m.lore = lines(args),
        (ItemProp::Lore, ChangeOp::Add) => {
            m.lore.extend(lines(args));
            m.lore.truncate(256);
        }
        (ItemProp::Lore, ChangeOp::Remove) => {
            let gone = lines(args);
            m.lore.retain(|l| !gone.contains(l));
        }
        (ItemProp::Lore, ChangeOp::Delete) => m.lore.clear(),
        (ItemProp::LoreLine, ChangeOp::Set) => {
            let n = number().ok_or("the lore line must be a number")?.floor();
            if !(1.0..=256.0).contains(&n) {
                return Err(format!("lore line {n} is out of range (1 to 256)"));
            }
            let n = n as usize;
            if m.lore.len() < n {
                m.lore.resize(n, String::new());
            }
            if let (Some(line), Some(v)) = (m.lore.get_mut(n - 1), args.get(1)) {
                *line = v.to_string();
            }
        }
        (ItemProp::ModelData, op) => {
            use crate::item_parts::{ModelKind, Part, change};
            use crate::parity::Change;
            let how = match op {
                ChangeOp::Set if number().is_some() => Change::Set,
                ChangeOp::Add => Change::Add,
                ChangeOp::Remove => Change::Remove,
                ChangeOp::Set | ChangeOp::Delete => Change::Reset,
            };
            change(Part::Model(ModelKind::Int), how, args, &id, &mut m)?;
        }
        (ItemProp::Damage | ItemProp::Durability, op) => {
            let max = crate::item_parts::max_durability(&id, Some(&m));
            if prop == ItemProp::Durability && max.is_none() {
                return Err(format!("{id} has no durability"));
            }
            let max = max.map_or(f64::from(i32::MAX), f64::from);
            let used = f64::from(m.damage.unwrap_or(0));
            let shown = if prop == ItemProp::Damage {
                used
            } else {
                max - used
            };
            let n = match op {
                ChangeOp::Set => number().ok_or("expected a number")?,
                ChangeOp::Add => shown + number().ok_or("expected a number")?,
                ChangeOp::Remove => shown - number().ok_or("expected a number")?,
                ChangeOp::Delete => {
                    if prop == ItemProp::Damage {
                        0.0
                    } else {
                        max
                    }
                }
            };
            let used = if prop == ItemProp::Damage { n } else { max - n }.clamp(0.0, max);
            m.damage = (used >= 1.0).then_some(used as u32);
        }
        (ItemProp::Amount, op) => {
            let n = number().unwrap_or(0.0).floor();
            let now = f64::from(count);
            let next = match op {
                ChangeOp::Set => n,
                ChangeOp::Add => now + n,
                ChangeOp::Remove => now - n,
                ChangeOp::Delete => 0.0,
            };
            if next < 1.0 {
                return Ok(Value::Item {
                    id: "air".into(),
                    count: 1,
                    meta: None,
                });
            }
            count = next.min(99.0) as u32;
        }
        (ItemProp::Enchants, ChangeOp::Delete) => m.enchants.clear(),
        (ItemProp::Enchants, op) => {
            let level = if op == ChangeOp::Add {
                args.get(1).and_then(Value::as_num)
            } else {
                None
            };
            let specs = if level.is_some() {
                args.get(..1).unwrap_or_default()
            } else {
                args
            };
            for v in lines(specs) {
                let (id, own) =
                    crate::item_meta::split_spec(&v).ok_or_else(|| format!("'{v}' is not an enchantment"))?;
                let level = level.map_or(own.max(1), |l| l.clamp(1.0, 255.0) as u32);
                m.enchant(&id, level);
            }
        }
        _ => {}
    }
    Ok(Value::Item {
        id,
        count,
        meta: (!m.is_empty()).then(|| Box::new(m)),
    })
}

impl Engine {
    #[inline(never)]
    pub(crate) fn sk_expr(
        &mut self,
        e: &SkExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match e {
            SkExpr::Count(n, item) => {
                let n = self.num(n, ex, host)?;
                let item = self.eval(item, ex, host)?;
                changed(item, ItemProp::Amount, ChangeOp::Set, &[Value::Num(n)])?
            }
            SkExpr::OneOf(all) => {
                let mut pool = Vec::new();
                for e in all {
                    match self.eval(e, ex, host)? {
                        Value::List(l) => pool.extend(l),
                        Value::None => {}
                        v => pool.push(v),
                    }
                }
                if pool.is_empty() {
                    Value::None
                } else {
                    let i = ((self.next_random(host) * pool.len() as f64) as usize).min(pool.len() - 1);
                    pool.swap_remove(i)
                }
            }
            SkExpr::ModelDataOf(item) => match self.eval(item, ex, host)? {
                Value::Item { id, meta, .. } => {
                    use crate::item_parts::{ModelKind, Part, read};
                    read(Part::Model(ModelKind::Int), &id, meta.as_deref())
                }
                _ => Value::None,
            },
            SkExpr::WaterBottle => {
                let mut m = ItemMeta::default();
                m.comps
                    .push(("potion_contents".into(), "{potion:\"minecraft:water\"}".into()));
                Value::Item {
                    id: "potion".into(),
                    count: 1,
                    meta: Some(Box::new(m)),
                }
            }
            SkExpr::Unbreakable(item, on) => match self.eval(item, ex, host)? {
                Value::Item { id, count, meta } => {
                    let mut m = meta.map(|b| *b).unwrap_or_default();
                    m.comps.retain(|(k, _)| k != "unbreakable");
                    if *on {
                        m.comps.push(("unbreakable".into(), "{}".into()));
                    }
                    Value::Item {
                        id,
                        count,
                        meta: Some(Box::new(m)),
                    }
                }
                v => v,
            },
            SkExpr::Change(item, prop, op, args) => {
                let item = self.eval(item, ex, host)?;
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval(a, ex, host)?);
                }
                changed(item, *prop, *op, &vals)?
            }
        })
    }
}

// ------------------------------------------- components kept on a stack

/// The components a host can write on a stack itself, by their `give` name.
pub const STORED: [&str; 13] = [
    "unbreakable",
    crate::item_parts::MODEL_DATA,
    crate::item_parts::POTION,
    crate::item_parts::TOOLTIP,
    crate::item_parts::ITEM_MODEL,
    crate::item_parts::MAX_DAMAGE_KEY,
    crate::item_parts::PROFILE,
    crate::item_parts::GLINT,
    crate::equip_values::KEY,
    crate::item_comps::COLOR,
    crate::item_comps::RARITY,
    crate::item_comps::PATTERN_KEY,
    crate::item_comps::RESISTANT,
];

/// Network bytes for a component written as in `give`. `None`: only the
/// command can set it.
pub fn stored_bytes(key: &str, text: &str) -> Option<Vec<u8>> {
    if crate::kept_comps::name(key).is_some() {
        return crate::kept_comps::bytes(text);
    }
    match key {
        "unbreakable" => Some(Vec::new()),
        "dyed_color" | "rarity" | "banner_patterns" | "damage_resistant" => {
            crate::item_comps::to_bytes(key, text)
        }
        crate::equip_values::KEY => crate::equip_values::Equip::from_text(text).map(|e| e.to_bytes()),
        _ => crate::item_parts::to_bytes(key, text),
    }
}

/// The `give` form of a stored component read from a stack.
pub fn stored_text(key: &str, bytes: &[u8]) -> Option<String> {
    match key {
        "unbreakable" => Some("{}".into()),
        "dyed_color" | "rarity" | "banner_patterns" | "damage_resistant" => {
            crate::item_comps::from_bytes(key, bytes)
        }
        crate::equip_values::KEY => crate::equip_values::Equip::from_bytes(bytes).map(|e| e.to_text()),
        _ => crate::item_parts::from_bytes(key, bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_components_round_trip() {
        for (k, v) in [
            ("unbreakable", "{}"),
            ("custom_model_data", "{floats:[7f]}"),
            (
                "custom_model_data",
                "{floats:[1.5f,2f],flags:[true,false],strings:[\"a\"],colors:[255]}",
            ),
            ("potion_contents", "{potion:\"minecraft:water\"}"),
            (
                "potion_contents",
                "{potion:\"minecraft:healing\",custom_color:255,custom_effects:[{id:\"minecraft:speed\",amplifier:1,duration:-1,ambient:0b,show_particles:1b}],custom_name:\"x\"}",
            ),
            (
                "tooltip_display",
                "{hide_tooltip:false,hidden_components:[\"minecraft:enchantments\",\"minecraft:painting/variant\"]}",
            ),
            ("item_model", "\"my:model\""),
            ("max_damage", "300"),
            ("enchantment_glint_override", "true"),
            ("profile", "{name:\"Steve\"}"),
            ("profile", "{name:\"Steve\",id:[I;1,-2,3,4]}"),
            ("profile", "{properties:[{name:\"textures\",value:\"abc\"}]}"),
        ] {
            let b = stored_bytes(k, v).unwrap();
            assert_eq!(stored_text(k, &b).as_deref(), Some(v), "{k}");
        }
        assert_eq!(
            stored_bytes("potion_contents", "{potion:\"minecraft:water\"}").unwrap(),
            [1, 0, 0, 0, 0]
        );
        // Unknown names and cut-off bytes give nothing.
        assert!(stored_bytes("potion_contents", "{potion:\"minecraft:nope\"}").is_none());
        assert!(stored_text("potion_contents", &[1, 0, 0, 9]).is_none());
        assert!(stored_text("profile", &[1, 2]).is_none());
        assert!(stored_text("custom_model_data", &[255, 255, 255, 255, 15]).is_none());
    }
}
