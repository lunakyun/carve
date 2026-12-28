//! `custom item "id":` blocks: parsing, the bytes of the item components,
//! the loaded definitions, identity and the script expressions.
//!
//! An item carries its id in `custom_data` (`carve:item`). Identity is that
//! id, never the name, lore or model. Creative clients can send any item
//! data, so the id is not proof of where an item came from.

#[cfg(not(target_family = "wasm"))]
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use crate::blocks::Line;
use crate::compile::{Effect, Instr, Trigger, compile_triggers};
use crate::data::custom_item_ids::{BLOCK_IDS, EFFECTS};
use crate::data::tags::BLOCK_TAGS;
use crate::engine::{Engine, Exec, online};
use crate::error::ScriptError;
use crate::expr::{Env, Expr, P, Part, Sig, Ty, parse_expr};
use crate::host::Host;
use crate::item_meta::ItemMeta;
use crate::lexer::{Tok, lex};
use crate::pattern::closest;
use crate::value::{PlayerRef, Value};

/// Namespace and key of the id in an item's custom data.
pub const DATA_NAMESPACE: &str = "carve";
pub const DATA_KEY: &str = "item";

const MAX_ID: usize = 64;
const MAX_LORE: usize = 64;
const MAX_EFFECTS: usize = 16;
const MAX_MINES: usize = 256;

/// Something that can happen to one custom item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEv {
    RightClick,
    LeftClick,
    Hit,
    Eat,
    Break,
    Drop,
    PickUp,
    Wear,
    TakeOff,
}

/// Trigger names inside an item: (as written, the event it compiles as, what it is).
const TRIGGERS: &[(&str, &str, ItemEv)] = &[
    ("right click", "right click", ItemEv::RightClick),
    ("rightclick", "right click", ItemEv::RightClick),
    ("left click", "left click", ItemEv::LeftClick),
    ("leftclick", "left click", ItemEv::LeftClick),
    ("hit", "damage", ItemEv::Hit),
    ("eat", "consume", ItemEv::Eat),
    ("drink", "consume", ItemEv::Eat),
    ("consume", "consume", ItemEv::Eat),
    ("break", "break", ItemEv::Break),
    ("mine", "break", ItemEv::Break),
    ("drop", "drop", ItemEv::Drop),
    ("pick up", "pick up", ItemEv::PickUp),
    ("pickup", "pick up", ItemEv::PickUp),
    ("wear", "armor change", ItemEv::Wear),
    ("equip", "armor change", ItemEv::Wear),
    ("take off", "armor change", ItemEv::TakeOff),
    ("unequip", "armor change", ItemEv::TakeOff),
];

impl ItemEv {
    pub fn name(self) -> &'static str {
        TRIGGERS
            .iter()
            .find(|(_, _, e)| *e == self)
            .map_or("event", |(n, _, _)| n)
    }

    fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// An event that happened to (or with) one custom item. A trigger inside an
/// item runs only when the event carries the same id and kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemHit {
    pub id: Arc<str>,
    pub ev: ItemEv,
    /// Run only the item's triggers, not the ordinary ones of the event.
    pub only: bool,
}

/// Which item a trigger belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTrigger {
    pub id: Arc<str>,
    pub ev: ItemEv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WearSlot {
    Feet,
    Legs,
    Chest,
    Head,
    OffHand,
}

impl WearSlot {
    fn parse(s: &str) -> Option<WearSlot> {
        Some(match s {
            "head" | "helmet" => WearSlot::Head,
            "chest" | "chestplate" | "body" => WearSlot::Chest,
            "legs" | "leggings" => WearSlot::Legs,
            "feet" | "boots" => WearSlot::Feet,
            "off hand" | "offhand" => WearSlot::OffHand,
            _ => return None,
        })
    }

    /// The slot index of the `equippable` component.
    fn index(self) -> u32 {
        match self {
            WearSlot::Feet => 1,
            WearSlot::Legs => 2,
            WearSlot::Chest => 3,
            WearSlot::Head => 4,
            WearSlot::OffHand => 5,
        }
    }

    /// The slot a vanilla item is worn in.
    fn of_base(base: &str) -> Option<WearSlot> {
        Some(match base {
            "elytra" => WearSlot::Chest,
            "shield" => WearSlot::OffHand,
            b if b.ends_with("_helmet") || b == "carved_pumpkin" => WearSlot::Head,
            b if b.ends_with("_chestplate") => WearSlot::Chest,
            b if b.ends_with("_leggings") => WearSlot::Legs,
            b if b.ends_with("_boots") => WearSlot::Feet,
            _ => return None,
        })
    }

