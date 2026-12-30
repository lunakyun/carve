//! Equippable component values (Skript's equippable syntax): the component of
//! an item as a value, its parts, and writing it back onto items.
//!
//! On an item the component is kept in the item's meta as `equippable` (JSON,
//! which is also valid SNBT), and goes to the server as component bytes.

use serde_json::{Map, Value as Json, json};

use crate::compile::{Cond, Effect};
use crate::data::equip_defaults::{ENTITY_IDS, EQUIP_DEFAULTS, SOUND_IDS};
use crate::engine::{Engine, Exec};
use crate::expr::{Env, Expr, Prop, VarRef, parse_expr};
use crate::host::Host;
use crate::item_meta::ItemMeta;
use crate::lexer::Tok;
use crate::potions_particles_queues::Obj;
use crate::vals::VFx;
use crate::value::Value;

/// The key in [`ItemMeta::comps`].
pub const KEY: &str = "equippable";

/// Slot names by the game's slot index.
const SLOTS: [&str; 8] = [
    "mainhand", "feet", "legs", "chest", "head", "offhand", "body", "saddle",
];

/// Flag bits, the same as `data/equippable.rs`.
pub const DISPENSABLE: u8 = 1;
pub const SWAPPABLE: u8 = 2;
pub const DAMAGE_ON_HURT: u8 = 4;
pub const EQUIP_ON_INTERACT: u8 = 8;
pub const SHEARABLE: u8 = 16;

const DEFAULT_EQUIP_SOUND: &str = "minecraft:item.armor.equip_generic";
const DEFAULT_SHEAR_SOUND: &str = "minecraft:item.shears.snip";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Equip {
    /// Index into [`SLOTS`].
    pub slot: u8,
    pub equip_sound: Option<String>,
    pub model: Option<String>,
    pub overlay: Option<String>,
    /// Entity type ids (`minecraft:zombie`), or one `#tag`. `None`: any.
    pub entities: Option<Vec<String>>,
    pub flags: u8,
    pub shear_sound: Option<String>,
}

impl Equip {
    /// What `a blank equippable component` is.
    pub fn blank() -> Equip {
        Equip {
            slot: 4,
            equip_sound: Some(DEFAULT_EQUIP_SOUND.into()),
            model: None,
            overlay: None,
            entities: None,
            flags: DISPENSABLE | SWAPPABLE | DAMAGE_ON_HURT,
            shear_sound: Some(DEFAULT_SHEAR_SOUND.into()),
        }
    }

    /// The component a vanilla item has by itself.
    pub fn default_of(id: &str) -> Option<Equip> {
        let i = EQUIP_DEFAULTS.binary_search_by_key(&id, |r| r.0).ok()?;
        let (_, slot, flags, equip, model, overlay, entities) = *EQUIP_DEFAULTS.get(i)?;
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Some(Equip {
            slot,
            flags,
            equip_sound: some(equip),
            model: some(model),
            overlay: some(overlay),
            entities: (!entities.is_empty()).then(|| entities.split(' ').map(str::to_string).collect()),
            shear_sound: Some(DEFAULT_SHEAR_SOUND.into()),
        })
    }

