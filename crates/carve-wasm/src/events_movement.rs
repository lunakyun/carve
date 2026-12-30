//! `on command`, `on first join`, `on move`, `on swap hand items`,
//! `on teleport` and `on world change`. Each game event becomes an
//! `EventKind::Mv(..)` with its values in `EventCtx::ev`.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Mutex;

use crate::live::Listeners;
use carve_core::events_movement::{self as mv, MvEvent};
use carve_core::persist::Seen;
use carve_core::value::Value;
use carve_core::{EventCtx, EventKind};
use pumpkin_plugin_api::Server;
use pumpkin_plugin_api::events::{
    EventData, EventHandler, EventPriority, FromIntoEvent, PlayerChangedWorldEvent,
    PlayerCommandPreprocessEvent, PlayerJoinEvent, PlayerMoveEvent, PlayerSwapHandsEvent,
    PlayerTeleportEvent, TeleportCause, TeleportDetails,
};
use pumpkin_plugin_api::logging::{LogLevel as ApiLevel, log};

use super::{TickHost, player_ref, with_state, world_name};

/// Players that have joined before, by uuid (table `seen_players` of the store).
static SEEN: Mutex<Option<HashMap<String, Seen>>> = Mutex::new(None);
/// Players whose first join is in this server run: they have not played before.
static FRESH: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The players the store knows, read once at load.
pub(crate) fn init_seen(rows: Vec<Seen>) {
    if let Ok(mut g) = SEEN.lock() {
        *g = Some(rows.into_iter().map(|r| (r.uuid.clone(), r)).collect());
    }
}

/// A player left: from their next join on, they have played before.
pub(crate) fn left(uuid: &str) {
    if let Ok(mut fresh) = FRESH.lock() {
        fresh.retain(|u| u != uuid);
    }
}

/// `player has played before`: joined in an earlier server run, or left and
/// came back in this one. `None` when the list can't be read.
pub(crate) fn played_before(uuid: &str) -> Option<bool> {
    if FRESH.lock().ok()?.iter().any(|u| u == uuid) {
        return Some(false);
    }
    let g = SEEN.lock().ok()?;
    Some(g.as_ref()?.contains_key(uuid))
}

trait MvAccess: FromIntoEvent {
    const KIND: MvEvent;
    /// `None` skips the event (throttled).
    fn ctx(d: &EventData<Self>) -> Option<EventCtx>;
    fn cancel(_d: &mut EventData<Self>) {}
    /// The player this event shows to be active (for `idle time of`).
    fn active(_d: &EventData<Self>) -> Option<String> {
        None
    }
}