    fn mod_slot(self) -> ModSlot {
        match self {
            WearSlot::Feet => ModSlot::Feet,
            WearSlot::Legs => ModSlot::Legs,
            WearSlot::Chest => ModSlot::Chest,
            WearSlot::Head => ModSlot::Head,
            WearSlot::OffHand => ModSlot::OffHand,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModSlot {
    MainHand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attr {
    AttackDamage,
    AttackSpeed,
    Armor,
    MaxHealth,
}

/// One attribute modifier. It replaces the base item's modifiers of the same
/// attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct Modifier {
    pub attr: Attr,
    pub amount: f64,
    pub slot: ModSlot,
    pub id: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FoodEffect {
    /// Position in [`EFFECTS`].
    pub effect: u16,
    pub level: u32,
    pub ticks: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Food {
    pub hunger: u32,
    pub saturation: f32,
    pub always: bool,
    pub eat_ticks: u32,
    pub effects: Vec<FoodEffect>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tool {
    pub speed: f32,
    pub blocks: Vec<u16>,
    pub tags: Vec<String>,
    pub per_block: u32,
}

/// Components Carve sets from bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comp {
    Rarity,
    MaxStackSize,
    MaxDamage,
    Damage,
    Food,
    Consumable,
    UseCooldown,
    Equippable,
    Glider,
    Tool,
}

/// Every component Carve may set, apart from `damage` (which is the item's
/// wear and stays when it is refreshed).
pub const MANAGED: &[Comp] = &[
    Comp::Rarity,
    Comp::MaxStackSize,
    Comp::MaxDamage,
    Comp::Food,
    Comp::Consumable,
    Comp::UseCooldown,
    Comp::Equippable,
    Comp::Glider,
    Comp::Tool,
];

/// One loaded `custom item` definition.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CustomItem {
    pub id: Arc<str>,
    /// Vanilla item id without `minecraft:`.
    pub base: String,
    pub name: Option<String>,
    pub lore: Vec<String>,
    pub enchants: Vec<(String, u32)>,
    pub rarity: Option<u8>,
    pub glint: Option<bool>,
    pub model: Option<String>,
    pub max_stack: Option<u8>,
    pub durability: Option<u32>,
    pub attack_damage: Option<f64>,
    pub attack_speed: Option<f64>,
    pub cooldown_ticks: Option<u32>,
    pub food: Option<Food>,
    pub wear: Option<WearSlot>,
    pub armor: Option<f64>,
    pub max_health: Option<f64>,
    pub glider: bool,
    pub tool: Option<Tool>,
    /// Bit set of the [`ItemEv`]s it has triggers for.
    pub events: u16,
}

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

fn put_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_be_bytes());
}

/// An optional sound, written inline by name.
fn put_sound(out: &mut Vec<u8>, name: &str) {
    out.push(1);
    put_varint(out, 0);
    put_str(out, name);
    out.push(0); // no fixed range
}

fn bytes_varint(n: u32) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, n);
    out
}

impl CustomItem {
    pub fn has(&self, ev: ItemEv) -> bool {
        self.events & ev.bit() != 0
    }

    /// Can a player eat or drink it?
    pub fn edible(&self) -> bool {
        self.food.is_some() || (self.has(ItemEv::Eat) && crate::conditions_values::is_edible(&self.base))
    }

    fn drink(&self) -> bool {
        matches!(
            self.base.as_str(),
            "potion" | "honey_bottle" | "milk_bucket" | "ominous_bottle"
        )
    }

    /// Ticks from the first use to the moment it is eaten.
    pub fn eat_ticks(&self) -> u32 {
        match &self.food {
            Some(f) => f.eat_ticks,
            None if self.base == "honey_bottle" => 40,
            None => 32,
        }
    }

    /// The cooldown group of the item, a namespaced id.
    pub fn group(&self) -> String {
        format!("carve:item/{}", self.id.replace(':', "/"))
    }

    /// The components to set, as the server's codecs read them
    /// (`pumpkin-protocol/src/codec/data_component.rs`).
    pub fn components(&self) -> Vec<(Comp, Vec<u8>)> {
        let mut out = Vec::new();
        if let Some(r) = self.rarity {
            out.push((Comp::Rarity, bytes_varint(u32::from(r))));
        }
        let stack = self.max_stack.or((self.durability.is_some()).then_some(1));
        if let Some(n) = stack {
            out.push((Comp::MaxStackSize, bytes_varint(u32::from(n))));
        }
        if let Some(d) = self.durability {
            out.push((Comp::MaxDamage, bytes_varint(d)));
            // Clients only show wear when the item also has `damage`.
            out.push((Comp::Damage, bytes_varint(0)));
        }
        if let Some(f) = &self.food {
            let mut b = bytes_varint(f.hunger);
            put_f32(&mut b, f.saturation);
            b.push(u8::from(f.always));
            out.push((Comp::Food, b));
            out.push((Comp::Consumable, self.consumable(f)));
        }
        if self.edible() || self.cooldown_ticks.is_some() {
            // An eaten item always gets a short cooldown: the server starts it
            // when the eating is done, which is how `on eat` is seen.
            let ticks = self.cooldown_ticks.unwrap_or(4).max(4);
            let mut b = Vec::new();
            put_f32(&mut b, ticks as f32 / 20.0);
            b.push(1);
            put_str(&mut b, &self.group());
            out.push((Comp::UseCooldown, b));
        }
        if let Some(w) = self.wear {
            let mut b = bytes_varint(w.index());
            put_sound(&mut b, "minecraft:item.armor.equip_generic");
            b.extend_from_slice(&[0, 0, 0]); // asset, camera overlay, allowed entities
            b.extend_from_slice(&[1, 1, 1, 0, 0]); // dispensable, swappable, damage on hurt, on interact, shear
            b.push(0); // shearing sound
            out.push((Comp::Equippable, b));
        }
        if self.glider {
            out.push((Comp::Glider, Vec::new()));
        }
        if let Some(t) = &self.tool {
            out.push((Comp::Tool, tool_bytes(t)));
        }
        out
    }

