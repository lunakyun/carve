//! Game side of `carve_core::recheck`: its host calls, potion effects on mobs,
//! `make player say`, item pickup, and the events read from packets
//! (`stop using item`, `stonecutting`, `unknown command`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::live::Listeners;
use carve_core::engine::EventCtx;
use carve_core::events_blocks_players::ExtEvent;
use carve_core::recheck::{Call, EventData as WorldData};
use carve_core::skbee_nbt::{Compound, Tag};
use carve_core::{EventKind, FireOutcome, PlayerRef, Value};
use pumpkin_plugin_api::common::{BlockPos as WitPos, Hand};
use pumpkin_plugin_api::deferred::{defer, has_deferred};
use pumpkin_plugin_api::display::{DisplayEntity, InteractionEntity, ItemDisplayEntity, Quaternionf};
use pumpkin_plugin_api::events::{
    EntityPickupItemEvent, EventData, EventHandler, EventPriority, InventoryOpenEvent, PacketReceivedEvent,
    PacketSentEvent,
};
use pumpkin_plugin_api::wit::pumpkin::plugin::event::ServerboundPacket;
use pumpkin_plugin_api::wit::pumpkin::plugin::java_packets::{
    CBlockEvent, CLevelEvent, ClientboundPacket as JavaPacket, ServerboundPacket as JavaIn,
};
use pumpkin_plugin_api::wit::pumpkin::plugin::screens::Screen;
use pumpkin_plugin_api::wit::pumpkin::plugin::sounds::SoundCategory;
use pumpkin_plugin_api::world::{BlockEntityType, BlockFlags, Entity, LivingEntity};
use pumpkin_plugin_api::{Block, BlockTypeExt, GameRule, GameRuleValue, Player, Server, World, uuid};

use super::raw::Raw;
use super::{State, TickHost, WasmHost, player_ref, text, with_state};

type At<'a> = (f64, f64, f64, Option<&'a str>);

/// Vanilla world events reach players within this many blocks.
const HEAR: f64 = 64.0;

