//! The plugin side of `carve_core::finish`.

use carve_core::finish::{FinOp, hits_used};
use carve_core::{PlayerRef, Value};
use pumpkin_plugin_api::DamageType;
use pumpkin_plugin_api::common::{NbtTag, NbtTree};
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::uuid;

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
            facts.last_hits.insert(key(v)?.to_string(), hit);
            Some(Value::Bool(true))
        }
        _ => None,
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
    if facts.last_hits.len() >= MAX_HITS && !facts.last_hits.contains_key(id) {
        facts.last_hits.clear();
    }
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
}