    fn consumable(&self, f: &Food) -> Vec<u8> {
        let mut b = Vec::new();
        put_f32(&mut b, f.eat_ticks as f32 / 20.0);
        put_varint(&mut b, if self.drink() { 2 } else { 1 });
        put_sound(
            &mut b,
            if self.drink() {
                "minecraft:entity.generic.drink"
            } else {
                "minecraft:entity.generic.eat"
            },
        );
        b.push(u8::from(!self.drink())); // particles
        if f.effects.is_empty() {
            put_varint(&mut b, 0);
            return b;
        }
        put_varint(&mut b, 1); // one consume effect
        put_varint(&mut b, 0); // apply_effects
        put_varint(&mut b, f.effects.len() as u32);
        for e in &f.effects {
            put_varint(&mut b, u32::from(e.effect));
            put_varint(&mut b, e.level - 1);
            put_varint(&mut b, e.ticks);
            b.extend_from_slice(&[0, 1, 1, 0]); // ambient, particles, icon, no hidden effect
        }
        put_f32(&mut b, 1.0); // probability
        b
    }

    /// Attribute modifiers, by what the player sees: `attack damage: 9` is a
    /// total of 9 (a player hits for 1 and swings at speed 4 without an item).
    pub fn modifiers(&self) -> Vec<Modifier> {
        let mut out = Vec::new();
        if let Some(v) = self.attack_damage {
            out.push(Modifier {
                attr: Attr::AttackDamage,
                amount: v - 1.0,
                slot: ModSlot::MainHand,
                id: "minecraft:base_attack_damage",
            });
        }
        if let Some(v) = self.attack_speed {
            out.push(Modifier {
                attr: Attr::AttackSpeed,
                amount: v - 4.0,
                slot: ModSlot::MainHand,
                id: "minecraft:base_attack_speed",
            });
        }
        let slot = self
            .wear
            .or_else(|| WearSlot::of_base(&self.base))
            .map_or(ModSlot::MainHand, WearSlot::mod_slot);
        if let Some(amount) = self.armor {
            out.push(Modifier {
                attr: Attr::Armor,
                amount,
                slot,
                id: "carve:armor",
            });
        }
        if let Some(amount) = self.max_health {
            out.push(Modifier {
                attr: Attr::MaxHealth,
                amount,
                slot,
                id: "carve:max_health",
            });
        }
        out
    }

    /// The item as a script value. `literal`: written as `custom item "id"`.
    pub fn value(&self, literal: bool) -> Value {
        Value::Item {
            id: self.base.clone(),
            count: 1,
            meta: Some(Box::new(ItemMeta {
                name: self.name.clone(),
                lore: self.lore.clone(),
                enchants: self.enchants.clone(),
                custom: Some(self.id.to_string()),
                literal,
                ..ItemMeta::default()
            })),
        }
    }
}

fn tool_bytes(t: &Tool) -> Vec<u8> {
    let mut b = Vec::new();
    let rules = t.tags.len() + usize::from(!t.blocks.is_empty());
    put_varint(&mut b, rules as u32);
    let speed_and_drops = |b: &mut Vec<u8>| {
        b.push(1);
        put_f32(b, t.speed);
        b.extend_from_slice(&[1, 1]); // correct for drops
    };
    if !t.blocks.is_empty() {
        put_varint(&mut b, t.blocks.len() as u32 + 1);
        for id in &t.blocks {
            put_varint(&mut b, u32::from(*id));
        }
        speed_and_drops(&mut b);
    }
    for tag in &t.tags {
        put_varint(&mut b, 0);
        put_str(&mut b, tag);
        speed_and_drops(&mut b);
    }
    // Without `mines:` the speed is for every block.
    put_f32(&mut b, if rules == 0 { t.speed } else { 1.0 });
    put_varint(&mut b, t.per_block);
    b.push(1); // may break blocks in creative
    b
}

// ---------- the loaded definitions ----------

#[derive(Default)]
struct Registry {
    items: HashMap<String, Arc<CustomItem>>,
    events: u16,
    cooldowns: bool,
}

