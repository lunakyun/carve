//! Item values' colour, rarity, banner patterns and fire resistance: each is
//! an item component kept in the item's meta.

use crate::compile::Effect;
use crate::data::item_facts::{DYES, PATTERNS, RARITIES};
use crate::engine::{Engine, Exec};
use crate::equip_values::Place;
use crate::expr::{Env, Expr, P, Prop, Ty, parse_expr};
use crate::host::Host;
use crate::item_meta::ItemMeta;
use crate::item_parts::{ModelKind, Part as ItemPart};
use crate::lexer::Tok;
use crate::named_types::parse_color;
use crate::parity::Change;
use crate::potions_particles_queues::Obj;
use crate::vals::{VExpr, VFx};
use crate::value::Value;

pub const COLOR: &str = "dyed_color";
pub const RARITY: &str = "rarity";
pub const PATTERN_KEY: &str = "banner_patterns";
pub const RESISTANT: &str = "damage_resistant";
const FIRE: &str = "{types:\"#minecraft:is_fire\"}";
const NOTHING: &str = "{types:[]}";
const FIRE_TAG: &str = "minecraft:is_fire";
/// Loom and command limits are far lower; this bounds what bytes may claim.
const MAX_LAYERS: usize = 64;
const RARITY_NAMES: [&str; 4] = ["common", "uncommon", "rare", "epic"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pattern {
    /// Index into `PATTERNS`.
    pub kind: u8,
    /// Index into `DYES`.
    pub color: u8,
}

impl Pattern {
    pub(crate) fn new(kind: &str, color: &str) -> Option<Pattern> {
        let kind = kind.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        let kind = kind.strip_prefix("minecraft:").unwrap_or(&kind);
        Some(Pattern {
            kind: u8::try_from(PATTERNS.iter().position(|p| *p == kind)?).ok()?,
            color: dye_of(color)?,
        })
    }

    pub(crate) fn kind_name(self) -> &'static str {
        PATTERNS.get(usize::from(self.kind)).copied().unwrap_or("base")
    }

    pub(crate) fn color_name(self) -> &'static str {
        DYES.get(usize::from(self.color)).copied().unwrap_or("white")
    }

    pub(crate) fn value(self) -> Value {
        pattern_value(self)
    }

    pub(crate) fn of(v: &Value) -> Result<Pattern, String> {
        as_pattern(v)
    }

    pub fn push_to(self, out: &mut String) {
        out.push_str(&self.color_name().replace('_', " "));
        out.push(' ');
        out.push_str(&self.kind_name().replace('_', " "));
        out.push_str(" banner pattern");
    }
}

fn dye_of(text: &str) -> Option<u8> {
    let n = text.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let n = n.replace("grey", "gray");
    DYES.iter()
        .position(|d| *d == n)
        .and_then(|i| u8::try_from(i).ok())
}

/// The index of the dye a value names; a colour must be a dye's own.
fn dye_index(color: &Value) -> Result<u8, String> {
    match color {
        Value::Color { r, g, b } => DYES
            .iter()
            .position(|d| parse_color(d) == Some((*r, *g, *b)))
            .and_then(|i| u8::try_from(i).ok()),
        v => dye_of(&v.to_string()),
    }
    .ok_or_else(|| format!("{color} is not a dye colour"))
}

/// The name of the dye a value names.
pub(crate) fn dye_value(color: &Value) -> Result<&'static str, String> {
    let i = dye_index(color)?;
    Ok(DYES.get(usize::from(i)).copied().unwrap_or("white"))
}

fn varint(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        out.push(if v == 0 { b } else { b | 0x80 });
        if v == 0 {
            return;
        }
    }
}