global! {
    /// When each player started using an item (wall clock ms), and which hand.
    static USING: RefCell<HashMap<String, (i64, bool)>> = RefCell::new(HashMap::new());
    /// Players whose open menu is a stonecutter.
    static STONECUTTING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// The last command each player typed.
    static TYPED: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    /// Players whose unknown command reply is being hidden or replaced: the
    /// server's second line (where it failed) goes with it.
    static HIDING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

fn block_pos(at: At<'_>) -> WitPos {
    WitPos {
        x: at.0.floor() as i32,
        y: at.1.floor() as i32,
        z: at.2.floor() as i32,
    }
}

fn direction_id(side: &str) -> Option<u8> {
    Some(match side {
        "down" => 0,
        "up" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        "east" => 5,
        _ => return None,
    })
}

/// The block's `name` property, like `facing`.
fn property(w: &World, pos: WitPos, name: &str) -> Option<String> {
    pumpkin_plugin_api::wit::pumpkin::plugin::world::get_block_properties(w.get_block_state_id(pos))
        .into_iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
}

/// Send a packet to a Java player, after the calls that are already queued.
fn send(player: Player, packet: JavaPacket) {
    if has_deferred() {
        defer(move || async move {
            if let Some(java) = player.as_java() {
                java.send_packet(&packet);
            }
        });
    } else if let Some(java) = player.as_java() {
        java.send_packet(&packet);
    }
}

impl WasmHost<'_> {
    fn rc_world(&self, at: At<'_>) -> Option<World> {
        match at.3 {
            Some(name) => self.server.get_world_by_name(name),
            None => self.server.get_all_worlds().into_iter().next(),
        }
    }

    /// The mob (or other living entity) a [`PlayerRef`] without an online
    /// player stands for.
    pub(crate) fn mob_ref(&mut self, p: &PlayerRef) -> Option<LivingEntity> {
        if self.get_by_uuid(&p.uuid).is_some() {
            return None;
        }
        self.find_entity(&p.uuid)?.as_living()
    }

    /// Vanilla chat line `<name> message`, without chat events or signing.
    pub(crate) fn say_as_impl(&mut self, p: &PlayerRef, msg: &str) {
        if msg.starts_with('/') {
            self.execute_command_as(p, msg.trim_start_matches('/'));
            return;
        }
        for to in self.server.get_all_players() {
            let line =
                pumpkin_plugin_api::text::TextComponent::text(&format!("<{}> ", p.name)).add_child(text(msg));
            to.send_system_message(line, false);
        }
        super::plog(super::ApiLevel::Info, &format!("<{}> {msg}", p.name));
    }

    fn rc_body(&mut self, v: &Value) -> Option<Entity> {
        match v {
            Value::Player(p) => self.get(p).map(|pl| pl.as_entity()),
            Value::Entity(e) => self.find_entity(&e.uuid),
            _ => None,
        }
    }

    fn players_in(&self, world: &str) -> Vec<Player> {
        let mut all = self.server.get_all_players();
        all.retain(|p| p.get_world().get_name() == world);
        all
    }

    fn rc_world_event(
        &mut self,
        at: At<'_>,
        id: i32,
        data: &WorldData,
        to: Option<&[PlayerRef]>,
    ) -> Option<Value> {
        let data = match data {
            WorldData::Num(n) => *n,
            WorldData::Block(b) => i32::from(super::block_shapes_ai::resolve_block(b)?),
        };
        let pos = block_pos(at);
        let players = match to {
            Some(list) => list.iter().filter_map(|p| self.own_player(p)).collect(),
            None => {
                let w = self.rc_world(at)?;
                let mut near = self.players_in(&w.get_name());
                near.retain(|p| {
                    let (x, y, z) = p.as_entity().get_position();
                    (x - at.0).powi(2) + (y - at.1).powi(2) + (z - at.2).powi(2) <= HEAR * HEAR
                });
                near
            }
        };
        for p in players {
            send(
                p,
                JavaPacket::CLevelEvent(CLevelEvent {
                    event: id,
                    location: (pos.x, pos.y, pos.z),
                    data,
                    disable_relative_volume: false,
                }),
            );
        }
        Some(Value::Bool(true))
    }

    fn rc_ring(&mut self, at: At<'_>, side: Option<&str>) -> Option<Value> {
        let w = self.rc_world(at)?;
        let pos = block_pos(at);
        if !w.get_block(pos).name.ends_with("bell") {
            return Some(Value::Bool(false));
        }
        let side = side.map(str::to_string).or_else(|| property(&w, pos, "facing"))?;
        let param = direction_id(&side)?;
        let block = i32::from(Block::of("minecraft:bell")?.id);
        let centre = (
            f64::from(pos.x) + 0.5,
            f64::from(pos.y) + 0.5,
            f64::from(pos.z) + 0.5,
        );
        for p in self.players_in(&w.get_name()) {
            let (x, y, z) = p.as_entity().get_position();
            if (x - centre.0).powi(2) + (y - centre.1).powi(2) + (z - centre.2).powi(2) <= HEAR * HEAR {
                send(
                    p,
                    JavaPacket::CBlockEvent(CBlockEvent {
                        location: (pos.x, pos.y, pos.z),
                        action_id: 1,
                        action_parameter: param,
                        block_type: block,
                    }),
                );
            }
        }
        self.play_sound_at_impl(&w, "block.bell.use", centre);
        Some(Value::Bool(true))
    }

    fn play_sound_at_impl(&mut self, w: &World, name: &str, pos: (f64, f64, f64)) {
        w.play_custom_sound(name, SoundCategory::Blocks, pos, 2.0, 1.0);
    }

    fn rc_container(&mut self, at: At<'_>) -> Option<pumpkin_plugin_api::block_entity::ContainerBlockEntity> {
        match self.rc_world(at)?.get_block_entity(block_pos(at))? {
            BlockEntityType::FurnaceBlockEntity(b) => Some(b.get_container()),
            BlockEntityType::BlastingFurnaceBlockEntity(b) => Some(b.get_container()),
            BlockEntityType::SmokerBlockEntity(b) => Some(b.get_container()),
            _ => None,
        }
    }

    fn rc_beacon(&mut self, at: At<'_>, primary: bool, effect: Option<&str>) -> Option<Value> {
        let w = self.rc_world(at)?;
        let pos = block_pos(at);
        if !w.get_block(pos).name.ends_with("beacon") {
            return Some(Value::Bool(false));
        }
        let mut nbt = w
            .get_block_entity_nbt(pos)
            .and_then(|b| Compound::from_bytes(&b).ok())
            .unwrap_or_default();
        nbt.insert("id".into(), Tag::Str("minecraft:beacon".into()));
        let key = if primary {
            "primary_effect"
        } else {
            "secondary_effect"
        };
        // An empty name is no effect.
        let value = effect.map_or(String::new(), |e| format!("minecraft:{e}"));
        nbt.insert(key.into(), Tag::Str(value));
        let bytes = nbt.to_bytes().ok()?;
        Some(Value::Bool(w.set_block_entity_nbt(pos, &bytes).is_ok()))
    }

    pub(super) fn recheck_impl(&mut self, call: Call<'_>) -> Value {
        self.rc_call(call).unwrap_or(Value::None)
    }

    fn rc_call(&mut self, call: Call<'_>) -> Option<Value> {
        Some(match call {
            Call::Handed(e, left) => {
                self.find_entity(&e.uuid)?.as_mob()?;
                self.execute_command(&format!(
                    "data merge entity {} {{LeftHanded:{}b}}",
                    e.uuid,
                    u8::from(left)
                ));
                Value::Bool(true)
            }
            Call::HasTag(v, tag) => Value::Bool(self.rc_body(v)?.has_scoreboard_tag(tag)),
            Call::UpdateBlock { at, block, physics } => {
                let w = self.rc_world(at)?;
                let data = match block {
                    Value::Item { id, .. } => id.clone(),
                    other => other.to_string(),
                };
                let Some(state) = super::block_shapes_ai::resolve_block(&data) else {
                    return Some(Value::Bool(false));
                };
                let quiet = BlockFlags::NOTIFY_LISTENERS | BlockFlags::FORCE_STATE;
                let flags = if physics {
                    quiet | BlockFlags::NOTIFY_NEIGHBORS
                } else {
                    quiet
                };
                let pos = block_pos(at);
                defer(move || async move { w.set_block_state(pos, state, flags).await });
                Value::Bool(true)
            }
            Call::Pvp(world, on) => {
                let worlds = match world {
                    Some(name) => vec![self.server.get_world_by_name(name)?],
                    None => self.server.get_all_worlds(),
                };
                for w in worlds {
                    w.set_game_rule(GameRule::Pvp, GameRuleValue::Bool(on));
                }
                Value::Bool(true)
            }
            Call::Ring { at, side } => self.rc_ring(at, side)?,
            Call::WorldEvent { at, id, data, to } => match self.rc_world_event(at, id, data, to) {
                Some(v) => v,
                None => Value::Bool(false),
            },
            Call::SlotGet(at, slot) => {
                let stack = self.rc_container(at)?.get_stack(u32::from(slot))?;
                crate::gaps::value_of(&stack)
            }
            Call::SlotSet(at, slot, item) => {
                let c = self.rc_container(at)?;
                let stack = match item {
                    Some(v) => Some(crate::gaps::stack_of(v)?),
                    None => None,
                };
                defer(move || async move { c.set_stack(u32::from(slot), stack) });
                Value::Bool(true)
            }
            Call::InteractionGet(e, width) => {
                let i = InteractionEntity::from_entity(&self.find_entity(&e.uuid)?)?;
                Value::Num(f64::from(if width { i.get_width() } else { i.get_height() }))
            }
            Call::InteractionSet(e, width, size) => {
                let (id, size) = (e.uuid.clone(), size as f32);
                // Looked up when the queued calls run: it may have just been spawned.
                defer(move || async move {
                    if let Some(i) = super::ent_host::find_entity_late(&id)
                        .and_then(|e| InteractionEntity::from_entity(&e))
                    {
                        if width {
                            i.set_width(size);
                        } else {
                            i.set_height(size);
                        }
                    }
                });
                Value::Bool(true)
            }
            Call::LastClicker(e, kind) => {
                let i = InteractionEntity::from_entity(&self.find_entity(&e.uuid)?)?;
                // The server keeps no order between the two, so "click" takes
                // the interaction first.
                let id = match kind {
                    0 => i.get_last_attacker(),
                    1 => i.get_last_interaction(),
                    _ => i.get_last_interaction().or_else(|| i.get_last_attacker()),
                }?;
                let name = self
                    .server
                    .get_player_by_uuid(id)
                    .map_or_else(String::new, |p| p.get_name());
                Value::Player(PlayerRef {
                    uuid: uuid::to_string(id),
                    name,
                })
            }
            Call::TransformGet(e) => {
                let d = ItemDisplayEntity::from_entity(&self.find_entity(&e.uuid)?)?;
                Value::Text(super::displays::item_mode_name(d.get_item_display_mode()).to_string())
            }
            Call::TransformSet(e, name) => {
                let (id, mode) = (e.uuid.clone(), super::displays::item_mode(name));
                defer(move || async move {
                    if let Some(d) = super::ent_host::find_entity_late(&id)
                        .and_then(|e| ItemDisplayEntity::from_entity(&e))
                    {
                        d.set_item_display_mode(mode);
                    }
                });
                Value::Bool(true)
            }
            Call::RotationGet(e) => {
                let d = DisplayEntity::from_entity(&self.find_entity(&e.uuid)?)?;
                let q = d.get_transformation().left_rotation;
                Value::Quaternion {
                    w: f64::from(q.w),
                    x: f64::from(q.x),
                    y: f64::from(q.y),
                    z: f64::from(q.z),
                }
            }
            Call::RotationSet(e, q) => {
                let Value::Quaternion { w, x, y, z } = *q else {
                    return None;
                };
                let d = DisplayEntity::from_entity(&self.find_entity(&e.uuid)?)?;
                let mut t = d.get_transformation();
                t.left_rotation = Quaternionf {
                    x: x as f32,
                    y: y as f32,
                    z: z as f32,
                    w: w as f32,
                };
                d.set_transformation(t);
                Value::Bool(true)
            }
            Call::BeaconSet { at, primary, effect } => self.rc_beacon(at, primary, effect)?,
            Call::SetHotbar(p, slot) => {
                let player = self.own_player(p)?;
                player.get_inventory().set_selected_slot(slot);
                // The server only stores the slot; the client is told here.
                if let Err(why) = self.send_raw(player, Raw::HeldSlot, vec![slot]) {
                    self.fail(&format!("hotbar slot: {} {why}", p.name));
                }
                Value::Bool(true)
            }
            Call::LastDamage(e) => Value::Num(f64::from(
                self.find_entity(&e.uuid)?.as_living()?.get_last_damage(),
            )),
            Call::SetLastDamage(v, n) => {
                let Some(living) = self.rc_body(v).and_then(|e| e.as_living()) else {
                    return Some(Value::Bool(false));
                };
                living.set_last_damage(n as f32);
                Value::Bool(true)
            }
            Call::BlockFacing(at) => Value::Text(property(&self.rc_world(at)?, block_pos(at), "facing")?),
        })
    }
}