impl MvAccess for PlayerCommandPreprocessEvent {
    const KIND: MvEvent = MvEvent::Command;
    fn ctx(d: &EventData<Self>) -> Option<EventCtx> {
        let mut c = EventCtx::player(player_ref(&d.player));
        c.ev = mv::command_vals(&d.command);
        Some(c)
    }
    fn cancel(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl MvAccess for PlayerMoveEvent {
    const KIND: MvEvent = MvEvent::Move;
    fn active(d: &EventData<Self>) -> Option<String> {
        (d.from_position != d.to_position).then(|| pumpkin_plugin_api::uuid::to_string(d.player.get_id()))
    }
    fn ctx(d: &EventData<Self>) -> Option<EventCtx> {
        if !mv::moved_enough(d.from_position, d.to_position) {
            return None;
        }
        let mut c = EventCtx::player(player_ref(&d.player));
        c.ev = mv::loc_vals(
            d.to_position,
            d.from_position,
            Some(world_name(&d.player.get_world())),
        );
        Some(c)
    }
    fn cancel(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl MvAccess for PlayerTeleportEvent {
    const KIND: MvEvent = MvEvent::Teleport;
    fn ctx(d: &EventData<Self>) -> Option<EventCtx> {
        let mut c = EventCtx::player(player_ref(&d.player));
        c.ev = mv::loc_vals(
            d.to_position,
            d.from_position,
            Some(world_name(&d.player.get_world())),
        );
        Some(c)
    }
    fn cancel(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl MvAccess for PlayerSwapHandsEvent {
    const KIND: MvEvent = MvEvent::SwapHands;
    fn ctx(d: &EventData<Self>) -> Option<EventCtx> {
        Some(EventCtx::player(player_ref(&d.player)))
    }
    fn cancel(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl MvAccess for PlayerChangedWorldEvent {
    const KIND: MvEvent = MvEvent::WorldChange;
    fn ctx(d: &EventData<Self>) -> Option<EventCtx> {
        let mut c = EventCtx::player(player_ref(&d.player));
        c.ev = mv::world_vals(world_name(&d.to_world), world_name(&d.from_world));
        Some(c)
    }
}

/// The name scripts see for a teleport cause.
fn cause_name(c: TeleportCause) -> &'static str {
    match c {
        TeleportCause::EnderPearl => "ender pearl",
        TeleportCause::Command => "command",
        TeleportCause::Plugin => "plugin",
        TeleportCause::NetherPortal => "nether portal",
        TeleportCause::EndPortal => "end portal",
        TeleportCause::EndGateway => "end gateway",
        TeleportCause::Spectate => "spectate",
        TeleportCause::ConsumableEffect => "chorus fruit",
        TeleportCause::Dismount => "dismount",
        TeleportCause::ExitBed => "exit bed",
        TeleportCause::Unknown => "unknown",
    }
}

/// Where each player looked at the last tick.
static LOOKS: Mutex<Vec<(String, f32, f32)>> = Mutex::new(Vec::new());

/// `on turn around`: the server has no event for it, so the views are compared
/// once per tick, and only while a script asks.
pub(super) fn poll_turns(server: &Server, st: &mut super::State, host: &mut super::WasmHost) {
    let used: Vec<EventKind> = [MvEvent::Rotate, MvEvent::MoveOrRotate]
        .into_iter()
        .map(EventKind::Mv)
        .filter(|k| st.engine.table().has_event(*k))
        .collect();
    if used.is_empty() {
        return;
    }
    let mut now = Vec::new();
    let mut turned = Vec::new();
    {
        let Ok(mut old) = LOOKS.lock() else { return };
        for p in server.get_all_players() {
            let who = player_ref(&p);
            let (yaw, pitch) = (p.get_yaw(), p.get_pitch());
            if let Some((_, y, t)) = old.iter().find(|(u, _, _)| *u == who.uuid)
                && (*y != yaw || *t != pitch)
            {
                let mut ev = mv::loc_vals(
                    p.get_position(),
                    p.get_position(),
                    Some(world_name(&p.get_world())),
                );
                for (v, r) in ev.iter_mut().zip([(yaw, pitch), (*y, *t)]) {
                    if let Value::Location { rot, .. } = v {
                        *rot = Some(r);
                    }
                }
                turned.push((who.clone(), ev, (*y, *t)));
            }
            now.push((who.uuid, yaw, pitch));
        }
        *old = now;
    }
    for (who, ev, (yaw, pitch)) in turned {
        let mut cancelled = false;
        for kind in &used {
            let mut ctx = EventCtx::player(who.clone());
            ctx.ev = ev.clone();
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            cancelled |= st.engine.fire(*kind, ctx, &mut th).cancelled;
        }
        if cancelled {
            // Look the old way again; that is no turn of its own.
            if let Ok(mut old) = LOOKS.lock()
                && let Some(e) = old.iter_mut().find(|(u, _, _)| *u == who.uuid)
            {
                (e.1, e.2) = (yaw, pitch);
            }
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            carve_core::Host::set_rotation(&mut th, &who, yaw, pitch);
        }
    }
}

struct OnMv<E>(PhantomData<fn() -> E>);

impl<E: MvAccess> EventHandler<E> for OnMv<E> {
    fn handle(&self, server: Server, data: EventData<E>) -> EventData<E> {
        self.handle_with(server, data, None)
    }

    fn handle_with(
        &self,
        server: Server,
        mut data: EventData<E>,
        teleport: Option<TeleportDetails>,
    ) -> EventData<E> {
        let kind = EventKind::Mv(E::KIND);
        if let Some(u) = E::active(&data) {
            crate::expr_player_state::touch(&u);
        }
        let cancelled = with_state(&server, None, |st, host| {
            // A move also runs `on move or turn around`.
            let both = EventKind::Mv(MvEvent::MoveOrRotate);
            let both = (E::KIND == MvEvent::Move && st.engine.table().has_event(both)).then_some(both);
            if !st.engine.table().has_event(kind) && both.is_none() {
                return false;
            }
            let Some(mut ctx) = E::ctx(&data) else {
                return false;
            };
            if let Some(t) = &teleport {
                ctx.ev.push(Value::Text(cause_name(t.cause).into()));
            }
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let too = both.is_some_and(|k| st.engine.fire(k, ctx.clone(), &mut th).cancelled);
            st.engine.fire(kind, ctx, &mut th).cancelled || too
        });
        if cancelled == Some(true) {
            E::cancel(&mut data);
        }
        data
    }
}

/// Fires `on first join` the first time a uuid joins, then remembers it.
struct OnFirstJoin;

impl EventHandler<PlayerJoinEvent> for OnFirstJoin {
    fn handle(&self, server: Server, data: EventData<PlayerJoinEvent>) -> EventData<PlayerJoinEvent> {
        let who = player_ref(&data.player);
        with_state(&server, None, |st, host| {
            let first = {
                let Ok(mut g) = SEEN.lock() else { return };
                let seen = g.get_or_insert_with(HashMap::new);
                let first = !seen.contains_key(&who.uuid);
                if let Ok(mut fresh) = FRESH.lock() {
                    fresh.retain(|u| *u != who.uuid);
                    if first {
                        fresh.push(who.uuid.clone());
                    }
                }
                let row = seen.entry(who.uuid.clone()).or_insert_with(|| Seen {
                    uuid: who.uuid.clone(),
                    first_ms: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as u64),
                    name: None,
                });
                // A first join or a new name: written with the next transaction (the next tick).
                if row.name.as_deref() != Some(who.name.as_str()) {
                    row.name = Some(who.name.clone());
                    crate::store::with(|s| s.queue_seen(row));
                }
                first
            };
            st.engine.remember_player(who.clone());
            let kind = EventKind::Mv(MvEvent::FirstJoin);
            if first && st.engine.table().has_event(kind) {
                let mut th = TickHost {
                    inner: host,
                    hs: &mut st.hs,
                };
                st.engine.fire(kind, EventCtx::player(who), &mut th);
            }
        });
        data
    }
}

fn reg<E: MvAccess + Send + Sync + 'static>(ctx: &Listeners) {
    if let Err(e) = ctx.register_event_handler::<E, _>(OnMv::<E>(PhantomData), EventPriority::Normal, true) {
        log(
            ApiLevel::Error,
            &format!("could not listen to {} events: {e}", E::KIND.name()),
        );
    }
}

/// Listen to the events. `on move` fires for every movement packet, so the
/// server only calls into the plugin when a script uses it at startup
/// (adding the first `on move` script needs a restart).
pub fn register_all(ctx: &Listeners, move_used: bool) {
    reg::<PlayerCommandPreprocessEvent>(ctx);
    reg::<PlayerTeleportEvent>(ctx);
    reg::<PlayerSwapHandsEvent>(ctx);
    reg::<PlayerChangedWorldEvent>(ctx);
    if move_used {
        reg::<PlayerMoveEvent>(ctx);
    }
    if let Err(e) = ctx.register_event_handler::<PlayerJoinEvent, _>(OnFirstJoin, EventPriority::Normal, true)
    {
        log(
            ApiLevel::Error,
            &format!("could not listen to first join events: {e}"),
        );
    }
}
