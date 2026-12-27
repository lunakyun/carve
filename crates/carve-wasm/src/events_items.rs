//! Item, mob and level events: drop, pick up, consume, projectile hit,
//! mob spawn, gamemode change, craft and level change.

use super::*;
use carve_core::{EvPos, EventExtra};
use pumpkin_plugin_api::events::{
    CraftItemEvent, CreatureSpawnEvent, EntityInteractionAction, EntityPickupItemEvent, PlayerDropItemEvent,
    PlayerGamemodeChangeEvent, PlayerInteractEntityEvent, PlayerItemConsumeEvent, PlayerLevelChangeEvent,
    ProjectileHitEvent,
};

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
        let extra = EventExtra {
            item: Some((short(&d.item_name), u32::from(d.count))),
            ..Default::default()
        };
        EventCtx::with_extra(player_ref(&d.player), extra)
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
            let extra = EventExtra {
                item,
                ..Default::default()
            };
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine
                .fire(EventKind::PickUp, EventCtx::with_extra(p, extra), &mut th)
                .cancelled
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

/// The last right click that ran (player, entity, tick) and whether it was cancelled.
static LAST_CLICK: std::sync::Mutex<Option<((String, i32, u64), bool)>> = std::sync::Mutex::new(None);

/// A player clicks an entity: `on rightclick on a creature`, `on left click on zombie`.
struct OnEntityClick;

impl EventHandler<PlayerInteractEntityEvent> for OnEntityClick {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<PlayerInteractEntityEvent>,
    ) -> EventData<PlayerInteractEntityEvent> {
        // A 26.x client's right click arrives as `InteractAt`, older ones as
        // `Interact`. The server does not say which hand it was.
        let kind = match data.action {
            EntityInteractionAction::Interact | EntityInteractionAction::InteractAt => {
                EventKind::EntityClick
            }
            EntityInteractionAction::Attack => EventKind::EntityAttack,
        };
        let cancelled = with_state(&server, None, |st, host| {
            let t = st.engine.table();
            if !t.has_event(kind) && !t.has_event(EventKind::EntityAnyClick) {
                return false;
            }
            // One right click can send a packet for each hand, in the same tick.
            let who = (uuid::to_string(data.player.get_id()), data.entity_id, st.hs.tick);
            if kind == EventKind::EntityClick
                && let Ok(last) = LAST_CLICK.lock()
                && let Some((click, cancelled)) = last.as_ref()
                // The two packets can fall on either side of a tick.
                && click.0 == who.0
                && click.1 == who.1
                && who.2.saturating_sub(click.2) <= 1
            {
                return *cancelled;
            }
            let entity = host.entity_by_id(data.entity_id).map(|e| e.kind);
            let extra = EventExtra {
                entity,
                entity_id: Some(data.entity_id),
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
            if kind == EventKind::EntityClick
                && let Ok(mut last) = LAST_CLICK.lock()
            {
                *last = Some((who, cancelled));
            }
            cancelled
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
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
            let hit_player = match data.hit_entity_id {
                Some(id) => st.player_by_entity(host, id),
                None => None,
            };
            let (x, y, z) = data.hit_position;
            let extra = EventExtra {
                location: Some(EvPos { x, y, z, world: None }),
                hit_player,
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
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

pub fn register(context: &Context, table: &carve_core::engine::ScriptTable) {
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
