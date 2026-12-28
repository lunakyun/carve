//! Game side of `carve_core::custom_items`: building the stacks, reading the
//! id back, and the events that only custom items need.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use carve_core::custom_items::{
    self as core, Attr, Comp, CustomItem, DATA_KEY, DATA_NAMESPACE, ItemEv, ItemHit, ModSlot,
};
use carve_core::events_world_vehicles::ExtEvent;
use carve_core::item_meta::ItemMeta;
use carve_core::{EventCtx, EventExtra, EventKind, PlayerRef, Value};
use pumpkin_plugin_api::common::{Hand, NbtTag, NbtTree};
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::events::{EventData, InteractAction, PlayerInteractEvent};
use pumpkin_plugin_api::item_stack::{ItemAttributeModifier, ItemStack};
use pumpkin_plugin_api::wit::pumpkin::plugin::attributes::{Attribute, AttributeModifier, ModifierOperation};
use pumpkin_plugin_api::wit::pumpkin::plugin::data_components::DataComponent;
use pumpkin_plugin_api::wit::pumpkin::plugin::enchantments::AttributeModifierSlot;
use pumpkin_plugin_api::{Player, Server, uuid};

use super::{ApiLevel, State, TickHost, WasmHost, gaps, inv, player_ref, plog};

/// Most stacks one `drop` of custom items makes.
const MAX_DROPPED_STACKS: u32 = 64;
/// Player inventory slots: 0-35, then boots, leggings, chestplate, helmet, off hand.
const SLOTS: u32 = 41;

struct Eating {
    uuid: String,
    group: String,
    deadline: u64,
    hit: ItemHit,
    base: String,
}

// Plain statics: exports run as separate wasip3 tasks, which do not share
// thread locals.
static EATING: Mutex<Vec<Eating>> = Mutex::new(Vec::new());
/// Custom ids worn last time, by player uuid: boots, leggings, chestplate, helmet.
static WORN: Mutex<Vec<(String, [Option<String>; 4])>> = Mutex::new(Vec::new());

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The custom item id a stack carries.
pub fn read_id(stack: &ItemStack) -> Option<String> {
    let tree = stack.get_custom_data(DATA_NAMESPACE, DATA_KEY)?;
    match tree.tags.get(tree.root as usize) {
        Some(NbtTag::StringTag(s)) => Some(s.clone()),
        _ => None,
    }
}

fn data_component(c: Comp) -> DataComponent {
    use DataComponent as D;
    match c {
        Comp::Rarity => D::Rarity,
        Comp::MaxStackSize => D::MaxStackSize,
        Comp::MaxDamage => D::MaxDamage,
        Comp::Damage => D::Damage,
        Comp::Food => D::Food,
        Comp::Consumable => D::Consumable,
        Comp::UseCooldown => D::UseCooldown,
        Comp::Equippable => D::Equippable,
        Comp::Glider => D::Glider,
        Comp::Tool => D::Tool,
    }
}

fn attribute(a: Attr) -> Attribute {
    match a {
        Attr::AttackDamage => Attribute::AttackDamage,
        Attr::AttackSpeed => Attribute::AttackSpeed,
        Attr::Armor => Attribute::Armor,
        Attr::MaxHealth => Attribute::MaxHealth,
    }
}

fn mod_slot(s: ModSlot) -> AttributeModifierSlot {
    match s {
        ModSlot::MainHand => AttributeModifierSlot::MainHand,
        ModSlot::OffHand => AttributeModifierSlot::OffHand,
        ModSlot::Feet => AttributeModifierSlot::Feet,
        ModSlot::Legs => AttributeModifierSlot::Legs,
        ModSlot::Chest => AttributeModifierSlot::Chest,
        ModSlot::Head => AttributeModifierSlot::Head,
    }
}