/// Is the text of an unknown command reply in these packet bytes?
fn has(payload: &[u8], what: &str) -> bool {
    payload.windows(what.len()).any(|w| w == what.as_bytes())
}

struct Packets;

/// `on pick item` and the event of this `kind` of pick. True when either cancels.
fn picked(st: &mut State, host: &mut WasmHost, kind: u8, player: PlayerRef, values: Vec<Value>) -> bool {
    let any = fire(st, host, ExtEvent::PickItem(0), player.clone(), values.clone()).cancelled;
    fire(st, host, ExtEvent::PickItem(kind), player, values).cancelled || any
}

/// Fire one of the events of this module for `player`.
fn fire(
    st: &mut State,
    host: &mut WasmHost,
    ev: ExtEvent,
    player: PlayerRef,
    values: Vec<Value>,
) -> FireOutcome {
    let mut ctx = EventCtx::player(player);
    ctx.ev = values;
    let mut th = TickHost {
        inner: host,
        hs: &mut st.hs,
    };
    st.engine.fire(EventKind::Ext(ev), ctx, &mut th)
}

impl EventHandler<PacketReceivedEvent> for Packets {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<PacketReceivedEvent>,
    ) -> EventData<PacketReceivedEvent> {
        let ServerboundPacket::Java(packet) = &data.packet else {
            return data;
        };
        let id = || uuid::to_string(data.player.get_id());
        match packet {
            JavaIn::SUseItem(p) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as i64);
                let off = p.hand == 1;
                USING.with(|u| u.borrow_mut().insert(id(), (now, off)));
            }
            // Status 5 releases the item in use.
            JavaIn::SPlayerAction(p) if p.status == 5 => {
                let started = USING.with(|u| u.borrow_mut().remove(&id()));
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as i64);
                let off = started.is_some_and(|(_, off)| off);
                let item = data
                    .player
                    .get_item_in_hand(if off { Hand::Left } else { Hand::Right })
                    .map_or(Value::None, |s| crate::gaps::value_of(&s));
                let millis = started.map_or(0, |(t, _)| (now - t).max(0));
                let player = player_ref(&data.player);
                with_state(&server, None, |st, host| {
                    let values = vec![item, Value::Timespan { millis }];
                    fire(st, host, ExtEvent::StopUsing, player, values);
                });
            }
            JavaIn::SPickItemFromBlock(p) => {
                let (x, y, z) = p.pos;
                let world = super::world_name(&data.player.get_world());
                let player = player_ref(&data.player);
                let cancelled = with_state(&server, None, |st, host| {
                    let at = carve_core::block_ops::BlockPos {
                        x,
                        y,
                        z,
                        world: Some(world.clone()),
                    };
                    let block = host.block_type(&at).map_or(Value::None, |b| super::ev_item(&b));
                    let place = Value::Location {
                        x: f64::from(x),
                        y: f64::from(y),
                        z: f64::from(z),
                        world: Some(world),
                        rot: None,
                        block: false,
                    };
                    picked(st, host, 1, player, vec![block, place, Value::None])
                });
                data.cancelled |= cancelled == Some(true);
            }
            JavaIn::SPickItemFromEntity(p) => {
                let id = p.id;
                let player = player_ref(&data.player);
                let cancelled = with_state(&server, None, |st, host| {
                    let entity = host.entity_by_id(id).map_or(Value::None, Value::Entity);
                    picked(st, host, 2, player, vec![Value::None, Value::None, entity])
                });
                data.cancelled |= cancelled == Some(true);
            }
            JavaIn::SContainerButtonClick(_) if STONECUTTING.with(|s| s.borrow().contains(&id())) => {
                let player = player_ref(&data.player);
                let cancelled = with_state(&server, None, |st, host| {
                    fire(st, host, ExtEvent::Stonecutting, player, Vec::new()).cancelled
                });
                if cancelled == Some(true) {
                    data.cancelled = true;
                }
            }
            JavaIn::SChatCommand(p) => {
                let (id, command) = (id(), p.command.clone());
                TYPED.with(|t| t.borrow_mut().insert(id, command));
            }
            JavaIn::SChatCommandSigned(p) => {
                let (id, command) = (id(), p.command.clone());
                TYPED.with(|t| t.borrow_mut().insert(id, command));
            }
            _ => {}
        }
        data
    }
}

