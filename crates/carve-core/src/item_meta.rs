//! Item meta: names, lore and enchantments on item values.
//!
//! An item value carries an optional [`ItemMeta`]. It is boxed, so plain items stay small and
//! cheap. The meta is saved with the variable as JSON.

use serde_json::{Map, Value as Json, json};

use crate::compile::CondKind;
use crate::lexer::Tok;
use crate::value::Value;

/// Name, lore and enchantments of one item.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemMeta {
    /// Custom name, with `&` colour codes as the script wrote it.
    pub name: Option<String>,
    pub lore: Vec<String>,
    /// Enchantment id (`sharpness`, `sweeping_edge`) and level.
    pub enchants: Vec<(String, u32)>,
    /// Other item components, as name and SNBT value (`profile`, `"Notch"`).
    /// They go into the `give` command.
    pub comps: Vec<(String, String)>,
    /// Used-up durability (the `damage` component), when the item has any.
    pub damage: Option<u32>,
    /// Id of the `custom item` this is (see `custom_items`).
    pub custom: Option<String>,
    /// Written as `custom item "id"` in a script, not taken from the game.
    pub literal: bool,
}

impl ItemMeta {
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.lore.is_empty()
            && self.enchants.is_empty()
            && self.comps.is_empty()
            && self.damage.is_none()
            && self.custom.is_none()
    }

    /// Add an enchantment, replacing the level when it is already there.
    pub fn enchant(&mut self, id: &str, level: u32) {
        match self.enchants.iter_mut().find(|(i, _)| i == id) {
            Some(e) => e.1 = level,
            None => self.enchants.push((id.to_string(), level)),
        }
    }

    /// Level of an enchantment, 0 when absent.
    pub fn level_of(&self, id: &str) -> u32 {
        self.enchants.iter().find(|(i, _)| i == id).map_or(0, |e| e.1)
    }

    pub fn to_json(&self) -> Json {
        let mut o = Map::new();
        if let Some(n) = &self.name {
            o.insert("name".into(), json!(n));
        }
        if !self.lore.is_empty() {
            o.insert("lore".into(), json!(self.lore));
        }
        if !self.enchants.is_empty() {
            let e: Map<String, Json> = self.enchants.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
            o.insert("enchants".into(), Json::Object(e));
        }
        if !self.comps.is_empty() {
            let c: Map<String, Json> = self.comps.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
            o.insert("comps".into(), Json::Object(c));
        }
        if let Some(d) = self.damage {
            o.insert("damage".into(), json!(d));
        }
        if let Some(c) = &self.custom {
            o.insert("custom".into(), json!(c));
            if self.literal {
                o.insert("literal".into(), json!(true));
            }
        }
        Json::Object(o)
    }

    /// Read meta saved by [`ItemMeta::to_json`]. `None` when it holds nothing.
    pub fn from_json(j: &Json) -> Option<Box<ItemMeta>> {
        let o = j.as_object()?;
        let mut m = ItemMeta {
            name: o.get("name").and_then(Json::as_str).map(str::to_string),
            ..ItemMeta::default()
        };
        if let Some(l) = o.get("lore").and_then(Json::as_array) {
            m.lore = l.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
        }
        if let Some(e) = o.get("enchants").and_then(Json::as_object) {
            for (k, v) in e {
                if let Some(n) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                    m.enchants.push((k.clone(), n));
                }
            }
        }
        if let Some(c) = o.get("comps").and_then(Json::as_object) {
            for (k, v) in c {
                if let Some(s) = v.as_str() {
                    m.comps.push((k.clone(), s.to_string()));
                }
            }
        }
        m.damage = o
            .get("damage")
            .and_then(Json::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        m.custom = o.get("custom").and_then(Json::as_str).map(str::to_string);
        m.literal = o.get("literal").and_then(Json::as_bool).unwrap_or(false);
        (!m.is_empty()).then(|| Box::new(m))
    }
}

