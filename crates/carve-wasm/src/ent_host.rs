//! Entity calls of the host: spawn, find, kill, move and name entities
//! through the Pumpkin WIT entity API.

use carve_core::EntityRef;
use carve_core::world_effects::FxPos;
use pumpkin_plugin_api::world::Entity;
use pumpkin_plugin_api::{DamageType, uuid};

use super::{WasmHost, text, world_name};
use crate::ents;
use pumpkin_plugin_api::deferred::defer;

pub(super) fn uuid_of(e: &Entity) -> String {
    uuid::to_string(e.get_uuid())
}

impl WasmHost<'_> {
    pub(super) fn spawn_entity(&mut self, kind: &str, at: &FxPos) -> Option<EntityRef> {
        let kind_enum = ents::entity_type(kind)?;
        let w = self.fx_world(at)?;
        // Spawning fires an event the plugin may hear, so it runs after the
        // script's code, under a uuid made here.
        let id = uuid::generate();
        let pos = (at.x, at.y, at.z);
        defer(move || async move {
            w.spawn_entity_with_uuid(kind_enum, pos, id, 0.0, 0.0).await;
        });
        self.pending_entities.push(uuid::to_string(id));
        Some(EntityRef {
            uuid: uuid::to_string(id),
            kind: ents::entity_name(kind_enum).to_string(),
        })
    }

    pub(super) fn entity_kill(&mut self, r: &EntityRef) {
        if let Some(e) = self.find_entity(&r.uuid) {
            match e.as_living() {
                Some(l) => defer(move || async move {
                    l.damage(1.0e9, DamageType::GenericKill).await;
                }),
                None => take_away(e),
            }
        }
    }

    pub(super) fn entity_remove(&mut self, r: &EntityRef) {
        if let Some(e) = self.find_entity(&r.uuid) {
            take_away(e);
        }
    }

    pub(super) fn entity_location(&mut self, r: &EntityRef) -> Option<(f64, f64, f64, String)> {
        let e = self.find_entity(&r.uuid)?;
        let (x, y, z) = e.get_position();
        Some((x, y, z, world_name(&e.get_world())))
    }

    pub(super) fn entity_eye_location(&mut self, r: &EntityRef) -> Option<(f64, f64, f64, String)> {
        let e = self.find_entity(&r.uuid)?;
        let (x, y, z) = e.get_eye_position();
        Some((x, y, z, world_name(&e.get_world())))
    }

    pub(super) fn entity_name(&mut self, r: &EntityRef) -> Option<String> {
        self.find_entity(&r.uuid)?.get_custom_name().map(|t| t.get_text())
    }

    pub(super) fn entity_health(&mut self, r: &EntityRef) -> Option<f64> {
        let l = self.find_entity(&r.uuid)?.as_living()?;
        Some(f64::from(l.get_health()))
    }

    pub(super) fn set_entity_health(&mut self, r: &EntityRef, health: f64) {
        if let Some(l) = self.find_entity(&r.uuid).and_then(|e| e.as_living()) {
            let max = f64::from(l.get_max_health());
            l.set_health(health.min(max) as f32);
        }
    }

    pub(super) fn set_entity_name(&mut self, r: &EntityRef, name: Option<&str>) {
        if self.pending_entities.contains(&r.uuid) {
            let (id, name) = (r.uuid.clone(), name.map(text));
            defer(move || async move {
                if let Some(e) = find_entity_late(&id) {
                    match name {
                        Some(n) => {
                            e.set_custom_name(n);
                            e.set_custom_name_visible(true);
                        }
                        None => e.set_custom_name_visible(false),
                    }
                }
            });
            return;
        }
        if let Some(e) = self.find_entity(&r.uuid) {
            match name {
                Some(n) => {
                    e.set_custom_name(text(n));
                    e.set_custom_name_visible(true);
                }
                None => e.set_custom_name_visible(false),
            }
        }
    }

    pub(super) fn entity_velocity(&mut self, r: &EntityRef) -> Option<(f64, f64, f64)> {
        Some(self.find_entity(&r.uuid)?.get_velocity())
    }

    pub(super) fn set_entity_velocity(&mut self, r: &EntityRef, v: (f64, f64, f64)) {
        if self.pending_entities.contains(&r.uuid) {
            let id = r.uuid.clone();
            defer(move || async move {
                if let Some(e) = find_entity_late(&id) {
                    e.set_velocity(v);
                }
            });
            return;
        }
        // The entity call only stores the velocity, and the client moves its own
        // player, so a player needs the player call that sends the packet.
        if let Some(p) = self.get_by_uuid(&r.uuid) {
            p.set_velocity(v);
            return;
        }
        if let Some(e) = self.find_entity(&r.uuid) {
            e.set_velocity(v);
        }
    }

    pub(super) fn entity_teleport(&mut self, r: &EntityRef, x: f64, y: f64, z: f64, world: Option<&str>) {
        let target = world.and_then(|w| self.server.get_world_by_name(w));
        if let Some(e) = self.find_entity(&r.uuid) {
            let w = target.unwrap_or_else(|| e.get_world());
            defer(move || async move {
                e.teleport((x, y, z), w).await;
            });
        }
    }
}

/// The live entity with this uuid, for queued calls that run after the script.
pub(super) fn find_entity_late(id: &str) -> Option<Entity> {
    let server = crate::SERVER.get()?;
    let parsed = uuid::parse(id)?;
    server
        .0
        .get_all_worlds()
        .into_iter()
        .find_map(|w| w.get_entity_by_uuid(parsed))
}

/// Removing something with passengers makes the server tell plugins about each
/// dismount, and `remove` waits for the answer: the server would lock. So the
/// passengers get off first, through the call that does not wait.
fn take_away(e: pumpkin_plugin_api::world::Entity) {
    if e.get_passengers().is_empty() {
        e.remove();
        return;
    }
    defer(move || async move {
        e.eject_passengers().await;
        // A script that cancels the dismount keeps the vehicle.
        if e.get_passengers().is_empty() {
            e.remove();
        }
    });
}
