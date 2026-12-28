//! Host calls that only Pumpkin's plugin API v0.2 has.
//!
//! The v0.2 crate compiles carve-wasm's source with this module added
//! (`cfg(carve_api_v0_2)`). Each function here replaces the v0.1 version of
//! the same `WasmHost` method, which is compiled out in this build.

use carve_core::skbee_raytrace_world::TagKind;
use carve_core::world_effects::FxPos;
use carve_core::{EntityRef, PlayerRef};
use pumpkin_plugin_api::world::Entity;
use pumpkin_plugin_api::{item_stack, uuid, world};

use super::WasmHost;
use crate::ents;

/// Shown by `/carve info`.
pub(super) const API: &str = "v0.2.1";

fn handle(e: &Entity) -> EntityRef {
    EntityRef {
        uuid: uuid::to_string(e.get_uuid()),
        kind: ents::entity_name(e.get_type()).to_string(),
    }
}

impl WasmHost<'_> {
    pub(super) fn close_inventory(&mut self, p: &PlayerRef) {
        if let Some(pl) = self.own_player(p) {
            pumpkin_plugin_api::deferred::defer(move || async move {
                pl.close_inventory().await;
            });
        }
    }

    /// The live entity (or player) with this uuid.
    /// The entity id of a player or entity, by UUID.
    pub(super) fn entity_id_of(&mut self, id: &str) -> Option<i32> {
        Some(self.find_entity(id)?.get_id() as i32)
    }

    /// Where the entity with this id is.
    pub(super) fn location_of_id(&mut self, id: i32) -> Option<carve_core::EvPos> {
        let (world, e) = self
            .server
            .get_all_worlds()
            .into_iter()
            .find_map(|w| w.get_entity_by_id(id).map(|e| (w, e)))?;
        let (x, y, z) = e.get_position();
        Some(carve_core::EvPos {
            x,
            y,
            z,
            world: Some(crate::world_name(&world)),
        })
    }

    pub(super) fn find_entity(&mut self, id: &str) -> Option<Entity> {
        if let Some(p) = self.get_by_uuid(id) {
            return Some(p.as_entity());
        }
        let parsed = uuid::parse(id)?;
        self.server
            .get_all_worlds()
            .into_iter()
            .find_map(|w| w.get_entity_by_uuid(parsed))
    }

    /// The entity with this server entity id, searched in every world.
    pub(super) fn entity_by_id(&mut self, id: i32) -> Option<EntityRef> {
        self.server
            .get_all_worlds()
            .into_iter()
            .find_map(|w| w.get_entity_by_id(id))
            .map(|e| handle(&e))
    }

    /// Entities (never players) within `radius` of a point: the server finds
    /// the ones in the surrounding box, Carve keeps those inside the sphere.
    pub(super) fn entities_near(&mut self, at: &FxPos, radius: f64, kind: Option<&str>) -> Vec<EntityRef> {
        let worlds = match at.world.as_deref() {
            Some(name) => self.server.get_world_by_name(name).into_iter().collect(),
            None => self.server.get_all_worlds(),
        };
        let min = (at.x - radius, at.y - radius, at.z - radius);
        let max = (at.x + radius, at.y + radius, at.z + radius);
        let mut out = Vec::new();
        for w in worlds {
            for e in w.get_entities_in_box(min, max) {
                let h = handle(&e);
                if h.kind == "player" || kind.is_some_and(|k| k != h.kind) {
                    continue;
                }
                let (x, y, z) = e.get_position();
                let (dx, dy, dz) = (x - at.x, y - at.y, z - at.z);
                if (dx * dx + dy * dy + dz * dz).sqrt() <= radius {
                    out.push(h);
                }
            }
        }
        out
    }

    /// Tag members from the server's registry. `Any` is handled by the engine.
    pub(super) fn live_tag(&mut self, kind: TagKind, tag: &str) -> Option<Vec<String>> {
        let bare = tag.strip_prefix("minecraft:").unwrap_or(tag);
        let get = |t: &str| match kind {
            TagKind::Block => world::get_blocks_in_tag(t),
            TagKind::Item => item_stack::get_items_in_tag(t),
            TagKind::Any => Vec::new(),
        };
        let found = get(tag);
        Some(if found.is_empty() && bare != tag {
            get(bare)
        } else {
            found
        })
    }

    /// A score on the default world's scoreboard (where `/scoreboard` writes).
    pub(super) fn score(&mut self, holder: &str, objective: &str) -> Option<i32> {
        self.named_world(None)?
            .get_scoreboard()
            .get_score(holder, objective)
    }
}