/// Vanilla enchantment ids, sorted.
pub const ENCHANTS: &[&str] = &[
    "aqua_affinity",
    "bane_of_arthropods",
    "binding_curse",
    "blast_protection",
    "breach",
    "channeling",
    "density",
    "depth_strider",
    "efficiency",
    "feather_falling",
    "fire_aspect",
    "fire_protection",
    "flame",
    "fortune",
    "frost_walker",
    "impaling",
    "infinity",
    "knockback",
    "looting",
    "loyalty",
    "luck_of_the_sea",
    "lunge",
    "lure",
    "mending",
    "multishot",
    "piercing",
    "power",
    "projectile_protection",
    "protection",
    "punch",
    "quick_charge",
    "respiration",
    "riptide",
    "sharpness",
    "silk_touch",
    "smite",
    "soul_speed",
    "sweeping_edge",
    "swift_sneak",
    "thorns",
    "unbreaking",
    "vanishing_curse",
    "wind_burst",
];

/// Other ways to write an enchantment.
const ALIASES: &[(&str, &str)] = &[
    ("curse_of_binding", "binding_curse"),
    ("curse_of_vanishing", "vanishing_curse"),
    ("sweeping", "sweeping_edge"),
];

fn canonical(joined: &str) -> Option<&'static str> {
    if let Ok(i) = ENCHANTS.binary_search(&joined) {
        return ENCHANTS.get(i).copied();
    }
    ALIASES.iter().find(|(a, _)| *a == joined).map(|(_, c)| *c)
}

/// Could this word start an enchantment name? Cheap test before a longer look.
pub fn could_start(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    let i = ENCHANTS.partition_point(|n| *n < w.as_str());
    ENCHANTS
        .get(i)
        .is_some_and(|n| n.starts_with(&w) && (n.len() == w.len() || n.as_bytes()[w.len()] == b'_'))
        || ALIASES.iter().any(|(a, _)| a.starts_with(&w))
}

fn roman(w: &str) -> Option<u32> {
    Some(match w.to_ascii_lowercase().as_str() {
        "i" => 1,
        "ii" => 2,
        "iii" => 3,
        "iv" => 4,
        "v" => 5,
        "vi" => 6,
        "vii" => 7,
        "viii" => 8,
        "ix" => 9,
        "x" => 10,
        _ => return None,
    })
}

/// Read `sharpness`, `sharpness 5`, `sweeping edge iii` starting at `at`.
/// Returns the id, the level (0 when absent) and the number of tokens used.
pub fn enchant_at(toks: &[Tok], at: usize) -> Option<(&'static str, u32, usize)> {
    let Some(Tok::Word(first)) = toks.get(at) else {
        return None;
    };
    if !could_start(first) {
        return None;
    }
    let mut words: Vec<String> = Vec::new();
    for t in toks.get(at..)?.iter().take(4) {
        match t {
            Tok::Word(w) => words.push(w.to_ascii_lowercase()),
            _ => break,
        }
    }
    for n in (1..=words.len()).rev() {
        let Some(id) = canonical(&words[..n].join("_")) else {
            continue;
        };
        let used = n;
        return Some(match toks.get(at + used) {
            Some(Tok::Num(l)) if l.fract() == 0.0 && (1.0..=255.0).contains(l) => (id, *l as u32, used + 1),
            Some(Tok::Word(w)) if roman(w).is_some() => (id, roman(w).unwrap_or(1), used + 1),
            _ => (id, 0, used),
        });
    }
    None
}

/// Split the text an enchantment expression makes (`sharpness 5`) into id and level.
/// The level is 0 when the text names no level.
pub fn split_spec(s: &str) -> Option<(String, u32)> {
    let s = s.trim().to_ascii_lowercase().replace(' ', "_");
    let (name, level) = match s.rsplit_once('_') {
        Some((n, l)) if l.chars().all(|c| c.is_ascii_digit()) && !l.is_empty() => {
            (n.to_string(), l.parse().ok()?)
        }
        _ => (s, 0),
    };
    let id = canonical(&name)?;
    Some((id.to_string(), level))
}

/// Condition patterns. Tried before the main list.
pub const CONDITION_PATTERNS: &[(&str, CondKind)] = &[
    (
        "%item% is enchanted with %text%",
        CondKind::ItemEnchanted {
            any: false,
            negate: false,
        },
    ),
    (
        "%item% (isn't|is not) enchanted with %text%",
        CondKind::ItemEnchanted {
            any: false,
            negate: true,
        },
    ),
    (
        "%item% is enchanted",
        CondKind::ItemEnchanted {
            any: true,
            negate: false,
        },
    ),
    (
        "%item% (isn't|is not) enchanted",
        CondKind::ItemEnchanted {
            any: true,
            negate: true,
        },
    ),
];

