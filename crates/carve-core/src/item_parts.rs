//! The parts of an item value that live in its components: model data, item
//! flags, item model, maximum durability, potion effects and the owner of a
//! head. Each part has its `give` text, its network bytes, a reader and the
//! changes scripts can make.

use crate::data::item_uses::{MAX_DAMAGE, POTIONS};
use crate::item_meta::ItemMeta;
use crate::parity::Change;
use crate::potions_particles_queues::{INFINITE, Obj, PotionVal, potion_of};
use crate::skbee_nbt::{Compound, Tag};
use crate::value::Value;

pub const MODEL_DATA: &str = "custom_model_data";
pub const TOOLTIP: &str = "tooltip_display";
pub const ITEM_MODEL: &str = "item_model";
pub const MAX_DAMAGE_KEY: &str = "max_damage";
pub const POTION: &str = "potion_contents";
pub const PROFILE: &str = "profile";
pub const GLINT: &str = "enchantment_glint_override";
const UNBREAKABLE: &str = "unbreakable";
/// The most entries any list in these components may have.
const MAX_LIST: usize = 256;
const MAX_TEXT: usize = 32767;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    /// The first float, the whole component in older versions.
    Int,
    Floats,
    Flags,
    Strings,
    Colors,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Model(ModelKind),
    Flags,
    ItemModel,
    MaxDurability,
    Unbreakable,
    Effects,
    Effect(&'static str),
    Owner,
    Texture,
    /// Is the tooltip (true: its additional lines) shown?
    Tooltip(bool),
}

impl Part {
    /// Does it hold several values?
    pub fn is_list(self) -> bool {
        match self {
            Part::Model(k) => k != ModelKind::Int,
            Part::Flags | Part::Effects => true,
            _ => false,
        }
    }
}

// ------------------------------------------------------------------- bytes

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn varint(&mut self, n: u32) {
        let mut n = n;
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            self.0.push(if n == 0 { b } else { b | 0x80 });
            if n == 0 {
                return;
            }
        }
    }

    fn count(&mut self, n: usize) {
        self.varint(u32::try_from(n).unwrap_or(0));
    }

    fn bool(&mut self, b: bool) {
        self.0.push(u8::from(b));
    }

    fn i32(&mut self, n: i32) {
        self.0.extend_from_slice(&n.to_be_bytes());
    }

    fn text(&mut self, s: &str) {
        self.count(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }

    fn maybe_text(&mut self, s: Option<&str>) {
        self.bool(s.is_some());
        if let Some(s) = s {
            self.text(s);
        }
    }
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn varint(&mut self) -> Option<u32> {
        let mut n = 0u32;
        for shift in 0..5 {
            let [b] = self.take()?;
            n |= u32::from(b & 0x7f) << (7 * shift);
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    fn count(&mut self) -> Option<usize> {
        self.varint().map(|n| n as usize).filter(|n| *n <= MAX_LIST)
    }

    fn bool(&mut self) -> Option<bool> {
        self.take::<1>().map(|[b]| b != 0)
    }

    fn i32(&mut self) -> Option<i32> {
        self.take().map(i32::from_be_bytes)
    }

    fn text(&mut self) -> Option<String> {
        let n = self.varint()? as usize;
        if n > MAX_TEXT || n > self.0.len() {
            return None;
        }
        let (s, rest) = self.0.split_at(n);
        self.0 = rest;
        String::from_utf8(s.to_vec()).ok()
    }

    fn maybe_text(&mut self) -> Option<Option<String>> {
        if self.bool()? {
            self.text().map(Some)
        } else {
            Some(None)
        }
    }

    fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.count()?;
        (0..n).map(|_| one(self)).collect()
    }
}

fn number(t: &Tag) -> Option<f64> {
    Some(match t {
        Tag::Byte(n) => f64::from(*n),
        Tag::Short(n) => f64::from(*n),
        Tag::Int(n) => f64::from(*n),
        Tag::Long(n) => *n as f64,
        Tag::Float(n) => f64::from(*n),
        Tag::Double(n) => *n,
        _ => return None,
    })
}

fn list_of<'a>(c: &'a Compound, key: &str) -> &'a [Tag] {
    match c.get(key) {
        Some(Tag::List(l)) => l,
        _ => &[],
    }
}

