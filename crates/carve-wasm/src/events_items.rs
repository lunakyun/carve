//! Item, mob and level events: drop, pick up, consume, projectile hit,
//! mob spawn, gamemode change, craft and level change.

use super::*;
use carve_core::{EvPos, EventExtra};
use pumpkin_plugin_api::JavaMinecraftVersion;
use pumpkin_plugin_api::events::{
    CraftItemEvent, CreatureSpawnEvent, EntityPickupItemEvent, PlayerDropItemEvent,
    PlayerGamemodeChangeEvent, PlayerInteractEntityEvent, PlayerItemConsumeEvent, PlayerLevelChangeEvent,
    ProjectileHitEvent,
};
use pumpkin_plugin_api::wit::pumpkin::plugin::event::EntityInteractionAction as Action;

/// `minecraft:stone` -> `stone`.
fn short(s: &str) -> String {
    s.strip_prefix("minecraft:").unwrap_or(s).to_string()
}

fn mode_name(m: GameMode) -> String {
    match m {
        GameMode::Survival => "survival",
        GameMode::Creative => "creative",
        GameMode::Adventure => "adventure",
        GameMode::Spectator => "spectator",
    }
    .to_string()
}

impl EventAccess for PlayerDropItemEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let item = short(&d.item_name);
        let extra = EventExtra {
            custom: super::custom_items::held_id(&d.player, &item),
            item: Some((item, u32::from(d.count))),
            ..Default::default()
        };
        let mut ctx = EventCtx::with_extra(player_ref(&d.player), extra);
        ctx.item_hit = super::custom_items::held_hit(&d.player, carve_core::custom_items::ItemEv::Drop);
        ctx
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerItemConsumeEvent {
    /// Pumpkin fires this for every right click with any item (even an empty
    /// hand), so only food and drinks reach `on consume`.
    fn skip(d: &EventData<Self>) -> bool {
        !carve_core::conditions_values::is_edible(&short(&d.item_name))
    }
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let extra = EventExtra {
            item: Some((short(&d.item_name), 1)),
            ..Default::default()
        };
        EventCtx::with_extra(player_ref(&d.player), extra)
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for CraftItemEvent {
    /// The server gives the recipe id only; recipes named like their result
    /// (most of them) also fill `event-item`.
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let recipe = short(&d.recipe_id);
        let extra = EventExtra {
            item: Some((recipe.clone(), 1)),
            recipe: Some(recipe),
            ..Default::default()
        };
        EventCtx::with_extra(player_ref(&d.player), extra)
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerGamemodeChangeEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let extra = EventExtra {
            old_mode: Some(mode_name(d.previous_gamemode)),
            new_mode: Some(mode_name(d.new_gamemode)),
            ..Default::default()
        };
        EventCtx::with_extra(player_ref(&d.player), extra)
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerLevelChangeEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let extra = EventExtra {
            old_level: Some(i64::from(d.old_level)),
            new_level: Some(i64::from(d.new_level)),
            ..Default::default()
        };
        EventCtx::with_extra(player_ref(&d.player), extra)
    }
    fn set_cancelled(_d: &mut EventData<Self>) {}
}

impl EventAccess for CreatureSpawnEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let (x, y, z) = d.position;
        let extra = EventExtra {
            entity: Some(short(&d.entity_type)),
            entity_id: Some(d.entity_id),
            location: Some(EvPos {
                x,
                y,
                z,
                world: Some(world_name(&d.target_world)),
            }),
            reason: Some(d.spawn_reason.to_ascii_lowercase()),
            ..Default::default()
        };
        EventCtx::console_with_extra(extra)
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

/// An item picked up by an entity. Only players are reported.
struct OnPickUp;