/// Text of a JSON text component, without styling. Used to read names and lore.
pub fn plain_from_json(json: &str) -> String {
    fn walk(j: &Json, out: &mut String) {
        match j {
            Json::String(s) => out.push_str(s),
            Json::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Json::Object(o) => {
                if let Some(t) = o.get("text").and_then(Json::as_str) {
                    out.push_str(t);
                }
                if let Some(e) = o.get("extra") {
                    walk(e, out);
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    match serde_json::from_str::<Json>(json) {
        Ok(j) => walk(&j, &mut out),
        Err(_) => out.push_str(json),
    }
    out
}

fn snbt_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        if c == '"' || c == '\\' {
            o.push('\\');
        }
        o.push(c);
    }
    o.push('"');
    o
}

/// The vanilla `give` command for an item with meta. Pumpkin reads names and lore as plain
/// strings, so colour codes go in as `§` codes.
pub fn give_command(player: &str, id: &str, count: u32, meta: &ItemMeta) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(n) = &meta.name {
        parts.push(format!("custom_name={}", snbt_str(&crate::colors::colorize(n))));
    }
    if !meta.lore.is_empty() {
        let l: Vec<String> = meta
            .lore
            .iter()
            .map(|l| snbt_str(&crate::colors::colorize(l)))
            .collect();
        parts.push(format!("lore=[{}]", l.join(",")));
    }
    if !meta.enchants.is_empty() {
        let e: Vec<String> = meta
            .enchants
            .iter()
            .map(|(k, v)| format!("\"minecraft:{k}\":{v}"))
            .collect();
        parts.push(format!("enchantments={{{}}}", e.join(",")));
    }
    let shown = |(k, _): &&(String, String)| crate::kept_comps::name(k).is_none();
    for (k, v) in meta.comps.iter().filter(shown) {
        parts.push(format!("{k}={v}"));
    }
    if let Some(d) = meta.damage {
        parts.push(format!("damage={d}"));
    }
    if parts.is_empty() {
        format!("give {player} minecraft:{id} {count}")
    } else {
        format!("give {player} minecraft:{id}[{}] {count}", parts.join(","))
    }
}

/// What `<thing> of <item>` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemInfo {
    Name,
    Lore,
    Enchants,
    /// `supported enchantments of x`: the ones that can go on the item.
    SupportedEnchants,
    /// `preferred enchantments of x`: the ones the enchanting table offers.
    PreferredEnchants,
    /// The item type alone: no amount, no meta.
    Type,
    Amount,
}

impl ItemInfo {
    /// `name`, `lore`, `enchantments` and so on, as one word.
    pub fn from_word(w: &str) -> Option<ItemInfo> {
        Some(match w {
            "name" => ItemInfo::Name,
            "lore" => ItemInfo::Lore,
            "enchantments" | "enchants" => ItemInfo::Enchants,
            "type" => ItemInfo::Type,
            "amount" => ItemInfo::Amount,
            _ => return None,
        })
    }
}

/// `<item> named "x" with lore "a" and "b" enchanted with sharpness 5`.
#[derive(Debug, Clone, PartialEq)]
pub struct MetaExpr {
    pub base: crate::expr::Expr,
    pub name: Option<crate::expr::Expr>,
    pub lore: Vec<crate::expr::Expr>,
    pub enchants: Vec<crate::expr::Expr>,
    /// `with all flags hidden`.
    pub hide_flags: bool,
    /// `without tooltip`, `with item flags hide dye`, in the order written.
    pub tooltip: Vec<TooltipOp>,
}