// The plugin runs its exports as separate wasip3 tasks, which do not share
// thread locals, so it needs a real static. Native tests load different
// scripts on parallel threads, so there each thread has its own.
#[cfg(target_family = "wasm")]
fn registry<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    static REGISTRY: std::sync::LazyLock<std::sync::Mutex<Registry>> =
        std::sync::LazyLock::new(Default::default);
    f(&mut REGISTRY.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

#[cfg(not(target_family = "wasm"))]
fn registry<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    thread_local! {
        static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
    }
    REGISTRY.with(|r| f(&mut r.borrow_mut()))
}

/// Replace the loaded definitions (after a load or reload).
pub fn set_loaded(items: &[Arc<CustomItem>]) {
    let mut r = Registry::default();
    for i in items {
        r.events |= i.events;
        r.cooldowns |= i.cooldown_ticks.is_some();
        r.items.insert(i.id.to_string(), i.clone());
    }
    registry(|x| *x = r);
}

pub fn get(id: &str) -> Option<Arc<CustomItem>> {
    registry(|r| r.items.get(id).cloned())
}

/// Every definition, sorted by id.
pub fn all() -> Vec<Arc<CustomItem>> {
    let mut v: Vec<_> = registry(|r| r.items.values().cloned().collect());
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

/// Does any loaded item have this trigger? Costs one flag test.
pub fn wants(ev: ItemEv) -> bool {
    registry(|r| r.events & ev.bit() != 0)
}

pub fn any_cooldown() -> bool {
    registry(|r| r.cooldowns)
}

pub fn any() -> bool {
    registry(|r| !r.items.is_empty())
}

fn unknown_item(id: &str) -> String {
    let names: Vec<String> = all().iter().map(|i| i.id.to_string()).collect();
    let near = closest(id, names.iter().map(String::as_str), 1);
    match near.first() {
        Some(n) => format!("no custom item \"{id}\", did you mean \"{n}\"?"),
        None => format!("no custom item \"{id}\": no script defines one"),
    }
}

/// `is` between two item values. Two custom items are equal when their ids
/// are. A `custom item "x"` written in a script never equals a plain item; a
/// custom item taken from the game still is its vanilla type.
pub fn items_eq(a: &str, am: Option<&ItemMeta>, b: &str, bm: Option<&ItemMeta>) -> bool {
    let custom =
        |m: Option<&ItemMeta>| m.and_then(|m| m.custom.as_deref().map(|c| (c.to_string(), m.literal)));
    match (custom(am), custom(bm)) {
        (Some((x, _)), Some((y, _))) => x == y,
        (Some((_, true)), None) | (None, Some((_, true))) => false,
        _ => crate::items::same_kind(a, b),
    }
}

/// How many of a custom item the player carries.
pub fn count(host: &mut dyn Host, p: &PlayerRef, id: &str) -> u32 {
    host.inv_items(p)
        .iter()
        .map(|v| match v {
            Value::Item {
                count, meta: Some(m), ..
            } if m.custom.as_deref() == Some(id) => *count,
            _ => 0,
        })
        .sum()
}

/// The custom id of an item value.
pub fn id_of(v: &Value) -> Option<&str> {
    match v {
        Value::Item { meta: Some(m), .. } => m.custom.as_deref(),
        _ => None,
    }
}

// ---------- expressions and effects ----------

#[derive(Debug, Clone, PartialEq)]
pub enum CustomExpr {
    /// `custom item "id"`.
    Make(Expr),
    /// `custom item id of <item>`.
    IdOf(Expr),
    /// `all custom items`.
    All,
}

impl CustomExpr {
    pub fn ty(&self) -> Ty {
        match self {
            CustomExpr::Make(_) => Ty::Item,
            CustomExpr::IdOf(_) => Ty::Text,
            CustomExpr::All => Ty::List,
        }
    }
}

pub const EFFECT_PATTERNS: &[(&str, crate::compile::EffKind)] = &[(
    "refresh [the] custom items of %player%",
    crate::compile::EffKind::CustomRefresh,
)];

impl P<'_> {
    /// `custom item "x"`, `custom item id of x`, `all custom items`. The
    /// first word is already read.
    pub(crate) fn custom_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        // The pattern matcher tries growing spans and gives up on one that
        // fails without reaching its end, so looking past the end must be noted.
        let at = |p: &P, n: usize, lit: &str| match p.toks.get(p.pos + n) {
            Some(t) => t.is_lit(lit),
            None => {
                p.hit_end.set(true);
                false
            }
        };
        let make = |e: CustomExpr| Ok(Some(Expr::Custom(Box::new(e))));
        if lw == "all" {
            let skip = if at(self, 0, "of") && at(self, 1, "the") {
                2
            } else {
                usize::from(at(self, 0, "the"))
            };
            if at(self, skip, "custom") && at(self, skip + 1, "items") {
                self.pos += skip + 2;
                return make(CustomExpr::All);
            }
            return Ok(None);
        }
        if lw != "custom" {
            return Ok(None);
        }
        let id_of = if at(self, 0, "id") && at(self, 1, "of") {
            Some(2)
        } else if at(self, 0, "item") && at(self, 1, "id") && at(self, 2, "of") {
            Some(3)
        } else {
            None
        };
        if let Some(n) = id_of {
            self.pos += n;
            let of = self.primary()?;
            return make(CustomExpr::IdOf(of));
        }
        if at(self, 0, "item") {
            if self.toks.get(self.pos + 1).is_some() {
                self.pos += 1;
                let id = self.primary()?;
                return make(CustomExpr::Make(id));
            }
            self.hit_end.set(true);
        }
        Ok(None)
    }
}

