//! The plugin side of `carve_core::finish`.

use carve_core::finish::{FinOp, MobPart, hits_used};
use carve_core::{PlayerRef, Value};
use pumpkin_plugin_api::DamageType;
use pumpkin_plugin_api::common::{NbtTag, NbtTree};
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::display::TextDisplayEntity;
use pumpkin_plugin_api::uuid;
use pumpkin_plugin_api::world::{DyeColor, EquipmentSlot, MobData, VillagerProfession};

use super::expr_item_damage_facts::{FactState, damage_name};
use super::{WasmHost, world_name};

/// Where an entity keeps the values scripts stored on it.
const NAMESPACE: &str = "carve";
const KEY: &str = "data";
/// Entities whose last hit is remembered at most.
const MAX_HITS: usize = 4096;

/// What last hurt an entity: the damage type and who did it.
pub struct Hit {
    cause: String,
    by: Value,
}

fn key(v: &Value) -> Option<&str> {
    match v {
        Value::Player(p) => Some(&p.uuid),
        Value::Entity(e) => Some(&e.uuid),
        _ => None,
    }
}

/// `last attacker of x`, `last damage cause of x` and its changes.
pub fn hit_op(facts: &mut FactState, op: FinOp<'_>) -> Option<Value> {
    match op {
        FinOp::LastHit(v) => {
            let h = facts.last_hits.get(key(v)?)?;
            Some(Value::List(vec![Value::Text(h.cause.clone()), h.by.clone()]))
        }
        FinOp::SetCause(v, cause) => {
            let hit = Hit {
                cause: cause.unwrap_or("custom").to_string(),
                by: Value::None,
            };
            make_room(facts, key(v)?);
            facts.last_hits.insert(key(v)?.to_string(), hit);
            Some(Value::Bool(true))
        }
        _ => None,
    }
}

/// Keep the memory of hits bounded before one for `id` goes in.
fn make_room(facts: &mut FactState, id: &str) {
    if facts.last_hits.len() >= MAX_HITS && !facts.last_hits.contains_key(id) {
        facts.last_hits.clear();
    }
}

/// Remember a hit for scripts that ask. The by-entity event has no cause and
/// follows the plain one, so it only adds the attacker.
pub fn remember(
    facts: &mut FactState,
    host: &mut WasmHost<'_>,
    victim: i32,
    cause: Option<DamageType>,
    by: Option<i32>,
) {
    if !hits_used() {
        return;
    }
    let mut value = |id: i32| -> Option<Value> {
        let e = host.entity_by_id(id)?;
        Some(match host.get_by_uuid(&e.uuid) {
            Some(p) => Value::Player(PlayerRef {
                name: p.get_name(),
                uuid: e.uuid,
            }),
            None => Value::Entity(e),
        })
    };
    let Some(victim) = value(victim) else { return };
    let by = by.and_then(&mut value).unwrap_or(Value::None);
    let Some(id) = key(&victim) else { return };
    make_room(facts, id);
    let hit = facts.last_hits.entry(id.to_string()).or_insert_with(|| Hit {
        cause: String::new(),
        by: Value::None,
    });
    hit.by = by;
    if let Some(c) = cause {
        hit.cause = damage_name(c);
    }
}

