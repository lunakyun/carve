//! Game calls and events for `carve_core::parity`.

use std::cell::RefCell;
use std::collections::HashMap;

use carve_core::events_blocks_players::ExtEvent;
use carve_core::parity::{HostOp, SlotEdit};
use carve_core::{EntityRef, PlayerRef, Value};
use pumpkin_plugin_api::common::{BlockPos as WitPos, Hand};
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::events::{self as ev, EventData, EventHandler, EventPriority};
use pumpkin_plugin_api::wit::pumpkin::plugin::data_components::DataComponent;
use pumpkin_plugin_api::wit::pumpkin::plugin::entity_statuses::EntityStatus;
use pumpkin_plugin_api::wit::pumpkin::plugin::java_packets::{
    CBlockEvent, CLevelEvent, ClientboundPacket as JavaPacket,
};
use pumpkin_plugin_api::wit::pumpkin::plugin::screens::Screen;
use pumpkin_plugin_api::world::{self as wapi, BlockFlags, Entity};
use pumpkin_plugin_api::{Context, EntityDisplayExt, Player, Server, uuid};

use super::{EventCtx, EventKind, TickHost, WasmHost, player_ref, with_state, world_name};
use crate::raw::Raw;

global! {
    /// (entity uuid) -> when it was last attacked and used, in ms.
    static CLICKED: RefCell<Option<HashMap<String, (Option<i64>, Option<i64>)>>> =
        const { RefCell::new(None) };
    /// Entity uuid -> uuid and kind of its leash holder.
    static LEASHED: RefCell<Option<HashMap<String, (String, String)>>> = const { RefCell::new(None) };
    /// Player uuid -> first and last login, in ms. `None` until the file is read.
    static LOGINS: RefCell<Option<HashMap<String, (i64, i64)>>> = const { RefCell::new(None) };
    /// Players who got into a bed: uuid and the tick to look again.
    static SLEEPERS: RefCell<Vec<(String, u64)>> = const { RefCell::new(Vec::new()) };
    static DATA_DIR: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Ticks in bed before sleep is deep.
const DEEP_SLEEP: u64 = 100;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn logins_path() -> String {
    DATA_DIR.with(|d| format!("{}/logins.txt", d.borrow()))
}

fn with_logins<R>(f: impl FnOnce(&mut HashMap<String, (i64, i64)>) -> R) -> R {
    LOGINS.with(|l| {
        let mut l = l.borrow_mut();
        let map = l.get_or_insert_with(|| {
            std::fs::read_to_string(logins_path())
                .unwrap_or_default()
                .lines()
                .filter_map(|line| {
                    let mut w = line.split(' ');
                    Some((
                        w.next()?.to_string(),
                        (w.next()?.parse().ok()?, w.next()?.parse().ok()?),
                    ))
                })
                .collect()
        });
        f(map)
    })
}

fn save_logins() {
    let text: String = with_logins(|m| {
        m.iter()
            .map(|(u, (first, last))| format!("{u} {first} {last}\n"))
            .collect()
    });
    if let Err(e) = std::fs::write(logins_path(), text) {
        super::plog(
            super::ApiLevel::Warn,
            &format!("could not save the login times: {e}"),
        );
    }
}

fn wpos(x: i32, y: i32, z: i32) -> WitPos {
    WitPos { x, y, z }
}

fn varint(mut n: u32, out: &mut Vec<u8>) {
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

fn status(name: &str) -> Option<EntityStatus> {
    use EntityStatus as S;
    Some(match name {
        "death" => S::Death,
        "love-hearts" => S::LoveHearts,
        "taming-succeeded" => S::TamingSucceeded,
        "taming-failed" => S::TamingFailed,
        "protected-from-death" => S::ProtectedFromDeath,
        "shake" => S::Shake,
        "eat-grass" => S::EatGrass,
        "start-attacking" => S::StartAttacking,
        "offer-flower" => S::OfferFlower,
        "stop-offer-flower" => S::StopOfferFlower,
        "villager-angry" => S::VillagerAngry,
        "villager-happy" => S::VillagerHappy,
        "villager-sweat" => S::VillagerSweat,
        "in-love-hearts" => S::InLoveHearts,
        "witch-hat-magic" => S::WitchHatMagic,
        "zombie-converting" => S::ZombieConverting,
        "fireworks-explode" => S::FireworksExplode,
        "ravager-roared" => S::RavagerRoared,
        "ravager-stunned" => S::RavagerStunned,
        "poof" => S::Poof,
        "jump" => S::Jump,
        _ => return None,
    })
}

impl WasmHost<'_> {
    /// Players in the world `name` within `range` blocks of `at`.
    fn viewers(&self, name: &str, at: (f64, f64, f64), range: f64) -> Vec<Player> {
        self.server
            .get_all_players()
            .into_iter()
            .filter(|p| {
                let (x, y, z) = p.get_position();
                let d = (x - at.0, y - at.1, z - at.2);
                world_name(&p.get_world()) == name && d.0 * d.0 + d.1 * d.1 + d.2 * d.2 <= range * range
            })
            .collect()
    }

    fn par_world(&mut self, name: Option<&str>) -> Option<pumpkin_plugin_api::World> {
        match name {
            Some(n) => self.server.get_world_by_name(n),
            None => self
                .server
                .get_all_players()
                .first()
                .map(Player::get_world)
                .or_else(|| self.server.get_world_by_name("world")),
        }
    }

    pub(super) fn parity_op(&mut self, op: HostOp) -> Result<Value, String> {
        let done = Ok(Value::Bool(true));
        match op {
            HostOp::Conditional(at, on) => {
                let w = self.par_world(at.world.as_deref()).ok_or("no such world")?;
                let pos = wpos(at.x, at.y, at.z);
                let info = wapi::block_state_to_info(w.get_block_state_id(pos));
                let Some(mut info) = info.filter(|i| i.name.ends_with("command_block")) else {
                    return Err(format!(
                        "there is no command block at {}, {}, {}",
                        at.x, at.y, at.z
                    ));
                };
                for (k, v) in &mut info.properties {
                    if k == "conditional" {
                        *v = on.to_string();
                    }
                }
                let state = wapi::resolve_block_state(&info.name, &info.properties)
                    .ok_or("the server has no such command block state")?;
                let pos = wpos(at.x, at.y, at.z);
                defer(move || async move {
                    w.set_block_state(pos, state, BlockFlags::NOTIFY_LISTENERS).await;
                });
                done
            }
            HostOp::BlockNbt(at, nbt) => {
                let w = self.par_world(at.world.as_deref()).ok_or("no such world")?;
                w.set_block_entity_nbt(wpos(at.x, at.y, at.z), &nbt)
                    .map_err(|e| {
                        format!(
                            "could not change the block at {}, {}, {}: {e:?}",
                            at.x, at.y, at.z
                        )
                    })?;
                done
            }
            HostOp::Lid(at, open) => {
                let w = self.par_world(at.world.as_deref()).ok_or("no such world")?;
                // Only containers have a lid; the event means something else elsewhere.
                let block = w.get_block(wpos(at.x, at.y, at.z));
                let id = block.name.strip_prefix("minecraft:").unwrap_or(&block.name);
                if !(id.ends_with("chest") || id.ends_with("shulker_box") || id == "barrel") {
                    return Err(format!("a {id} has no lid"));
                }
                let packet = JavaPacket::CBlockEvent(CBlockEvent {
                    location: (at.x, at.y, at.z),
                    action_id: 1,
                    action_parameter: u8::from(open),
                    block_type: i32::from(block.id),
                });
                let centre = (f64::from(at.x), f64::from(at.y), f64::from(at.z));
                for p in self.viewers(&world_name(&w), centre, 64.0) {
                    if let Some(java) = p.as_java() {
                        java.send_packet(&packet);
                    }
                }
                done
            }
            HostOp::WorldEvent(at, id, data) => {
                let w = self.par_world(at.world.as_deref()).ok_or("no such world")?;
                // "block break" shows the block that is there.
                let data = if id == 2001 {
                    i32::from(w.get_block_state_id(wpos(at.x, at.y, at.z)))
                } else {
                    data
                };
                let packet = JavaPacket::CLevelEvent(CLevelEvent {
                    event: id,
                    location: (at.x, at.y, at.z),
                    data,
                    disable_relative_volume: false,
                });
                let centre = (f64::from(at.x), f64::from(at.y), f64::from(at.z));
                for p in self.viewers(&world_name(&w), centre, 64.0) {
                    if let Some(java) = p.as_java() {
                        java.send_packet(&packet);
                    }
                }
                done
            }
            HostOp::Status(id, name) => {
                let status = status(name).ok_or("unknown entity effect")?;
                let Some(e) = self.find_entity(&id) else {
                    return Ok(Value::Bool(false));
                };
                let Ok(net) = i32::try_from(e.get_id()) else {
                    return Ok(Value::Bool(false));
                };
                for p in self.viewers(&world_name(&e.get_world()), e.get_position(), 64.0) {
                    if let Some(java) = p.as_java() {
                        java.send_entity_status(net, status);
                    }
                }
                done
            }
            HostOp::PlayDead(id, on) => {
                let Some(e) = self.find_entity(&id) else {
                    return Ok(Value::Bool(false));
                };
                let mut data = Vec::new();
                varint(e.get_id(), &mut data);
                // Axolotl field 19 is "playing dead", a boolean (type 8).
                data.extend_from_slice(&[19, 8, u8::from(on), 0xff]);
                for p in self.viewers(&world_name(&e.get_world()), e.get_position(), 64.0) {
                    let _ = self.send_raw(p, Raw::EntityData, data.clone());
                }
                done
            }
            HostOp::OpenBook(to, book) => {
                let pl = self
                    .own_player(&to)
                    .ok_or_else(|| format!("{} is not online", to.name))?;
                let stack = super::gaps::stack_of(&book).ok_or("expected a book")?;
                self.book_on(pl, stack);
                done
            }
            HostOp::OpenHeld(to, from, slot) => {
                let pl = self
                    .own_player(&to)
                    .ok_or_else(|| format!("{} is not online", to.name))?;
                let Some(stack) = self.equipment(&from, slot) else {
                    return Err(format!("{} holds no book", from.name));
                };
                if !super::inv::pair(&stack).0.ends_with("_book") {
                    return Err(format!("{} holds no book", from.name));
                }
                if to.uuid == from.uuid && slot == 0 {
                    defer(move || async move {
                        pl.open_book(Hand::Right);
                    });
                } else {
                    self.book_on(pl, stack);
                }
                done
            }
            HostOp::Slot(p, slot, edit) => {
                let Some(stack) = self.equipment(&p, slot) else {
                    return Ok(Value::Bool(false));
                };
                match edit {
                    SlotEdit::Repair(by) => {
                        let Some(now) = super::block_shapes_ai::damage_of(&stack) else {
                            return Ok(Value::Bool(false));
                        };
                        let left = now.saturating_sub(by.unwrap_or(u32::MAX));
                        super::block_shapes_ai::set_damage(&stack, Some(left));
                    }
                    SlotEdit::FireResistant(on) => {
                        // A tag (0 and its id), or an empty list of damage types (1).
                        let bytes = if on {
                            let tag = b"minecraft:is_fire";
                            let mut b = vec![0, tag.len() as u8];
                            b.extend_from_slice(tag);
                            b
                        } else {
                            vec![1]
                        };
                        stack.set_component(DataComponent::DamageResistant, &bytes);
                    }
                }
                self.put_equipment(&p, slot, stack)?;
                done
            }
            HostOp::Fireworks(p, slot, more) => {
                let Some(stack) = self
                    .equipment(&p, slot)
                    .filter(|s| super::inv::pair(s).0 == "firework_rocket")
                else {
                    return Err(format!("{} holds no firework rocket there", p.name));
                };
                let old = stack
                    .get_components()
                    .into_iter()
                    .find(|c| c.component == DataComponent::Fireworks)
                    .map(|c| c.value);
                let bytes = carve_core::parity::fireworks_bytes(old.as_deref(), &more);
                stack.set_component(DataComponent::Fireworks, &bytes);
                self.put_equipment(&p, slot, stack)?;
                done
            }
            HostOp::Rotation(id, left, set) => {
                let Some(d) = self.find_entity(&id).and_then(|e| e.as_display()) else {
                    return Ok(Value::None);
                };
                let mut t = d.get_transformation();
                let q = if left {
                    &mut t.left_rotation
                } else {
                    &mut t.right_rotation
                };
                let Some([x, y, z, w]) = set else {
                    return Ok(Value::Quaternion {
                        w: f64::from(q.w),
                        x: f64::from(q.x),
                        y: f64::from(q.y),
                        z: f64::from(q.z),
                    });
                };
                (q.x, q.y, q.z, q.w) = (x, y, z, w);
                d.set_transformation(t);
                done
            }
            HostOp::LastClick(id, kind) => {
                let at = CLICKED.with(|c| c.borrow().as_ref().and_then(|m| m.get(&id).copied()));
                let at = at.and_then(|(hit, used)| match kind {
                    0 => hit,
                    1 => used,
                    _ => hit.max(used),
                });
                Ok(at.map_or(Value::None, Value::Date))
            }
            HostOp::Login(id, first) => {
                let at = with_logins(|m| m.get(&id).copied());
                Ok(at.map_or(Value::None, |(f, l)| Value::Date(if first { f } else { l })))
            }
            HostOp::LeashHolder(id) => {
                let holder = LEASHED.with(|l| l.borrow().as_ref().and_then(|m| m.get(&id).cloned()));
                Ok(match holder {
                    Some((uuid, kind)) if kind == "player" => Value::Player(PlayerRef {
                        name: self
                            .find_entity(&uuid)
                            .and_then(|e| e.get_custom_name().map(|t| t.get_text()))
                            .or_else(|| {
                                uuid::parse(&uuid)
                                    .and_then(|i| self.server.get_player_by_uuid(i))
                                    .map(|p| p.get_name())
                            })
                            .unwrap_or_default(),
                        uuid,
                    }),
                    Some((uuid, kind)) => Value::Entity(EntityRef { uuid, kind }),
                    None => Value::None,
                })
            }
            HostOp::Leashed(id, holder) => {
                let holder = match holder {
                    Some(Value::Player(p)) => Some((p.uuid, "player".to_string())),
                    Some(Value::Entity(e)) => Some((e.uuid, e.kind)),
                    _ => None,
                };
                leashed(id, holder);
                done
            }
        }
    }

    fn book_on(&mut self, pl: Player, book: pumpkin_plugin_api::item_stack::ItemStack) {
        // The client opens the book it holds, so it holds it for a moment.
        defer(move || async move {
            let had = pl.get_item_in_hand(Hand::Right);
            pl.set_item_in_hand(Hand::Right, Some(book)).await;
            pl.open_book(Hand::Right);
            pl.set_item_in_hand(Hand::Right, had).await;
        });
    }

    fn put_equipment(
        &mut self,
        p: &PlayerRef,
        slot: u8,
        stack: pumpkin_plugin_api::item_stack::ItemStack,
    ) -> Result<(), String> {
        let pl = self
            .own_player(p)
            .ok_or_else(|| format!("{} is not online", p.name))?;
        defer(move || async move {
            let pi = pl.get_inventory();
            match slot {
                0 => pl.set_item_in_hand(Hand::Right, Some(stack)).await,
                1 => pi.set_off_hand(Some(stack)),
                2 => pi.set_helmet(Some(stack)),
                3 => pi.set_chestplate(Some(stack)),
                4 => pi.set_leggings(Some(stack)),
                _ => pi.set_boots(Some(stack)),
            }
        });
        Ok(())
    }

    fn equipment(&mut self, p: &PlayerRef, slot: u8) -> Option<pumpkin_plugin_api::item_stack::ItemStack> {
        let pl = self.own_player(p)?;
        let pi = pl.get_inventory();
        let stack = match slot {
            0 => pl.get_item_in_hand(Hand::Right),
            1 => pi.get_off_hand(),
            2 => pi.get_helmet(),
            3 => pi.get_chestplate(),
            4 => pi.get_leggings(),
            _ => pi.get_boots(),
        }?;
        (super::inv::pair(&stack).0 != "air").then_some(stack)
    }
}

fn leashed(id: String, holder: Option<(String, String)>) {
    LEASHED.with(|l| {
        let mut l = l.borrow_mut();
        let m = l.get_or_insert_with(HashMap::new);
        match holder {
            Some(h) => {
                m.insert(id, h);
            }
            None => {
                m.remove(&id);
            }
        }
    });
}

/// Fire one of this module's events; true when a script cancelled it.
fn fire(server: &Server, kind: ExtEvent, ctx: impl FnOnce(&mut WasmHost) -> Option<EventCtx>) -> bool {
    with_state(server, None, |st, host| {
        let kind = EventKind::Ext(kind);
        if !st.engine.table().has_event(kind) {
            return false;
        }
        let Some(ctx) = ctx(host) else {
            return false;
        };
        let mut th = TickHost {
            inner: host,
            hs: &mut st.hs,
        };
        st.engine.fire(kind, ctx, &mut th).cancelled
    })
    .unwrap_or(false)
}

fn entity_value(e: &Entity) -> (String, String) {
    let uuid = super::ent_host::uuid_of(e);
    let kind = if e.get_type() == pumpkin_plugin_api::EntityType::Player {
        "player".to_string()
    } else {
        crate::ents::entity_name(e.get_type()).to_string()
    };
    (uuid, kind)
}

struct OnEnrage;
impl EventHandler<ev::EntityTargetEvent> for OnEnrage {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<ev::EntityTargetEvent>,
    ) -> EventData<ev::EntityTargetEvent> {
        let Some(target) = data.target_id else {
            return data;
        };
        let (who, whom) = (data.entity_id, target);
        let cancelled = fire(&server, ExtEvent::EndermanEnrage, |host| {
            let who = host.entity_by_id(who)?;
            if who.kind != "enderman" {
                return None;
            }
            let target = host
                .server
                .get_all_players()
                .into_iter()
                .find(|p| p.as_entity().get_id() as i32 == whom)?;
            let mut c = EventCtx::player(player_ref(&target));
            c.ev = vec![Value::Entity(who)];
            Some(c)
        });
        if cancelled {
            data.cancelled = true;
        }
        data
    }
}