impl Engine {
    #[inline(never)]
    pub(crate) fn custom_expr(
        &mut self,
        e: &CustomExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match e {
            CustomExpr::Make(id) => {
                let id = self.text(id, ex, host)?.to_ascii_lowercase();
                get(&id).ok_or_else(|| unknown_item(&id))?.value(true)
            }
            CustomExpr::IdOf(item) => {
                let v = self.eval(item, ex, host)?;
                id_of(&v).map_or(Value::None, |i| Value::Text(i.to_string()))
            }
            CustomExpr::All => Value::List(all().iter().map(|i| i.value(true)).collect()),
        })
    }

    #[inline(never)]
    pub(crate) fn custom_refresh(
        &mut self,
        who: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let v = self.eval(who, ex, host)?;
        let list = match v {
            Value::List(l) => l,
            v => vec![v],
        };
        for v in list {
            if let Some(p) = online(&v, &mut ex.seen, host) {
                host.custom_refresh(&p);
            }
        }
        Ok(())
    }
}

// ---------- parsing ----------

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/'))
}

const KEYS: &[&str] = &[
    "item",
    "lore",
    "model",
    "rarity",
    "glint",
    "max stack",
    "durability",
    "attack damage",
    "attack speed",
    "cooldown",
    "food",
    "wear",
    "armor",
    "max health",
    "glider",
    "tool",
];
const FOOD_KEYS: &[&str] = &["hunger", "saturation", "always edible", "eat time", "effects"];
const TOOL_KEYS: &[&str] = &["mining speed", "mines", "damage per block"];

struct Errs<'a> {
    file: &'a str,
    out: &'a mut Vec<ScriptError>,
}

impl Errs<'_> {
    fn at(&mut self, line: usize, msg: impl Into<String>) {
        self.out.push(ScriptError::new(self.file, line, msg));
    }

    fn unknown(&mut self, line: usize, what: &str, got: &str, known: &[&str]) {
        let mut e = ScriptError::new(self.file, line, format!("unknown {what} '{got}'"));
        e.suggestions = closest(got, known.iter().copied(), 2);
        self.out.push(e);
    }
}

fn number(v: &str, lo: f64, hi: f64) -> Result<f64, String> {
    match v.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && n >= lo && n <= hi => Ok(n),
        _ => Err(format!("expected a number from {lo} to {hi}, got '{v}'")),
    }
}

fn integer(v: &str, lo: u32, hi: u32) -> Result<u32, String> {
    match v.trim().parse::<u32>() {
        Ok(n) if n >= lo && n <= hi => Ok(n),
        _ => Err(format!("expected a whole number from {lo} to {hi}, got '{v}'")),
    }
}

fn boolean(v: &str) -> Result<bool, String> {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" => Ok(true),
        "false" | "no" => Ok(false),
        _ => Err(format!("expected true or false, got '{v}'")),
    }
}

/// A timespan like `2 seconds`, in ticks.
fn ticks(v: &str, lo: u32, hi: u32) -> Result<u32, String> {
    let ms = crate::drops_border_leashes::parse_span(&v.trim().to_ascii_lowercase());
    let t = ms.map(crate::timespans::to_ticks).unwrap_or(0);
    match u32::try_from(t) {
        Ok(t) if ms.is_some() && t >= lo && t <= hi => Ok(t),
        _ => Err(format!(
            "expected a time from {} to {} seconds like '2 seconds', got '{v}'",
            f64::from(lo) / 20.0,
            f64::from(hi) / 20.0
        )),
    }
}

/// Text written in quotes, without `%...%`.
fn plain(parts: &[Part]) -> Option<String> {
    parts
        .iter()
        .map(|p| match p {
            Part::Lit(s) => Some(s.as_str()),
            Part::Expr(_) => None,
        })
        .collect()
}

fn const_text(e: &Expr) -> Result<String, String> {
    match e {
        Expr::Text(p) => plain(p),
        _ => None,
    }
    .ok_or_else(|| "custom item texts are fixed: no %...% or variables".to_string())
}

/// `"a", "b" and "c"`.
fn text_list(v: &str) -> Result<Vec<String>, String> {
    let bad = || "expected texts in quotes, like \"one\", \"two\"".to_string();
    let toks = lex(v)?;
    let env = Env::default();
    let mut out = Vec::new();
    for t in &toks {
        match t {
            Tok::Str(s) => {
                let parts = crate::expr::parse_template(s, &env)?;
                out.push(plain(&parts).ok_or_else(|| "custom item texts are fixed: no %...%".to_string())?);
            }
            t if t.is_lit(",") || t.is_lit("and") => {}
            _ => return Err(bad()),
        }
    }
    if out.is_empty() {
        return Err(bad());
    }
    Ok(out)
}