/// Put the definition's components, attributes and id on a stack. The name,
/// lore and enchantments come from the item value.
fn dress(stack: &ItemStack, def: &CustomItem) {
    let had_damage = stack
        .get_components()
        .iter()
        .any(|c| c.component == DataComponent::Damage);
    let wanted = def.components();
    for (c, bytes) in &wanted {
        if *c == Comp::Damage && had_damage {
            continue;
        }
        stack.set_component(data_component(*c), bytes);
    }
    // Bytes the server can't read are ignored without an error: check.
    let now = stack.get_components();
    for (c, _) in &wanted {
        if !now.iter().any(|x| x.component == data_component(*c)) {
            plog(
                ApiLevel::Warn,
                &format!(
                    "custom item {}: the server did not take its {c:?} component",
                    def.id
                ),
            );
        }
    }
    if let Some(m) = &def.model {
        stack.set_item_model(Some(m));
    }
    if let Some(g) = def.glint {
        stack.set_enchantment_glint_override(Some(g));
    }
    for m in def.modifiers() {
        let attr = attribute(m.attr);
        stack.remove_attribute_modifiers(attr);
        let mut id = m.id.to_string();
        // An item whose only default is this attribute still has it: take its
        // id, so ours replaces the value and is not added to it.
        if let Some(d) = stack
            .get_attribute_modifiers()
            .into_iter()
            .find(|d| d.attribute == attr && d.slot == mod_slot(m.slot))
        {
            id = d.modifier.id;
        }
        stack.add_attribute_modifier(&ItemAttributeModifier {
            attribute: attr,
            modifier: AttributeModifier {
                id,
                amount: m.amount,
                operation: ModifierOperation::Add,
            },
            slot: mod_slot(m.slot),
        });
    }
}

/// Mark a new stack as the custom item of `meta`, with its stats when a script
/// still defines it.
pub fn apply(stack: &ItemStack, meta: &ItemMeta) {
    let Some(id) = &meta.custom else { return };
    if let Some(def) = core::get(id) {
        dress(stack, &def);
    }
    let tree = NbtTree {
        root: 0,
        tags: vec![NbtTag::StringTag(id.clone())],
    };
    stack.set_custom_data(DATA_NAMESPACE, DATA_KEY, &tree);
    if read_id(stack).as_deref() != Some(id.as_str()) {
        plog(
            ApiLevel::Warn,
            &format!("custom item {id}: could not store its id"),
        );
    }
}

/// Take what the old definition set off a stack, then apply the loaded one.
/// Amount, wear and other data stay.
fn refresh_stack(stack: &ItemStack, def: &CustomItem) {
    for c in core::MANAGED {
        stack.remove_component(data_component(*c));
    }
    stack.set_item_model(None);
    stack.set_enchantment_glint_override(None);
    stack.clear_attribute_modifiers();
    dress(stack, def);
    stack.set_custom_name(def.name.as_deref().map(super::text));
    let lore: Vec<_> = def.lore.iter().map(|l| super::text(l)).collect();
    stack.set_lore(lore);
    for (id, level) in &def.enchants {
        if let Some(e) = gaps::enchantment(id) {
            stack.add_enchantment(e, *level);
        }
    }
}

fn slot_get(pl: &Player, slot: u32) -> Option<ItemStack> {
    let pi = pl.get_inventory();
    match slot {
        0..=35 => pi.as_inventory().get_item(slot),
        36 => pi.get_boots(),
        37 => pi.get_leggings(),
        38 => pi.get_chestplate(),
        39 => pi.get_helmet(),
        _ => pi.get_off_hand(),
    }
}

fn slot_set(pl: &Player, slot: u32, stack: Option<ItemStack>) {
    let pi = pl.get_inventory();
    match slot {
        0..=35 => pi.as_inventory().set_item(slot, stack),
        36 => pi.set_boots(stack),
        37 => pi.set_leggings(stack),
        38 => pi.set_chestplate(stack),
        39 => pi.set_helmet(stack),
        _ => pi.set_off_hand(stack),
    }
}

/// Drop `count` of an item value at a place. Runs as a queued host call, since
/// spawning the item fires events.
pub fn drop_at(server: &Server, v: &Value, at: (f64, f64, f64), world: Option<&str>) -> bool {
    let Value::Item { id, count, meta } = v else {
        return false;
    };
    let world = match world {
        Some(w) => server.get_world_by_name(w),
        None => server.get_all_worlds().into_iter().next(),
    };
    let Some(world) = world else { return false };
    let Some(one) = gaps::stack_of(v) else {
        return false;
    };
    let max = u32::from(one.get_max_count()).max(1);
    let mut left = *count;
    let mut stacks = Vec::new();
    while left > 0 && stacks.len() < MAX_DROPPED_STACKS as usize {
        let n = left.min(max);
        let part = Value::Item {
            id: id.clone(),
            count: n,
            meta: meta.clone(),
        };
        stacks.extend(gaps::stack_of(&part));
        left -= n;
    }
    defer(move || async move {
        for s in stacks {
            world.drop_item(at, s).await;
        }
    });
    true
}