struct OnTrade;
impl EventHandler<ev::InventoryClickEvent> for OnTrade {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<ev::InventoryClickEvent>,
    ) -> EventData<ev::InventoryClickEvent> {
        // Slot 2 of the trading screen is what the player takes.
        if data.cancelled || data.window_type != Some(Screen::Merchant) || data.slot != 2 {
            return data;
        }
        let Some(item) = data.clicked_item.as_ref().map(super::gaps::value_of) else {
            return data;
        };
        if matches!(&item, Value::Item { id, .. } if id == "air") {
            return data;
        }
        let cancelled = fire(&server, ExtEvent::Trade, |_| {
            let mut c = EventCtx::player(player_ref(&data.player));
            c.ev = vec![item];
            Some(c)
        });
        if cancelled {
            data.cancelled = true;
        }
        data
    }
}

struct OnBed;
impl EventHandler<ev::PlayerBedEnterEvent> for OnBed {
    fn handle(
        &self,
        server: Server,
        data: EventData<ev::PlayerBedEnterEvent>,
    ) -> EventData<ev::PlayerBedEnterEvent> {
        if !data.cancelled {
            let id = uuid::to_string(data.player.get_id());
            with_state(&server, None, |st, _| {
                SLEEPERS.with(|s| {
                    let mut s = s.borrow_mut();
                    s.retain(|(u, _)| *u != id);
                    s.push((id, st.hs.tick + DEEP_SLEEP));
                });
            });
        }
        data
    }
}