/// One tooltip change of an item.
#[derive(Debug, Clone, PartialEq)]
pub enum TooltipOp {
    /// `with[out] [entire] tooltip`: the whole tooltip.
    Entire { hide: bool },
    /// `with[out] additional tooltip`: the lines the game adds.
    Additional { hide: bool },
    /// `with item flags <flags>`: the hidden components.
    Flags(Vec<&'static str>),
}

/// The lines the game adds under an item's name and lore.
const ADDITIONAL: &[&str] = &[
    "banner_patterns",
    "bees",
    "block_entity_data",
    "block_state",
    "bundle_contents",
    "charged_projectiles",
    "container",
    "container_loot",
    "firework_explosion",
    "fireworks",
    "instrument",
    "map_id",
    "painting/variant",
    "pot_decorations",
    "potion_contents",
    "tropical_fish/pattern",
    "written_book_content",
];

/// The names of Bukkit's item flags and the component each one hides.
const ITEM_FLAGS: &[(&str, &[&str])] = &[
    ("hide enchants", &["enchantments"]),
    ("hide attributes", &["attribute_modifiers"]),
    ("hide unbreakable", &["unbreakable"]),
    ("hide destroys", &["can_break"]),
    ("hide placed on", &["can_place_on"]),
    ("hide dye", &["dyed_color"]),
    ("hide armor trim", &["trim"]),
    ("hide stored enchants", &["stored_enchantments"]),
    ("hide additional tooltip", ADDITIONAL),
];

/// The item flags written at `toks[at..]` (`hide dye and hide_enchants`), with
/// the number of tokens read. Quoted names work too.
fn flag_list(toks: &[Tok], at: usize) -> (Vec<&'static str>, usize) {
    let mut out: Vec<&'static str> = Vec::new();
    let mut used = 0;
    loop {
        let start = at + used;
        let mut found = None;
        for (name, comps) in ITEM_FLAGS {
            let quoted = matches!(toks.get(start), Some(Tok::Str(s))
                if s.to_ascii_lowercase().replace('_', " ") == *name);
            let words: Vec<&str> = name.split(' ').collect();
            let plain = words
                .iter()
                .enumerate()
                .all(|(i, w)| matches!(toks.get(start + i), Some(t) if t.is_lit(w)));
            let joined = matches!(toks.get(start), Some(t) if t.is_lit(&name.replace(' ', "_")));
            let n = if quoted || joined {
                1
            } else if plain {
                words.len()
            } else {
                continue;
            };
            found = Some((comps, n));
            break;
        }
        let Some((comps, n)) = found else {
            break;
        };
        for c in *comps {
            if !out.contains(c) {
                out.push(c);
            }
        }
        used += n;
        // `and` or `,` before another flag.
        if matches!(toks.get(at + used), Some(t) if t.is_lit("and") || t.is_lit(","))
            && !flag_list(toks, at + used + 1).0.is_empty()
        {
            used += 1;
        } else {
            break;
        }
    }
    (out, used)
}

/// A tooltip or item flag change starting at `toks[at]` (`with` or `without`),
/// with the number of tokens read.
pub fn tooltip_op(toks: &[Tok], at: usize) -> Option<(TooltipOp, usize)> {
    let lit = |i: usize, w: &str| matches!(toks.get(i), Some(t) if t.is_lit(w));
    let hide = if lit(at, "without") {
        true
    } else if lit(at, "with") {
        false
    } else {
        return None;
    };
    let mut i = at + 1;
    let additional = lit(i, "additional");
    if additional || lit(i, "entire") {
        i += 1;
    }
    let tip = if lit(i, "tooltip") || lit(i, "tooltips") {
        Some(1)
    } else if lit(i, "tool") && (lit(i + 1, "tip") || lit(i + 1, "tips")) {
        Some(2)
    } else {
        None
    };
    if let Some(n) = tip {
        let op = if additional {
            TooltipOp::Additional { hide }
        } else {
            TooltipOp::Entire { hide }
        };
        return Some((op, i + n - at));
    }
    if hide {
        return None;
    }
    let mut i = at + 1;
    if lit(i, "all") {
        i += 1;
        if lit(i, "item") {
            i += 1;
        }
        // `with all flags hidden` is read by the caller.
        if !lit(i, "flags") || lit(i + 1, "hidden") {
            return None;
        }
        let all = ITEM_FLAGS.iter().flat_map(|(_, c)| c.iter().copied()).collect();
        return Some((TooltipOp::Flags(all), i + 1 - at));
    }
    if lit(i, "the") {
        i += 1;
    }
    if lit(i, "item") {
        i += 1;
    }
    if !lit(i, "flag") && !lit(i, "flags") {
        return None;
    }
    let (flags, n) = flag_list(toks, i + 1);
    (n > 0).then_some((TooltipOp::Flags(flags), i + 1 + n - at))
}

/// Could more words make `toks[at..]` a tooltip or flag change? The caller
/// tries longer and longer slices of a line, so it has to be told to go on.
pub fn tooltip_may_follow(toks: &[Tok], at: usize) -> bool {
    let lit = |i: usize, w: &str| matches!(toks.get(i), Some(t) if t.is_lit(w));
    if lit(at, "and") {
        // `hide dye and hide <more>`
        return toks.len() <= at + 4;
    }
    (lit(at, "with") || lit(at, "without"))
        && (toks.len() <= at + 5
            || ["the", "all", "item", "flag", "flags"]
                .iter()
                .any(|w| lit(at + 1, w)))
}

/// The `tooltip_display` settings Carve wrote on an item: whole tooltip hidden,
/// and the hidden components.
fn tooltip_state(meta: Option<&ItemMeta>) -> (bool, Vec<&'static str>) {
    let Some(s) = meta.and_then(|m| m.comps.iter().find(|(k, _)| k == "tooltip_display")) else {
        return (false, Vec::new());
    };
    let known = ITEM_FLAGS.iter().flat_map(|(_, c)| c.iter().copied());
    let mut hidden = Vec::new();
    for c in known {
        if s.1.contains(&format!("\"minecraft:{c}\"")) && !hidden.contains(&c) {
            hidden.push(c);
        }
    }
    (s.1.contains("hide_tooltip:true"), hidden)
}

/// The `give` text of a tooltip setting; `None` when nothing is hidden.
pub(crate) fn tooltip_text(entire: bool, hidden: &[impl AsRef<str>]) -> Option<String> {
    if !entire && hidden.is_empty() {
        return None;
    }
    let list: Vec<String> = hidden
        .iter()
        .map(|c| format!("\"minecraft:{}\"", c.as_ref()))
        .collect();
    Some(format!(
        "{{hide_tooltip:{entire},hidden_components:[{}]}}",
        list.join(",")
    ))
}

fn write_tooltip(m: &mut ItemMeta, entire: bool, hidden: &[&str]) {
    m.comps.retain(|(k, _)| k != "tooltip_display");
    if let Some(t) = tooltip_text(entire, hidden) {
        m.comps.push(("tooltip_display".to_string(), t));
    }
}

/// How the tooltip settings name a component of the server's list.
pub(crate) fn hidden_name(component: &'static str) -> &'static str {
    ITEM_FLAGS
        .iter()
        .flat_map(|(_, c)| c.iter().copied())
        .find(|c| c.replace('/', "_") == component.replace('/', "_"))
        .unwrap_or(component)
}

fn flag_named(name: &str) -> Option<&'static (&'static str, &'static [&'static str])> {
    let n = name.trim().to_ascii_lowercase().replace('_', " ");
    ITEM_FLAGS.iter().find(|(f, _)| *f == n)
}

