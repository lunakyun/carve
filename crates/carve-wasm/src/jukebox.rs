//! `Host::jukebox`: the disc in a jukebox block.
//!
//! Changing the disc sets block states, which can fire events, so it runs
//! from the queue (see `dialogs.rs`). `pending_discs` answers reads made
//! before the queue runs.

use carve_core::Value;
use carve_core::block_ops::BlockPos;
use carve_core::jukebox::JukeOp;
use pumpkin_plugin_api::block_entity::{BlockEntityType, ContainerBlockEntity};
use pumpkin_plugin_api::common::BlockPos as WitPos;
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::{ItemStack, World};

use super::{ApiLevel, WasmHost, plog};

fn container(world: &World, at: WitPos) -> Option<ContainerBlockEntity> {
    match world.get_block_entity(at)? {
        BlockEntityType::JukeboxBlockEntity(j) => Some(j.get_container()),
        _ => None,
    }
}

fn disc_in(world: &World, at: WitPos) -> Option<String> {
    let stack = container(world, at)?.get_stack(0)?;
    let key = stack.get_registry_key();
    let id = key.strip_prefix("minecraft:").unwrap_or(&key);
    (stack.get_count() > 0 && id != "air").then(|| id.to_string())
}

impl WasmHost<'_> {
    pub(super) fn jukebox_impl(
        &mut self,
        op: &JukeOp,
        world: Option<&str>,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<Value, String> {
        let here = BlockPos {
            x,
            y,
            z,
            world: world.map(str::to_string),
        };
        let none = || format!("there is no jukebox at {x}, {y}, {z}");
        let w = self.block_world(&here).ok_or_else(none)?;
        let at = WitPos { x, y, z };
        // A block set just before in this run is not in the world yet.
        let block = match self.pending_blocks.iter().find(|(p, _)| *p == here) {
            Some((_, id)) => id.clone(),
            None => w.get_block(at).name,
        };
        if block.strip_prefix("minecraft:").unwrap_or(&block) != "jukebox" {
            return Err(none());
        }
        let pending = self.pending_discs.iter().find(|(p, _)| *p == here);
        let disc = match pending {
            Some((_, d)) => d.clone(),
            None => disc_in(&w, at),
        };
        let new = match op {
            JukeOp::Disc => {
                return Ok(disc.map_or(Value::None, |id| Value::Item {
                    id,
                    count: 1,
                    meta: None,
                }));
            }
            JukeOp::Playing => {
                let playing = match pending {
                    Some((_, d)) => d.is_some(),
                    None => matches!(
                        w.get_block_entity(at),
                        Some(BlockEntityType::JukeboxBlockEntity(j)) if j.is_playing()
                    ),
                };
                return Ok(Value::Bool(playing));
            }
            JukeOp::Insert(id) => Some(id.clone()),
            JukeOp::Eject => {
                if disc.is_none() {
                    return Ok(Value::None);
                }
                None
            }
        };
        self.pending_discs.retain(|(p, _)| *p != here);
        self.pending_discs.push((here, new.clone()));
        defer(move || async move {
            let Some(jukebox) = container(&w, at) else {
                plog(ApiLevel::Warn, "jukebox: the block is not a jukebox any more");
                return;
            };
            // The disc inside drops out on top, so it is never lost.
            if let Some(old) = jukebox.remove_stack(0) {
                let above = (
                    f64::from(at.x) + 0.5,
                    f64::from(at.y) + 1.1,
                    f64::from(at.z) + 0.5,
                );
                w.drop_item(above, old).await;
            }
            if let Some(id) = new {
                jukebox.set_stack(0, Some(ItemStack::new(&format!("minecraft:{id}"), 1)));
            }
        });
        Ok(Value::None)
    }
}