/// Called every tick: costs nothing until somebody is in bed.
pub(super) fn tick(server: &Server, st: &mut super::State, host: &mut WasmHost, now: u64) {
    if SLEEPERS.with(|s| s.borrow().is_empty()) {
        return;
    }
    let due: Vec<String> = SLEEPERS.with(|s| {
        let mut due = Vec::new();
        s.borrow_mut().retain(|(u, at)| {
            if *at > now {
                return true;
            }
            due.push(u.clone());
            false
        });
        due
    });
    for id in due {
        let Some(p) = uuid::parse(&id).and_then(|i| server.get_player_by_uuid(i)) else {
            continue;
        };
        let kind = EventKind::Ext(ExtEvent::DeepSleep);
        if !p.is_sleeping() || !st.engine.table().has_event(kind) {
            continue;
        }
        let ctx = EventCtx::player(player_ref(&p));
        let mut th = TickHost {
            inner: &mut *host,
            hs: &mut st.hs,
        };
        st.engine.fire(kind, ctx, &mut th);
    }
}

struct OnClicked;
impl EventHandler<ev::PlayerInteractEntityEvent> for OnClicked {
    fn handle(
        &self,
        server: Server,
        data: EventData<ev::PlayerInteractEntityEvent>,
    ) -> EventData<ev::PlayerInteractEntityEvent> {
        use pumpkin_plugin_api::wit::pumpkin::plugin::event::EntityInteractionAction as Action;
        let attack = matches!(data.action, Action::Attack);
        let id = data.entity_id;
        with_state(&server, None, |_, host| {
            if let Some(e) = host.entity_by_id(id) {
                CLICKED.with(|c| {
                    let mut c = c.borrow_mut();
                    let m = c.get_or_insert_with(HashMap::new);
                    if m.len() > 10_000 {
                        m.clear();
                    }
                    let at = m.entry(e.uuid).or_default();
                    *(if attack { &mut at.0 } else { &mut at.1 }) = Some(now_ms());
                });
            }
        });
        data
    }
}