impl EventHandler<PacketSentEvent> for Packets {
    fn handle(&self, server: Server, mut data: EventData<PacketSentEvent>) -> EventData<PacketSentEvent> {
        let context = has(&data.raw_payload, "command.context.here");
        if !context && !has(&data.raw_payload, "command.unknown.command") {
            return data;
        }
        let id = uuid::to_string(data.player.get_id());
        // The line that shows where the command failed follows the reply.
        if context {
            if HIDING.with(|h| h.borrow_mut().remove(&id)) {
                data.cancelled = true;
            }
            return data;
        }
        HIDING.with(|h| h.borrow_mut().remove(&id));
        let command = TYPED.with(|t| t.borrow().get(&id).cloned());
        let player = player_ref(&data.player);
        let out = with_state(&server, None, |st, host| {
            st.engine.recheck.unknown_message = None;
            let values = vec![command.map_or(Value::None, Value::Text)];
            let cancelled = fire(st, host, ExtEvent::UnknownCommand, player, values).cancelled;
            (cancelled, st.engine.recheck.unknown_message.take())
        });
        let Some((cancelled, message)) = out else {
            return data;
        };
        if cancelled || message.is_some() {
            data.cancelled = true;
            HIDING.with(|h| h.borrow_mut().insert(id));
        }
        if let Some(message) = message.filter(|_| !cancelled) {
            if let Some(p) = server.get_player_by_uuid(data.player.get_id()) {
                defer(move || async move { p.send_system_message(text(&message), false) });
            }
        }
        data
    }
}