fn read_varint(b: &[u8], at: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    for i in 0..5 {
        let x = *b.get(*at)?;
        *at += 1;
        v |= u32::from(x & 0x7f) << (7 * i);
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn patterns_text(layers: &[Pattern]) -> String {
    let all: Vec<String> = layers
        .iter()
        .map(|p| {
            format!(
                "{{pattern:\"minecraft:{}\",color:\"{}\"}}",
                p.kind_name(),
                p.color_name()
            )
        })
        .collect();
    format!("[{}]", all.join(","))
}

fn patterns_of_text(text: &str) -> Option<Vec<Pattern>> {
    let inner = text.strip_prefix('[')?.strip_suffix(']')?;
    if inner.is_empty() {
        return Some(Vec::new());
    }
    inner
        .strip_prefix('{')?
        .strip_suffix('}')?
        .split("},{")
        .map(|layer| {
            let (kind, color) = layer.strip_prefix("pattern:\"")?.split_once("\",color:\"")?;
            Pattern::new(kind, color.strip_suffix('"')?)
        })
        .collect()
}

/// Network bytes of one of these components, from its meta text.
pub fn to_bytes(key: &str, text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match key {
        COLOR => out.extend_from_slice(&text.parse::<i32>().ok()?.to_be_bytes()),
        RARITY => {
            let id = RARITY_NAMES.iter().position(|r| text.trim_matches('"') == *r)?;
            varint(u32::try_from(id).ok()?, &mut out);
        }
        PATTERN_KEY => {
            let layers = patterns_of_text(text)?;
            varint(u32::try_from(layers.len()).ok()?, &mut out);
            for p in layers {
                varint(u32::from(p.kind) + 1, &mut out);
                varint(u32::from(p.color), &mut out);
            }
        }
        // A set of damage types: 0 and a tag name, or the count plus one.
        RESISTANT if text == FIRE => {
            varint(0, &mut out);
            varint(u32::try_from(FIRE_TAG.len()).ok()?, &mut out);
            out.extend_from_slice(FIRE_TAG.as_bytes());
        }
        RESISTANT if text == NOTHING => varint(1, &mut out),
        _ => return None,
    }
    Some(out)
}

/// The meta text of a component's bytes. `None`: a form Carve does not write.
pub fn from_bytes(key: &str, b: &[u8]) -> Option<String> {
    let mut at = 0;
    Some(match key {
        COLOR => i32::from_be_bytes(b.try_into().ok()?).to_string(),
        RARITY => {
            let id = read_varint(b, &mut at)?;
            let name = RARITY_NAMES.get(id as usize)?;
            format!("\"{name}\"")
        }
        PATTERN_KEY => {
            let n = read_varint(b, &mut at)? as usize;
            if n > MAX_LAYERS {
                return None;
            }
            let mut layers = Vec::with_capacity(n);
            for _ in 0..n {
                let kind = read_varint(b, &mut at)?.checked_sub(1)?;
                let color = read_varint(b, &mut at)?;
                let p = Pattern {
                    kind: u8::try_from(kind).ok()?,
                    color: u8::try_from(color).ok()?,
                };
                PATTERNS.get(usize::from(p.kind))?;
                DYES.get(usize::from(p.color))?;
                layers.push(p);
            }
            patterns_text(&layers)
        }
        RESISTANT => [FIRE, NOTHING]
            .into_iter()
            .find(|t| to_bytes(key, t).as_deref() == Some(b))?
            .to_string(),
        _ => return None,
    })
}

fn comp<'a>(meta: Option<&'a ItemMeta>, key: &str) -> Option<&'a str> {
    meta?
        .comps
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn put(meta: &mut ItemMeta, key: &str, text: Option<String>) {
    meta.comps.retain(|(k, _)| k != key);
    if let Some(t) = text {
        meta.comps.push((key.into(), t));
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Color,
    Rarity,
    Patterns,
    /// One of `item_parts`.
    Item(ItemPart),
}

impl Part {
    fn words(self) -> &'static str {
        match self {
            Part::Color => "colour",
            Part::Rarity => "item rarity",
            Part::Patterns => "banner patterns",
            Part::Item(ItemPart::ItemModel) => "item model",
            Part::Item(ItemPart::Owner) => "skull owner",
            Part::Item(ItemPart::Texture) => "skull texture",
            Part::Item(_) => "that part",
        }
    }

    fn can(self, change: CompChange) -> bool {
        match self {
            Part::Item(ItemPart::Owner) => change == CompChange::Set,
            Part::Color
            | Part::Rarity
            | Part::Item(
                ItemPart::ItemModel | ItemPart::Texture | ItemPart::Unbreakable | ItemPart::Tooltip(_),
            ) => matches!(change, CompChange::Set | CompChange::Reset),
            Part::Item(ItemPart::Effect(_)) => change != CompChange::Set,
            Part::Patterns | Part::Item(_) => true,
        }
    }
}

/// The part named at `toks[i]`, and how many tokens its name takes.
fn part_at(toks: &[Tok], i: usize) -> Option<(Part, usize)> {
    let w = |k: usize, s: &str| toks.get(i + k).is_some_and(|t| t.is_lit(s));
    if w(0, "color") || w(0, "colour") {
        Some((Part::Color, 1))
    } else if w(0, "item") && w(1, "rarity") {
        Some((Part::Rarity, 2))
    } else if w(0, "banner") && (w(1, "patterns") || w(1, "pattern")) && !w(2, "item") && !w(2, "type") {
        Some((Part::Patterns, 2))
    } else if w(0, "item") && w(1, "flags") {
        Some((Part::Item(ItemPart::Flags), 2))
    } else if w(0, "item") && w(1, "model") {
        Some((Part::Item(ItemPart::ItemModel), 2))
    } else if (w(0, "max") || w(0, "maximum")) && (w(1, "durability") || w(1, "damage")) {
        Some((Part::Item(ItemPart::MaxDurability), 2))
    } else if w(0, "unbreakable") {
        Some((Part::Item(ItemPart::Unbreakable), 1))
    } else {
        model_at(toks, i)
    }
}

/// `[complete|full] [custom] model data [floats|flags|strings|colors]`
fn model_at(toks: &[Tok], i: usize) -> Option<(Part, usize)> {
    let w = |k: usize, s: &str| toks.get(i + k).is_some_and(|t| t.is_lit(s));
    let all = w(0, "complete") || w(0, "full");
    let at = usize::from(all);
    let at = at + usize::from(w(at, "custom"));
    if !(w(at, "model") && w(at + 1, "data")) {
        return None;
    }
    let kind = [
        ("floats", ModelKind::Floats),
        ("flags", ModelKind::Flags),
        ("strings", ModelKind::Strings),
        ("colors", ModelKind::Colors),
        ("colours", ModelKind::Colors),
    ]
    .into_iter()
    .find(|(n, _)| w(at + 2, n));
    Some(match (all, kind) {
        (true, _) => (Part::Item(ItemPart::Model(ModelKind::All)), at + 2),
        (_, Some((_, k))) => (Part::Item(ItemPart::Model(k)), at + 3),
        _ => (Part::Item(ItemPart::Model(ModelKind::Int)), at + 2),
    })
}

/// The held item's parts that `skbee_nbt` reads and writes by themselves.
fn nbt_has(part: Part, of: &Expr) -> bool {
    matches!(of, Expr::Prop(Prop::Tool, _)) && nbt_part(part)
}

fn nbt_part(part: Part) -> bool {
    matches!(
        part,
        Part::Item(ItemPart::Model(ModelKind::Int) | ItemPart::ItemModel | ItemPart::Unbreakable)
    )
}

/// Words that can only mean an item: an item, a variable or the held tool.
fn is_itemish(e: &Expr, env: &Env) -> bool {
    matches!(e, Expr::Var(v) if !v.list) || e.ty(env) == Ty::Item
}

#[derive(Debug, Clone, PartialEq)]
pub enum CompExpr {
    Part(Part, Expr),
    /// `x with fire resistance`, or without.
    Fire(Expr, bool),
    /// `[a] creeper banner pattern colored red`
    NewPattern(u8, Expr),
    /// The item after one change.
    Changed(Part, CompChange, Expr, Vec<Expr>),
}

impl CompExpr {
    pub fn ty(&self) -> Ty {
        match self {
            CompExpr::Part(Part::Patterns, _) => Ty::List,
            CompExpr::Part(Part::Rarity, _) => Ty::Text,
            CompExpr::Part(Part::Item(p), _) => match p {
                p if p.is_list() => Ty::List,
                ItemPart::Model(_) | ItemPart::MaxDurability => Ty::Number,
                _ => Ty::Object,
            },
            CompExpr::Part(Part::Color, _) | CompExpr::NewPattern(..) => Ty::Object,
            CompExpr::Fire(..) | CompExpr::Changed(..) => Ty::Item,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CompChange {
    Set,
    Add,
    Remove,
    Reset,
}

impl CompChange {
    fn plain(self) -> Change {
        match self {
            CompChange::Set => Change::Set,
            CompChange::Add => Change::Add,
            CompChange::Remove => Change::Remove,
            CompChange::Reset => Change::Reset,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompFx {
    pub part: Part,
    pub place: Place,
    pub change: CompChange,
    pub value: Vec<Expr>,
}

/// Where the item to change is.
enum Where {
    /// A variable or the held item, which has its own effect.
    Own(Place),
    /// A slot or a piece of equipment.
    At(crate::sk_items::Place),
}

fn place(toks: &[Tok], env: &Env) -> Option<Where> {
    match parse_expr(toks, env) {
        Ok(Expr::Var(v)) if !v.list => return Some(Where::Own(Place::Var(v))),
        Ok(Expr::Prop(Prop::Tool, who)) => return Some(Where::Own(Place::Held(*who))),
        _ => {}
    }
    Some(match crate::sk_items::place(toks, env)? {
        crate::sk_items::Place::Var(v) => Where::Own(Place::Var(v)),
        crate::sk_items::Place::Equip(who, None) => Where::Own(Place::Held(who)),
        p => Where::At(p),
    })
}

/// `<part> of <place>` or `<place>'s <part>` filling `toks`.
fn target(toks: &[Tok], env: &Env) -> Option<(Part, Where)> {
    let i = usize::from(toks.first().is_some_and(|t| t.is_lit("the")));
    let part_at = |at: usize| {
        part_at(toks, at).or_else(|| {
            let (p, n) = crate::finish::item_part_at(toks, at)?;
            Some((Part::Item(p), n))
        })
    };
    let (part, at) = if let Some((part, n)) = part_at(i)
        && toks.get(i + n).is_some_and(|t| t.is_lit("of"))
    {
        (part, place(toks.get(i + n + 1..)?, env)?)
    } else {
        (i..toks.len()).rev().find_map(|k| {
            let (part, n) = part_at(k + 1)?;
            if !(toks.get(k)?.is_lit("'s") && k + 1 + n == toks.len()) {
                return None;
            }
            Some((part, place(toks.get(i..k)?, env)?))
        })?
    };
    // A variable may hold an entity or a block: `finish` looks when it runs.
    let shared = matches!(
        part,
        Part::Item(ItemPart::Effects | ItemPart::Effect(_) | ItemPart::Owner | ItemPart::Texture)
    );
    if shared && matches!(at, Where::Own(Place::Var(_))) {
        return None;
    }
    Some((part, at))
}

fn bool_value(b: bool) -> Vec<Expr> {
    vec![Expr::Bool(b)]
}

fn effect(part: Part, at: Where, change: CompChange, value: Vec<Expr>) -> Effect {
    match at {
        Where::Own(place) => Effect::Vals(Box::new(VFx::Comp(Box::new(CompFx {
            part,
            place,
            change,
            value,
        })))),
        Where::At(p) => p.write(expr(CompExpr::Changed(part, change, p.read(), value))),
    }
}

/// `make <item> [un]breakable`, `(show|reveal|hide) [entire|additional] tooltip of <item>`.
fn words_effect(toks: &[Tok], env: &Env) -> Option<Effect> {
    let (verb, rest) = toks.split_first()?;
    if verb.is_lit("make") {
        let (last, item) = rest.split_last()?;
        let on = last.is_lit("unbreakable");
        if !on && !last.is_lit("breakable") {
            return None;
        }
        let at = place(item, env)?;
        return Some(effect(
            Part::Item(ItemPart::Unbreakable),
            at,
            CompChange::Set,
            bool_value(on),
        ));
    }
    let show = verb.is_lit("show") || verb.is_lit("reveal");
    if !show && !verb.is_lit("hide") {
        return None;
    }
    let w = |i: usize, s: &str| rest.get(i).is_some_and(|t| t.is_lit(s));
    // The words at `i`: are they only the additional lines, and how many words.
    let tip = |i: usize| {
        let kind = usize::from(w(i, "entire") || w(i, "additional"));
        let j = i + kind;
        let n = if w(j, "tooltip") || w(j, "tooltips") {
            1
        } else if w(j, "tool") && (w(j + 1, "tip") || w(j + 1, "tips")) {
            2
        } else {
            return None;
        };
        Some((w(i, "additional"), kind + n))
    };
    let i = usize::from(w(0, "the"));
    let (additional, item) = match tip(i) {
        Some((a, n)) if w(i + n, "of") => (a, rest.get(i + n + 1..)?),
        _ => {
            let s = rest.iter().rposition(|t| t.is_lit("'s"))?;
            let (a, n) = tip(s + 1)?;
            if s + 1 + n != rest.len() {
                return None;
            }
            (a, rest.get(..s)?)
        }
    };
    let at = place(item, env)?;
    Some(effect(
        Part::Item(ItemPart::Tooltip(additional)),
        at,
        CompChange::Set,
        bool_value(show),
    ))
}

fn text(s: &str) -> Expr {
    Expr::Text(vec![crate::expr::Part::Lit(s.to_string())])
}

/// The values of a change; some parts have names that are not expressions.
fn part_values(part: Part, toks: &[Tok], env: &Env) -> Result<Vec<Expr>, String> {
    if part == Part::Item(ItemPart::Flags)
        && let Some(names) = crate::item_meta::flag_names(toks)
    {
        return Ok(names.into_iter().map(text).collect());
    }
    if part == Part::Rarity
        && let [Tok::Word(w)] = toks
        && RARITY_NAMES.iter().any(|r| w.eq_ignore_ascii_case(r))
    {
        return Ok(vec![text(w)]);
    }
    match crate::list_literals::split_items(toks, env) {
        Some(all) => Ok(all),
        None => Ok(vec![parse_expr(toks, env)?]),
    }
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some(verb) = toks.first() else {
        return Ok(None);
    };
    if let Some(e) = words_effect(toks, env) {
        return Ok(Some(e));
    }
    let change = if verb.is_lit("set") {
        CompChange::Set
    } else if verb.is_lit("add") {
        CompChange::Add
    } else if verb.is_lit("remove") {
        CompChange::Remove
    } else if ["reset", "clear", "delete"].iter().any(|w| verb.is_lit(w)) {
        CompChange::Reset
    } else {
        return Ok(None);
    };
    let (head, value) = match change {
        CompChange::Reset => (toks.get(1..), None),
        CompChange::Set => match toks.iter().position(|t| t.is_lit("to")) {
            Some(p) => (toks.get(1..p), toks.get(p + 1..)),
            None => return Ok(None),
        },
        CompChange::Add | CompChange::Remove => {
            let joint = if change == CompChange::Add { "to" } else { "from" };
            match toks.iter().rposition(|t| t.is_lit(joint)) {
                Some(p) => (toks.get(p + 1..), toks.get(1..p)),
                None => return Ok(None),
            }
        }
    };
    let Some((part, at)) = head.and_then(|h| target(h, env)) else {
        return Ok(None);
    };
    let whole = matches!(change, CompChange::Set | CompChange::Reset);
    if whole && nbt_part(part) && matches!(at, Where::Own(Place::Held(_))) {
        return Ok(None);
    }
    if !part.can(change) {
        return Err(format!("you can only set or reset the {}", part.words()));
    }
    let value = match value {
        Some(v) => part_values(part, v, env)?,
        None => Vec::new(),
    };
    Ok(Some(effect(part, at, change, value)))
}

fn expr(c: CompExpr) -> Expr {
    Expr::Vals(Box::new(VExpr::Comp(Box::new(c))))
}

impl P<'_> {
    fn cword(&self, at: usize, w: &str) -> bool {
        self.toks.get(at).is_some_and(|t| t.is_lit(w))
    }

    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn comp_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        if matches!(
            lw,
            "color"
                | "colour"
                | "item"
                | "banner"
                | "fire"
                | "a"
                | "an"
                | "custom"
                | "model"
                | "complete"
                | "full"
                | "max"
                | "maximum"
        ) && self.pos + 5 > self.toks.len()
        {
            self.hit_end.set(true);
        }
        if let Some((part, n)) = part_at(self.toks, start)
            && self.cword(start + n, "of")
        {
            self.pos = start + n + 1;
            let of = self.primary()?;
            // Other things have colours too.
            if is_itemish(&of, self.env) && !nbt_has(part, &of) {
                return Ok(Some(expr(CompExpr::Part(part, of))));
            }
            self.pos = start + 1;
            return Ok(None);
        }
        if lw == "fire" && self.cword(self.pos, "resistant") && self.pos + 1 < self.toks.len() {
            self.pos += 1;
            let of = self.primary()?;
            return Ok(Some(expr(CompExpr::Fire(of, true))));
        }
        self.new_pattern(start, lw)
    }

    /// `[a] <type> [banner pattern] colo[u]red <color>`
    fn new_pattern(&mut self, start: usize, lw: &str) -> Result<Option<Expr>, String> {
        let at = start + usize::from(matches!(lw, "a" | "an"));
        let Some(colored) = (at + 1..at + 6).find(|&i| self.cword(i, "colored") || self.cword(i, "coloured"))
        else {
            return Ok(None);
        };
        let mut words: Vec<String> = Vec::new();
        for t in self.toks.get(at..colored).unwrap_or_default() {
            match t {
                Tok::Word(w) => words.push(w.to_ascii_lowercase()),
                _ => return Ok(None),
            }
        }
        if words.ends_with(&["banner".into(), "pattern".into()]) {
            words.truncate(words.len() - 2);
        }
        let name = words.join("_");
        let Some(kind) = PATTERNS
            .iter()
            .position(|p| *p == name)
            .and_then(|i| u8::try_from(i).ok())
        else {
            return Ok(None);
        };
        self.pos = colored + 1;
        let color = self.primary()?;
        Ok(Some(expr(CompExpr::NewPattern(kind, color))))
    }

    /// `x's colour`, `x with[out] fire resistance`. `true`: consumed.
    pub(crate) fn comp_post(&mut self, e: &mut Expr) -> bool {
        if !is_itemish(e, self.env) {
            return false;
        }
        if self.cword(self.pos, "'s")
            && let Some((part, n)) = part_at(self.toks, self.pos + 1)
            && !nbt_has(part, e)
        {
            self.pos += 1 + n;
            *e = expr(CompExpr::Part(part, e.clone()));
            return true;
        }
        let on = self.cword(self.pos, "with");
        if !on && !self.cword(self.pos, "without") {
            return false;
        }
        let n = if self.cword(self.pos + 1, "fireresistance") {
            2
        } else if self.cword(self.pos + 1, "fire") && self.cword(self.pos + 2, "resistance") {
            3
        } else {
            return false;
        };
        self.pos += n;
        *e = expr(CompExpr::Fire(e.clone(), on));
        true
    }
}

fn pattern_value(p: Pattern) -> Value {
    Value::Obj(Box::new(Obj::Pattern(p)))
}

fn as_pattern(v: &Value) -> Result<Pattern, String> {
    match v {
        Value::Obj(o) => match **o {
            Obj::Pattern(p) => Ok(p),
            _ => Err(format!("{v} is not a banner pattern")),
        },
        _ => Err(format!("{v} is not a banner pattern")),
    }
}

fn rgb_of(v: &Value) -> Result<(u8, u8, u8), String> {
    match v {
        Value::Color { r, g, b } => Some((*r, *g, *b)),
        v => parse_color(&v.to_string()),
    }
    .ok_or_else(|| format!("{v} is not a colour"))
}

pub(crate) fn rgb_value(v: &Value) -> Result<Value, String> {
    let (r, g, b) = rgb_of(v)?;
    Ok(Value::Color { r, g, b })
}

/// The banner patterns an item's meta holds.
pub(crate) fn patterns_of(meta: Option<&ItemMeta>) -> Vec<Pattern> {
    comp(meta, PATTERN_KEY)
        .and_then(patterns_of_text)
        .unwrap_or_default()
}

pub(crate) fn patterns_value(meta: Option<&ItemMeta>) -> Value {
    Value::List(patterns_of(meta).into_iter().map(pattern_value).collect())
}

pub(crate) fn set_patterns(meta: &mut ItemMeta, all: &[Pattern]) {
    put(meta, PATTERN_KEY, (!all.is_empty()).then(|| patterns_text(all)));
}

/// The part of an item value.
fn read(part: Part, id: &str, meta: Option<&ItemMeta>) -> Value {
    match part {
        Part::Color => comp(meta, COLOR)
            .and_then(|t| t.parse::<i32>().ok())
            .map_or(Value::None, |n| {
                let [_, r, g, b] = n.to_be_bytes();
                Value::Color { r, g, b }
            }),
        Part::Rarity => {
            let set = comp(meta, RARITY).map(|t| t.trim_matches('"'));
            let id = id.strip_prefix("minecraft:").unwrap_or(id);
            let default = RARITIES
                .binary_search_by(|(k, _)| (*k).cmp(id))
                .ok()
                .and_then(|i| RARITIES.get(i))
                .map_or("common", |(_, r)| r);
            Value::Text(set.unwrap_or(default).to_string())
        }
        Part::Patterns => patterns_value(meta),
        Part::Item(p) => crate::item_parts::read(p, id, meta),
    }
}

/// The meta after the change.
fn changed(
    part: Part,
    change: CompChange,
    values: &[Value],
    id: &str,
    meta: &mut ItemMeta,
) -> Result<(), String> {
    if let Part::Item(p) = part {
        let how = match change {
            CompChange::Set if values.is_empty() => Change::Reset,
            CompChange::Add | CompChange::Remove if values.is_empty() => return Ok(()),
            c => c.plain(),
        };
        return crate::item_parts::change(p, how, values, id, meta);
    }
    if change == CompChange::Reset || values.is_empty() {
        if matches!(change, CompChange::Reset | CompChange::Set) {
            put(meta, part_key(part), None);
        }
        return Ok(());
    }
    let one = values.first().cloned().unwrap_or(Value::None);
    let text = match part {
        Part::Color => {
            let (r, g, b) = rgb_of(&one)?;
            Some(i32::from_be_bytes([0, r, g, b]).to_string())
        }
        Part::Rarity => {
            let r = one.to_string().trim().to_ascii_lowercase();
            if !RARITY_NAMES.contains(&r.as_str()) {
                return Err(format!(
                    "item rarity must be common, uncommon, rare or epic, not '{r}'"
                ));
            }
            Some(format!("\"{r}\""))
        }
        Part::Patterns => {
            let new = values.iter().map(as_pattern).collect::<Result<Vec<_>, _>>()?;
            let mut all = comp(Some(meta), PATTERN_KEY)
                .and_then(patterns_of_text)
                .unwrap_or_default();
            match change {
                CompChange::Add => all.extend(new),
                CompChange::Remove => all.retain(|p| !new.contains(p)),
                _ => all = new,
            }
            if all.len() > MAX_LAYERS {
                return Err("too many banner patterns".into());
            }
            (!all.is_empty()).then(|| patterns_text(&all))
        }
        Part::Item(_) => return Ok(()),
    };
    put(meta, part_key(part), text);
    Ok(())
}

fn part_key(part: Part) -> &'static str {
    match part {
        Part::Color => COLOR,
        Part::Rarity => RARITY,
        Part::Patterns => PATTERN_KEY,
        Part::Item(_) => "",
    }
}

impl Engine {
    pub(crate) fn comp_eval(
        &mut self,
        c: &CompExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match c {
            CompExpr::Part(part, of) => match self.eval(of, ex, host)? {
                Value::Item { id, meta, .. } => read(*part, &id, meta.as_deref()),
                Value::Location { .. } if *part == Part::Patterns => {
                    let get =
                        crate::server_things::SrvExpr::Get(crate::server_things::Prop::Patterns, of.clone());
                    self.things_eval(&get, ex, host)?
                }
                v if *part == Part::Color => self.fin_color(&v, ex, host),
                _ => Value::None,
            },
            CompExpr::Fire(of, on) => match self.eval(of, ex, host)? {
                Value::Item { id, count, meta } => {
                    let mut m = meta.map(|m| *m).unwrap_or_default();
                    put(&mut m, RESISTANT, Some(if *on { FIRE } else { NOTHING }.into()));
                    Value::Item {
                        id,
                        count,
                        meta: Some(Box::new(m)),
                    }
                }
                _ => Value::None,
            },
            CompExpr::Changed(part, how, of, values) => {
                let item = self.eval(of, ex, host)?;
                let values = self.things_all(values, ex, host)?;
                let Value::Item { id, count, meta } = item else {
                    return Ok(item);
                };
                let mut m = meta.map(|m| *m).unwrap_or_default();
                if id != "air" {
                    changed(*part, *how, &values, &id, &mut m)?;
                }
                Value::Item {
                    id,
                    count,
                    meta: (!m.is_empty()).then(|| Box::new(m)),
                }
            }
            CompExpr::NewPattern(kind, color) => {
                let color = self.eval(color, ex, host)?;
                let color = dye_index(&color)?;
                pattern_value(Pattern { kind: *kind, color })
            }
        })
    }

    pub(crate) fn comp_effect(
        &mut self,
        f: &CompFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let values = self.things_all(&f.value, ex, host)?;
        match &f.place {
            Place::Var(var) => {
                let k = self.key(var, ex, host)?;
                let (id, count, meta) = match self.eval(&Expr::Var(var.clone()), ex, host)? {
                    Value::Item { id, count, meta } => (id, count, meta),
                    Value::Location { .. } if f.part == Part::Patterns => {
                        let fx =
                            crate::server_things::SrvFx::Change(Box::new(crate::server_things::SrvChange {
                                prop: crate::server_things::Prop::Patterns,
                                nth: None,
                                of: Expr::Var(var.clone()),
                                change: f.change.plain(),
                                value: f.value.clone(),
                            }));
                        return self.things_effect(&fx, ex, host);
                    }
                    v if f.part == Part::Color && f.change == CompChange::Set
                        || matches!(v, Value::Entity(_)) && f.part == Part::Color =>
                    {
                        return self.fin_paint(&v, values.first(), ex, host);
                    }
                    _ => return Ok(()),
                };
                let mut m = meta.map(|m| *m).unwrap_or_default();
                changed(f.part, f.change, &values, &id, &mut m)?;
                let meta = (m != ItemMeta::default()).then(|| Box::new(m));
                self.store(var.local, &k, Value::Item { id, count, meta }, ex, host);
            }
            Place::Held(who) => {
                let v = self.eval(who, ex, host)?;
                let Some(p) = crate::engine::online(&v, &mut ex.seen, host) else {
                    return Ok(());
                };
                let Some((id, _)) = host.held_item(&p) else {
                    return Ok(());
                };
                let mut m = host.held_item_meta(&p).unwrap_or_default();
                changed(f.part, f.change, &values, &id, &mut m)?;
                host.set_held_item_meta(&p, &m);
            }
        }
        Ok(())
    }
}