/// `item: diamond sword named "&cRuby Sword"`.
fn base_item(v: &str, item: &mut CustomItem) -> Result<(), String> {
    let bad = || format!("expected an item like 'diamond sword' or 'paper named \"Pie\"', got '{v}'");
    let env = Env::default();
    let mut e = parse_expr(&lex(v)?, &env).map_err(|_| bad())?;
    if let Expr::ItemMeta(m) = e {
        if let Some(n) = &m.name {
            item.name = Some(const_text(n)?);
        }
        for l in &m.lore {
            item.lore.push(const_text(l)?);
        }
        for s in &m.enchants {
            let (id, level) = match s {
                Expr::Enchant(e) => (e.0.clone(), e.1),
                e => crate::item_meta::split_spec(&const_text(e)?)
                    .ok_or_else(|| "unknown enchantment".to_string())?,
            };
            item.enchants.push((id, level.max(1)));
        }
        e = m.base;
    }
    match e {
        Expr::Item { id, count: 1 } if id != "air" && crate::items::is_known(&id) => {
            item.base = id;
            Ok(())
        }
        _ => Err(bad()),
    }
}

/// `regeneration 2 for 5 seconds, speed for 1 minute`.
fn effects(v: &str) -> Result<Vec<FoodEffect>, String> {
    let mut out = Vec::new();
    for part in v.split(',').flat_map(|p| p.split(" and ")) {
        let part = part.trim().to_ascii_lowercase();
        let Some((what, time)) = part.split_once(" for ") else {
            return Err(format!("expected '<effect> [level] for <time>', got '{part}'"));
        };
        let (name, level) = match what.trim().rsplit_once(' ') {
            Some((n, l)) if l.parse::<u32>().is_ok() => (n, integer(l, 1, 256)?),
            _ => (what.trim(), 1),
        };
        let name = name.trim().replace(' ', "_");
        let Some(effect) = EFFECTS.iter().position(|e| *e == name) else {
            let near = closest(&name, EFFECTS.iter().copied(), 1);
            return Err(format!(
                "unknown effect '{name}', did you mean '{}'?",
                near.first().map_or("speed", String::as_str)
            ));
        };
        out.push(FoodEffect {
            effect: effect as u16,
            level,
            ticks: ticks(time, 1, 20 * 3600 * 24)?,
        });
    }
    if out.len() > MAX_EFFECTS {
        return Err(format!("at most {MAX_EFFECTS} effects"));
    }
    Ok(out)
}

/// `stone, "#minecraft:logs" or mineable/pickaxe`.
fn mines(v: &str, tool: &mut Tool) -> Result<(), String> {
    let parts: Vec<&str> = v
        .split(',')
        .flat_map(|p| p.split(" or "))
        .flat_map(|p| p.split(" and "))
        .map(|p| p.trim().trim_matches('"').trim())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() || parts.len() > MAX_MINES {
        return Err(format!("expected 1 to {MAX_MINES} blocks or tags"));
    }
    for part in parts {
        let lower = part.to_ascii_lowercase();
        let tag = lower.strip_prefix('#').or_else(|| lower.strip_prefix("tag "));
        if let Some(tag) = tag {
            let tag = crate::skbee_recipes_advancements::namespaced(tag.trim(), "minecraft");
            if !BLOCK_TAGS.iter().any(|(t, _)| *t == tag) {
                let near = closest(&tag, BLOCK_TAGS.iter().map(|(t, _)| *t), 1);
                return Err(format!(
                    "unknown block tag '{tag}', did you mean '{}'?",
                    near.first().map_or("minecraft:logs", String::as_str)
                ));
            }
            tool.tags.push(tag);
            continue;
        }
        let name = lower.trim_start_matches("minecraft:").replace(' ', "_");
        let found = [
            Some(name.as_str()),
            name.strip_suffix("es"),
            name.strip_suffix('s'),
        ]
        .into_iter()
        .flatten()
        .find_map(|n| {
            let i = BLOCK_IDS.binary_search_by_key(&n, |(b, _)| b).ok()?;
            BLOCK_IDS.get(i).map(|(_, id)| *id)
        });
        let Some(id) = found else {
            let near = closest(&name, BLOCK_IDS.iter().map(|(b, _)| *b), 1);
            return Err(format!(
                "unknown block '{part}', did you mean '{}'?",
                near.first().map_or("stone", String::as_str)
            ));
        };
        tool.blocks.push(id);
    }
    Ok(())
}

/// Split `key: value`; `key:` with lines below gives an empty value.
fn entry(l: &Line) -> (String, &str) {
    match l.text.split_once(':') {
        Some((k, v)) => (k.trim().to_ascii_lowercase(), v.trim()),
        None => (l.text.trim().to_ascii_lowercase(), ""),
    }
}