/// `hide dye and hide enchants` as names, when that is all there is.
pub(crate) fn flag_names(toks: &[Tok]) -> Option<Vec<&'static str>> {
    let (comps, n) = flag_list(toks, 0);
    (n > 0 && n == toks.len()).then(|| {
        ITEM_FLAGS
            .iter()
            .filter(|(_, c)| c.iter().all(|c| comps.contains(c)))
            .map(|(f, _)| *f)
            .collect()
    })
}

/// The item flags an item has.
pub(crate) fn flags_of(m: Option<&ItemMeta>) -> Vec<&'static str> {
    let (_, hidden) = tooltip_state(m);
    ITEM_FLAGS
        .iter()
        .filter(|(_, c)| c.iter().all(|c| hidden.contains(c)))
        .map(|(f, _)| *f)
        .collect()
}

pub(crate) fn change_flags(
    m: &mut ItemMeta,
    how: crate::parity::Change,
    flags: &[Value],
) -> Result<(), String> {
    use crate::parity::Change;
    let (entire, mut hidden) = tooltip_state(Some(m));
    if matches!(how, Change::Set | Change::Reset) {
        hidden.clear();
    }
    for f in flags {
        let name = f.to_string();
        let (_, comps) = flag_named(&name).ok_or_else(|| format!("'{name}' is not an item flag"))?;
        hidden.retain(|c| !comps.contains(c));
        if how != Change::Remove {
            hidden.extend(*comps);
        }
    }
    write_tooltip(m, entire, &hidden);
    Ok(())
}