    pub fn slot_name(&self) -> &'static str {
        SLOTS.get(usize::from(self.slot)).copied().unwrap_or("head")
    }

    pub fn to_text(&self) -> String {
        let mut o = Map::new();
        o.insert("slot".into(), json!(self.slot_name()));
        let text = [
            ("equip_sound", &self.equip_sound),
            ("asset_id", &self.model),
            ("camera_overlay", &self.overlay),
            ("shearing_sound", &self.shear_sound),
        ];
        for (k, v) in text {
            if let Some(v) = v {
                o.insert(k.into(), json!(v));
            }
        }
        if let Some(e) = &self.entities {
            match e.as_slice() {
                [tag] if tag.starts_with('#') => o.insert("allowed_entities".into(), json!(tag)),
                _ => o.insert("allowed_entities".into(), json!(e)),
            };
        }
        for (k, bit) in FLAG_KEYS {
            o.insert((*k).into(), json!(self.flags & bit != 0));
        }
        Json::Object(o).to_string()
    }

    pub fn from_text(text: &str) -> Option<Equip> {
        let j: Json = serde_json::from_str(text).ok()?;
        let s = |k: &str| j.get(k).and_then(Json::as_str).map(str::to_string);
        let slot = s("slot")?;
        let mut flags = 0;
        for (k, bit) in FLAG_KEYS {
            if j.get(*k).and_then(Json::as_bool).unwrap_or(false) {
                flags |= bit;
            }
        }
        let entities = match j.get("allowed_entities") {
            Some(Json::String(t)) => Some(vec![t.clone()]),
            Some(Json::Array(a)) => Some(a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()),
            _ => None,
        };
        Some(Equip {
            slot: SLOTS.iter().position(|n| *n == slot)? as u8,
            equip_sound: s("equip_sound"),
            model: s("asset_id"),
            overlay: s("camera_overlay"),
            entities,
            flags,
            shear_sound: s("shearing_sound"),
        })
    }

    /// The component as the server's codec reads it
    /// (`pumpkin-protocol/src/codec/data_component.rs`).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        put_varint(&mut b, u32::from(self.slot));
        put_sound(&mut b, self.equip_sound.as_deref());
        put_opt_str(&mut b, self.model.as_deref());
        put_opt_str(&mut b, self.overlay.as_deref());
        match &self.entities {
            None => b.push(0),
            Some(e) => {
                b.push(1);
                match e.as_slice() {
                    [tag] if tag.starts_with('#') => {
                        put_varint(&mut b, 0);
                        put_str(&mut b, tag.trim_start_matches('#'));
                    }
                    _ => {
                        let ids: Vec<u32> = e.iter().filter_map(|n| entity_id(n)).collect();
                        put_varint(&mut b, ids.len() as u32 + 1);
                        for id in ids {
                            put_varint(&mut b, id);
                        }
                    }
                }
            }
        }
        for bit in [
            DISPENSABLE,
            SWAPPABLE,
            DAMAGE_ON_HURT,
            EQUIP_ON_INTERACT,
            SHEARABLE,
        ] {
            b.push(u8::from(self.flags & bit != 0));
        }
        put_sound(&mut b, self.shear_sound.as_deref());
        b
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Equip> {
        let mut r = Reader(bytes);
        let slot = u8::try_from(r.varint()?)
            .ok()
            .filter(|s| usize::from(*s) < SLOTS.len())?;
        let equip_sound = r.sound()?;
        let model = r.opt_str()?;
        let overlay = r.opt_str()?;
        let entities = if r.byte()? == 0 {
            None
        } else {
            match r.varint()? {
                0 => Some(vec![format!("#{}", r.str()?)]),
                n => {
                    let mut all = Vec::new();
                    for _ in 1..n.min(1024) {
                        let id = r.varint()? as usize;
                        all.push(format!("minecraft:{}", ENTITY_IDS.get(id)?));
                    }
                    Some(all)
                }
            }
        };
        let mut flags = 0;
        for bit in [
            DISPENSABLE,
            SWAPPABLE,
            DAMAGE_ON_HURT,
            EQUIP_ON_INTERACT,
            SHEARABLE,
        ] {
            if r.byte()? != 0 {
                flags |= bit;
            }
        }
        let shear_sound = r.sound()?;
        Some(Equip {
            slot,
            equip_sound,
            model,
            overlay,
            entities,
            flags,
            shear_sound,
        })
    }
}

const FLAG_KEYS: &[(&str, u8)] = &[
    ("dispensable", DISPENSABLE),
    ("swappable", SWAPPABLE),
    ("damage_on_hurt", DAMAGE_ON_HURT),
    ("equip_on_interact", EQUIP_ON_INTERACT),
    ("can_be_sheared", SHEARABLE),
];