fn food_section(l: &Line, errs: &mut Errs) -> Food {
    let mut f = Food {
        hunger: 0,
        saturation: 0.0,
        always: false,
        eat_ticks: 32,
        effects: Vec::new(),
    };
    for c in &l.children {
        let (k, v) = entry(c);
        let r = match k.as_str() {
            "hunger" => integer(v, 0, 20).map(|n| f.hunger = n),
            "saturation" => number(v, 0.0, 20.0).map(|n| f.saturation = n as f32),
            "always edible" => boolean(v).map(|b| f.always = b),
            "eat time" => ticks(v, 1, 20 * 600).map(|t| f.eat_ticks = t),
            "effects" => effects(v).map(|e| f.effects = e),
            _ => {
                errs.unknown(c.num, "food key", &k, FOOD_KEYS);
                continue;
            }
        };
        if let Err(m) = r {
            errs.at(c.num, m);
        }
    }
    f
}

fn tool_section(l: &Line, errs: &mut Errs) -> Tool {
    let mut t = Tool {
        speed: 1.0,
        ..Tool::default()
    };
    for c in &l.children {
        let (k, v) = entry(c);
        let r = match k.as_str() {
            "mining speed" => number(v, 0.0, 1000.0).map(|n| t.speed = n as f32),
            "mines" => mines(v, &mut t),
            "damage per block" => integer(v, 0, 1000).map(|n| t.per_block = n),
            _ => {
                errs.unknown(c.num, "tool key", &k, TOOL_KEYS);
                continue;
            }
        };
        if let Err(m) = r {
            errs.at(c.num, m);
        }
    }
    t
}

/// An `on ...:` inside an item, compiled like the ordinary event.
fn trigger(
    file: &str,
    l: &Line,
    sigs: &Arc<Vec<Sig>>,
    item: &mut CustomItem,
    triggers: &mut Vec<Trigger>,
    errs: &mut Errs,
) {
    let lower = l.head().to_ascii_lowercase();
    let written = lower.strip_prefix("on ").unwrap_or(&lower).trim();
    let (name, suffix) = match written.find(" with priority ") {
        Some(i) => written.split_at(i),
        None => (written, ""),
    };
    let Some(&(_, event, ev)) = TRIGGERS.iter().find(|(n, _, _)| *n == name.trim()) else {
        let known: Vec<&str> = TRIGGERS.iter().map(|(n, _, _)| *n).collect();
        errs.unknown(l.num, "item event", name, &known);
        return;
    };
    let header = Line {
        num: l.num,
        text: format!("on {event}{suffix}:"),
        children: l.children.clone(),
    };
    let (mut compiled, errors) = compile_triggers(file, std::slice::from_ref(&header), sigs, &mut Vec::new());
    errs.out.extend(errors);
    for t in &mut compiled {
        t.item = Some(ItemTrigger {
            id: item.id.clone(),
            ev,
        });
        if ev == ItemEv::Eat {
            for (i, ins) in t.code.instrs.iter().enumerate() {
                if matches!(ins, Instr::Eff(Effect::Cancel)) {
                    errs.at(
                        t.code.lines.get(i).copied().unwrap_or(l.num),
                        "'on eat' runs after the item is eaten and can't be cancelled; cancel 'on right click' instead",
                    );
                }
            }
        }
        item.events |= ev.bit();
    }
    triggers.append(&mut compiled);
}

