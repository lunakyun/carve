//! The plugin side of `carve_core::server_things`.

use carve_core::block_ops::BlockPos;
use carve_core::parity::Change;
use carve_core::server_things::SrvOp;
use carve_core::{PlayerRef, Value};
use pumpkin_plugin_api::Entity;
use pumpkin_plugin_api::common::BlockPos as WitPos;
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::wit::pumpkin::plugin::display::DisplayEntity;
use pumpkin_plugin_api::world::MobData;

use super::{WasmHost, gaps};

fn wit(at: &BlockPos) -> WitPos {
    WitPos {
        x: at.x,
        y: at.y,
        z: at.z,
    }
}

impl WasmHost<'_> {
    pub(super) fn thing_entity(&mut self, v: &Value) -> Option<Entity> {
        match v {
            Value::Player(p) => self.own_player(p).map(|pl| pl.as_entity()),
            Value::Entity(e) => self.find_entity(&e.uuid),
            _ => None,
        }
    }

    pub(super) fn things_op(&mut self, op: SrvOp<'_>) -> Option<Value> {
        match op {
            SrvOp::Fin(op) => self.fin_op(op),
            SrvOp::Sound(call) => self.act_sound(call),
            SrvOp::Tags(v) => {
                let tags = self.thing_entity(v)?.get_scoreboard_tags();
                Some(Value::List(tags.into_iter().map(Value::Text).collect()))
            }
            SrvOp::Tag(v, tag, add) => {
                let e = self.thing_entity(v)?;
                Some(Value::Bool(if add {
                    e.add_scoreboard_tag(tag)
                } else {
                    e.remove_scoreboard_tag(tag)
                }))
            }
            SrvOp::Drops(at, tool, entity) => {
                let world = at
                    .world
                    .clone()
                    .or_else(|| self.server.get_all_worlds().first().map(|w| w.get_id()))?;
                let world = self.server.get_world_by_name(&world)?;
                let tool = tool.and_then(gaps::stack_of);
                let entity = entity.and_then(|e| self.thing_entity(e));
                let drops = world.get_block_drops(wit(at), tool, entity);
                Some(Value::List(drops.iter().map(gaps::value_of).collect()))
            }
            SrvOp::DisplaySize(v, width, new) => {
                let d = DisplayEntity::from_entity(&self.thing_entity(v)?)?;
                match new {
                    Some(n) if width => d.set_display_width(n),
                    Some(n) => d.set_display_height(n),
                    None => {}
                }
                let now = if width {
                    d.get_display_width()
                } else {
                    d.get_display_height()
                };
                Some(Value::Num(f64::from(now)))
            }
            SrvOp::Charge(v, on) => {
                let mob = self.thing_entity(v)?.as_mob()?;
                let MobData::Creeper(mut d) = mob.get_mob_data() else {
                    return None;
                };
                d.is_powered = on;
                Some(Value::Bool(mob.set_mob_data(MobData::Creeper(d))))
            }
            SrvOp::Sleep(p, bed) => {
                self.thing_sleep(p, bed)?;
                Some(Value::None)
            }
            SrvOp::Completions(p, change, words) => {
                let pl = self.own_player(p)?;
                let words = words.to_vec();
                match change {
                    Change::Add => pl.add_custom_chat_completions(&words),
                    Change::Remove => pl.remove_custom_chat_completions(&words),
                    Change::Set | Change::Reset => pl.set_custom_chat_completions(&words),
                }
                Some(Value::None)
            }
        }
    }

    /// Both fire bed events that call back into the plugin.
    fn thing_sleep(&mut self, p: &PlayerRef, bed: Option<&BlockPos>) -> Option<()> {
        let pl = self.own_player(p)?;
        match bed.map(wit) {
            Some(at) => defer(move || async move { pl.sleep(at) }),
            None => defer(move || async move { pl.wake_up().await }),
        }
        Some(())
    }
}