impl EventHandler<InventoryOpenEvent> for Packets {
    fn handle(&self, _server: Server, data: EventData<InventoryOpenEvent>) -> EventData<InventoryOpenEvent> {
        let id = uuid::to_string(data.player.get_id());
        let stonecutter = matches!(data.window_type, Some(Screen::Stonecutter));
        STONECUTTING.with(|s| {
            if stonecutter {
                s.borrow_mut().insert(id);
            } else {
                s.borrow_mut().remove(&id);
            }
        });
        data
    }
}

struct Pickup;

impl EventHandler<EntityPickupItemEvent> for Pickup {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<EntityPickupItemEvent>,
    ) -> EventData<EntityPickupItemEvent> {
        let entity_id = data.entity_id;
        let forbidden = with_state(&server, None, |st, host| {
            !st.engine.recheck.no_pickup.is_empty()
                && host
                    .entity_by_id(entity_id)
                    .is_some_and(|e| st.engine.recheck.no_pickup.contains(&e.uuid))
        });
        if forbidden == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

/// Events of this module that have a script.
fn used(table: &carve_core::engine::ScriptTable) -> [bool; 4] {
    [
        ExtEvent::StopUsing,
        ExtEvent::Stonecutting,
        ExtEvent::UnknownCommand,
        ExtEvent::PickItem(0),
    ]
    .map(|e| table.has_event(EventKind::Ext(e)))
}

/// Listen for item pickups, and for packets when a script uses their events
/// (every packet of a player passes them).
pub(crate) fn register(context: &Listeners, table: &carve_core::engine::ScriptTable) {
    let [stop, cut, unknown, any_pick] = used(table);
    let pick = any_pick
        || [1, 2]
            .iter()
            .any(|k| table.has_event(EventKind::Ext(ExtEvent::PickItem(*k))));
    let mut results =
        vec![context.register_event_handler::<EntityPickupItemEvent, _>(Pickup, EventPriority::Lowest, true)];
    if stop || cut || unknown || pick {
        results.push(context.register_event_handler::<PacketReceivedEvent, _>(
            Packets,
            EventPriority::Low,
            true,
        ));
    }
    if cut {
        results.push(context.register_event_handler::<InventoryOpenEvent, _>(
            Packets,
            EventPriority::Normal,
            false,
        ));
    }
    if unknown {
        results.push(context.register_event_handler::<PacketSentEvent, _>(
            Packets,
            EventPriority::Normal,
            true,
        ));
    }
    for r in results {
        if let Err(e) = r {
            super::plog(
                super::ApiLevel::Error,
                &format!("could not listen to an event: {e}"),
            );
        }
    }
}