impl WasmHost<'_> {
    pub(super) fn inv_item(&mut self, p: &PlayerRef, current: bool, slot: i64) -> Option<Value> {
        let pl = self.get(p)?;
        let stack = inv::get_stack(pl, &p.uuid, current, slot)?;
        // Custom items carry their whole meta; others stay type and amount.
        if read_id(&stack).is_some() {
            return Some(gaps::value_of(&stack));
        }
        let (id, count) = inv::pair(&stack);
        Some(Value::Item {
            id,
            count,
            meta: None,
        })
    }

    pub(super) fn custom_remove(&mut self, p: &PlayerRef, id: &str, count: u32) -> u32 {
        let Some(pl) = self.get(p) else { return 0 };
        let mut left = count;
        for slot in 0..SLOTS {
            if left == 0 {
                break;
            }
            let Some(s) = slot_get(pl, slot) else { continue };
            if read_id(&s).as_deref() != Some(id) {
                continue;
            }
            let have = u32::from(s.get_count());
            let take = have.min(left);
            left -= take;
            if take == have {
                slot_set(pl, slot, None);
            } else {
                s.set_count((have - take) as u8);
                slot_set(pl, slot, Some(s));
            }
        }
        count - left
    }

    pub(super) fn custom_refresh(&mut self, p: &PlayerRef) -> u32 {
        let Some(pl) = self.get(p) else { return 0 };
        let mut n = 0;
        for slot in 0..SLOTS {
            let Some(s) = slot_get(pl, slot) else { continue };
            if let Some(def) = read_id(&s).and_then(|id| core::get(&id)) {
                refresh_stack(&s, &def);
                slot_set(pl, slot, Some(s));
                n += 1;
            }
        }
        n
    }

    pub(super) fn custom_drop(
        &mut self,
        item: &Value,
        at: (f64, f64, f64),
        world: Option<&str>,
        _still: bool,
    ) -> bool {
        drop_at(self.server, item, at, world)
    }
}

// ---------- events ----------

fn hit(def: &CustomItem, ev: ItemEv, only: bool) -> Box<ItemHit> {
    Box::new(ItemHit {
        id: def.id.clone(),
        ev,
        only,
    })
}

/// The item in the player's main hand, when it has a trigger for `ev`.
pub fn held_hit(pl: &Player, ev: ItemEv) -> Option<Box<ItemHit>> {
    if !core::wants(ev) {
        return None;
    }
    let def = core::get(&read_id(&pl.get_item_in_hand(Hand::Right)?)?)?;
    def.has(ev).then(|| hit(&def, ev, false))
}

/// The custom id of the held item, if it is an item of this type. For events
/// that only name the item (`on drop`).
pub fn held_id(pl: &Player, item: &str) -> Option<String> {
    if !core::any() {
        return None;
    }
    let s = pl.get_item_in_hand(Hand::Right)?;
    (inv::pair(&s).0 == item).then(|| read_id(&s)).flatten()
}

/// The custom id of an item entity of this type lying next to the player (the
/// pick up event only names the item type).
pub fn nearby_drop_id(server: &Server, pl: &Player, item: &str, count: u32) -> Option<String> {
    if !core::any() {
        return None;
    }
    let (x, y, z) = pl.get_position();
    let world = server.get_world_by_name(&pl.get_world().get_name())?;
    for e in world.get_entities_in_box((x - 2.5, y - 2.0, z - 2.5), (x + 2.5, y + 3.0, z + 2.5)) {
        let Some(s) = e.get_item_stack() else { continue };
        if inv::pair(&s) == (item.to_string(), count) {
            return read_id(&s);
        }
    }
    None
}