struct OnLogin;
impl EventHandler<ev::PlayerJoinEvent> for OnLogin {
    fn handle(
        &self,
        _server: Server,
        data: EventData<ev::PlayerJoinEvent>,
    ) -> EventData<ev::PlayerJoinEvent> {
        let (id, now) = (uuid::to_string(data.player.get_id()), now_ms());
        with_logins(|m| m.entry(id).or_insert((now, now)).1 = now);
        save_logins();
        data
    }
}

struct OnLeash;
impl EventHandler<ev::PlayerLeashEntityEvent> for OnLeash {
    fn handle(
        &self,
        server: Server,
        data: EventData<ev::PlayerLeashEntityEvent>,
    ) -> EventData<ev::PlayerLeashEntityEvent> {
        if !data.cancelled {
            let (leashed_id, holder_id) = (data.entity_id, data.holder_id);
            with_state(&server, None, |_, host| {
                let Some(e) = host.entity_by_id(leashed_id) else {
                    return;
                };
                let holder = host
                    .server
                    .get_all_worlds()
                    .into_iter()
                    .find_map(|w| w.get_entity_by_id(holder_id))
                    .map(|h| entity_value(&h));
                leashed(e.uuid, holder);
            });
        }
        data
    }
}

struct OnUnleash;
impl EventHandler<ev::EntityUnleashEvent> for OnUnleash {
    fn handle(
        &self,
        server: Server,
        data: EventData<ev::EntityUnleashEvent>,
    ) -> EventData<ev::EntityUnleashEvent> {
        if !data.cancelled {
            let id = data.entity_id;
            with_state(&server, None, |_, host| {
                if let Some(e) = host.entity_by_id(id) {
                    leashed(e.uuid, None);
                }
            });
        }
        data
    }
}