fn put_varint(out: &mut Vec<u8>, mut n: u32) {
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

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_varint(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn put_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    out.push(u8::from(s.is_some()));
    if let Some(s) = s {
        put_str(out, s);
    }
}

/// An optional sound, written inline by name.
fn put_sound(out: &mut Vec<u8>, name: Option<&str>) {
    out.push(u8::from(name.is_some()));
    if let Some(name) = name {
        put_varint(out, 0);
        put_str(out, name);
        out.push(0); // no fixed range
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*b)
    }

    fn varint(&mut self) -> Option<u32> {
        let mut n = 0u32;
        for shift in 0..5 {
            let b = self.byte()?;
            n |= u32::from(b & 0x7f) << (7 * shift);
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    fn str(&mut self) -> Option<String> {
        let n = self.varint()? as usize;
        let s = self.0.get(..n)?;
        self.0 = self.0.get(n..)?;
        String::from_utf8(s.to_vec()).ok()
    }

    fn opt_str(&mut self) -> Option<Option<String>> {
        if self.byte()? == 0 {
            return Some(None);
        }
        self.str().map(Some)
    }

    fn sound(&mut self) -> Option<Option<String>> {
        if self.byte()? == 0 {
            return Some(None);
        }
        let id = self.varint()? as usize;
        if id > 0 {
            return Some(SOUND_IDS.get(id - 1).map(|n| format!("minecraft:{n}")));
        }
        let name = self.str()?;
        if self.byte()? != 0 {
            for _ in 0..4 {
                self.byte()?;
            }
        }
        Some(Some(name))
    }
}

fn entity_id(name: &str) -> Option<u32> {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    ENTITY_IDS.iter().position(|e| *e == n).map(|i| i as u32)
}

/// The component an item value has: its own, else the item type's.
pub fn of_item(id: &str, meta: Option<&ItemMeta>) -> Option<Equip> {
    meta.and_then(|m| m.comps.iter().find(|(k, _)| k == KEY))
        .and_then(|(_, v)| Equip::from_text(v))
        .or_else(|| Equip::default_of(id))
}

/// The item with this component.
pub fn put_on(item: &Value, e: &Equip) -> Option<Value> {
    let Value::Item { id, count, meta } = item else {
        return None;
    };
    let mut m = meta.clone().unwrap_or_default();
    m.comps.retain(|(k, _)| k != KEY);
    m.comps.push((KEY.into(), e.to_text()));
    Some(Value::Item {
        id: id.clone(),
        count: *count,
        meta: Some(m),
    })
}

pub fn value(e: Equip) -> Value {
    Value::Obj(Box::new(Obj::Equip(Box::new(e))))
}

/// The component of a component value or an item value.
pub fn component(v: &Value) -> Option<Equip> {
    match v {
        Value::Obj(o) => match o.as_ref() {
            Obj::Equip(e) => Some(e.as_ref().clone()),
            _ => None,
        },
        Value::Item { id, meta, .. } => of_item(id, meta.as_deref()),
        _ => None,
    }
}

// ---- syntax ----------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Overlay,
    Entities,
    EquipSound,
    Model,
    ShearSound,
    Slot,
}

/// Every way to write a part, as words.
pub const PARTS: &[(&[&str], Part)] = &[
    (&["camera", "overlay"], Part::Overlay),
    (&["allowed", "entities"], Part::Entities),
    (&["equip", "sound"], Part::EquipSound),
    (&["equipped", "model", "key"], Part::Model),
    (&["equipped", "model", "id"], Part::Model),
    (&["equipped", "asset", "key"], Part::Model),
    (&["equipped", "asset", "id"], Part::Model),
    (&["shear", "sound"], Part::ShearSound),
    (&["sheared", "sound"], Part::ShearSound),
    (&["sheared", "off", "sound"], Part::ShearSound),
    (&["equipment", "slot"], Part::Slot),
];

/// The part named at `toks[i]`, and how many tokens its name takes.
pub fn part_at(toks: &[Tok], i: usize) -> Option<(Part, usize)> {
    PARTS
        .iter()
        .find(|(words, _)| {
            words
                .iter()
                .enumerate()
                .all(|(k, w)| toks.get(i + k).is_some_and(|t| t.is_lit(w)))
        })
        .map(|(words, p)| (*p, words.len()))
}

/// Where a component that is changed lives.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// A variable holding a component or an item.
    Var(VarRef),
    /// `player's tool`: the player.
    Held(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum EqExpr {
    /// `equippable component of x`, `item component copy of x`.
    Of(Expr),
    /// `a blank equippable component`.
    Blank,
    Part(Part, Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// `allowed entities` takes several values (`a, b and c`).
    Set(Part, Vec<Expr>),
    Reset(Part),
    Flag(u8, bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum EqFx {
    Change(Place, Change),
    /// `set equippable component of x to y`.
    Assign(Place, Expr),
}

fn is(t: Option<&Tok>, w: &str) -> bool {
    t.is_some_and(|t| t.is_lit(w))
}

/// Skip `[the] equippable component[s] of`.
fn skip_of(toks: &[Tok]) -> &[Tok] {
    let t = match toks.first() {
        Some(t) if t.is_lit("the") => toks.get(1..).unwrap_or_default(),
        _ => toks,
    };
    if is(t.first(), "equippable") && is(t.get(2), "of") {
        t.get(3..).unwrap_or_default()
    } else {
        t
    }
}

fn place(toks: &[Tok], env: &Env) -> Option<Place> {
    match skip_of(toks) {
        [Tok::Var(v)] => crate::expr::parse_varref(v, env)
            .ok()
            .filter(|v| !v.list)
            .map(Place::Var),
        rest if !rest.is_empty() => match parse_expr(rest, env).ok()? {
            Expr::Prop(Prop::Tool, who) => Some(Place::Held(*who)),
            _ => None,
        },
        _ => None,
    }
}

fn fx(f: EqFx) -> Result<Option<Effect>, String> {
    Ok(Some(Effect::Vals(Box::new(VFx::Equip(f)))))
}

/// The flag phrases after the place: `lose durability ...`, `be dispensed` ...
fn flag_phrase(words: &str) -> Option<u8> {
    let w = words
        .trim_start_matches("to ")
        .trim_end_matches(" on right click")
        .trim_end_matches(" when right clicked");
    Some(match w {
        "be dispensed" | "being dispensed" | "dispensable" => DISPENSABLE,
        "be equipped on entities"
        | "be equipped onto entities"
        | "being equipped on entities"
        | "being equipped onto entities"
        | "equippable on entities"
        | "equippable onto entities" => EQUIP_ON_INTERACT,
        "be sheared off"
        | "be sheared off of entities"
        | "being sheared off"
        | "being sheared off of entities" => SHEARABLE,
        "swap equipment" | "swapping equipment" => SWAPPABLE,
        w => {
            let w = w
                .strip_prefix("lose durability")
                .or_else(|| w.strip_prefix("be damaged"))
                .or_else(|| w.strip_prefix("being damaged"))?;
            let w = w.trim_start();
            let ok = matches!(w, "on injury" | "on wearer's injury" | "on wearer 's injury")
                || w.starts_with("when ") && ["hurt", "injured", "damaged"].iter().any(|e| w.ends_with(e));
            return ok.then_some(DAMAGE_ON_HURT);
        }
    })
}

fn words(toks: &[Tok]) -> Option<String> {
    let w: Option<Vec<String>> = toks
        .iter()
        .map(|t| match t {
            Tok::Word(w) => Some(w.to_ascii_lowercase()),
            Tok::Sym("'s") => Some("'s".into()),
            _ => None,
        })
        .collect();
    Some(w?.join(" "))
}

/// `allow x to be dispensed`, `make x not swap equipment`, `prevent x from ...`.
fn parse_flag(toks: &[Tok], env: &Env) -> Option<EqFx> {
    let head = match toks.first()? {
        t if t.is_lit("allow") || t.is_lit("force") => Some(true),
        t if t.is_lit("make") || t.is_lit("let") => Some(true),
        t if t.is_lit("block") || t.is_lit("prevent") || t.is_lit("disallow") => Some(false),
        _ => None,
    }?;
    // The place ends where the first phrase that reads as a flag starts.
    for split in 2..toks.len() {
        let mut rest = toks.get(split..)?;
        let mut target = toks.get(1..split)?;
        let mut on = head;
        if is(rest.first(), "not") {
            on = false;
            rest = rest.get(1..)?;
        } else if is(rest.first(), "from") {
            rest = rest.get(1..)?;
        }
        if is(target.last(), "not") {
            on = false;
            target = target.get(..target.len() - 1)?;
        }
        let Some(flag) = words(rest).as_deref().and_then(flag_phrase) else {
            continue;
        };
        let target = place(target, env)?;
        return Some(EqFx::Change(target, Change::Flag(flag, on)));
    }
    None
}

pub fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    if let Some(f) = parse_flag(toks, env) {
        return fx(f);
    }
    let set = is(toks.first(), "set");
    if !set && !is(toks.first(), "reset") && !is(toks.first(), "clear") && !is(toks.first(), "delete") {
        return Ok(None);
    }
    let i = 1 + usize::from(is(toks.get(1), "the"));
    let end = if set {
        match toks.iter().rposition(|t| t.is_lit("to")) {
            Some(p) => p,
            None => return Ok(None),
        }
    } else {
        toks.len()
    };
    let value = || parse_expr(toks.get(end + 1..).unwrap_or_default(), env);
    // `set equippable component of x to y`
    if set && is(toks.get(i), "equippable") && is(toks.get(i + 2), "of") {
        let Some(p) = place(toks.get(i..end).unwrap_or_default(), env) else {
            return Ok(None);
        };
        return fx(EqFx::Assign(p, value()?));
    }
    // `<part> of <place>` or `<place>'s <part>`
    let (part, target) = match part_at(toks, i) {
        Some((part, n)) if is(toks.get(i + n), "of") => (part, toks.get(i + n + 1..end)),
        _ => {
            let found = (i..end).rev().find_map(|k| {
                let (part, n) = part_at(toks, k + 1)?;
                (is(toks.get(k), "'s") && k + 1 + n == end).then_some((part, k))
            });
            match found {
                Some((part, k)) => (part, toks.get(i..k)),
                None => return Ok(None),
            }
        }
    };
    let Some(p) = target.and_then(|t| place(t, env)) else {
        return Ok(None);
    };
    let change = if set {
        let rest = toks.get(end + 1..).unwrap_or_default();
        let values: Result<Vec<Expr>, String> = if part == Part::Entities {
            rest.split(|t| t.is_lit("and") || t.is_lit(","))
                .filter(|s| !s.is_empty())
                .map(|s| parse_expr(s, env))
                .collect()
        } else {
            parse_expr(rest, env).map(|e| vec![e])
        };
        Change::Set(part, values?)
    } else {
        Change::Reset(part)
    };
    fx(EqFx::Change(p, change))
}

pub fn parse_cond(_toks: &[Tok], _env: &Env) -> Option<Cond> {
    None
}

/// Lines of a `set {_c} to a blank equippable component:` section.
pub(crate) fn section(cx: &mut crate::compile::Cx, l: &crate::blocks::Line) -> bool {
    let head = l.head().trim_end_matches(':').trim();
    let lower = head.to_ascii_lowercase();
    if !lower.starts_with("set {")
        || !(lower.ends_with(" blank equippable component") || lower.ends_with(" empty equippable component"))
    {
        return false;
    }
    let Some(var) = head.find('{').and_then(|a| {
        let end = head.find("} to ")?;
        head.get(a..=end)
    }) else {
        return false;
    };
    cx.effect(l.num, head);
    let body: Vec<crate::blocks::Line> = l
        .children
        .iter()
        .map(|c| crate::blocks::Line {
            num: c.num,
            text: body_line(&c.text, var),
            children: c.children.clone(),
        })
        .collect();
    cx.block(&body);
    true
}

/// `set the equip sound to "x"` -> `set the equip sound of {_c} to "x"`, and
/// `allow to be dispensed` style lines that name no component are left alone.
pub fn body_line(text: &str, var: &str) -> String {
    let lower = text.to_ascii_lowercase();
    for (words, _) in PARTS {
        let name = words.join(" ");
        for start in ["set the ", "set "] {
            let head = format!("{start}{name} to ");
            if lower.starts_with(&head)
                && let Some(rest) = text.get(head.len()..)
            {
                return format!("set {name} of {var} to {rest}");
            }
        }
    }
    text.to_string()
}

// ---- evaluation --------------------------------------------------------------

fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::None => None,
        v => Some(v.to_string()).filter(|s| !s.is_empty()),
    }
}

fn sound_id(v: &Value) -> Result<Option<String>, String> {
    let Some(s) = text_of(v) else { return Ok(None) };
    let id = s.trim().to_ascii_lowercase();
    if crate::sounds::classify(&id) == crate::sounds::SoundKind::Unknown {
        return Err(format!("'{s}' is not a sound id"));
    }
    Ok(Some(crate::sounds::namespaced(&id)))
}

fn entity_list(v: &Value) -> Result<Option<Vec<String>>, String> {
    let all = match v {
        Value::None => return Ok(None),
        Value::List(l) => l.clone(),
        v => vec![v.clone()],
    };
    let mut out = Vec::new();
    for v in all {
        let name = match &v {
            Value::Entity(e) => e.kind.clone(),
            v => v.to_string(),
        };
        let n = name.trim().to_ascii_lowercase().replace(' ', "_");
        let n = n.strip_prefix("minecraft:").unwrap_or(&n);
        // `zombies`, `a skeleton`
        let n = n
            .strip_prefix("a_")
            .or_else(|| n.strip_prefix("an_"))
            .unwrap_or(n);
        let known = [Some(n), n.strip_suffix('s')]
            .into_iter()
            .flatten()
            .find(|n| entity_id(n).is_some());
        match known {
            Some(n) => out.push(format!("minecraft:{n}")),
            None => return Err(format!("'{name}' is not an entity type")),
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

fn slot_index(v: &Value) -> Result<u8, String> {
    let name = v
        .to_string()
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_', '-'], "");
    let name = name.strip_suffix("slot").unwrap_or(&name);
    Ok(match name {
        "hand" | "mainhand" => 0,
        "boots" | "feet" => 1,
        "leggings" | "legs" => 2,
        "chestplate" | "chest" => 3,
        "helmet" | "head" => 4,
        "offhand" => 5,
        "body" => 6,
        "saddle" => 7,
        _ => return Err(format!("'{v}' is not an equipment slot")),
    })
}

fn read_part(e: &Equip, part: Part) -> Value {
    let text = |t: &Option<String>| t.clone().map_or(Value::None, Value::Text);
    match part {
        Part::Overlay => text(&e.overlay),
        Part::Model => text(&e.model),
        Part::EquipSound => text(&e.equip_sound),
        Part::ShearSound => text(&e.shear_sound),
        Part::Entities => Value::List(
            e.entities
                .iter()
                .flatten()
                .map(|n| Value::Text(n.strip_prefix("minecraft:").unwrap_or(n).to_string()))
                .collect(),
        ),
        Part::Slot => Value::Text(e.slot_name().to_string()),
    }
}

/// Apply a change; `base` is what `reset` goes back to.
pub fn apply(e: &mut Equip, part: Part, v: Option<&Value>, base: &Equip) -> Result<(), String> {
    let Some(v) = v else {
        match part {
            Part::Overlay => e.overlay = base.overlay.clone(),
            Part::Model => e.model = base.model.clone(),
            Part::EquipSound => e.equip_sound = base.equip_sound.clone(),
            Part::ShearSound => e.shear_sound = base.shear_sound.clone(),
            Part::Entities => e.entities = base.entities.clone(),
            Part::Slot => e.slot = base.slot,
        }
        return Ok(());
    };
    match part {
        Part::Overlay => e.overlay = text_of(v),
        Part::Model => e.model = text_of(v),
        Part::EquipSound => e.equip_sound = sound_id(v)?,
        Part::ShearSound => e.shear_sound = sound_id(v)?,
        Part::Entities => e.entities = entity_list(v)?,
        Part::Slot => e.slot = slot_index(v)?,
    }
    Ok(())
}

impl Engine {
    pub(crate) fn equip_eval(
        &mut self,
        q: &EqExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match q {
            EqExpr::Blank => value(Equip::blank()),
            EqExpr::Of(e) => {
                let v = self.eval(e, ex, host)?;
                component(&v).map_or(Value::None, value)
            }
            EqExpr::Part(part, of) => {
                let v = self.eval(of, ex, host)?;
                component(&v).map_or(Value::None, |e| read_part(&e, *part))
            }
        })
    }

    pub(crate) fn equip_effect(
        &mut self,
        f: &EqFx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let (place, change, new) = match f {
            EqFx::Change(p, c) => (p, Some(c), None),
            EqFx::Assign(p, e) => {
                let v = self.eval(e, ex, host)?;
                let e = component(&v)
                    .ok_or_else(|| format!("{} is not an equippable component", v.type_name()))?;
                (p, None, Some(e))
            }
        };
        let part_value = match change {
            Some(Change::Set(_, all)) => {
                let mut got = Vec::new();
                for e in all {
                    match self.eval(e, ex, host)? {
                        Value::List(l) => got.extend(l),
                        v => got.push(v),
                    }
                }
                Some(if got.len() == 1 {
                    got.remove(0)
                } else {
                    Value::List(got)
                })
            }
            _ => None,
        };
        // The new component from the old one; `base` is what reset goes to.
        let edit = |old: Option<Equip>, base: Option<Equip>| -> Result<Equip, String> {
            let base = base.unwrap_or_else(Equip::blank);
            let mut e = old.unwrap_or_else(Equip::blank);
            match change {
                Some(Change::Set(part, _)) => apply(&mut e, *part, part_value.as_ref(), &base)?,
                Some(Change::Reset(part)) => apply(&mut e, *part, None, &base)?,
                Some(Change::Flag(bit, on)) => {
                    e.flags = if *on { e.flags | bit } else { e.flags & !bit };
                }
                None => {
                    if let Some(n) = &new {
                        e = n.clone();
                    }
                }
            }
            Ok(e)
        };
        match place {
            Place::Var(var) => {
                let k = self.key(var, ex, host)?;
                let cur = self.eval(&Expr::Var(var.clone()), ex, host)?;
                let out = match &cur {
                    Value::Item { id, meta, .. } => {
                        let e = edit(of_item(id, meta.as_deref()), Equip::default_of(id))?;
                        put_on(&cur, &e).unwrap_or(Value::None)
                    }
                    v => {
                        let Some(old) = component(v) else {
                            return Err("that variable holds no item or equippable component".into());
                        };
                        value(edit(Some(old), None)?)
                    }
                };
                self.store(var.local, &k, out, ex, host);
            }
            Place::Held(who) => {
                let item = self.eval(&Expr::Prop(Prop::Tool, Box::new(who.clone())), ex, host)?;
                let Value::Item { id, meta, .. } = &item else {
                    return Ok(());
                };
                if id == "air" {
                    return Ok(());
                }
                let e = edit(of_item(id, meta.as_deref()), Equip::default_of(id))?;
                let Some(Value::Item { meta: Some(m), .. }) = put_on(&item, &e) else {
                    return Ok(());
                };
                let who = self.eval(who, ex, host)?;
                if let Value::Player(p) = who {
                    host.set_held_item_meta(&p, &m);
                }
            }
        }
        Ok(())
    }
}