/// One `custom item "id":` block.
pub(crate) fn block(
    file: &str,
    top: &Line,
    sigs: &Arc<Vec<Sig>>,
    triggers: &mut Vec<Trigger>,
    errors: &mut Vec<ScriptError>,
    items: &mut Vec<(Arc<str>, usize, Arc<CustomItem>)>,
) {
    let mut errs = Errs { file, out: errors };
    let head = top.head();
    let id = head
        .get("custom item".len()..)
        .map(str::trim)
        .and_then(|s| s.strip_prefix('"'))
        .and_then(|s| s.strip_suffix('"'));
    let Some(id) = id else {
        errs.at(top.num, "expected 'custom item \"id\":'");
        return;
    };
    if !valid_id(id) {
        errs.at(
            top.num,
            format!(
                "'{id}' is not an item id: use letters, digits, _ - . : / and at most {MAX_ID} characters"
            ),
        );
        return;
    }
    let id = id.to_ascii_lowercase();
    if let Some((first, line, _)) = items.iter().find(|(_, _, i)| *i.id == *id) {
        let msg = format!("custom item \"{id}\" is defined twice (first in {first}, line {line})");
        errs.at(top.num, msg);
        return;
    }
    let mut item = CustomItem {
        id: id.into(),
        ..CustomItem::default()
    };
    let mut mine = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    // Line numbers for the checks that need several keys.
    let mut lines: HashMap<&'static str, usize> = HashMap::new();
    let mut item_line_ok = false;
    for c in &top.children {
        let lower = c.text.to_ascii_lowercase();
        if lower.starts_with("on ") && c.opens_block() {
            trigger(file, c, sigs, &mut item, &mut mine, &mut errs);
            continue;
        }
        let (k, v) = entry(c);
        let Some(&key) = KEYS.iter().find(|x| **x == k) else {
            errs.unknown(c.num, "custom item key", &k, KEYS);
            continue;
        };
        if seen.contains(&k) {
            errs.at(c.num, format!("'{key}' is written twice"));
            continue;
        }
        seen.push(k.clone());
        lines.insert(key, c.num);
        let section = matches!(key, "food" | "tool");
        if section != (v.is_empty() && !c.children.is_empty()) {
            let m = if section {
                format!("'{key}:' is a section: put its keys on the lines below")
            } else {
                format!("'{key}' needs a value on the same line")
            };
            errs.at(c.num, m);
            continue;
        }
        let r = match key {
            "item" => base_item(v, &mut item).map(|()| item_line_ok = true),
            "lore" => text_list(v).and_then(|l| {
                item.lore = l;
                if item.lore.len() > MAX_LORE {
                    item.lore.truncate(MAX_LORE);
                    return Err(format!("at most {MAX_LORE} lore lines"));
                }
                Ok(())
            }),
            "model" => text_list(v).and_then(|l| {
                let m = l.first().cloned().unwrap_or_default();
                let ok = l.len() == 1
                    && !m.is_empty()
                    && m.len() <= 256
                    && m.matches(':').count() <= 1
                    && m.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.:/".contains(c));
                if !ok {
                    return Err("a model is one id like \"myserver:ruby_sword\" (lower case)".to_string());
                }
                item.model = Some(crate::skbee_recipes_advancements::namespaced(&m, "minecraft"));
                Ok(())
            }),
            "rarity" => {
                const R: [&str; 4] = ["common", "uncommon", "rare", "epic"];
                match R.iter().position(|r| v.eq_ignore_ascii_case(r)) {
                    Some(i) => {
                        item.rarity = Some(i as u8);
                        Ok(())
                    }
                    None => {
                        errs.unknown(c.num, "rarity", v, &R);
                        Ok(())
                    }
                }
            }
            "glint" => boolean(v).map(|b| item.glint = Some(b)),
            "max stack" => integer(v, 1, 99).map(|n| item.max_stack = Some(n as u8)),
            "durability" => integer(v, 1, 1_000_000).map(|n| item.durability = Some(n)),
            "attack damage" => number(v, 0.0, 2048.0).map(|n| item.attack_damage = Some(n)),
            "attack speed" => number(v, 0.0, 1024.0).map(|n| item.attack_speed = Some(n)),
            "cooldown" => ticks(v, 4, 20 * 3600).map(|t| item.cooldown_ticks = Some(t)),
            "wear" => match WearSlot::parse(&v.to_ascii_lowercase()) {
                Some(w) => {
                    item.wear = Some(w);
                    Ok(())
                }
                None => {
                    errs.unknown(
                        c.num,
                        "wear slot",
                        v,
                        &["head", "chest", "legs", "feet", "off hand"],
                    );
                    Ok(())
                }
            },
            "armor" => number(v, 0.0, 30.0).map(|n| item.armor = Some(n)),
            "max health" => number(v, -19.0, 1004.0).map(|n| item.max_health = Some(n)),
            "glider" => boolean(v).map(|b| item.glider = b),
            "food" => {
                item.food = Some(food_section(c, &mut errs));
                Ok(())
            }
            "tool" => {
                item.tool = Some(tool_section(c, &mut errs));
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(m) = r {
            errs.at(c.num, m);
        }
    }
    if !item_line_ok {
        if !seen.iter().any(|k| k == "item") {
            errs.at(top.num, "a custom item needs 'item: <vanilla item>'");
        }
        return;
    }
    let line = |k: &str| lines.get(k).copied().unwrap_or(top.num);
    let wearable = item.wear.is_some() || WearSlot::of_base(&item.base).is_some();
    if item.durability.is_some() && item.max_stack.is_some_and(|n| n > 1) {
        errs.at(
            line("max stack"),
            "an item with durability can't stack: leave 'max stack' out",
        );
        item.max_stack = None;
    }
    if item.armor.is_some() && !wearable {
        errs.at(line("armor"), "'armor' needs 'wear:' (or an armor item)");
        item.armor = None;
    }
    if item.glider && !wearable {
        errs.at(line("glider"), "'glider' needs 'wear:' (or an armor item)");
        item.glider = false;
    }
    if item.has(ItemEv::Eat) && !item.edible() {
        errs.at(
            top.num,
            "'on eat' needs a 'food:' section (or a vanilla food as the item)",
        );
    }
    if (item.has(ItemEv::Wear) || item.has(ItemEv::TakeOff)) && !wearable {
        errs.at(
            top.num,
            "'on wear' and 'on take off' need 'wear:' (or an armor item)",
        );
    }
    triggers.append(&mut mine);
    items.push((file.into(), top.num, Arc::new(item)));
}