fn text_of<'a>(c: &'a Compound, key: &str) -> Option<&'a str> {
    match c.get(key) {
        Some(Tag::Str(s)) => Some(s),
        _ => None,
    }
}

fn flag_of(c: &Compound, key: &str, or: bool) -> bool {
    c.get(key).and_then(number).map_or(or, |n| n != 0.0)
}

fn quoted(s: &str) -> String {
    Tag::Str(s.to_string()).to_snbt()
}

// -------------------------------------------------------------- model data

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub floats: Vec<f32>,
    pub flags: Vec<bool>,
    pub strings: Vec<String>,
    pub colors: Vec<i32>,
}

impl Model {
    fn parse(text: &str) -> Option<Model> {
        let c = Compound::parse(text).ok()?;
        Some(Model {
            floats: list_of(&c, "floats")
                .iter()
                .filter_map(number)
                .map(|n| n as f32)
                .collect(),
            flags: list_of(&c, "flags")
                .iter()
                .filter_map(number)
                .map(|n| n != 0.0)
                .collect(),
            strings: list_of(&c, "strings")
                .iter()
                .filter_map(|t| match t {
                    Tag::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            colors: list_of(&c, "colors")
                .iter()
                .filter_map(number)
                .map(|n| n as i32)
                .collect(),
        })
    }

    fn text(&self) -> Option<String> {
        let mut parts = Vec::new();
        let mut part = |name: &str, all: Vec<String>| {
            if !all.is_empty() {
                parts.push(format!("{name}:[{}]", all.join(",")));
            }
        };
        part("floats", self.floats.iter().map(|f| format!("{f}f")).collect());
        part("flags", self.flags.iter().map(ToString::to_string).collect());
        part("strings", self.strings.iter().map(|s| quoted(s)).collect());
        part("colors", self.colors.iter().map(ToString::to_string).collect());
        (!parts.is_empty()).then(|| format!("{{{}}}", parts.join(",")))
    }

    fn bytes(&self) -> Vec<u8> {
        let mut o = Out::default();
        o.count(self.floats.len());
        for f in &self.floats {
            o.0.extend_from_slice(&f.to_be_bytes());
        }
        o.count(self.flags.len());
        for f in &self.flags {
            o.bool(*f);
        }
        o.count(self.strings.len());
        for s in &self.strings {
            o.text(s);
        }
        o.count(self.colors.len());
        for c in &self.colors {
            o.i32(*c);
        }
        o.0
    }

    fn from_bytes(b: &[u8]) -> Option<Model> {
        let mut i = In(b);
        Some(Model {
            floats: i.list(|i| i.take().map(f32::from_be_bytes))?,
            flags: i.list(In::bool)?,
            strings: i.list(In::text)?,
            colors: i.list(In::i32)?,
        })
    }

    fn values(&self, kind: ModelKind) -> Vec<Value> {
        let floats = || self.floats.iter().map(|f| Value::Num(f64::from(*f)));
        let flags = || self.flags.iter().map(|f| Value::Bool(*f));
        let strings = || self.strings.iter().cloned().map(Value::Text);
        let colors = || {
            self.colors.iter().map(|c| {
                let [_, r, g, b] = c.to_be_bytes();
                Value::Color { r, g, b }
            })
        };
        match kind {
            ModelKind::Int => floats().take(1).collect(),
            ModelKind::Floats => floats().collect(),
            ModelKind::Flags => flags().collect(),
            ModelKind::Strings => strings().collect(),
            ModelKind::Colors => colors().collect(),
            ModelKind::All => floats().chain(flags()).chain(strings()).chain(colors()).collect(),
        }
    }

    fn clear(&mut self, kind: ModelKind) {
        match kind {
            ModelKind::Int | ModelKind::All => *self = Model::default(),
            ModelKind::Floats => self.floats.clear(),
            ModelKind::Flags => self.flags.clear(),
            ModelKind::Strings => self.strings.clear(),
            ModelKind::Colors => self.colors.clear(),
        }
    }

    /// Add one value to the list its type belongs to, or take it out.
    fn put(&mut self, kind: ModelKind, v: &Value, add: bool) -> Result<(), String> {
        fn one<T: PartialEq>(list: &mut Vec<T>, v: T, add: bool) {
            if add {
                list.push(v);
            } else if let Some(i) = list.iter().position(|x| *x == v) {
                list.remove(i);
            }
        }
        let color = match v {
            Value::Color { r, g, b } => Some((*r, *g, *b)),
            Value::Text(t) if kind == ModelKind::Colors => crate::named_types::parse_color(t),
            Value::Enum(e) if kind != ModelKind::Strings => crate::named_types::parse_color(e.id()),
            _ => None,
        };
        let any = kind == ModelKind::All;
        match (v, color) {
            (_, Some((r, g, b))) if any || kind == ModelKind::Colors => {
                one(&mut self.colors, i32::from_be_bytes([0, r, g, b]), add);
            }
            (Value::Num(n), _) if any || kind == ModelKind::Floats => one(&mut self.floats, *n as f32, add),
            (Value::Bool(b), _) if any || kind == ModelKind::Flags => one(&mut self.flags, *b, add),
            (Value::Text(t), _) if any || kind == ModelKind::Strings => {
                one(&mut self.strings, t.clone(), add)
            }
            (v, _) if kind == ModelKind::Strings => one(&mut self.strings, v.to_string(), add),
            _ => return Err(format!("{v} doesn't fit that model data")),
        }
        if self
            .floats
            .len()
            .max(self.flags.len())
            .max(self.strings.len())
            .max(self.colors.len())
            > MAX_LIST
        {
            return Err("too much model data".into());
        }
        Ok(())
    }
}

// ----------------------------------------------------------- potion contents

#[derive(Debug, Clone, Default, PartialEq)]
struct Potion {
    /// Index into `POTIONS`, the server's own id.
    base: Option<usize>,
    color: Option<i32>,
    effects: Vec<PotionVal>,
    name: Option<String>,
}

fn effect_index(id: &str) -> Option<usize> {
    crate::data::named_types::EFFECT_TYPES
        .iter()
        .position(|e| *e == id)
}

fn plain(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

impl Potion {
    fn parse(text: &str) -> Option<Potion> {
        let c = Compound::parse(text).ok()?;
        let base = match text_of(&c, "potion") {
            Some(p) => Some(POTIONS.iter().position(|(n, _)| *n == plain(p))?),
            None => None,
        };
        let effects = list_of(&c, "custom_effects")
            .iter()
            .map(|t| {
                let Tag::Compound(e) = t else { return None };
                let ticks = e.get("duration").and_then(number).unwrap_or(1.0);
                Some(PotionVal {
                    effect: plain(text_of(e, "id")?).to_string(),
                    amplifier: e
                        .get("amplifier")
                        .and_then(number)
                        .unwrap_or(0.0)
                        .clamp(0.0, 255.0) as u8,
                    ticks: if ticks < 0.0 { INFINITE } else { ticks as u32 },
                    ambient: flag_of(e, "ambient", false),
                    particles: flag_of(e, "show_particles", true),
                    icon: flag_of(e, "show_icon", flag_of(e, "show_particles", true)),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Potion {
            base,
            color: c.get("custom_color").and_then(number).map(|n| n as i32),
            effects,
            name: text_of(&c, "custom_name").map(String::from),
        })
    }

    fn text(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some((name, _)) = self.base.and_then(|b| POTIONS.get(b)) {
            parts.push(format!("potion:\"minecraft:{name}\""));
        }
        if let Some(c) = self.color {
            parts.push(format!("custom_color:{c}"));
        }
        if !self.effects.is_empty() {
            let all: Vec<String> = self
                .effects
                .iter()
                .map(|p| {
                    let ticks = if p.ticks == INFINITE { -1 } else { i64::from(p.ticks) };
                    format!(
                        "{{id:\"minecraft:{}\",amplifier:{},duration:{ticks},ambient:{}b,show_particles:{}b{}}}",
                        p.effect,
                        p.amplifier,
                        u8::from(p.ambient),
                        u8::from(p.particles),
                        // The icon follows the particles unless told otherwise.
                        match (p.icon == p.particles, p.icon) {
                            (true, _) => "",
                            (_, true) => ",show_icon:1b",
                            _ => ",show_icon:0b",
                        }
                    )
                })
                .collect();
            parts.push(format!("custom_effects:[{}]", all.join(",")));
        }
        if let Some(n) = &self.name {
            parts.push(format!("custom_name:{}", quoted(n)));
        }
        (!parts.is_empty()).then(|| format!("{{{}}}", parts.join(",")))
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        let mut o = Out::default();
        o.bool(self.base.is_some());
        if let Some(b) = self.base {
            o.count(b);
        }
        o.bool(self.color.is_some());
        if let Some(c) = self.color {
            o.i32(c);
        }
        o.count(self.effects.len());
        for p in &self.effects {
            o.count(effect_index(&p.effect)?);
            o.varint(u32::from(p.amplifier));
            // Minus one, as a variable-length number, is five bytes of ones.
            o.varint(if p.ticks == INFINITE { u32::MAX } else { p.ticks });
            o.bool(p.ambient);
            o.bool(p.particles);
            o.bool(p.icon);
            o.bool(false);
        }
        o.maybe_text(self.name.as_deref());
        Some(o.0)
    }

    fn from_bytes(b: &[u8]) -> Option<Potion> {
        let mut i = In(b);
        let base = if i.bool()? {
            let n = i.varint()? as usize;
            POTIONS.get(n)?;
            Some(n)
        } else {
            None
        };
        let color = if i.bool()? { Some(i.i32()?) } else { None };
        let effects = i.list(|i| {
            let effect = crate::data::named_types::EFFECT_TYPES.get(i.varint()? as usize)?;
            let amplifier = u8::try_from(i.varint()?).ok()?;
            let ticks = i.varint()?;
            let (ambient, particles, icon) = (i.bool()?, i.bool()?, i.bool()?);
            // A weaker effect hidden below this one: a form Carve does not write.
            if i.bool()? {
                return None;
            }
            Some(PotionVal {
                effect: (*effect).to_string(),
                amplifier,
                ticks: if ticks > i32::MAX as u32 { INFINITE } else { ticks },
                ambient,
                particles,
                icon,
            })
        })?;
        Some(Potion {
            base,
            color,
            effects,
            name: i.maybe_text()?,
        })
    }

    /// The effects of the potion itself, then the added ones.
    fn all(&self) -> Vec<PotionVal> {
        let base = self.base.and_then(|b| POTIONS.get(b)).map_or(&[][..], |(_, e)| e);
        base.iter()
            .map(|(effect, amplifier, ticks)| PotionVal {
                effect: (*effect).to_string(),
                amplifier: *amplifier,
                ticks: *ticks,
                ambient: false,
                particles: true,
                icon: true,
            })
            .chain(self.effects.iter().cloned())
            .collect()
    }
}

/// Items that can hold potion effects.
fn holds_potion(id: &str) -> bool {
    matches!(
        plain(id),
        "potion" | "splash_potion" | "lingering_potion" | "tipped_arrow"
    )
}

// ---------------------------------------------------------------- profiles

/// Who a head belongs to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    pub name: Option<String>,
    /// The UUID as four numbers, as NBT keeps it.
    pub id: Option<[i32; 4]>,
    /// The base64 `textures` property.
    pub texture: Option<String>,
}

/// `069a79f4-44e9-4726-a5be-fca90e38aaf5` as four numbers.
fn uuid_parts(text: &str) -> Option<[i32; 4]> {
    let hex: String = text.trim().chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let n = u128::from_str_radix(&hex, 16).ok()?;
    Some([96, 64, 32, 0].map(|s| (n >> s) as u32 as i32))
}

fn uuid_text(parts: [i32; 4]) -> String {
    let n = parts.iter().fold(0u128, |n, p| (n << 32) | u128::from(*p as u32));
    let h = format!("{n:032x}");
    let cut = |a: usize, b: usize| h.get(a..b).unwrap_or_default();
    format!(
        "{}-{}-{}-{}-{}",
        cut(0, 8),
        cut(8, 12),
        cut(12, 16),
        cut(16, 20),
        cut(20, 32)
    )
}

impl Profile {
    pub fn from_tag(t: &Tag) -> Option<Profile> {
        let c = match t {
            Tag::Str(s) => {
                return Some(Profile {
                    name: Some(s.clone()),
                    ..Profile::default()
                });
            }
            Tag::Compound(c) => c,
            _ => return None,
        };
        Some(Profile {
            name: text_of(c, "name").filter(|s| !s.is_empty()).map(String::from),
            id: match c.get("id") {
                Some(Tag::IntArray(a)) => <[i32; 4]>::try_from(a.as_slice()).ok(),
                _ => None,
            },
            texture: list_of(c, "properties").iter().find_map(|t| match t {
                Tag::Compound(p) if text_of(p, "name") == Some("textures") => {
                    text_of(p, "value").map(String::from)
                }
                _ => None,
            }),
        })
    }

    pub fn to_tag(&self) -> Tag {
        let mut c = Compound::default();
        if let Some(n) = &self.name {
            c.insert("name".into(), Tag::Str(n.clone()));
        }
        if let Some(id) = self.id {
            c.insert("id".into(), Tag::IntArray(id.to_vec()));
        }
        if let Some(t) = &self.texture {
            let mut p = Compound::default();
            p.insert("name".into(), Tag::Str("textures".into()));
            p.insert("value".into(), Tag::Str(t.clone()));
            c.insert("properties".into(), Tag::List(vec![Tag::Compound(p)]));
        }
        Tag::Compound(c)
    }

    pub fn is_empty(&self) -> bool {
        *self == Profile::default()
    }

    /// The owner a script names: a player, or a name as text.
    pub fn of(v: &Value) -> Result<Profile, String> {
        match v {
            Value::Player(p) => Ok(Profile {
                name: Some(p.name.clone()).filter(|n| !n.is_empty()),
                id: uuid_parts(&p.uuid),
                texture: None,
            }),
            Value::Text(t) if !t.trim().is_empty() && t.trim().chars().count() <= 16 => Ok(Profile {
                name: Some(t.trim().to_string()),
                ..Profile::default()
            }),
            v => Err(format!("{v} can't own a head")),
        }
    }

    /// The owner's UUID as text.
    pub fn uuid(&self) -> Option<String> {
        self.id.map(uuid_text)
    }

    fn parse(text: &str) -> Option<Profile> {
        let t = crate::skbee_nbt::parse_snbt(text).ok()?;
        Profile::from_tag(&t)
    }

    fn text(&self) -> String {
        self.to_tag().to_snbt()
    }

    fn bytes(&self) -> Vec<u8> {
        let mut o = Out::default();
        let id = |o: &mut Out, id: [i32; 4]| id.iter().for_each(|n| o.i32(*n));
        match (self.id, &self.name) {
            (Some(i), Some(n)) => {
                o.bool(true);
                id(&mut o, i);
                o.text(n);
            }
            (i, n) => {
                o.bool(false);
                o.maybe_text(n.as_deref());
                o.bool(i.is_some());
                if let Some(i) = i {
                    id(&mut o, i);
                }
            }
        }
        o.count(usize::from(self.texture.is_some()));
        if let Some(t) = &self.texture {
            o.text("textures");
            o.text(t);
            o.bool(false);
        }
        // No texture, cape, elytra or model of its own.
        o.0.extend_from_slice(&[0; 4]);
        o.0
    }

    fn from_bytes(b: &[u8]) -> Option<Profile> {
        let mut i = In(b);
        let id = |i: &mut In| Some([i.i32()?, i.i32()?, i.i32()?, i.i32()?]);
        let mut p = Profile::default();
        if i.bool()? {
            p.id = Some(id(&mut i)?);
            p.name = Some(i.text()?);
        } else {
            p.name = i.maybe_text()?;
            if i.bool()? {
                p.id = Some(id(&mut i)?);
            }
        }
        for (name, value) in i.list(|i| {
            let pair = (i.text()?, i.text()?);
            i.maybe_text()?;
            Some(pair)
        })? {
            if name == "textures" {
                p.texture = Some(value);
            }
        }
        Some(p)
    }
}

// ------------------------------------------------------ text to bytes, back

/// Network bytes of one of these components, from its `give` text.
pub fn to_bytes(key: &str, text: &str) -> Option<Vec<u8>> {
    let mut o = Out::default();
    match key {
        MODEL_DATA => return Some(Model::parse(text)?.bytes()),
        POTION => return Potion::parse(text)?.bytes(),
        PROFILE => return Some(Profile::parse(text)?.bytes()),
        ITEM_MODEL => o.text(text.trim_matches('"')),
        MAX_DAMAGE_KEY => o.varint(text.parse().ok()?),
        GLINT => o.bool(text == "true" || text == "1b"),
        TOOLTIP => {
            let c = Compound::parse(text).ok()?;
            o.bool(flag_of(&c, "split_lines", true));
            o.bool(flag_of(&c, "hide_tooltip", false));
            let hidden = list_of(&c, "hidden_components");
            o.count(hidden.len());
            for t in hidden {
                let Tag::Str(s) = t else { return None };
                let name = plain(s).replace('/', "_");
                let id = crate::data::named_types::COMPONENTS
                    .iter()
                    .position(|c| c.replace('/', "_") == name)?;
                o.count(id);
            }
        }
        _ => return None,
    }
    Some(o.0)
}

/// The `give` text of a component's bytes. `None`: a form Carve does not write.
pub fn from_bytes(key: &str, b: &[u8]) -> Option<String> {
    let mut i = In(b);
    match key {
        MODEL_DATA => Model::from_bytes(b)?.text(),
        POTION => Potion::from_bytes(b)?.text(),
        PROFILE => Some(Profile::from_bytes(b)?.text()),
        ITEM_MODEL => Some(quoted(&i.text()?)),
        MAX_DAMAGE_KEY => Some(i.varint()?.to_string()),
        GLINT => Some(i.bool()?.to_string()),
        TOOLTIP => {
            i.bool()?;
            let entire = i.bool()?;
            let hidden = i.list(|i| {
                let name = crate::data::named_types::COMPONENTS.get(i.varint()? as usize)?;
                Some(crate::item_meta::hidden_name(name).to_string())
            })?;
            crate::item_meta::tooltip_text(entire, &hidden)
        }
        _ => None,
    }
}

// ------------------------------------------------------------ read, change

fn comp<'a>(m: Option<&'a ItemMeta>, key: &str) -> Option<&'a str> {
    m?.comps.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn put(m: &mut ItemMeta, key: &str, text: Option<String>) {
    m.comps.retain(|(k, _)| k != key);
    if let Some(t) = text {
        m.comps.push((key.into(), t));
    }
}

/// The most durability an item has: its own, or its kind's.
pub fn max_durability(id: &str, m: Option<&ItemMeta>) -> Option<u32> {
    if let Some(n) = comp(m, MAX_DAMAGE_KEY).and_then(|t| t.parse().ok()) {
        return Some(n);
    }
    table(MAX_DAMAGE, plain(id))
}

/// Find `id` in a table sorted by name.
pub fn table(all: &[(&str, u32)], id: &str) -> Option<u32> {
    let i = all.binary_search_by(|(k, _)| (*k).cmp(id)).ok()?;
    all.get(i).map(|(_, n)| *n)
}

fn potion_value(p: PotionVal) -> Value {
    Value::Obj(Box::new(Obj::Potion(p)))
}

/// The profile of a head item.
pub fn profile(m: Option<&ItemMeta>) -> Option<Profile> {
    comp(m, PROFILE).and_then(Profile::parse)
}

pub fn read(part: Part, id: &str, m: Option<&ItemMeta>) -> Value {
    let model = || comp(m, MODEL_DATA).and_then(Model::parse).unwrap_or_default();
    let potion = || comp(m, POTION).and_then(Potion::parse).unwrap_or_default();
    match part {
        Part::Model(ModelKind::Int) => model().values(ModelKind::Int).pop().unwrap_or(Value::None),
        Part::Model(k) => Value::List(model().values(k)),
        Part::Flags => Value::List(
            crate::item_meta::flags_of(m)
                .into_iter()
                .map(|f| Value::Text(f.to_string()))
                .collect(),
        ),
        Part::ItemModel => {
            comp(m, ITEM_MODEL).map_or(Value::None, |t| Value::Text(t.trim_matches('"').into()))
        }
        Part::MaxDurability => max_durability(id, m).map_or(Value::None, |n| Value::Num(f64::from(n))),
        Part::Unbreakable => Value::Bool(comp(m, UNBREAKABLE).is_some()),
        Part::Effects => Value::List(potion().all().into_iter().map(potion_value).collect()),
        Part::Effect(e) => potion()
            .all()
            .into_iter()
            .find(|p| p.effect == e)
            .map_or(Value::None, potion_value),
        Part::Owner => profile(m).and_then(|p| p.name).map_or(Value::None, Value::Text),
        Part::Tooltip(additional) => Value::Bool(crate::item_meta::tooltip_seen(m, additional)),
        Part::Texture => profile(m)
            .and_then(|p| p.texture)
            .map_or(Value::None, Value::Text),
    }
}

/// Change a part of an item's meta.
pub fn change(part: Part, how: Change, values: &[Value], id: &str, m: &mut ItemMeta) -> Result<(), String> {
    let first = values.first();
    let num = || {
        first
            .and_then(Value::as_num)
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("{} is not a number", first.unwrap_or(&Value::None)))
    };
    let only_set = |what: &str| format!("the {what} can only be set or reset");
    match part {
        Part::Model(ModelKind::Int) => {
            let mut model = comp(Some(m), MODEL_DATA)
                .and_then(Model::parse)
                .unwrap_or_default();
            let old = f64::from(model.floats.first().copied().unwrap_or(0.0));
            let new = match how {
                Change::Reset => {
                    put(m, MODEL_DATA, None);
                    return Ok(());
                }
                Change::Set => num()?,
                Change::Add => old + num()?,
                Change::Remove => old - num()?,
            };
            match model.floats.first_mut() {
                Some(f) => *f = new as f32,
                None => model.floats.push(new as f32),
            }
            put(m, MODEL_DATA, model.text());
        }
        Part::Model(kind) => {
            let mut model = comp(Some(m), MODEL_DATA)
                .and_then(Model::parse)
                .unwrap_or_default();
            if matches!(how, Change::Set | Change::Reset) {
                model.clear(kind);
            }
            for v in values {
                model.put(kind, v, how != Change::Remove)?;
            }
            put(m, MODEL_DATA, model.text());
        }
        Part::Flags => crate::item_meta::change_flags(m, how, values)?,
        Part::ItemModel => match (how, first) {
            (Change::Reset, _) | (Change::Set, None | Some(Value::None)) => put(m, ITEM_MODEL, None),
            (Change::Set, Some(v)) => {
                let t = v.to_string().trim().to_ascii_lowercase();
                let ok = |c: char| c.is_ascii_alphanumeric() || "_-./:".contains(c);
                if t.is_empty() || !t.chars().all(ok) {
                    return Err(format!("'{t}' is not an item model like \"minecraft:stick\""));
                }
                let t = if t.contains(':') {
                    t
                } else {
                    format!("minecraft:{t}")
                };
                put(m, ITEM_MODEL, Some(quoted(&t)));
            }
            _ => return Err(only_set("item model")),
        },
        Part::MaxDurability => {
            let old = f64::from(max_durability(id, Some(m)).unwrap_or(0));
            let new = match how {
                Change::Reset => 0.0,
                Change::Set => num()?,
                Change::Add => old + num()?,
                Change::Remove => (old - num()?).max(1.0),
            };
            let new = new.floor().min(f64::from(i32::MAX));
            put(m, MAX_DAMAGE_KEY, (new >= 1.0).then(|| (new as u32).to_string()));
        }
        Part::Unbreakable => match (how, first) {
            (Change::Reset, _) => put(m, UNBREAKABLE, None),
            (Change::Set, Some(Value::Bool(b))) => put(m, UNBREAKABLE, b.then(|| "{}".into())),
            _ => return Err("unbreakable can only be set to true or false".into()),
        },
        Part::Effects | Part::Effect(_) => {
            if !holds_potion(id) {
                return Err(format!(
                    "{} can't hold potion effects",
                    plain(id).replace('_', " ")
                ));
            }
            let mut p = comp(Some(m), POTION).and_then(Potion::parse).unwrap_or_default();
            if let Part::Effect(e) = part {
                change_one(&mut p.effects, e, how, first)?;
            } else {
                if matches!(how, Change::Set | Change::Reset) {
                    p.effects.clear();
                }
                for v in values {
                    let e = potion_of(v).ok_or_else(|| format!("'{v}' is not a potion effect"))?;
                    let had = p.effects.iter().position(|x| x.effect == e.effect);
                    match (how, had) {
                        (Change::Remove, _) => p.effects.retain(|x| x.effect != e.effect),
                        (_, None) if p.effects.len() < MAX_LIST => p.effects.push(e),
                        _ => {}
                    }
                }
            }
            put(m, POTION, p.text());
        }
        Part::Tooltip(additional) => {
            use crate::item_meta::TooltipOp;
            let hide = !matches!(first, Some(Value::Bool(true)));
            let op = if additional {
                TooltipOp::Additional { hide }
            } else {
                TooltipOp::Entire { hide }
            };
            crate::item_meta::change_tooltip(m, &[op]);
        }
        Part::Owner => {
            let (Change::Set, Some(v)) = (how, first) else {
                return Err("the skull owner can only be set".into());
            };
            put(m, PROFILE, Some(Profile::of(v)?.text()));
        }
        Part::Texture => {
            let texture = match (how, first) {
                (Change::Set, Some(v)) => Some(v.to_string()),
                (Change::Reset, _) => None,
                _ => return Err(only_set("skull texture")),
            };
            let p = Profile {
                texture,
                ..Profile::default()
            };
            put(m, PROFILE, (!p.is_empty()).then(|| p.text()));
        }
    }
    Ok(())
}

/// Lengthen, shorten or end one added effect.
fn change_one(all: &mut Vec<PotionVal>, id: &str, how: Change, by: Option<&Value>) -> Result<(), String> {
    let ticks = match (how, by) {
        (Change::Reset, _) | (_, None) => {
            all.retain(|p| p.effect != id);
            return Ok(());
        }
        (_, Some(Value::Timespan { millis })) => millis / 50,
        (_, Some(v)) => return Err(format!("{v} is not a time span")),
    };
    for p in all.iter_mut().filter(|p| p.effect == id && p.ticks != INFINITE) {
        let by = if how == Change::Remove { -ticks } else { ticks };
        let new = i64::from(p.ticks)
            .saturating_add(by)
            .clamp(0, i64::from(i32::MAX));
        p.ticks = new as u32;
    }
    all.retain(|p| p.ticks > 0);
    Ok(())
}