/// The trigger of a click with a custom item, after its cooldown. Also starts
/// watching for the end of eating.
pub fn on_interact(st: &State, data: &EventData<PlayerInteractEvent>) -> Option<Box<ItemHit>> {
    let right = matches!(
        data.action,
        InteractAction::RightClickAir | InteractAction::RightClickBlock
    );
    let used = if right {
        core::wants(ItemEv::RightClick) || core::wants(ItemEv::Eat) || core::any_cooldown()
    } else {
        core::wants(ItemEv::LeftClick)
    };
    if !used {
        return None;
    }
    let pl = &data.player;
    let def = core::get(&read_id(&pl.get_item_in_hand(data.hand)?)?)?;
    if !right {
        return def
            .has(ItemEv::LeftClick)
            .then(|| hit(&def, ItemEv::LeftClick, false));
    }
    if def.cooldown_ticks.is_some() || def.edible() {
        let group = def.group();
        if pl.is_on_cooldown(&group) {
            return None;
        }
        if def.edible() {
            // The server starts the cooldown when the eating is done.
            if def.has(ItemEv::Eat) {
                watch_eating(st, pl, &def, group);
            }
        } else if let Some(t) = def.cooldown_ticks {
            pl.start_cooldown(&group, i32::try_from(t).unwrap_or(i32::MAX));
        }
    }
    def.has(ItemEv::RightClick)
        .then(|| hit(&def, ItemEv::RightClick, false))
}

fn watch_eating(st: &State, pl: &Player, def: &Arc<CustomItem>, group: String) {
    let uuid = uuid::to_string(pl.get_id());
    let mut e = lock(&EATING);
    e.retain(|x| x.uuid != uuid);
    e.push(Eating {
        uuid,
        group,
        deadline: st.hs.tick + u64::from(def.eat_ticks()) + 40,
        hit: *hit(def, ItemEv::Eat, true),
        base: def.base.clone(),
    });
}

fn eating_tick(server: &Server, st: &mut State, host: &mut WasmHost) {
    if lock(&EATING).is_empty() {
        return;
    }
    let now = st.hs.tick;
    let mut done = Vec::new();
    lock(&EATING).retain(|x| {
        let Some(pl) = uuid::parse(&x.uuid).and_then(|id| server.get_player_by_uuid(id)) else {
            return false;
        };
        if pl.is_on_cooldown(&x.group) {
            done.push((player_ref(&pl), x.hit.clone(), x.base.clone()));
            return false;
        }
        now < x.deadline
    });
    for (p, item_hit, base) in done {
        let extra = EventExtra {
            item: Some((base, 1)),
            custom: Some(item_hit.id.to_string()),
            ..Default::default()
        };
        let mut ctx = EventCtx::with_extra(p, extra);
        ctx.item_hit = Some(Box::new(item_hit));
        let mut th = TickHost {
            inner: host,
            hs: &mut st.hs,
        };
        st.engine.fire(EventKind::Consume, ctx, &mut th);
    }
}

fn armor_tick(server: &Server, st: &mut State, host: &mut WasmHost) {
    if !st.hs.tick.is_multiple_of(4) || !(core::wants(ItemEv::Wear) || core::wants(ItemEv::TakeOff)) {
        return;
    }
    const NAMES: [&str; 4] = ["boots", "leggings", "chestplate", "helmet"];
    let mut changes: Vec<(PlayerRef, usize, Option<String>, Option<String>)> = Vec::new();
    let players = server.get_all_players();
    {
        let mut w = lock(&WORN);
        let mut seen = Vec::with_capacity(players.len());
        for pl in &players {
            let who = player_ref(pl);
            let now: [Option<String>; 4] =
                std::array::from_fn(|i| slot_get(pl, 36 + i as u32).and_then(|s| read_id(&s)));
            if let Some((_, before)) = w.iter().find(|(u, _)| *u == who.uuid) {
                for i in 0..4 {
                    if before[i] != now[i] {
                        changes.push((who.clone(), i, before[i].clone(), now[i].clone()));
                    }
                }
            }
            seen.push((who.uuid, now));
        }
        *w = seen;
    }
    for (p, slot, old, new) in changes {
        let value = |id: &Option<String>| {
            id.as_deref()
                .and_then(core::get)
                .map_or(Value::None, |d| d.value(false))
        };
        for (id, ev) in [(&old, ItemEv::TakeOff), (&new, ItemEv::Wear)] {
            let Some(def) = id.as_deref().and_then(core::get).filter(|d| d.has(ev)) else {
                continue;
            };
            let mut ctx = EventCtx::player(p.clone());
            ctx.args = vec![Value::Text(NAMES[slot].to_string()), value(&new), value(&old)];
            ctx.item_hit = Some(hit(&def, ev, true));
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine
                .fire(EventKind::WorldVehicles(ExtEvent::ArmorChange), ctx, &mut th);
        }
    }
}

/// Every tick. Costs two flag tests when no custom item needs it.
pub fn tick(server: &Server, st: &mut State, host: &mut WasmHost) {
    eating_tick(server, st, host);
    armor_tick(server, st, host);
}