impl WasmHost<'_> {
    pub(super) fn fin_op(&mut self, op: FinOp<'_>) -> Option<Value> {
        match op {
            FinOp::LastHit(_) | FinOp::SetCause(..) => None,
            FinOp::Lived(v, new) => {
                let e = self.thing_entity(v)?;
                if let Some(n) = new {
                    e.set_ticks_lived(n);
                }
                Some(Value::Num(f64::from(e.get_ticks_lived())))
            }
            FinOp::InWorld(v) => {
                let there = self.thing_entity(v).is_some_and(|e| e.is_valid() && !e.is_dead());
                Some(Value::Bool(there))
            }
            FinOp::MaxFreeze(v) => {
                let ticks = self.thing_entity(v)?.get_max_freeze_ticks();
                Some(Value::Num(f64::from(ticks)))
            }
            FinOp::Passenger(vehicle, rider, on) => {
                // Looked up when it runs: the script may have just spawned one.
                let vehicle = uuid::parse(key(vehicle)?)?;
                let rider = uuid::parse(key(rider)?)?;
                let worlds = self.server.get_all_worlds();
                defer(move || async move {
                    let find = |id| worlds.iter().find_map(|w| w.get_entity_by_uuid(id));
                    let (Some(vehicle), Some(rider)) = (find(vehicle), find(rider)) else {
                        return;
                    };
                    if on {
                        vehicle.add_passenger(rider).await;
                    } else {
                        vehicle.remove_passenger(rider).await;
                    }
                });
                Some(Value::Bool(true))
            }
            FinOp::Data(v, new) => {
                let e = self.thing_entity(v)?;
                match new {
                    Some("{}") => e.remove_custom_data(NAMESPACE, KEY),
                    Some(text) => e.set_custom_data(
                        NAMESPACE,
                        KEY,
                        &NbtTree {
                            root: 0,
                            tags: vec![NbtTag::StringTag(text.to_string())],
                        },
                    ),
                    None => {}
                }
                let tree = e.get_custom_data(NAMESPACE, KEY)?;
                match tree.tags.get(tree.root as usize)? {
                    NbtTag::StringTag(s) => Some(Value::Text(s.clone())),
                    _ => None,
                }
            }
            FinOp::Gear(v, slot, new) => {
                let slot = match slot {
                    36 => EquipmentSlot::Feet,
                    37 => EquipmentSlot::Legs,
                    38 => EquipmentSlot::Chest,
                    39 => EquipmentSlot::Head,
                    40 => EquipmentSlot::OffHand,
                    41 => EquipmentSlot::Body,
                    42 => EquipmentSlot::Saddle,
                    _ => return None,
                };
                let e = self.thing_entity(v)?;
                let living = e.as_living()?;
                match new {
                    Some(item) => {
                        let stack = match item {
                            Value::Item { id, .. } if id == "air" => None,
                            v => Some(super::gaps::stack_of(v)?),
                        };
                        defer(move || async move { living.set_equipment(slot, stack).await });
                        Some(Value::Bool(true))
                    }
                    None => Some(match living.get_equipment(slot) {
                        Some(s) => super::gaps::value_of(&s),
                        None => Value::Item {
                            id: "air".into(),
                            count: 1,
                            meta: None,
                        },
                    }),
                }
            }
            FinOp::Mob(v, part, new) => self.mob_part(v, part, new),
            FinOp::Loaded(name) => Some(Value::List(
                self.server
                    .get_world_by_name(name)?
                    .get_loaded_chunks()
                    .iter()
                    .map(|c| Value::Chunk {
                        x: c.get_x(),
                        z: c.get_z(),
                        world: Some(name.to_string()),
                    })
                    .collect(),
            )),
            FinOp::WorldUuid(name) => {
                let w = self.server.get_world_by_name(name)?;
                Some(Value::Text(uuid::to_string(w.get_uuid())))
            }
            FinOp::WorldOfUuid(id) => {
                let id = uuid::to_string(uuid::parse(id)?);
                self.server
                    .get_all_worlds()
                    .into_iter()
                    .find(|w| uuid::to_string(w.get_uuid()) == id)
                    .map(|w| Value::World(world_name(&w)))
            }
        }
    }

    fn mob_part(&mut self, v: &Value, part: MobPart, new: Option<&Value>) -> Option<Value> {
        let e = self.thing_entity(v)?;
        if let Some(d) = TextDisplayEntity::from_entity(&e) {
            if part != MobPart::Color {
                return None;
            }
            match new {
                Some(Value::Color { r, g, b }) => {
                    d.set_default_background(false);
                    d.set_background(i32::from_be_bytes([255, *r, *g, *b]));
                }
                Some(_) => d.set_default_background(true),
                None => {}
            }
            // The game's own background is black.
            let argb = if d.get_default_background() {
                0
            } else {
                d.get_background()
            };
            let [_, r, g, b] = argb.to_be_bytes();
            return Some(Value::Color { r, g, b });
        }
        let mob = e.as_mob()?;
        let data = mob.get_mob_data();
        let Some(new) = new else {
            return Some(match (part, data) {
                (MobPart::Color, MobData::Sheep(d)) => Value::Text(name(&d.color)),
                (MobPart::Color, MobData::Shulker(d)) => Value::Text(name(&d.color?)),
                (MobPart::Level, MobData::Villager(d)) => Value::Num(f64::from(d.level)),
                (MobPart::Experience, MobData::Villager(d)) => Value::Num(f64::from(d.experience)),
                (MobPart::Profession, MobData::Villager(d)) => Value::Text(name(&d.profession)),
                _ => return None,
            });
        };
        let data = match (part, new, data) {
            (MobPart::Color, Value::Text(t), MobData::Sheep(mut d)) => {
                d.color = dye(t)?;
                MobData::Sheep(d)
            }
            (MobPart::Color, Value::Text(t), MobData::Shulker(mut d)) => {
                d.color = Some(dye(t)?);
                MobData::Shulker(d)
            }
            (MobPart::Level, Value::Num(n), MobData::Villager(mut d)) => {
                d.level = *n as u8;
                MobData::Villager(d)
            }
            (MobPart::Experience, Value::Num(n), MobData::Villager(mut d)) => {
                d.experience = *n as u32;
                MobData::Villager(d)
            }
            (MobPart::Profession, Value::Text(t), MobData::Villager(mut d)) => {
                d.profession = profession(t)?;
                MobData::Villager(d)
            }
            _ => return None,
        };
        Some(Value::Bool(mob.set_mob_data(data)))
    }
}

/// `DyeColor::LightBlue` as `light_blue`.
fn name(v: &impl std::fmt::Debug) -> String {
    let s = format!("{v:?}");
    let mut out = String::new();
    for c in s.rsplit("::").next().unwrap_or(&s).chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn dye(id: &str) -> Option<DyeColor> {
    use DyeColor as D;
    [
        D::White,
        D::Orange,
        D::Magenta,
        D::LightBlue,
        D::Yellow,
        D::Lime,
        D::Pink,
        D::Gray,
        D::LightGray,
        D::Cyan,
        D::Purple,
        D::Blue,
        D::Brown,
        D::Green,
        D::Red,
        D::Black,
    ]
    .into_iter()
    .find(|d| name(d) == id)
}

fn profession(id: &str) -> Option<VillagerProfession> {
    use VillagerProfession as V;
    [
        V::None,
        V::Armorer,
        V::Butcher,
        V::Cartographer,
        V::Cleric,
        V::Farmer,
        V::Fisherman,
        V::Fletcher,
        V::Leatherworker,
        V::Librarian,
        V::Mason,
        V::Nitwit,
        V::Shepherd,
        V::Toolsmith,
        V::Weaponsmith,
    ]
    .into_iter()
    .find(|p| name(p) == id)
}

/// An entity type for the egg throw event, written the way the server wrote `old`.
pub(crate) fn hatch_kind(old: &str, new: &str) -> String {
    let bare = new.trim().trim_start_matches("minecraft:");
    if old.contains(':') {
        format!("minecraft:{bare}")
    } else {
        bare.to_string()
    }
}