/// Listen only to what the loaded scripts use. Answers the script events that
/// are now listened to.
pub(super) fn register(
    ctx: &Context,
    table: &carve_core::engine::ScriptTable,
    data_dir: &str,
) -> Vec<ExtEvent> {
    DATA_DIR.with(|d| *d.borrow_mut() = data_dir.to_string());
    let mut done = Vec::new();
    macro_rules! on {
        ($ty:ty, $h:expr) => {
            if let Err(e) = ctx.register_event_handler::<$ty, _>($h, EventPriority::Normal, true) {
                super::plog(
                    super::ApiLevel::Error,
                    &format!("could not listen to an event: {e}"),
                );
            }
        };
    }
    let used = |e: ExtEvent| table.has_event(EventKind::Ext(e));
    if used(ExtEvent::EndermanEnrage) {
        on!(ev::EntityTargetEvent, OnEnrage);
        done.push(ExtEvent::EndermanEnrage);
    }
    if used(ExtEvent::Trade) {
        on!(ev::InventoryClickEvent, OnTrade);
        done.push(ExtEvent::Trade);
    }
    if used(ExtEvent::DeepSleep) {
        on!(ev::PlayerBedEnterEvent, OnBed);
        done.push(ExtEvent::DeepSleep);
    }
    if carve_core::parity::uses_clicks() {
        on!(ev::PlayerInteractEntityEvent, OnClicked);
    }
    if carve_core::parity::uses_logins() {
        on!(ev::PlayerJoinEvent, OnLogin);
    }
    if carve_core::parity::uses_leash() {
        on!(ev::PlayerLeashEntityEvent, OnLeash);
        on!(ev::EntityUnleashEvent, OnUnleash);
    }
    done
}