/// Apply tooltip changes to an item value. Anything else passes through.
pub fn with_tooltip(v: Value, ops: &[TooltipOp]) -> Value {
    let Value::Item { id, count, meta } = v else {
        return v;
    };
    let mut m = meta.map(|b| *b).unwrap_or_default();
    change_tooltip(&mut m, ops);
    Value::Item {
        id,
        count,
        meta: (!m.is_empty()).then(|| Box::new(m)),
    }
}

pub(crate) fn change_tooltip(m: &mut ItemMeta, ops: &[TooltipOp]) {
    let (mut entire, mut hidden) = tooltip_state(Some(m));
    for op in ops {
        match op {
            TooltipOp::Entire { hide } => entire = *hide,
            TooltipOp::Additional { hide: true } => {
                for c in ADDITIONAL {
                    if !hidden.contains(c) {
                        hidden.push(c);
                    }
                }
            }
            TooltipOp::Additional { hide: false } => hidden.retain(|c| !ADDITIONAL.contains(c)),
            TooltipOp::Flags(f) => {
                for c in f {
                    if !hidden.contains(c) {
                        hidden.push(c);
                    }
                }
            }
        }
    }
    write_tooltip(m, entire, &hidden);
}

/// Is the item's tooltip (or its additional lines) shown?
pub fn tooltip_shown(v: &Value, additional: bool) -> bool {
    let meta = match v {
        Value::Item { meta, .. } => meta.as_deref(),
        _ => None,
    };
    tooltip_seen(meta, additional)
}

pub(crate) fn tooltip_seen(meta: Option<&ItemMeta>, additional: bool) -> bool {
    let (entire, hidden) = tooltip_state(meta);
    !entire && !(additional && ADDITIONAL.iter().any(|c| hidden.contains(c)))
}

/// `hide [the] [entire] tooltip of {_item}` as `set {_item} to {_item} without
/// ... tooltip`. `None` when the item is not a variable.
pub fn rewrite_tooltip_effect(toks: &[Tok]) -> Option<Vec<Tok>> {
    let (first, rest) = toks.split_first()?;
    let without = if first.is_lit("hide") {
        true
    } else if first.is_lit("show") || first.is_lit("reveal") {
        false
    } else {
        return None;
    };
    let n = rest.len();
    let lit = |i: usize, w: &str| matches!(rest.get(i), Some(t) if t.is_lit(w));
    let tip_at = |i: usize| -> Option<(usize, usize)> {
        if lit(i, "tooltip") || lit(i, "tooltips") {
            Some((i, i + 1))
        } else if lit(i, "tool") && (lit(i + 1, "tip") || lit(i + 1, "tips")) {
            Some((i, i + 2))
        } else {
            None
        }
    };
    let (start, end) = (0..n).find_map(tip_at)?;
    let kind = if start > 0 && (lit(start - 1, "additional") || lit(start - 1, "entire")) {
        rest.get(start - 1).cloned()
    } else {
        None
    };
    let before = rest.get(..start - usize::from(kind.is_some()))?;
    let target = if end == n {
        // `<item>'s tooltip`
        match before {
            [t, Tok::Sym("'s")] | [t] => t,
            // Slots and equipment are `item_comps`'s.
            _ => return None,
        }
    } else {
        // `the tooltip of <item>`
        match rest.get(end..) {
            Some([of, t]) if of.is_lit("of") && before.iter().all(|t| t.is_lit("the")) => t,
            _ => return None,
        }
    };
    if !matches!(target, Tok::Var(_)) {
        return None;
    }
    let mut out = vec![
        Tok::Word("set".into()),
        target.clone(),
        Tok::Word("to".into()),
        target.clone(),
        Tok::Word(if without { "without" } else { "with" }.into()),
    ];
    out.extend(kind);
    out.push(Tok::Word("tooltip".into()));
    Some(out)
}