impl EventHandler<EntityPickupItemEvent> for OnPickUp {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<EntityPickupItemEvent>,
    ) -> EventData<EntityPickupItemEvent> {
        let cancelled = with_state(&server, None, |st, host| {
            if !st.engine.table().has_event(EventKind::PickUp) {
                return false;
            }
            let Some(p) = st.player_by_entity(host, data.entity_id) else {
                return false;
            };
            // Pumpkin 0.2.2 sends the item entity's type id ("72") here, not
            // the item; leave `event-item` unset rather than a wrong item.
            let item = (!data.item_name.bytes().all(|b| b.is_ascii_digit()))
                .then(|| (short(&data.item_name), u32::from(data.count)));
            let custom = item.as_ref().and_then(|(id, n)| {
                let pl = host.own_player(&p)?;
                super::custom_items::nearby_drop_id(host.server, &pl, id, *n)
            });
            let item_hit = custom.as_deref().and_then(|id| {
                use carve_core::custom_items::{ItemEv, ItemHit};
                let def = carve_core::custom_items::get(id).filter(|d| d.has(ItemEv::PickUp))?;
                Some(Box::new(ItemHit {
                    id: def.id.clone(),
                    ev: ItemEv::PickUp,
                    only: false,
                }))
            });
            let extra = EventExtra {
                item,
                custom,
                ..Default::default()
            };
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let mut ctx = EventCtx::with_extra(p, extra);
            ctx.item_hit = item_hit;
            st.engine.fire(EventKind::PickUp, ctx, &mut th).cancelled
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

fn one_packet_click(v: JavaMinecraftVersion) -> bool {
    use JavaMinecraftVersion as V;
    matches!(v, V::V261 | V::V262 | V::V263 | V::V264)
}

struct Click {
    player: String,
    entity: i32,
    tick: u64,
    cancelled: bool,
}

/// The last entity click of each player, for one or two ticks.
static CLICKS: std::sync::Mutex<Vec<Click>> = std::sync::Mutex::new(Vec::new());

/// A player clicks an entity: `on rightclick on a creature`, `on left click on zombie`.
struct OnEntityClick;

impl EventHandler<PlayerInteractEntityEvent> for OnEntityClick {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<PlayerInteractEntityEvent>,
    ) -> EventData<PlayerInteractEntityEvent> {
        // One click counts once. Before 26.1 a client sends `Interact` and
        // `InteractAt`; from 26.1 it sends one packet, reported as `InteractAt`.
        let one_packet = data
            .player
            .as_java()
            .is_some_and(|j| one_packet_click(j.get_version()));
        let kind = match data.action {
            Action::InteractAt if one_packet => EventKind::EntityClick,
            Action::Interact if !one_packet => EventKind::EntityClick,
            Action::Attack => EventKind::EntityAttack,
            _ => return data,
        };
        let cancelled = with_state(&server, None, |st, host| {
            let t = st.engine.table();
            if !t.has_event(kind) && !t.has_event(EventKind::EntityAnyClick) {
                return false;
            }
            // The client clicks once per hand when the main hand did nothing.
            // The event has no hand, so a second click on the same entity right
            // away is the off hand: it gets the answer of the first.
            let player = player_ref(&data.player);
            let tick = st.hs.tick;
            if kind == EventKind::EntityClick {
                let mut clicks = CLICKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                clicks.retain(|c| c.tick <= tick && tick - c.tick <= 1);
                if let Some(c) = clicks
                    .iter()
                    .find(|c| c.player == player.uuid && c.entity == data.entity_id)
                {
                    return c.cancelled;
                }
            }
            let entity = host.entity_by_id(data.entity_id).map(|e| e.kind);
            let extra = EventExtra {
                entity,
                entity_id: Some(data.entity_id),
                hit_entity: Some(super::events_step_jump::ent(st, host, data.entity_id)),
                ..Default::default()
            };
            let ctx = EventCtx::with_extra(player_ref(&data.player), extra);
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let a = st.engine.fire(kind, ctx.clone(), &mut th).cancelled;
            let b = st.engine.fire(EventKind::EntityAnyClick, ctx, &mut th).cancelled;
            let cancelled = a || b;
            if kind == EventKind::EntityClick {
                CLICKS
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(Click {
                        player: player.uuid,
                        entity: data.entity_id,
                        tick,
                        cancelled,
                    });
            }
            cancelled
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

/// Run `on projectile hit`; true when a script cancelled it.
pub(super) fn fire_projectile_hit(
    st: &mut State,
    host: &mut WasmHost,
    location: Option<EvPos>,
    projectile: Option<Value>,
    hit_entity: Option<Value>,
) -> bool {
    let extra = EventExtra {
        location,
        hit_player: match &hit_entity {
            Some(Value::Player(p)) => Some(p.clone()),
            _ => None,
        },
        projectile,
        hit_entity,
        ..Default::default()
    };
    let mut th = TickHost {
        inner: host,
        hs: &mut st.hs,
    };
    st.engine
        .fire(
            EventKind::ProjectileHit,
            EventCtx::console_with_extra(extra),
            &mut th,
        )
        .cancelled
}

/// A projectile landed. `hit player` is set when it hit a player.
struct OnProjectileHit;

impl EventHandler<ProjectileHitEvent> for OnProjectileHit {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<ProjectileHitEvent>,
    ) -> EventData<ProjectileHitEvent> {
        let cancelled = with_state(&server, None, |st, host| {
            if !st.engine.table().has_event(EventKind::ProjectileHit) {
                return false;
            }
            let hit = data
                .hit_entity_id
                .map(|id| super::events_step_jump::ent(st, host, id));
            let shot = super::events_step_jump::ent(st, host, data.entity_id);
            let (x, y, z) = data.hit_position;
            let at = Some(EvPos { x, y, z, world: None });
            fire_projectile_hit(st, host, at, Some(shot), hit)
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

pub fn register(context: &Listeners, table: &carve_core::engine::ScriptTable) {
    register_event::<PlayerDropItemEvent>(context, EventKind::Drop, table);
    register_event::<PlayerItemConsumeEvent>(context, EventKind::Consume, table);
    register_event::<CraftItemEvent>(context, EventKind::Craft, table);
    register_event::<PlayerGamemodeChangeEvent>(context, EventKind::GamemodeChange, table);
    register_event::<PlayerLevelChangeEvent>(context, EventKind::LevelChange, table);
    register_event::<CreatureSpawnEvent>(context, EventKind::MobSpawn, table);
    if let Err(e) =
        context.register_event_handler::<EntityPickupItemEvent, _>(OnPickUp, EventPriority::Normal, true)
    {
        plog(
            ApiLevel::Error,
            &format!("could not listen to pick up events: {e}"),
        );
    }
    let clicks = [
        EventKind::EntityClick,
        EventKind::EntityAttack,
        EventKind::EntityAnyClick,
    ];
    if clicks.iter().any(|k| table.has_event(*k))
        && let Err(e) = context.register_event_handler::<PlayerInteractEntityEvent, _>(
            OnEntityClick,
            EventPriority::Normal,
            true,
        )
    {
        plog(
            ApiLevel::Error,
            &format!("could not listen to entity click events: {e}"),
        );
    }
    if let Err(e) =
        context.register_event_handler::<ProjectileHitEvent, _>(OnProjectileHit, EventPriority::Normal, true)
    {
        plog(
            ApiLevel::Error,
            &format!("could not listen to projectile hit events: {e}"),
        );
    }
}