/// `with all flags hidden`: the item hides its enchantment, attribute and
/// similar tooltip lines.
pub fn hide_flags(v: Value) -> Value {
    let Value::Item { id, count, meta } = v else {
        return v;
    };
    let mut m = meta.map(|b| *b).unwrap_or_default();
    if !m.comps.iter().any(|(k, _)| k == "tooltip_display") {
        m.comps.push((
            "tooltip_display".to_string(),
            "{hidden_components:[\"minecraft:enchantments\",\"minecraft:attribute_modifiers\",\"minecraft:unbreakable\",\"minecraft:dyed_color\",\"minecraft:stored_enchantments\",\"minecraft:trim\",\"minecraft:can_break\",\"minecraft:can_place_on\"]}"
                .to_string(),
        ));
    }
    Value::Item {
        id,
        count,
        meta: Some(Box::new(m)),
    }
}

/// Build an item value with meta added to `base`. Non-items pass through unchanged.
/// An enchantment spec without a level gets level 1.
pub fn with_meta(base: Value, name: Option<String>, lore: Vec<String>, specs: &[String]) -> Value {
    let Value::Item { id, count, meta } = base else {
        return base;
    };
    let mut m = meta.map(|b| *b).unwrap_or_default();
    if name.is_some() {
        m.name = name;
    }
    m.lore.extend(lore);
    for s in specs {
        if let Some((e, l)) = split_spec(s) {
            m.enchant(&e, l.max(1));
        }
    }
    Value::Item {
        id,
        count,
        meta: (!m.is_empty()).then(|| Box::new(m)),
    }
}

/// Value of `name of`, `lore of`, ... for an item value.
pub fn info(what: ItemInfo, v: &Value) -> Value {
    match (what, v) {
        (ItemInfo::Amount, Value::Item { count, .. }) => Value::Num(f64::from(*count)),
        (ItemInfo::Amount, Value::List(l)) => Value::Num(l.len() as f64),
        (ItemInfo::Type, Value::Item { id, .. }) => Value::Item {
            id: id.clone(),
            count: 1,
            meta: None,
        },
        (ItemInfo::Name, Value::Item { meta, .. }) => match meta.as_ref().and_then(|m| m.name.clone()) {
            Some(n) => Value::Text(n),
            None => Value::None,
        },
        (ItemInfo::Lore, Value::Item { meta, .. }) => Value::List(
            meta.as_ref()
                .map(|m| m.lore.iter().cloned().map(Value::Text).collect())
                .unwrap_or_default(),
        ),
        (ItemInfo::Enchants, Value::Item { meta, .. }) => Value::List(
            meta.as_ref()
                .map(|m| {
                    m.enchants
                        .iter()
                        .map(|(k, l)| Value::Text(spec_text(k, *l)))
                        .collect()
                })
                .unwrap_or_default(),
        ),
        (ItemInfo::SupportedEnchants | ItemInfo::PreferredEnchants, Value::Item { id, .. }) => Value::List(
            crate::data::enchant_items::ENCHANT_ITEMS
                .iter()
                .filter(|(_, supported, preferred)| {
                    let on = if what == ItemInfo::SupportedEnchants {
                        supported
                    } else {
                        preferred
                    };
                    on.contains(&id.as_str())
                })
                .map(|(e, ..)| Value::Text(spec_text(e, 0)))
                .collect(),
        ),
        (
            ItemInfo::Lore | ItemInfo::Enchants | ItemInfo::SupportedEnchants | ItemInfo::PreferredEnchants,
            _,
        ) => Value::List(Vec::new()),
        _ => Value::None,
    }
}

/// `item is enchanted [with spec]`. A spec without a level matches any level. A spec with a
/// level matches that level or higher.
pub fn has_enchant(v: &Value, spec: Option<&str>) -> bool {
    let Value::Item { meta, .. } = v else {
        return false;
    };
    let Some(m) = meta else {
        return false;
    };
    let Some(spec) = spec else {
        return !m.enchants.is_empty();
    };
    match split_spec(spec) {
        Some((id, 0)) => m.level_of(&id) > 0,
        Some((id, l)) => m.level_of(&id) >= l,
        None => false,
    }
}

/// `sharpness 5`, as `enchantments of` and enchantment expressions print it.
pub fn spec_text(id: &str, level: u32) -> String {
    if level == 0 {
        id.replace('_', " ")
    } else {
        format!("{} {level}", id.replace('_', " "))
    }
}
