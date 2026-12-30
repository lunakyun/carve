//! Carve as a Pumpkin WASM plugin. All game access goes through
//! [`WasmHost`], which implements the core's `Host` trait.
#![deny(unused_must_use)]
#![allow(clippy::missing_const_for_thread_local)]

/// State shared by every call into the plugin. On wasm32-wasip3 a
/// `thread_local!` is private to one task (one command, event or tick), so
/// state that must outlive a call lives here. The plugin runs on one thread.
pub(crate) struct Global<T>(T);
// SAFETY: the plugin is single-threaded.
unsafe impl<T> Sync for Global<T> {}
unsafe impl<T> Send for Global<T> {}
impl<T> Global<T> {
    pub(crate) fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.0)
    }
}
macro_rules! global {
    ($($(#[$m:meta])* $vis:vis static $name:ident : $t:ty = $init:expr;)*) => {
        $($(#[$m])* $vis static $name: std::sync::LazyLock<$crate::Global<$t>> =
            std::sync::LazyLock::new(|| $crate::Global($init));)*
    };
}

mod acts;
mod events_world_vehicles;
mod finish;

use std::sync::{Arc, Mutex};

use carve_core::block_ops::BlockPos;
use carve_core::expr_vectors_server::Query;
use carve_core::health_food::Vital;
use carve_core::inventories::InvClick;
use carve_core::skbee_recipes_advancements::{CookKind, Ingredient as RIngredient, RecipeDef, RecipeKind};
use carve_core::skbee_text::{Click, Hover, Kind, Part};
use carve_core::skbee_utilities::Info;
use carve_core::weather_time::Weather;
use carve_core::world_effects::{FxPos, ParticleFx};
use carve_core::{
    CommandOutcome, Engine, EventCtx, EventKind, Host, LogLevel, PlayerFlag, PlayerRef, Recipient, Value,
    Variables,
};
use pumpkin_plugin_api::BlockTypeExt;
mod events_player_server;

use pumpkin_plugin_api::CustomStatistic;
use pumpkin_plugin_api::DamageType;
use pumpkin_plugin_api::World;
use pumpkin_plugin_api::command::{
    ArgumentType, Command, CommandError, CommandNode, CommandSender, CommandSuggestion, CommandSuggestions,
    ConsumedArgs, StringType, SuggestionRequest,
};
use pumpkin_plugin_api::commands::{CommandHandler, CommandSuggestionHandler};
use pumpkin_plugin_api::common::{BlockPos as WitPos, EntityPose, GameMode, Hand, RgbColor};
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::events::{
    BlockBreakEvent, BlockPlaceEvent, EntityDamageByEntityEvent, EntityDamageEvent, EventData, EventHandler,
    EventPriority, FromIntoEvent, InteractAction, InventoryClickEvent, InventoryCloseEvent, PlayerChatEvent,
    PlayerDeathEvent, PlayerInteractEvent, PlayerJoinEvent, PlayerLeaveEvent, PlayerRespawnEvent,
    PlayerToggleFlightEvent, PlayerToggleSneakEvent, PlayerToggleSprintEvent,
};
use pumpkin_plugin_api::events::{PlayerAdvancementDoneEvent, PlayerRecipeDiscoverEvent};
use pumpkin_plugin_api::logging::{LogLevel as ApiLevel, log};
use pumpkin_plugin_api::permission::{Permission, PermissionDefault, PermissionLevel};
use pumpkin_plugin_api::player::JavaResourcePack;
use pumpkin_plugin_api::scheduler::schedule_repeating_task;
use pumpkin_plugin_api::text::TextComponent;
use pumpkin_plugin_api::wit::pumpkin::plugin::status_effect::StatusEffectInstance;
use pumpkin_plugin_api::wit::pumpkin::plugin::status_effect::StatusEffectType;
use pumpkin_plugin_api::world::{BlockFlags, ExplosionInteraction};
use pumpkin_plugin_api::{Block, GameRule, GameRuleValue};
use pumpkin_plugin_api::{
    Context, IpcMessage, Player, Plugin, PluginId, PluginMetadata, Server, permissions, register_plugin, uuid,
};

mod addons;
mod combat;
mod custom_stats;
mod dialogs;
mod direct;
mod displays;
mod ent_host;
mod ents;
mod events_items;
mod fx;
mod gaps;
mod inv;
mod jukebox;
mod live_props;
mod modern;
mod parity;
mod raw;
mod sb;
mod store;

mod block_shapes_ai;
mod conditions_entity_checks;
mod conditions_flags_metadata;
mod conditions_mob_block_state;
mod conditions_mobs_items;
mod custom_items;
mod damage_source;
mod drops_border_leashes;
mod effects_entity_commands;
mod entity_block_properties;
mod events_game;
mod events_movement;
mod events_step_jump;
mod expr_item_damage_facts;
mod expr_player_state;
mod functions_aliases;
mod live;
mod parsing_loot_components;
mod plugins;
mod potions_particles_queues;
mod power;
mod pvault;
mod quaternions_protocol;
use live::Listeners;
mod recheck;
mod server_things;

mod v02;
mod windows;
use v02::API;

const SCRIPTS_DIR: &str = "scripts";
const ADMIN_PERM: &str = "carve:admin";
const COMMAND_PERM: &str = "carve:command";

struct HostState {
    tick: u64,
    /// (due tick, resume token)
    pending: Vec<(u64, u64)>,
    facts: expr_item_damage_facts::FactState,
}

struct State {
    engine: Engine,
    /// `config.sk`.
    config: carve_core::config::Config,
    hs: HostState,
    data_dir: String,
    /// Commands and permission nodes the server knows.
    known: live::Known,
    /// The load of the scripts that [`live::sync`] handled last.
    synced: u64,
    /// entity id -> player uuid, rebuilt at most once per tick on a miss.
    entity_players: Vec<(i32, String)>,
    entity_map_tick: u64,
    /// Last wall-clock minute handled by `at HH:MM in real time` triggers.
    last_minute: i64,
    /// The entity that touched the victim of the hit being run.
    hit_direct: Option<i32>,
    /// Victim of the damage event being handled, and whether scripts already ran
    /// for it (the by-entity event that may follow must not run them twice).
    damage_pending: Option<(i32, bool, u64)>,
    /// A hit whose by-entity event may still follow (see `combat`).
    late_hit: Option<combat::LateHit>,
    /// Victim and tick of a wind charge hit, for `on projectile hit`.
    wind_hit: Option<(i32, u64)>,
    /// Tick at which an addon's new syntax is compiled in.
    addon_reload_at: Option<u64>,
    /// World time of the previous tick, for `at <time>:` triggers.
    /// The clock of each world at the last tick, by name.
    at_prev: std::collections::HashMap<String, i64>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

global! {
    // The server handle, kept for IPC calls from other plugins (they come without one).
    static PH_SERVER: std::cell::RefCell<Option<Server>> = std::cell::RefCell::new(None);
}

thread_local! {
    /// Script runs paused for a queued host call, resumed by `resume_paused`.
    static RESUME: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn plog(level: ApiLevel, msg: &str) {
    log(level, &format!("[Carve] {msg}"));
}

/// `Enchantment::SweepingEdge` (or `SweepingEdge`) as `sweeping_edge`.
fn enchant_id(debug: &str) -> String {
    let name = debug.rsplit("::").next().unwrap_or(debug);
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Build a component from parsed SkBee-style markup: hover, click,
/// insertion, keybinds, translations and per-letter colors.
fn rich(parts: &[Part]) -> TextComponent {
    let mut root = TextComponent::text("");
    for p in parts {
        root = root.add_child(rich_part(p));
    }
    root
}

fn rich_part(p: &Part) -> TextComponent {
    let mut c = match &p.kind {
        Kind::Text(t) => TextComponent::text(t),
        Kind::Key(k) => TextComponent::keybind(k),
        Kind::Lang(k, args) => TextComponent::translate(k, args.iter().map(|a| rich(a)).collect()),
        Kind::Head(name) => head(name),
        // Only chat and the action bar can show one (see `modern::send_sprites`).
        Kind::Sprite(_) => TextComponent::text(""),
    };
    let st = p.style;
    if let Some((r, g, b)) = st.color {
        c = c.color_rgb(RgbColor { r, g, b });
    }
    if st.bold {
        c = c.bold(true);
    }
    if st.italic {
        c = c.italic(true);
    }
    if st.underlined {
        c = c.underlined(true);
    }
    if st.strikethrough {
        c = c.strikethrough(true);
    }
    if st.obfuscated {
        c = c.obfuscated(true);
    }
    if let Some(i) = &p.insertion {
        c = c.insertion(i);
    }
    c = match &p.click {
        Some(Click::Url(u)) => c.click_open_url(u),
        Some(Click::Run(u)) => c.click_run_command(u),
        Some(Click::Suggest(u)) => c.click_suggest_command(u),
        Some(Click::Copy(u)) => c.click_copy_to_clipboard(u),
        Some(Click::File(u)) => c.click_open_file(u),
        Some(Click::Page(n)) => c.click_change_page(*n),
        None => c,
    };
    match p.hover.as_deref() {
        Some(Hover::Text(t)) => c.hover_show_text(rich(t)),
        Some(Hover::Item(i)) => c.hover_show_item(i),
        Some(Hover::Entity { kind, id, name }) => c.hover_show_entity(kind, id, name.as_deref().map(rich)),
        None => c,
    }
}

/// A player head. The name is checked by the core, so the JSON is safe.
fn head(name: &str) -> TextComponent {
    TextComponent::from_json(&format!(r#"{{"player":{{"name":"{name}"}}}}"#))
        .unwrap_or_else(|_| TextComponent::text(name))
}

/// Build a component from `&a` / `§a` codes, `<#rrggbb>` and `<red>` style tags.
fn text(s: &str) -> TextComponent {
    if !s.contains(['&', '§', '<']) {
        return TextComponent::text(s);
    }
    if carve_core::skbee_text::is_rich(s) {
        return rich(&carve_core::skbee_text::parse(s));
    }
    let mut root = TextComponent::text("");
    for span in carve_core::colors::parse(s) {
        let mut part = TextComponent::text(&span.text);
        let st = span.style;
        if let Some((r, g, b)) = st.color {
            part = part.color_rgb(RgbColor { r, g, b });
        }
        if st.bold {
            part = part.bold(true);
        }
        if st.italic {
            part = part.italic(true);
        }
        if st.underlined {
            part = part.underlined(true);
        }
        if st.strikethrough {
            part = part.strikethrough(true);
        }
        if st.obfuscated {
            part = part.obfuscated(true);
        }
        root = root.add_child(part);
    }
    root
}

/// Runs `f` with the plugin state. Returns None (and logs) when the state is
/// busy, which happens if the server calls back into the plugin while a script
/// is running (re-entrant event). Console commands queued by scripts run after
/// the state is released.
/// The server handle for code that has none (resuming paused runs). The
/// plugin runs on one thread; the wrapper only lets it sit in a static.
struct SharedServer(Server);
// SAFETY: the plugin is single-threaded.
unsafe impl Send for SharedServer {}
unsafe impl Sync for SharedServer {}
static SERVER: std::sync::OnceLock<SharedServer> = std::sync::OnceLock::new();

/// A player handle the caller keeps, for code that has no server handle.
pub(crate) fn player_by_uuid(uuid_str: &str) -> Option<Player> {
    let server = SERVER.get()?;
    uuid::parse(uuid_str).and_then(|id| server.0.get_player_by_uuid(id))
}

/// Resume the script runs that paused for a queued host call. True if there were any.
fn resume_paused() -> bool {
    let tokens = RESUME.with(|r| std::mem::take(&mut *r.borrow_mut()));
    if tokens.is_empty() {
        return false;
    }
    if let Some(server) = SERVER.get() {
        with_state(&server.0, None, |st, host| {
            for tok in tokens {
                let mut th = TickHost {
                    inner: host,
                    hs: &mut st.hs,
                };
                st.engine.resume(tok, &mut th);
            }
        });
    }
    true
}

fn with_state<R>(
    server: &Server,
    reply: Option<&CommandSender>,
    f: impl FnOnce(&mut State, &mut WasmHost) -> R,
) -> Option<R> {
    let mut host = WasmHost {
        server,
        reply,
        deferred: Vec::new(),
        pending_blocks: Vec::new(),
        pending_discs: Vec::new(),
        pending_entities: Vec::new(),
        origin: None,
        failures: Vec::new(),
        players: Vec::new(),
        late: Vec::new(),
    };
    let result = {
        let Ok(mut guard) = STATE.try_lock() else {
            plog(
                ApiLevel::Warn,
                "skipped a nested event while a script was running",
            );
            return None;
        };
        let state = guard.as_mut()?;
        f(state, &mut host)
    };
    // A failure the engine did not pick up (an event with no script line) is still told.
    for f in std::mem::take(&mut host.failures) {
        plog(ApiLevel::Warn, &f);
    }
    run_deferred(server, std::mem::take(&mut host.deferred));
    let late = std::mem::take(&mut host.late);
    if !late.is_empty() {
        fire_late(server, late);
    }
    Some(result)
}

/// Run the commands a script queued. A command can start a script that queues
/// the same command again, so the nesting is capped, and so is the number of
/// commands one run may queue.
fn run_deferred(_server: &Server, list: Vec<Deferred>) {
    use std::sync::atomic::{AtomicU8, Ordering};
    static DEPTH: AtomicU8 = AtomicU8::new(0);
    let at = |o: &Option<(Arc<str>, usize)>| o.as_ref().map_or(String::new(), |(f, l)| format!("{f}:{l}: "));
    let mut n = 0;
    for (who, cmd, origin) in list {
        n += 1;
        if n > MAX_DEFERRED {
            plog(
                ApiLevel::Error,
                &format!(
                    "{}script stopped queuing commands: more than {MAX_DEFERRED} in one run",
                    at(&origin)
                ),
            );
            break;
        }
        // The command can start Carve code again, so it runs as a queued host
        // call, awaited, which lets the server call back into the plugin.
        defer(move || async move {
            if DEPTH.load(Ordering::Relaxed) >= MAX_COMMAND_DEPTH {
                plog(
                    ApiLevel::Error,
                    &format!(
                        "{}command '{cmd}' skipped: commands started by scripts nest more than {MAX_COMMAND_DEPTH} levels deep (does it run itself?)",
                        at(&origin)
                    ),
                );
                return;
            }
            let Some(server) = SERVER.get() else { return };
            let sender = who
                .and_then(|u| uuid::parse(&u))
                .and_then(|id| server.0.get_player_by_uuid(id))
                .map_or(
                    pumpkin_plugin_api::server::CommandSender::Console,
                    pumpkin_plugin_api::server::CommandSender::Player,
                );
            DEPTH.fetch_add(1, Ordering::Relaxed);
            server.0.execute_command(cmd, sender).await;
            DEPTH.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

/// Fire the events a script's own effects started. Pumpkin fires them while
/// the script still holds the state, so the nested handler had to skip them.
/// They can no longer be cancelled. The depth cap stops an event that starts
/// itself again (`on weather change: set weather to rain`) from looping.
fn fire_late(server: &Server, late: Vec<(EventKind, carve_core::EventCtx)>) {
    use std::sync::atomic::{AtomicU8, Ordering};
    static DEPTH: AtomicU8 = AtomicU8::new(0);
    if DEPTH.load(Ordering::Relaxed) >= 4 {
        plog(ApiLevel::Warn, "events started by scripts nest too deep; skipped");
        return;
    }
    DEPTH.fetch_add(1, Ordering::Relaxed);
    if late.len() > MAX_LATE_EVENTS {
        plog(
            ApiLevel::Warn,
            &format!(
                "a script started {} events at once; only the first {MAX_LATE_EVENTS} run",
                late.len()
            ),
        );
    }
    with_state(server, None, |st, host| {
        for (kind, ctx) in late.into_iter().take(MAX_LATE_EVENTS) {
            if st.engine.table().has_event(kind) {
                let mut th = TickHost {
                    inner: host,
                    hs: &mut st.hs,
                };
                st.engine.fire(kind, ctx, &mut th);
            }
        }
    });
    DEPTH.fetch_sub(1, Ordering::Relaxed);
}

/// A command a script queued: who runs it (None: console), the command, and the script line.
type Deferred = (Option<String>, String, Option<(Arc<str>, usize)>);

/// Most commands one script run may queue, and how deep queued commands may start more.
const MAX_DEFERRED: usize = 256;
const MAX_COMMAND_DEPTH: u8 = 6;
/// Most events one script run may start through its own effects (explosions, teleports).
const MAX_LATE_EVENTS: usize = 64;

struct WasmHost<'a> {
    server: &'a Server,
    /// The sender of the command being run, for console replies.
    reply: Option<&'a CommandSender>,
    /// Queued commands: the player uuid to run as (None: console), and the command.
    deferred: Vec<Deferred>,
    /// Blocks set by queued calls that have not run yet, so a read in the same
    /// effect (block data) sees the new block.
    pending_blocks: Vec<(BlockPos, String)>,
    /// Discs put in or taken out by queued calls that have not run yet.
    pending_discs: Vec<(BlockPos, Option<String>)>,
    /// Entities queued to spawn in this run: calls on them wait for the spawn.
    pending_entities: Vec<String>,
    /// The script line of the effect that runs now.
    origin: Option<(Arc<str>, usize)>,
    /// Why calls could not be done, for the engine to log with the script line.
    failures: Vec<String>,
    /// Player handles looked up during this `with_state` call, by UUID.
    /// Every lookup crosses the component boundary, so each UUID is looked
    /// up at most once per call. `None` means offline.
    players: Vec<(String, Option<Player>)>,
    /// Events started by this call's own effects, fired once the state is free.
    late: Vec<(EventKind, carve_core::EventCtx)>,
}

impl WasmHost<'_> {
    fn get(&mut self, p: &PlayerRef) -> Option<&Player> {
        self.get_by_uuid(&p.uuid)
    }

    /// A player handle the caller keeps (for a queued host call).
    pub(crate) fn own_player(&mut self, p: &PlayerRef) -> Option<Player> {
        uuid::parse(&p.uuid).and_then(|id| self.server.get_player_by_uuid(id))
    }

    fn get_by_uuid(&mut self, uuid_str: &str) -> Option<&Player> {
        let i = match self.players.iter().position(|(u, _)| u == uuid_str) {
            Some(i) => i,
            None => {
                let player = uuid::parse(uuid_str).and_then(|id| self.server.get_player_by_uuid(id));
                self.players.push((uuid_str.to_string(), player));
                self.players.len() - 1
            }
        };
        self.players.get(i).and_then(|(_, p)| p.as_ref())
    }
}

/// UUIDs of players who are flying right now. The API reports flight only
/// through the toggle event, so it is tracked here.
static FLYING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// UUIDs of players whose resource pack finished loading. Set from the
/// resource pack status event; cleared when the player leaves.
static PACKS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct OnPackStatus;

impl EventHandler<pumpkin_plugin_api::events::PlayerResourcePackStatusEvent> for OnPackStatus {
    fn handle(
        &self,
        server: Server,
        data: EventData<pumpkin_plugin_api::events::PlayerResourcePackStatusEvent>,
    ) -> EventData<pumpkin_plugin_api::events::PlayerResourcePackStatusEvent> {
        let uuid = uuid::to_string(data.player.get_id());
        let status = data.status.to_lowercase();
        let _ = with_state(&server, None, |st, _| {
            st.hs.facts.packs.insert(uuid.clone(), status.clone());
        });
        if let Ok(mut p) = PACKS.lock() {
            p.retain(|u| *u != uuid);
            if status.contains("success") || status.contains("loaded") {
                p.push(uuid);
            }
        }
        data
    }
}

/// Bare permission names live in the plugin's namespace: `vip` -> `carve:vip`.
fn full_node(node: &str) -> String {
    if node.contains(':') {
        node.to_string()
    } else {
        format!("carve:{node}")
    }
}

/// The name scripts see for a world. Pumpkin 0.2.2 names every dimension
/// after the level folder (`world`), so the other dimensions go by their
/// dimension id (`minecraft:the_nether`), which `get_world_by_name` accepts.
fn world_name(w: &World) -> String {
    let dim = w.get_dimension();
    if dim == "minecraft:overworld" {
        w.get_name()
    } else {
        dim
    }
}

fn player_ref(p: &Player) -> PlayerRef {
    PlayerRef {
        uuid: uuid::to_string(p.get_id()),
        name: p.get_name(),
    }
}

// Inherent methods; `TickHost` exposes them through the `Host` trait.
impl WasmHost<'_> {
    fn send_message(&mut self, to: &Recipient, msg: &str) {
        match to {
            Recipient::Player(p) => {
                let own = self.own_player(p);
                if self.send_sprites(own, msg, false) {
                    return;
                }
                if let Some(pl) = self.get(p) {
                    pl.send_system_message(text(msg), false);
                }
            }
            Recipient::Console => match self.reply {
                Some(sender) => sender.send_message(text(msg)),
                None => plog(ApiLevel::Info, msg),
            },
        }
    }

    fn broadcast(&mut self, msg: &str) {
        for p in self.server.get_all_players() {
            if !self.send_sprites(self.server.get_player_by_uuid(p.get_id()), msg, false) {
                p.send_system_message(text(msg), false);
            }
        }
        plog(ApiLevel::Info, &format!("[broadcast] {msg}"));
    }

    fn send_title(&mut self, p: &PlayerRef, title: &str, subtitle: Option<&str>) {
        if let Some(pl) = self.get(p) {
            if let Some(s) = subtitle {
                pl.show_subtitle(text(s));
            }
            pl.show_title(text(title));
        }
    }

    fn send_action_bar(&mut self, p: &PlayerRef, msg: &str) {
        let own = self.own_player(p);
        if self.send_sprites(own, msg, true) {
            return;
        }
        if let Some(pl) = self.get(p) {
            pl.show_actionbar(text(msg));
        }
    }

    fn heal(&mut self, p: &PlayerRef) {
        if let Some(pl) = self.get(p) {
            pl.set_health(pl.get_max_health());
        }
    }

    fn set_health(&mut self, p: &PlayerRef, health: f64) {
        if let Some(pl) = self.get(p) {
            let max = pl.get_max_health();
            pl.set_health((health as f32).clamp(0.0, max));
        }
    }

    fn kill(&mut self, p: &PlayerRef) {
        if let Some(pl) = self.own_player(p) {
            let alive = pl.get_health() > 0.0;
            defer(move || async move {
                pl.kill().await;
            });
            // Pumpkin fires the death event while this script holds the state.
            if alive {
                self.late
                    .push((EventKind::Death, carve_core::EventCtx::player(p.clone())));
            }
        }
    }

    fn teleport(&mut self, p: &PlayerRef, x: f64, y: f64, z: f64) {
        if let Some(pl) = self.own_player(p) {
            let world = pl.get_world();
            defer(move || async move {
                pl.teleport((x, y, z), None, None, world).await;
            });
        }
    }

    fn execute_command(&mut self, command: &str) {
        self.deferred
            .push((None, command.to_string(), self.origin.clone()));
    }

    fn execute_command_as(&mut self, p: &PlayerRef, command: &str) {
        self.deferred
            .push((Some(p.uuid.clone()), command.to_string(), self.origin.clone()));
    }

    fn send_console(&mut self, msg: &str) {
        plog(ApiLevel::Info, msg);
    }

    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        self.get_by_uuid(uuid).map(|p| p.get_name())
    }

    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        let p = self.server.get_player_by_name(name)?;
        let r = player_ref(&p);
        if !self.players.iter().any(|(u, _)| *u == r.uuid) {
            self.players.push((r.uuid.clone(), Some(p)));
        }
        Some(r)
    }

    fn has_permission(&mut self, p: &PlayerRef, node: &str) -> bool {
        let node = full_node(node);
        self.get(p).is_some_and(|pl| pl.has_permission(&node))
    }

    fn online_players(&mut self) -> Vec<PlayerRef> {
        let mut out = Vec::new();
        for p in self.server.get_all_players() {
            let r = player_ref(&p);
            if !self.players.iter().any(|(u, _)| *u == r.uuid) {
                self.players.push((r.uuid.clone(), Some(p)));
            }
            out.push(r);
        }
        out
    }

    fn player_location(&mut self, p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        let pl = self.get(p)?;
        let (x, y, z) = pl.get_position();
        Some((x, y, z, world_name(&pl.get_world())))
    }

    fn teleport_to(&mut self, p: &PlayerRef, x: f64, y: f64, z: f64, world: Option<&str>) {
        let target = world.and_then(|w| self.server.get_world_by_name(w));
        if world.is_some() && target.is_none() {
            plog(
                ApiLevel::Warn,
                &format!("teleport: no world named '{}'", world.unwrap_or_default()),
            );
            return;
        }
        if let Some(pl) = self.own_player(p) {
            let w = target.unwrap_or_else(|| pl.get_world());
            defer(move || async move {
                pl.teleport((x, y, z), None, None, w).await;
            });
        }
    }

    fn server_op(&mut self, op: carve_core::server_things::SrvOp<'_>) -> Option<Value> {
        self.things_op(op)
    }

    fn parity(&mut self, op: carve_core::parity::HostOp) -> Result<Value, String> {
        self.parity_op(op)
    }

    fn teleport_facing(&mut self, p: &PlayerRef, at: (f64, f64, f64), world: Option<&str>, rot: (f32, f32)) {
        let target = world.and_then(|w| self.server.get_world_by_name(w));
        if world.is_some() && target.is_none() {
            return;
        }
        if let Some(pl) = self.own_player(p) {
            let w = target.unwrap_or_else(|| pl.get_world());
            defer(move || async move {
                pl.teleport(at, Some(rot.0), Some(rot.1), w).await;
            });
        }
    }

    fn clear_held_item(&mut self, p: &PlayerRef) {
        if let Some(pl) = self.own_player(p) {
            defer(move || async move {
                pl.set_item_in_hand(Hand::Right, None).await;
            });
        }
    }

    fn held_item(&mut self, p: &PlayerRef) -> Option<(String, u32)> {
        let stack = self.get(p)?.get_item_in_hand(Hand::Right)?;
        let key = stack.get_registry_key();
        let id = key.strip_prefix("minecraft:").unwrap_or(&key).to_string();
        Some((id, u32::from(stack.get_count())))
    }

    fn held_item_meta(&mut self, p: &PlayerRef) -> Option<carve_core::item_meta::ItemMeta> {
        use carve_core::item_meta::{ItemMeta, plain_from_json};
        let stack = self.get(p)?.get_item_in_hand(Hand::Right)?;
        let meta = ItemMeta {
            name: stack.get_custom_name().map(|n| plain_from_json(&n.to_json())),
            lore: stack
                .get_lore()
                .iter()
                .map(|l| plain_from_json(&l.to_json()))
                .collect(),
            enchants: stack
                .get_enchantments()
                .into_iter()
                .map(|e| (enchant_id(&format!("{:?}", e.enchantment)), e.level))
                .collect(),
            damage: block_shapes_ai::damage_of(&stack),
            custom: custom_items::read_id(&stack),
            comps: gaps::stored_comps(&stack),
            ..ItemMeta::default()
        };
        (!meta.is_empty()).then_some(meta)
    }

    fn held_component(&mut self, p: &PlayerRef, c: carve_core::skbee_nbt::ItemComp) -> Option<Vec<u8>> {
        let stack = self.get(p)?.get_item_in_hand(Hand::Right)?;
        let want = data_component(c);
        stack
            .get_components()
            .into_iter()
            .find(|v| v.component == want)
            .map(|v| v.value)
    }

    fn set_held_component(
        &mut self,
        p: &PlayerRef,
        c: carve_core::skbee_nbt::ItemComp,
        bytes: Option<Vec<u8>>,
    ) -> bool {
        let Some(pl) = self.own_player(p) else {
            return false;
        };
        let Some(stack) = pl.get_item_in_hand(Hand::Right) else {
            return false;
        };
        match bytes {
            Some(b) => stack.set_component(data_component(c), &b),
            None => stack.remove_component(data_component(c)),
        }
        defer(move || async move {
            pl.set_item_in_hand(Hand::Right, Some(stack)).await;
        });
        true
    }

    fn count_item(&mut self, p: &PlayerRef, id: &str) -> u32 {
        self.get(p)
            .map_or(0, |pl| pl.get_inventory().as_inventory().count_item(id))
    }

    fn biome_at(&mut self, world: &str, x: i32, y: i32, z: i32) -> Option<String> {
        let w = self.server.get_world_by_name(world)?;
        let b = w.get_biome(carve_block_pos(x, y, z));
        Some(enum_name(&format!("{b:?}")))
    }

    fn armor_item(
        &mut self,
        p: &PlayerRef,
        slot: carve_core::expr_item_world_facts::ArmorSlot,
    ) -> Option<(String, u32)> {
        use carve_core::expr_item_world_facts::ArmorSlot;
        use pumpkin_plugin_api::world::EquipmentSlot;
        let slot = match slot {
            ArmorSlot::Helmet => EquipmentSlot::Head,
            ArmorSlot::Chestplate => EquipmentSlot::Chest,
            ArmorSlot::Leggings => EquipmentSlot::Legs,
            ArmorSlot::Boots => EquipmentSlot::Feet,
            ArmorSlot::Body | ArmorSlot::Saddle => return None,
        };
        let stack = self.get(p)?.as_entity().as_living()?.get_equipment(slot)?;
        let key = stack.get_registry_key();
        let id = key.strip_prefix("minecraft:").unwrap_or(&key).to_string();
        Some((id, u32::from(stack.get_count())))
    }

    fn block_entity_nbt(&mut self, world: &str, x: i32, y: i32, z: i32) -> Option<Vec<u8>> {
        self.server
            .get_world_by_name(world)?
            .get_block_entity_nbt(carve_block_pos(x, y, z))
    }

    fn health(&mut self, p: &PlayerRef) -> Option<f64> {
        self.get(p).map(|pl| f64::from(pl.get_health()))
    }

    fn gamemode(&mut self, p: &PlayerRef) -> Option<String> {
        self.get(p).map(|pl| {
            match pl.get_gamemode() {
                GameMode::Survival => "survival",
                GameMode::Creative => "creative",
                GameMode::Adventure => "adventure",
                GameMode::Spectator => "spectator",
            }
            .to_string()
        })
    }

    fn set_gamemode(&mut self, p: &PlayerRef, mode: &str) {
        let m = match mode {
            "creative" => GameMode::Creative,
            "adventure" => GameMode::Adventure,
            "spectator" => GameMode::Spectator,
            _ => GameMode::Survival,
        };
        if let Some(pl) = self.own_player(p) {
            defer(move || async move {
                pl.set_gamemode(m).await;
            });
        }
    }

    fn player_flag(&mut self, p: &PlayerRef, flag: PlayerFlag) -> bool {
        let flying = FLYING.lock().is_ok_and(|f| f.contains(&p.uuid));
        let Some(pl) = self.get(p) else {
            return false;
        };
        let e = pl.as_entity();
        let pl_uuid = p.uuid.clone();
        match flag {
            PlayerFlag::Sneaking => e.is_sneaking(),
            PlayerFlag::Bedrock => pl.as_bedrock().is_some(),
            PlayerFlag::Sprinting => e.is_sprinting(),
            PlayerFlag::Swimming => e.is_swimming(),
            PlayerFlag::OnGround => e.is_on_ground(),
            // Not the entity pose: the server's pose tick can overwrite it in bed.
            PlayerFlag::Sleeping => pl.is_sleeping(),
            // The player's own flying state (tracked toggles only cover older hosts).
            PlayerFlag::Flying => pl.is_flying() || flying,
            PlayerFlag::CanFly => pl.get_abilities().allow_flying || flying,
            PlayerFlag::Blocking => e.as_living().is_some_and(|l| l.is_blocking()),
            PlayerFlag::Burning => e.is_on_fire(),
            PlayerFlag::CustomNameVisible => e.is_custom_name_visible(),
            // Vanilla: fully frozen at 140 ticks.
            PlayerFlag::Frozen => pl.get_freeze_ticks() >= 140,
            PlayerFlag::Gliding => e.is_fall_flying(),
            PlayerFlag::Glowing => e.is_glowing(),
            PlayerFlag::Invisible => e.is_invisible(),
            PlayerFlag::Invulnerable => e.is_invulnerable(),
            PlayerFlag::ResourcePack => PACKS.lock().is_ok_and(|p| p.contains(&pl_uuid)),
        }
    }

    fn player_state(
        &mut self,
        p: &PlayerRef,
        state: carve_core::conditions_entity_block::PlayerState,
    ) -> bool {
        use carve_core::conditions_entity_block::PlayerState;
        let Some(pl) = self.get(p) else {
            return state == PlayerState::Poisoned
                && self
                    .mob_ref(p)
                    .is_some_and(|m| m.has_effect(StatusEffectType::Poison));
        };
        match state {
            PlayerState::Poisoned => pl.has_effect(StatusEffectType::Poison),
            PlayerState::Silent => pl.as_entity().is_silent(),
            PlayerState::Riding => pl.as_entity().get_vehicle().is_some(),
        }
    }

    fn pvp_enabled(&mut self, world: Option<&str>) -> Option<bool> {
        let w = match world {
            Some(name) => self.server.get_world_by_name(name)?,
            None => self.server.get_all_worlds().into_iter().next()?,
        };
        match w.get_game_rule(GameRule::Pvp) {
            GameRuleValue::Bool(b) => Some(b),
            GameRuleValue::Int(n) => Some(n != 0),
        }
    }

    fn block_trait(&mut self, id: &str, t: carve_core::conditions_entity_block::BlockTrait) -> Option<bool> {
        use carve_core::conditions_entity_block::BlockTrait;
        let block = Block::from_name(id)?;
        match t {
            BlockTrait::Solid => Some(block.is_solid),
            BlockTrait::Transparent => Block::get_default_state_for_id(block.id).map(|s| s.opacity == 0),
            BlockTrait::Passable => {
                Block::get_default_state_for_id(block.id).map(|s| s.collision_shapes.is_empty())
            }
        }
    }
    fn xp_get(&mut self, p: &PlayerRef, field: carve_core::xp_level::XpField) -> Option<f64> {
        use carve_core::xp_level::XpField;
        self.get(p).map(|pl| match field {
            XpField::Level => f64::from(pl.get_experience_level()),
            XpField::Points => f64::from(pl.get_experience_points()),
            XpField::Progress => f64::from(pl.get_experience_progress()),
        })
    }

    fn xp_set(&mut self, p: &PlayerRef, field: carve_core::xp_level::XpField, value: f64) {
        use carve_core::xp_level::XpField;
        if let Some(pl) = self.own_player(p) {
            match field {
                XpField::Level => defer(move || async move {
                    pl.set_experience_level(value as i32).await;
                }),
                XpField::Points => defer(move || async move {
                    pl.set_experience_points(value as i32).await;
                }),
                XpField::Progress => defer(move || async move {
                    pl.set_experience_progress(value as f32).await;
                }),
            }
        }
    }

    fn strike_lightning(&mut self, at: &FxPos, effect_only: bool) {
        if let Some(w) = self.fx_world(at) {
            let pos = (at.x, at.y, at.z);
            defer(move || async move {
                w.strike_lightning(pos, effect_only).await;
            });
            let mut ctx = carve_core::EventCtx::console();
            ctx.ev = vec![Value::Location {
                x: at.x,
                y: at.y,
                z: at.z,
                world: at.world.clone(),
                rot: None,
                block: false,
            }];
            self.late.push((
                EventKind::PlayerServer(carve_core::events_player_server::PlayerServerEvent::LightningStrike),
                ctx,
            ));
        }
    }

    fn explode(&mut self, at: &FxPos, power: f64, fire: bool) {
        if let Some(w) = self.fx_world(at) {
            let pos = (at.x, at.y, at.z);
            defer(move || async move {
                w.create_explosion(pos, power as f32, fire, ExplosionInteraction::Tnt)
                    .await;
            });
            // Same values as Pumpkin's block explode event: yield 1 / power, no entity.
            let yield_rate = if power > 0.0 { 1.0 / power } else { 1.0 };
            let ev = carve_core::events_game::Ev::Explode;
            let ctx = carve_core::events_game::make_ctx(
                ev,
                None,
                &[yield_rate, at.x.floor(), at.y.floor(), at.z.floor(), -1.0],
                &[],
                &[],
            );
            self.late.push((EventKind::Game(ev), ctx));
        }
    }

    fn block_world(&mut self, at: &BlockPos) -> Option<World> {
        self.fx_world(&FxPos {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            world: at.world.clone(),
        })
    }

    fn block_type(&mut self, at: &BlockPos) -> Option<String> {
        let w = self.block_world(at)?;
        let b = w.get_block(WitPos {
            x: at.x,
            y: at.y,
            z: at.z,
        });
        Some(b.name.strip_prefix("minecraft:").unwrap_or(&b.name).to_string())
    }

    fn set_block(&mut self, at: &BlockPos, id: &str) {
        if let Some(w) = self.block_world(at) {
            let flags = BlockFlags::NOTIFY_NEIGHBORS | BlockFlags::NOTIFY_LISTENERS;
            let pos = WitPos {
                x: at.x,
                y: at.y,
                z: at.z,
            };
            self.pending_blocks.retain(|(p, _)| p != at);
            self.pending_blocks.push((at.clone(), id.to_string()));
            let id = id.to_string();
            defer(move || async move {
                if !w.set_block_by_name(pos, format!("minecraft:{id}"), flags).await {
                    plog(ApiLevel::Warn, &format!("set block: unknown block type '{id}'"));
                }
            });
        }
    }

    fn break_block(&mut self, at: &BlockPos, tool: Option<&Value>) {
        let tool = tool.and_then(gaps::stack_of);
        if let Some(w) = self.block_world(at) {
            let flags = BlockFlags::NOTIFY_NEIGHBORS | BlockFlags::NOTIFY_LISTENERS;
            let pos = WitPos {
                x: at.x,
                y: at.y,
                z: at.z,
            };
            self.pending_blocks.retain(|(p, _)| p != at);
            self.pending_blocks.push((at.clone(), "air".to_string()));
            defer(move || async move {
                w.break_block_naturally(pos, tool, true, flags).await;
            });
        }
    }

    fn targeted_block(&mut self, p: &PlayerRef, max: f64) -> Option<BlockPos> {
        let pl = self.get(p)?;
        let hit = pl.ray_trace_block(max, false)?;
        Some(BlockPos {
            x: hit.pos.x,
            y: hit.pos.y,
            z: hit.pos.z,
            world: Some(world_name(&pl.get_world())),
        })
    }

    fn supports_particle_data(&mut self) -> bool {
        true
    }

    fn spawn_particle(&mut self, p: &ParticleFx) {
        let Some(kind) = fx::particle(&p.name) else {
            return;
        };
        if p.data != carve_core::skbee_particles_display::ParticleData::None {
            let block = |id: &str| {
                let id = id.trim_start_matches("minecraft:");
                pumpkin_plugin_api::Block::from_name(&format!("minecraft:{id}")).map(|b| b.default_state_id)
            };
            let Some(data) = p.data.wire(block) else {
                self.fail(&format!("unknown block or item for the '{}' particle", p.name));
                return;
            };
            if let Some(w) = self.fx_world(&p.at) {
                let [dx, dy, dz] = p.offsets();
                w.spawn_particle_raw(
                    kind,
                    p.force,
                    (p.at.x, p.at.y, p.at.z),
                    (dx, dy, dz),
                    p.speed as f32,
                    p.count as i32,
                    &data,
                );
            }
            return;
        }
        // Only the command can force-show a particle to far away players.
        if p.force {
            self.execute_command(&carve_core::skbee_particles_display::particle_command(p));
            return;
        }
        if let Some(w) = self.fx_world(&p.at) {
            let [dx, dy, dz] = p.offsets();
            w.spawn_particle(
                kind,
                (p.at.x, p.at.y, p.at.z),
                (dx, dy, dz),
                p.speed as f32,
                p.count as i32,
            );
        }
    }

    fn spawn_display(&mut self, d: &carve_core::skbee_particles_display::DisplaySpec) {
        let Some(w) = self.fx_world(&d.at) else {
            return;
        };
        if let Err(e) = displays::spawn(w, d, text) {
            plog(ApiLevel::Warn, &format!("display not spawned: {e}"));
        }
    }

    fn say_as(&mut self, p: &PlayerRef, message: &str) {
        self.say_as_impl(p, message);
    }

    fn recheck(&mut self, call: carve_core::recheck::Call<'_>) -> Value {
        self.recheck_impl(call)
    }

    fn add_effect(&mut self, p: &PlayerRef, effect: &str, ticks: u32, amplifier: u8) {
        let Some(effect_type) = fx::effect(effect) else {
            return;
        };
        let inst = StatusEffectInstance {
            effect_type,
            duration: ticks,
            amplifier,
            ambient: false,
            show_particles: true,
            show_icon: true,
        };
        if let Some(pl) = self.own_player(p) {
            defer(move || async move { pl.add_effect(inst).await });
        } else if let Some(mob) = self.mob_ref(p) {
            defer(move || async move { mob.add_effect(inst).await });
        }
    }

    fn clear_effects(&mut self, p: &PlayerRef, effect: Option<&str>) {
        let kind = effect.map(fx::effect);
        if let Some(pl) = self.get(p) {
            match kind {
                Some(Some(k)) => pl.remove_effect(k),
                Some(None) => {}
                None => pl.clear_effects(),
            }
        } else if let Some(mob) = self.mob_ref(p) {
            match kind {
                Some(Some(k)) => {
                    mob.remove_effect(k);
                }
                Some(None) => {}
                None => defer(move || async move { mob.clear_effects().await }),
            }
        }
    }

    fn open_chest(&mut self, p: &PlayerRef, rows: u8, title: &str) {
        if let Some(pl) = self.get(p) {
            inv::open_chest(pl, &p.uuid, rows, title);
        }
    }

    fn menu_title(&mut self, p: &PlayerRef) -> Option<String> {
        inv::menu_info(&p.uuid).map(|m| m.1)
    }

    fn open_window(&mut self, p: &PlayerRef) -> Option<carve_core::windows::Window> {
        windows::get(&p.uuid)
    }

    fn coming_menu(&mut self, p: &PlayerRef) -> Option<(u64, String, u8)> {
        inv::coming_menu(&p.uuid)
    }

    fn open_menu_info(&mut self, p: &PlayerRef) -> Option<(u64, String, u8)> {
        inv::menu_info(&p.uuid)
    }

    fn window_get(&mut self, p: &PlayerRef, w: &carve_core::windows::Window, slot: u32) -> Option<Value> {
        let pl = self.get(p)?;
        let stack = if w.is_player() {
            inv::get_stack(pl, &p.uuid, false, i64::from(slot))
        } else {
            windows::get_stack(pl, w, slot)
        }?;
        Some(gaps::value_of(&stack))
            .filter(|v| !matches!(v, Value::Item { id, count, .. } if id == "air" || *count == 0))
    }

    fn window_set(&mut self, p: &PlayerRef, w: &carve_core::windows::Window, slot: u32, item: &Value) {
        let stack = match item {
            Value::Item { id, .. } if id == "air" => None,
            _ => gaps::stack_of(item),
        };
        if let Some(pl) = self.get(p) {
            if w.is_player() {
                inv::set_stack(pl, &p.uuid, false, i64::from(slot), stack);
            } else {
                windows::set_stack(pl, w, slot, stack);
            }
        }
    }

    fn inv_get(&mut self, p: &PlayerRef, current: bool, slot: i64) -> Option<(String, u32)> {
        let pl = self.get(p)?;
        inv::get(pl, &p.uuid, current, slot)
    }

    fn inv_set(&mut self, p: &PlayerRef, current: bool, slot: i64, item: Option<(&str, u32)>) {
        if let Some(pl) = self.get(p) {
            inv::set(pl, &p.uuid, current, slot, item);
        }
    }

    fn inv_set_item(&mut self, p: &PlayerRef, current: bool, slot: i64, item: &Value) {
        let stack = match item {
            Value::Item { id, .. } if id == "air" => None,
            _ => gaps::stack_of(item),
        };
        if let Some(pl) = self.get(p) {
            inv::set_stack(pl, &p.uuid, current, slot, stack);
        }
    }

    /// Through the inventory API, so the item is there for the rest of the
    /// script (the default `item replace` command only runs after it).
    fn equip(&mut self, p: &PlayerRef, slot: &str, id: &str) {
        let Some(pl) = self.get(p) else {
            return;
        };
        let index = match slot {
            "armor.head" => 39,
            "armor.chest" => 38,
            "armor.legs" => 37,
            "armor.feet" => 36,
            "weapon.offhand" => 40,
            _ => i64::from(pl.get_inventory().get_selected_slot()),
        };
        inv::set(pl, &p.uuid, false, index, Some((id, 1)));
    }

    fn inv_clear(&mut self, p: &PlayerRef, current: bool) {
        if let Some(pl) = self.get(p) {
            inv::clear(pl, &p.uuid, current);
        }
    }

    fn inv_remove(&mut self, p: &PlayerRef, id: &str, count: u32) -> u32 {
        self.get(p).map_or(0, |pl| inv::remove(pl, id, count))
    }

    fn has_effect(&mut self, p: &PlayerRef, effect: &str) -> bool {
        let Some(kind) = fx::effect(effect) else {
            return false;
        };
        match self.get(p) {
            Some(pl) => pl.has_effect(kind),
            None => self.mob_ref(p).is_some_and(|m| m.has_effect(kind)),
        }
    }

    fn advancement(&mut self, p: &PlayerRef, id: &str, criterion: Option<&str>, grant: bool) -> bool {
        let Some(pl) = self.own_player(p) else {
            return false;
        };
        let (id, criterion) = (id.to_string(), criterion.map(str::to_string));
        defer(move || async move {
            match (criterion, grant) {
                (None, true) => pl.award_advancement(id.clone()).await,
                (None, false) => pl.revoke_advancement(&id),
                (Some(c), true) => pl.award_advancement_criterion(id.clone(), c).await,
                (Some(c), false) => pl.revoke_advancement_criterion(&id, &c),
            };
        });
        true
    }

    fn has_advancement(&mut self, p: &PlayerRef, id: &str) -> bool {
        self.get(p).is_some_and(|pl| pl.has_advancement(id))
    }

    fn register_recipe(&mut self, r: &RecipeDef) -> Result<(), String> {
        use pumpkin_plugin_api::recipe::{
            CookingRecipeBuilder, Ingredient as Ing, ShapedRecipeBuilder, ShapelessRecipeBuilder,
        };
        let ing = |i: &RIngredient| match i {
            RIngredient::Item(s) => Ing::item(s),
            RIngredient::Tag(s) => Ing::tag(s),
        };
        let out = pumpkin_plugin_api::ItemStack::new(&r.result, r.count as u8);
        let res = match &r.kind {
            RecipeKind::Shaped { rows, key } => {
                let mut b =
                    ShapedRecipeBuilder::new(r.id.clone(), out).pattern(rows.iter().map(String::as_str));
                for (c, i) in key {
                    b = b.key(*c, ing(i));
                }
                self.server.register_recipe(b)
            }
            RecipeKind::Shapeless(list) => {
                let mut b = ShapelessRecipeBuilder::new(r.id.clone(), out);
                for i in list {
                    b = b.ingredient(ing(i));
                }
                self.server.register_recipe(b)
            }
            RecipeKind::Cooking {
                kind,
                ingredient,
                experience,
                ticks,
            } => {
                let i = ing(ingredient);
                let b = match kind {
                    CookKind::Smelting => CookingRecipeBuilder::smelting(r.id.clone(), i, out),
                    CookKind::Blasting => CookingRecipeBuilder::blasting(r.id.clone(), i, out),
                    CookKind::Smoking => CookingRecipeBuilder::smoking(r.id.clone(), i, out),
                    CookKind::Campfire => CookingRecipeBuilder::campfire(r.id.clone(), i, out),
                };
                self.server
                    .register_recipe(b.cooking_time(*ticks).experience(*experience))
            }
        };
        res.map_err(|e| e.to_string())
    }

    fn statistic(&mut self, p: &PlayerRef, category: &str, name: &str) -> Option<i64> {
        if category != "custom" {
            return None;
        }
        let stat = custom_stats::custom_statistic(name)?;
        self.get(p).map(|pl| i64::from(pl.get_custom_statistic(stat)))
    }

    fn set_statistic(&mut self, p: &PlayerRef, category: &str, name: &str, value: i64) -> bool {
        if category != "custom" {
            self.log(
                LogLevel::Warn,
                "only custom statistics (custom:jump, custom:play_time, ...) can be changed on this server",
            );
            return false;
        }
        let Some(stat) = custom_stats::custom_statistic(name) else {
            self.log(LogLevel::Warn, &format!("unknown custom statistic '{name}'"));
            return false;
        };
        let Some(pl) = self.get(p) else {
            return false;
        };
        pl.set_custom_statistic(stat, value.clamp(0, i64::from(i32::MAX)) as i32);
        pl.send_stats();
        true
    }

    fn set_fire(&mut self, p: &PlayerRef, ticks: i32) {
        if let Some(pl) = self.get(p) {
            let e = pl.as_entity();
            if ticks > 0 {
                e.set_fire_ticks(ticks);
            } else {
                e.set_fire_ticks(0);
                e.set_on_fire(false);
            }
        }
    }

    fn world_time(&mut self, world: Option<&str>) -> Option<i64> {
        let w = self.named_world(world)?;
        i64::try_from(w.get_time_of_day()).ok()
    }

    fn set_world_time(&mut self, world: Option<&str>, ticks: i64) {
        if let Some(w) = self.named_world(world) {
            w.set_time_of_day(ticks.max(0) as u64);
        }
    }

    fn weather(&mut self, world: Option<&str>) -> Option<Weather> {
        let w = self.named_world(world)?;
        Some(Weather::from_flags(w.is_raining(), w.is_thundering()))
    }

    fn set_weather(&mut self, world: Option<&str>, to: Weather, ticks: Option<u32>) {
        let Some(w) = self.named_world(world) else {
            if ticks.is_some() {
                self.execute_command(&to.command(ticks));
            }
            return;
        };
        let was_raining = w.is_raining();
        let wname = w.get_name();
        // The API has no length, so a length goes through the command.
        if ticks.is_some() {
            self.execute_command(&to.command(ticks));
        } else {
            let (rain, thunder) = (to != Weather::Clear, to == Weather::Thunder);
            defer(move || async move {
                w.set_raining(rain).await;
                w.set_thundering(thunder).await;
            });
        }
        // Pumpkin's own weather change event comes while this script holds
        // the state, so it is fired again here, after the script.
        let rain = to != Weather::Clear;
        if rain != was_raining {
            use carve_core::events_world_vehicles::{ExtEvent as E4, ctx};
            let name = if rain { "rain" } else { "clear" };
            let to_kind = if rain {
                E4::WeatherToRain
            } else {
                E4::WeatherToClear
            };
            for k in [E4::WeatherChange, to_kind] {
                let vals = vec![Value::World(wname.clone()), Value::Text(name.into())];
                self.late.push((EventKind::WorldVehicles(k), ctx(None, vals)));
            }
        }
    }

    fn game_rule(&mut self, world: Option<&str>, rule: &str) -> Option<String> {
        let rule = rule_enum(rule)?;
        let w = self.named_world(world)?;
        match w.get_game_rule(rule) {
            GameRuleValue::Bool(b) => Some(b.to_string()),
            GameRuleValue::Int(i) => Some(i.to_string()),
        }
    }

    fn set_game_rule(&mut self, world: Option<&str>, rule: &str, value: &str) {
        let (Some(r), Some(w)) = (rule_enum(rule), self.named_world(world)) else {
            return;
        };
        match value {
            "true" => w.set_game_rule_bool(r, true),
            "false" => w.set_game_rule_bool(r, false),
            n => match n.parse::<i32>() {
                Ok(i) => w.set_game_rule_int(r, i),
                Err(_) => plog(ApiLevel::Warn, &format!("bad game rule value '{n}'")),
            },
        }
    }

    fn set_difficulty(&mut self, _world: Option<&str>, to: &str) {
        // There is no difficulty API yet; the command changes the default world.
        self.execute_command(&format!("difficulty {to}"));
    }

    fn vital(&mut self, p: &PlayerRef, v: Vital) -> Option<f64> {
        self.get(p).map(|pl| match v {
            Vital::Health => f64::from(pl.get_health()),
            Vital::MaxHealth => f64::from(pl.get_max_health()),
            Vital::Food => f64::from(pl.get_food_level()),
            Vital::Saturation => f64::from(pl.get_saturation()),
        })
    }

    fn set_vital(&mut self, p: &PlayerRef, v: Vital, value: f64) {
        if let Some(pl) = self.get(p) {
            match v {
                Vital::Health => pl.set_health(value as f32),
                Vital::MaxHealth => pl.set_max_health(value as f32),
                Vital::Food => {
                    let level = value.round() as u8;
                    if let Some(pl) = self.own_player(p) {
                        defer(move || async move {
                            pl.set_food_level(level).await;
                        });
                    }
                }
                Vital::Saturation => pl.set_saturation(value as f32),
            }
        }
    }

    fn set_flight(&mut self, p: &PlayerRef, on: bool) {
        if let Some(pl) = self.get(p) {
            pl.set_allow_flight(on);
            pl.set_flying(on);
        }
        if let Ok(mut f) = FLYING.lock() {
            f.retain(|u| *u != p.uuid);
            if on {
                f.push(p.uuid.clone());
            }
        }
    }

    fn set_invulnerable(&mut self, p: &PlayerRef, on: bool) {
        if let Some(pl) = self.get(p) {
            pl.set_invulnerable(on);
        }
    }

    fn set_invisible(&mut self, p: &PlayerRef, on: bool) {
        if let Some(pl) = self.get(p) {
            pl.as_entity().set_invisible(on);
        }
    }

    fn apply_knockback(&mut self, p: &PlayerRef, strength: f64, x: f64, z: f64) {
        if let Some(pl) = self.get(p) {
            pl.apply_knockback(strength, x, z);
        }
    }

    fn set_rotation(&mut self, p: &PlayerRef, yaw: f32, pitch: f32) {
        if let Some(pl) = self.own_player(p) {
            let world = pl.get_world();
            let at = pl.get_position();
            defer(move || async move {
                pl.teleport(at, Some(yaw), Some(pitch), world).await;
            });
        }
    }

    fn open_book(&mut self, p: &PlayerRef, off_hand: bool) {
        if let Some(pl) = self.get(p) {
            pl.open_book(if off_hand { Hand::Left } else { Hand::Right });
        }
    }

    fn set_list_order(&mut self, p: &PlayerRef, order: i32) {
        if let Some(pl) = self.get(p) {
            pl.set_tab_list_order(order);
        }
    }

    fn damage(&mut self, p: &PlayerRef, amount: f64) {
        if let Some(pl) = self.own_player(p) {
            defer(move || async move {
                pl.damage(amount as f32, DamageType::Generic).await;
            });
        }
    }

    fn is_op(&mut self, p: &PlayerRef) -> bool {
        self.get(p)
            .is_some_and(|pl| !matches!(pl.get_permission_level(), PermissionLevel::Zero))
    }

    fn display_name(&mut self, p: &PlayerRef) -> Option<String> {
        self.get(p).map(|pl| pl.get_display_name().get_text())
    }

    fn saved_get(&mut self, namespace: &str, key: &str) -> Option<String> {
        saved_row(namespace, key)
    }

    fn saved_set(&mut self, namespace: &str, key: &str, value: Option<&str>) {
        let value = value.map(|v| v.as_bytes().to_vec());
        // Written with the rest at the next tick.
        store::with(|s| s.queue_kv(namespace, key, value));
    }

    fn set_display_name(&mut self, p: &PlayerRef, name: Option<&str>) {
        if let Some(pl) = self.get(p) {
            // Resetting means going back to the account name.
            let t = text(name.unwrap_or(&p.name));
            pl.set_display_name(t);
        }
    }

    fn tab_list_name(&mut self, p: &PlayerRef) -> Option<String> {
        self.get(p)?.get_tab_list_name().map(|t| t.get_text())
    }

    fn set_tab_list_name(&mut self, p: &PlayerRef, name: Option<&str>) {
        if let Some(pl) = self.get(p) {
            let t = name.map(text);
            pl.set_tab_list_name(t);
        }
    }

    fn board_show(&mut self, p: &PlayerRef, title: &str, lines: &[String]) {
        use pumpkin_plugin_api::wit::pumpkin::plugin::scoreboard::{DisplaySlot, NumberFormat, RenderType};
        const BOARD: &str = "carve_board";
        let Some(pl) = self.get(p) else {
            return;
        };
        let Some(java) = pl.as_java() else {
            return;
        };
        let sb = java.get_scoreboard();
        // Redraw from scratch: the sidebar has no "set line" call.
        sb.remove_objective(BOARD);
        sb.add_objective(BOARD, text(title), RenderType::Integer, Some(NumberFormat::Blank));
        sb.set_display_slot(DisplaySlot::Sidebar, BOARD);
        let n = lines.len();
        for (i, line) in lines.iter().enumerate() {
            // Each holder name must be unique, so pad with invisible resets.
            let mut name = carve_core::colors::colorize(line);
            name.push_str(&"\u{a7}r".repeat(i + 1));
            sb.update_score(&name, BOARD, (n - i) as i32, Some(NumberFormat::Blank));
        }
    }

    fn board_clear(&mut self, p: &PlayerRef) {
        if let Some(pl) = self.get(p)
            && let Some(java) = pl.as_java()
        {
            let sb = java.get_scoreboard();
            sb.remove_objective("carve_board");
            // A player with a private board misses the server scoreboard and
            // its teams, so give that back.
            java.reset_scoreboard();
        }
    }

    fn player_info(&mut self, p: &PlayerRef, info: Info) -> Option<String> {
        let pl = self.get(p)?;
        Some(match info {
            Info::Pose => match pl.as_entity().get_pose() {
                EntityPose::Standing => "standing",
                EntityPose::FallFlying => "fall flying",
                EntityPose::Sleeping => "sleeping",
                EntityPose::Swimming => "swimming",
                EntityPose::SpinAttack => "spin attack",
                EntityPose::Crouching => "crouching",
                EntityPose::LongJumping => "long jumping",
                EntityPose::Dying => "dying",
                _ => "other",
            }
            .to_string(),
            Info::Locale => pl.get_locale(),
            Info::Brand => pl.as_java()?.get_brand(),
            Info::ViewDistance => pl.as_java()?.get_settings().view_distance.to_string(),
            Info::MainHand => match pl.as_java()?.get_settings().main_hand {
                Hand::Left => "left",
                Hand::Right => "right",
            }
            .to_string(),
        })
    }

    fn ping(&mut self, p: &PlayerRef) -> Option<f64> {
        self.get(p).map(|pl| f64::from(pl.get_ping()))
    }

    fn ip(&mut self, p: &PlayerRef) -> Option<String> {
        // Pumpkin gives "ip:port"; Skript's ip has no port.
        self.get(p).map(|pl| {
            let ip = pl.get_ip();
            match ip.rsplit_once(':') {
                Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => {
                    host.trim_start_matches('[').trim_end_matches(']').to_string()
                }
                _ => ip,
            }
        })
    }

    fn player_count(&mut self) -> f64 {
        f64::from(self.server.get_player_count())
    }

    fn max_players(&mut self) -> Option<f64> {
        Some(f64::from(self.server.get_max_players()))
    }

    fn motd(&mut self) -> Option<String> {
        Some(self.server.get_motd())
    }

    fn server_version(&mut self) -> Option<String> {
        Some(self.server.get_sys_info().pumpkin_version)
    }

    fn is_whitelisted(&mut self, name: &str) -> bool {
        self.server
            .get_whitelist_manager()
            .list_entries()
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case(name))
    }

    fn set_whitelisted(&mut self, name: &str, uuid_str: Option<&str>, on: bool) {
        // Online players have a UUID, so the manager can be used. Offline
        // names need the profile lookup that only the command does.
        if let Some(id) = uuid_str.and_then(uuid::parse) {
            let m = self.server.get_whitelist_manager();
            if on {
                m.add_player(name, id);
            } else {
                m.remove_player(id);
            }
            return;
        }
        self.deferred.push((
            None,
            format!("whitelist {} {name}", if on { "add" } else { "remove" }),
            self.origin.clone(),
        ));
    }

    fn world_names(&mut self) -> Vec<String> {
        self.server.get_all_worlds().iter().map(world_name).collect()
    }

    fn broadcast_world(&mut self, world: &str, msg: &str) {
        let Some(w) = self.server.get_world_by_name(world) else {
            plog(ApiLevel::Warn, &format!("broadcast: no world named '{world}'"));
            return;
        };
        for p in self.server.get_players_in_world(w) {
            if !self.send_sprites(self.server.get_player_by_uuid(p.get_id()), msg, false) {
                p.send_system_message(text(msg), false);
            }
        }
    }

    fn world_spawn(&mut self, world: &str) -> Option<(f64, f64, f64)> {
        let w = self.server.get_world_by_name(world)?;
        let s = w.get_spawn_location().pos;
        Some((f64::from(s.x) + 0.5, f64::from(s.y), f64::from(s.z) + 0.5))
    }

    fn border_size(&mut self, world: &str) -> Option<f64> {
        Some(
            self.server
                .get_world_by_name(world)?
                .get_world_border()
                .get_diameter(),
        )
    }

    fn set_border_size(&mut self, world: &str, size: f64, seconds: f64) {
        let Some(w) = self.server.get_world_by_name(world) else {
            plog(ApiLevel::Warn, &format!("world border: no world named '{world}'"));
            return;
        };
        let b = w.get_world_border();
        if seconds > 0.0 {
            b.set_size_transition(size, seconds as u64);
        } else {
            b.set_size(size);
        }
    }

    fn set_server_links(&mut self, p: &PlayerRef, links: &[carve_core::modern::Link]) -> Result<(), String> {
        self.set_server_links_impl(p, links)
    }
    fn play_packet(
        &mut self,
        p: &PlayerRef,
        packet: carve_core::PlayPacket,
        data: Vec<u8>,
    ) -> Result<(), String> {
        self.play_packet_impl(p, packet, data)
    }
    fn entity_network(&mut self, e: &carve_core::EntityRef) -> Option<(i32, String)> {
        self.entity_network_impl(e)
    }
    fn player_skin(&mut self, p: &PlayerRef) -> Option<(String, Option<String>)> {
        self.player_skin_impl(p)
    }
    fn set_entity_pose(&mut self, e: &carve_core::EntityRef, pose: &str) {
        self.set_entity_pose_impl(e, pose);
    }
    fn tick_info(&mut self) -> Option<carve_core::modern::TickInfo> {
        self.tick_info_impl()
    }
    fn set_tick_rate(&mut self, rate: f32) {
        self.server.set_tick_rate(rate);
    }
    fn set_tick_frozen(&mut self, frozen: bool) {
        self.server.set_tick_frozen(frozen);
    }

    fn transfer(&mut self, p: &PlayerRef, host: &str, port: u16) {
        if let Some(pl) = self.own_player(p) {
            let host = host.to_string();
            defer(move || async move {
                pl.transfer(host, port).await;
            });
        }
    }

    fn respawn(&mut self, p: &PlayerRef) {
        if let Some(pl) = self.own_player(p) {
            defer(move || async move {
                pl.respawn().await;
            });
        }
    }

    fn hide_player(&mut self, viewer: &PlayerRef, target: &PlayerRef) {
        // The API takes the other player by value, so ask the server for a fresh handle.
        let Some(t) = uuid::parse(&target.uuid).and_then(|id| self.server.get_player_by_uuid(id)) else {
            return;
        };
        if let Some(v) = self.get(viewer) {
            v.hide_player(t);
        }
    }

    fn show_player(&mut self, viewer: &PlayerRef, target: &PlayerRef) {
        let Some(t) = uuid::parse(&target.uuid).and_then(|id| self.server.get_player_by_uuid(id)) else {
            return;
        };
        if let Some(v) = self.get(viewer) {
            v.show_player(t);
        }
    }

    fn compass_target(&mut self, p: &PlayerRef) -> Option<(f64, f64, f64, Option<String>)> {
        let pl = self.get(p)?;
        let (x, y, z) = pl.get_compass_target();
        Some((x, y, z, Some(world_name(&pl.get_world()))))
    }

    fn set_compass_target(&mut self, p: &PlayerRef, x: f64, y: f64, z: f64, _world: Option<&str>) {
        if let Some(pl) = self.get(p) {
            pl.set_compass_target((x, y, z));
        }
    }

    fn save_world(&mut self) {
        if let Err(e) = self.server.save_all() {
            plog(ApiLevel::Warn, &format!("save world failed: {e}"));
        }
    }

    fn set_sprinting(&mut self, p: &PlayerRef, on: bool) {
        if let Some(pl) = self.get(p) {
            pl.as_entity().set_sprinting(on);
        }
    }

    fn eject_passengers(&mut self, p: &PlayerRef) {
        if let Some(pl) = self.own_player(p) {
            defer(move || async move {
                pl.as_entity().eject_passengers().await;
            });
        }
    }

    fn set_name_visible(&mut self, p: &PlayerRef, visible: bool) {
        if let Some(pl) = self.get(p) {
            pl.as_entity().set_custom_name_visible(visible);
        }
    }

    fn send_resource_pack(&mut self, p: &PlayerRef, url: &str, hash: &str, id: &str) {
        let Some(id) = uuid::parse(id) else { return };
        if let Some(java) = self.get(p).and_then(Player::as_java) {
            java.send_resource_pack(JavaResourcePack {
                id,
                url: url.to_string(),
                hash: hash.to_string(),
                forced: false,
                prompt_message: None,
            });
        }
    }

    fn remaining_air(&mut self, p: &PlayerRef) -> Option<i64> {
        self.get(p)
            .map(|pl| i64::from(pl.as_entity().get_remaining_air()))
    }

    fn set_remaining_air(&mut self, p: &PlayerRef, ticks: i64) {
        if let Some(pl) = self.get(p) {
            let e = pl.as_entity();
            let max = i64::from(e.get_max_air());
            e.set_remaining_air(ticks.clamp(0, max.max(1)) as i32);
        }
    }

    fn respawn_location(&mut self, p: &PlayerRef) -> Option<(f64, f64, f64)> {
        self.get(p)?.get_respawn_location()
    }

    fn set_respawn_location(&mut self, p: &PlayerRef, x: f64, y: f64, z: f64) {
        if let Some(pl) = self.get(p) {
            pl.set_respawn_location((x, y, z));
        }
    }

    fn sea_level(&mut self, world: &str) -> Option<i64> {
        self.server
            .get_world_by_name(world)
            .map(|w| i64::from(w.get_sea_level()))
    }

    fn simulation_distance(&mut self) -> Option<i64> {
        Some(i64::from(self.server.get_simulation_distance()))
    }

    fn entity_check(&mut self, c: carve_core::conditions_entity_checks::Check, v: &Value) -> Option<bool> {
        self.entity_check_impl(c, v)
    }

    fn flags_query(&mut self, q: carve_core::conditions_flags_metadata::Query<'_>) -> Option<Value> {
        self.flags_query_impl(q)
    }

    fn default_world(&mut self) -> Option<String> {
        self.server.get_all_worlds().first().map(world_name)
    }

    fn potion_particle_query(&mut self, q: carve_core::potions_particles_queues::Q<'_>) -> Value {
        self.potion_particle_query_impl(q)
    }

    fn game_fact(&mut self, q: carve_core::parsing_loot_components::Q<'_>) -> Option<Value> {
        self.game_fact_impl(q)
    }

    fn mob_item_query(&mut self, q: carve_core::conditions_mobs_items::Q<'_>) -> Option<Value> {
        self.mob_item_query_impl(q)
    }

    fn mob_block_check(&mut self, q: carve_core::conditions_mob_block_state::Q<'_>) -> Option<Value> {
        self.mob_block_check_impl(q)
    }

    fn is_banned(&mut self, name: &str) -> bool {
        let bans = self.server.get_ban_manager();
        if name.parse::<std::net::IpAddr>().is_ok() {
            return bans.is_ip_banned(name);
        }
        bans.list_player_bans()
            .iter()
            .any(|b| b.name.eq_ignore_ascii_case(name) || uuid::to_string(b.uuid) == name)
    }

    fn drops_query(&mut self, op: carve_core::drops_border_leashes::HostOp<'_>) -> Option<bool> {
        self.drops_query_impl(op)
    }

    fn entity_damage(&mut self, e: &carve_core::EntityRef, amount: f64) {
        let Some(living) = self.find_entity(&e.uuid).and_then(|e| e.as_living()) else {
            return;
        };
        defer(move || async move {
            living.damage(amount as f32, DamageType::Generic).await;
        });
    }

    fn damage_with(&mut self, target: &Value, amount: f64, kind: &str) {
        damage_source::damage_with(self, target, amount, kind);
    }

    fn entity_fall_distance(&mut self, e: &carve_core::EntityRef, set: Option<f64>) -> Option<f64> {
        self.entity_fall_impl(e, set)
    }

    fn jukebox(
        &mut self,
        op: &carve_core::jukebox::JukeOp,
        world: Option<&str>,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<Value, String> {
        self.jukebox_impl(op, world, x, y, z)
    }

    fn entity_command(&mut self, op: carve_core::effects_entity_commands::HostOp<'_>) -> Option<bool> {
        self.entity_command_impl(op)
    }

    fn create_world(&mut self, name: &str, env: carve_core::skbee_raytrace_world::Env) -> Result<(), String> {
        use carve_core::skbee_raytrace_world::Env;
        let dimension = match env {
            Env::Normal => pumpkin_plugin_api::Dimension::Overworld,
            Env::Nether => pumpkin_plugin_api::Dimension::Nether,
            Env::End => pumpkin_plugin_api::Dimension::End,
        };
        // Loading a world fires events the plugin hears, so it runs after the script.
        let name = name.to_string();
        defer(move || async move {
            if let Some(server) = SERVER.get() {
                server.0.create_world(name, dimension).await;
            }
        });
        Ok(())
    }

    fn unload_world(&mut self, name: &str) -> Result<(), String> {
        if self.server.get_world_by_name(name).is_none() {
            return Err(format!("no world named '{name}' is loaded"));
        }
        let name = name.to_string();
        defer(move || async move {
            if let Some(server) = SERVER.get()
                && let Err(e) = server.0.unload_world(name).await
            {
                plog(ApiLevel::Warn, &format!("unload world failed: {e}"));
            }
        });
        Ok(())
    }

    fn world_loaded(&mut self, name: &str) -> bool {
        self.server.get_world_by_name(name).is_some()
            || self
                .server
                .get_all_worlds()
                .iter()
                .any(|w| world_name(w).eq_ignore_ascii_case(name))
    }

    fn ban_for(&mut self, name: &str, reason: Option<&str>, ip: bool, seconds: u64) -> bool {
        self.ban_for_impl(name, reason, ip, seconds)
    }

    fn read_data_file(&mut self, path: &str) -> Option<Vec<u8>> {
        drops_border_leashes::read_data_file(path)
    }

    fn block_shape_query(&mut self, q: carve_core::block_shapes_ai::Q<'_>) -> Option<Value> {
        self.block_shape_query_impl(q)
    }

    fn server_query(&mut self, q: Query<'_>) -> Option<Value> {
        let num = |n: f64| Some(Value::Num(n));
        match q {
            Query::Tps => num(self.server.get_tps()),
            Query::Mspt => num(self.server.get_mspt()),
            // The Minecraft version Pumpkin was built for; the plugin API has no call for it.
            Query::MinecraftVersion => Some(Value::Text("26.4.1".into())),
            Query::ServerViewDistance => num(f64::from(self.server.get_view_distance())),
            Query::PlayTicks(p) => {
                let pl = self.get(p)?;
                num(f64::from(pl.get_custom_statistic(CustomStatistic::PlayTime)))
            }
            Query::Yaw(p) => num(f64::from(self.get(p)?.get_yaw())),
            Query::Pitch(p) => num(f64::from(self.get(p)?.get_pitch())),
            Query::Environment(name) => {
                let w = self.server.get_world_by_name(name)?;
                Some(Value::Text(w.get_dimension()))
            }
            Query::Seed(name) => {
                let w = self.fx_world(&FxPos {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    world: (!name.is_empty()).then(|| name.to_string()),
                })?;
                Some(Value::Text(w.get_seed().to_string()))
            }
            Query::Hardness(id) => Block::of(id).map(|b| Value::Num(f64::from(b.hardness))),
            Query::BreakSpeed(p, x, y, z) => {
                let speed = self.get(p)?.get_mining_speed(WitPos { x, y, z });
                num(f64::from(speed))
            }
            Query::Permissions(p) => {
                let nodes = self.server.get_all_permissions();
                let pl = self.get(p)?;
                let has = nodes
                    .into_iter()
                    .take(4096)
                    .filter(|n| pl.has_permission(&n.node))
                    .map(|n| Value::Text(n.node))
                    .collect();
                Some(Value::List(has))
            }
        }
    }

    fn log(&mut self, level: LogLevel, msg: &str) {
        let l = match level {
            LogLevel::Info => ApiLevel::Info,
            LogLevel::Warn => ApiLevel::Warn,
            LogLevel::Error => ApiLevel::Error,
        };
        plog(l, msg);
    }

    /// `log "x"` goes to the server log, `log "x" to file "y"` to the data folder:
    /// the plugin can't write anywhere else.
    fn log_to_file(&mut self, file: &str, text: &str) {
        if file == carve_core::effects_player_actions::DEFAULT_LOG_FILE {
            plog(ApiLevel::Info, text);
            return;
        }
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let line = format!("[{ms}] {text}");
        if let Err(e) = drops_border_leashes::append_log(file, &line) {
            self.fail(&format!("could not write the log file {file}: {e}"));
        }
    }
}

impl WasmHost<'_> {
    /// A world by name; with none named, the world of the first player
    /// online, else the one called `world`.
    fn named_world(&mut self, name: Option<&str>) -> Option<World> {
        let found = match name {
            Some(n) => self.server.get_world_by_name(n),
            None => self
                .server
                .get_all_players()
                .first()
                .map(Player::get_world)
                .or_else(|| self.server.get_world_by_name("world")),
        };
        if found.is_none() {
            plog(
                ApiLevel::Warn,
                &format!("no world found: {}", name.unwrap_or("default")),
            );
        }
        found
    }
}

impl WasmHost<'_> {
    /// The world a position is in; with no world named, the world of the first
    /// player online, else the one called `world`.
    fn fx_world(&mut self, at: &FxPos) -> Option<World> {
        let found = match at.world.as_deref() {
            Some(name) => self.server.get_world_by_name(name),
            None => self
                .server
                .get_all_players()
                .first()
                .map(Player::get_world)
                .or_else(|| self.server.get_world_by_name("world")),
        };
        if found.is_none() {
            plog(ApiLevel::Warn, "no world found for this effect");
        }
        found
    }
}

/// The `Host` the engine sees: game calls go to `WasmHost`, waits and the
/// clock use the plugin's own tick counter.
struct TickHost<'a, 'b> {
    inner: &'a mut WasmHost<'b>,
    hs: &'a mut HostState,
}

/// `Biome::DarkForest` (the Debug form of a WIT enum) as `dark_forest`.
fn enum_name(debug: &str) -> String {
    let last = debug.rsplit("::").next().unwrap_or(debug);
    carve_core::expr_item_world_facts::snake(last)
}

macro_rules! delegate {
    ($($name:ident($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => {
        $(fn $name(&mut self, $($a: $t),*) $(-> $r)? { self.inner.$name($($a),*) })*
    };
}

impl Host for TickHost<'_, '_> {
    delegate! {
        live_tag(kind: carve_core::skbee_raytrace_world::TagKind, tag: &str) -> Option<Vec<String>>;
        score(holder: &str, objective: &str) -> Option<i32>;
    }
    delegate! {
        open_window(player: &PlayerRef) -> Option<carve_core::windows::Window>;
        open_menu_info(player: &PlayerRef) -> Option<(u64, String, u8)>;
        coming_menu(player: &PlayerRef) -> Option<(u64, String, u8)>;
        window_get(player: &PlayerRef, window: &carve_core::windows::Window, slot: u32) -> Option<Value>;
        window_set(player: &PlayerRef, window: &carve_core::windows::Window, slot: u32, item: &Value);
        saved_get(namespace: &str, key: &str) -> Option<String>;
        saved_set(namespace: &str, key: &str, value: Option<&str>);
        send_message(to: &Recipient, msg: &str);
        entity_network(entity: &carve_core::EntityRef) -> Option<(i32, String)>;
        player_skin(player: &PlayerRef) -> Option<(String, Option<String>)>;
        set_entity_pose(entity: &carve_core::EntityRef, pose: &str);
        tick_info() -> Option<carve_core::modern::TickInfo>;
        set_tick_rate(rate: f32);
        set_tick_frozen(frozen: bool);
        set_server_links(player: &PlayerRef, links: &[carve_core::modern::Link]) -> Result<(), String>;
        play_packet(player: &PlayerRef, packet: carve_core::PlayPacket, data: Vec<u8>) -> Result<(), String>;
        log_to_file(file: &str, text: &str);
        broadcast(msg: &str);
        send_title(p: &PlayerRef, title: &str, subtitle: Option<&str>);
        send_action_bar(p: &PlayerRef, msg: &str);
        heal(p: &PlayerRef);
        set_health(p: &PlayerRef, health: f64);
        kill(p: &PlayerRef);
        teleport(p: &PlayerRef, x: f64, y: f64, z: f64);
        execute_command(command: &str);
        execute_command_as(p: &PlayerRef, command: &str);
        clear_dialog(p: &PlayerRef);
        send_console(msg: &str);
        resolve_player(uuid: &str) -> Option<String>;
        find_player(name: &str) -> Option<PlayerRef>;
        has_permission(p: &PlayerRef, node: &str) -> bool;
        log(level: LogLevel, msg: &str);
        online_players() -> Vec<PlayerRef>;
        clear_held_item(p: &PlayerRef);
        player_location(p: &PlayerRef) -> Option<(f64, f64, f64, String)>;
        teleport_to(p: &PlayerRef, x: f64, y: f64, z: f64, world: Option<&str>);
        held_item(p: &PlayerRef) -> Option<(String, u32)>;
        held_item_meta(p: &PlayerRef) -> Option<carve_core::item_meta::ItemMeta>;
        count_item(p: &PlayerRef, id: &str) -> u32;
        held_component(p: &PlayerRef, c: carve_core::skbee_nbt::ItemComp) -> Option<Vec<u8>>;
        set_held_component(p: &PlayerRef, c: carve_core::skbee_nbt::ItemComp, bytes: Option<Vec<u8>>) -> bool;
        health(p: &PlayerRef) -> Option<f64>;
        gamemode(p: &PlayerRef) -> Option<String>;
        set_gamemode(p: &PlayerRef, mode: &str);
        player_flag(p: &PlayerRef, flag: PlayerFlag) -> bool;
        player_state(p: &PlayerRef, state: carve_core::conditions_entity_block::PlayerState) -> bool;
        pvp_enabled(world: Option<&str>) -> Option<bool>;
        block_trait(id: &str, t: carve_core::conditions_entity_block::BlockTrait) -> Option<bool>;
        xp_get(p: &PlayerRef, field: carve_core::xp_level::XpField) -> Option<f64>;
        xp_set(p: &PlayerRef, field: carve_core::xp_level::XpField, value: f64);
        vital(p: &PlayerRef, v: Vital) -> Option<f64>;
        set_vital(p: &PlayerRef, v: Vital, value: f64);
        damage(p: &PlayerRef, amount: f64);
        is_op(p: &PlayerRef) -> bool;
        display_name(p: &PlayerRef) -> Option<String>;
        set_display_name(p: &PlayerRef, name: Option<&str>);
        tab_list_name(p: &PlayerRef) -> Option<String>;
        set_tab_list_name(p: &PlayerRef, name: Option<&str>);
        ping(p: &PlayerRef) -> Option<f64>;
        ip(p: &PlayerRef) -> Option<String>;
        player_info(p: &PlayerRef, info: Info) -> Option<String>;
        strike_lightning(at: &FxPos, effect_only: bool);
        explode(at: &FxPos, power: f64, fire: bool);
        spawn_particle(p: &ParticleFx);
        supports_particle_data() -> bool;
        play_sound(p: &PlayerRef, sound: &str, volume: f64, pitch: f64, at: Option<(f64, f64, f64)>);
        stop_sound(p: &PlayerRef, sound: Option<&str>);
        kick(name: &str, reason: Option<&str>);
        ban(name: &str, reason: Option<&str>, ip: bool);
        unban(name: &str, ip: bool);
        set_op(name: &str, op: bool);
        give_item(p: &PlayerRef, id: &str, count: u32);
        give_item_meta(p: &PlayerRef, id: &str, count: u32, meta: &carve_core::item_meta::ItemMeta);
        xp_add(p: &PlayerRef, field: carve_core::xp_level::XpField, amount: f64);
        poison(p: &PlayerRef, seconds: Option<u64>);
        clear_title(p: &PlayerRef, reset: bool);
        ride(rider: &PlayerRef, vehicle: &PlayerRef);
        dismount(p: &PlayerRef);
        launch_firework(at: &FxPos);
        sb_edit(op: &carve_core::skbee_scoreboard_teams::SbEdit);
        fail(msg: &str);
        take_failures() -> Vec<String>;
        spawn_display(d: &carve_core::skbee_particles_display::DisplaySpec);
        add_effect(p: &PlayerRef, effect: &str, ticks: u32, amplifier: u8);
        clear_effects(p: &PlayerRef, effect: Option<&str>);
        has_effect(p: &PlayerRef, effect: &str) -> bool;
        set_fire(p: &PlayerRef, ticks: i32);
        block_type(at: &BlockPos) -> Option<String>;
        set_block(at: &BlockPos, id: &str);
        break_block(at: &BlockPos, tool: Option<&Value>);
        targeted_block(p: &PlayerRef, max: f64) -> Option<BlockPos>;
        open_chest(p: &PlayerRef, rows: u8, title: &str);
        menu_title(p: &PlayerRef) -> Option<String>;
        inv_get(p: &PlayerRef, current: bool, slot: i64) -> Option<(String, u32)>;
        inv_set(p: &PlayerRef, current: bool, slot: i64, item: Option<(&str, u32)>);
        inv_set_item(p: &PlayerRef, current: bool, slot: i64, item: &Value);
        equip(p: &PlayerRef, slot: &str, id: &str);
        inv_clear(p: &PlayerRef, current: bool);
        inv_remove(p: &PlayerRef, id: &str, count: u32) -> u32;
        close_inventory(p: &PlayerRef);
        world_time(world: Option<&str>) -> Option<i64>;
        set_world_time(world: Option<&str>, ticks: i64);
        weather(world: Option<&str>) -> Option<Weather>;
        set_weather(world: Option<&str>, to: Weather, ticks: Option<u32>);
        game_rule(world: Option<&str>, rule: &str) -> Option<String>;
        set_game_rule(world: Option<&str>, rule: &str, value: &str);
        set_difficulty(world: Option<&str>, to: &str);
        board_show(p: &PlayerRef, title: &str, lines: &[String]);
        board_clear(p: &PlayerRef);
        spawn_entity(kind: &str, at: &FxPos) -> Option<carve_core::EntityRef>;
        entity_kill(e: &carve_core::EntityRef);
        entity_remove(e: &carve_core::EntityRef);
        entity_location(e: &carve_core::EntityRef) -> Option<(f64, f64, f64, String)>;
        entity_eye_location(e: &carve_core::EntityRef) -> Option<(f64, f64, f64, String)>;
        entity_name(e: &carve_core::EntityRef) -> Option<String>;
        entity_health(e: &carve_core::EntityRef) -> Option<f64>;
        set_entity_health(e: &carve_core::EntityRef, health: f64);
        set_entity_name(e: &carve_core::EntityRef, name: Option<&str>);
        entities_near(at: &FxPos, radius: f64, kind: Option<&str>) -> Vec<carve_core::EntityRef>;
        entity_velocity(e: &carve_core::EntityRef) -> Option<(f64, f64, f64)>;
        set_entity_velocity(e: &carve_core::EntityRef, v: (f64, f64, f64));
        entity_teleport(e: &carve_core::EntityRef, x: f64, y: f64, z: f64, world: Option<&str>);
        open_inventory(p: &PlayerRef, v: &carve_core::gaps::InvVal);
        menu_update(id: u64, slot: u32, item: &Value);
        menu_set(p: &PlayerRef, slot: u32, item: &Value);
        set_held_item_meta(p: &PlayerRef, m: &carve_core::item_meta::ItemMeta) -> bool;
        inv_items(p: &PlayerRef) -> Vec<Value>;
        inv_item(p: &PlayerRef, current: bool, slot: i64) -> Option<Value>;
        custom_remove(p: &PlayerRef, id: &str, count: u32) -> u32;
        custom_refresh(p: &PlayerRef) -> u32;
        custom_drop(item: &Value, at: (f64, f64, f64), world: Option<&str>, still: bool) -> bool;
        entity_rotation(e: &carve_core::EntityRef) -> Option<(f64, f64)>;
        advancement(p: &PlayerRef, id: &str, criterion: Option<&str>, grant: bool) -> bool;
        has_advancement(p: &PlayerRef, id: &str) -> bool;
        register_recipe(r: &RecipeDef) -> Result<(), String>;
        statistic(p: &PlayerRef, category: &str, name: &str) -> Option<i64>;
        set_statistic(p: &PlayerRef, category: &str, name: &str, value: i64) -> bool;
        player_count() -> f64;
        max_players() -> Option<f64>;
        motd() -> Option<String>;
        server_version() -> Option<String>;
        is_whitelisted(name: &str) -> bool;
        set_whitelisted(name: &str, uuid: Option<&str>, on: bool);
        world_names() -> Vec<String>;
        broadcast_world(world: &str, msg: &str);
        world_spawn(world: &str) -> Option<(f64, f64, f64)>;
        border_size(world: &str) -> Option<f64>;
        set_border_size(world: &str, size: f64, seconds: f64);
        transfer(p: &PlayerRef, host: &str, port: u16);
        respawn(p: &PlayerRef);
        hide_player(viewer: &PlayerRef, target: &PlayerRef);
        show_player(viewer: &PlayerRef, target: &PlayerRef);
        set_flight(p: &PlayerRef, on: bool);
        set_invulnerable(p: &PlayerRef, on: bool);
        set_invisible(p: &PlayerRef, on: bool);
        apply_knockback(p: &PlayerRef, strength: f64, x: f64, z: f64);
        set_rotation(p: &PlayerRef, yaw: f32, pitch: f32);
        open_book(p: &PlayerRef, off_hand: bool);
        save_world();
        set_sprinting(p: &PlayerRef, on: bool);
        eject_passengers(p: &PlayerRef);
        set_name_visible(p: &PlayerRef, visible: bool);
        send_resource_pack(p: &PlayerRef, url: &str, hash: &str, id: &str);
        remaining_air(p: &PlayerRef) -> Option<i64>;
        set_remaining_air(p: &PlayerRef, ticks: i64);
        respawn_location(p: &PlayerRef) -> Option<(f64, f64, f64)>;
        set_respawn_location(p: &PlayerRef, x: f64, y: f64, z: f64);
        sea_level(world: &str) -> Option<i64>;
        simulation_distance() -> Option<i64>;
    }
    delegate! {
        biome_at(world: &str, x: i32, y: i32, z: i32) -> Option<String>;
        armor_item(p: &PlayerRef, slot: carve_core::expr_item_world_facts::ArmorSlot) -> Option<(String, u32)>;
        block_entity_nbt(world: &str, x: i32, y: i32, z: i32) -> Option<Vec<u8>>;
        compass_target(p: &PlayerRef) -> Option<(f64, f64, f64, Option<String>)>;
        set_compass_target(p: &PlayerRef, x: f64, y: f64, z: f64, world: Option<&str>);
    }

    fn pstat(&mut self, p: &PlayerRef, s: carve_core::expr_player_state::PStat) -> Option<f64> {
        self.inner.pstat_impl(p, s)
    }

    fn set_pstat(&mut self, p: &PlayerRef, s: carve_core::expr_player_state::PStat, v: f64) {
        self.inner.set_pstat_impl(p, s, v);
    }

    fn eye_location(&mut self, p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        self.inner.eye_location_impl(p)
    }

    fn first_empty_slot(&mut self, p: &PlayerRef) -> Option<u32> {
        self.inner.first_empty_slot_impl(p)
    }

    fn can_see(&mut self, viewer: &PlayerRef, other: &PlayerRef) -> bool {
        self.inner.can_see_impl(viewer, other)
    }

    fn system_memory(&mut self) -> Option<(u64, u64)> {
        self.inner.system_memory_impl()
    }

    /// Cached for the tick: every script of a hit asks for the same entities.
    fn entity_by_id(&mut self, id: i32) -> Option<carve_core::EntityRef> {
        let facts = &mut self.hs.facts;
        if facts.ent_tick != self.hs.tick {
            facts.ent_tick = self.hs.tick;
            facts.ent_ids.clear();
        }
        if let Some((_, r)) = facts.ent_ids.iter().find(|(i, _)| *i == id) {
            return r.clone();
        }
        let r = self.inner.entity_by_id(id);
        self.hs.facts.ent_ids.push((id, r.clone()));
        r
    }

    fn server_op(&mut self, op: carve_core::server_things::SrvOp<'_>) -> Option<Value> {
        use carve_core::finish::FinOp;
        use carve_core::server_things::SrvOp;
        match op {
            SrvOp::Fin(op @ (FinOp::LastHit(_) | FinOp::SetCause(..))) => {
                finish::hit_op(&mut self.hs.facts, op)
            }
            op => self.inner.server_op(op),
        }
    }

    fn entity_by_uuid(&mut self, uuid: &str) -> Option<carve_core::EntityRef> {
        self.inner.entity_by_uuid_impl(uuid)
    }

    fn top_block_y(&mut self, world: Option<&str>, x: i32, z: i32) -> Option<i32> {
        self.inner.top_block_y_impl(world, x, z)
    }

    /// Pumpkin has one difficulty for the whole server.
    fn difficulty(&mut self, _world: Option<&str>) -> Option<String> {
        Some(enum_name(&format!("{:?}", self.inner.server.get_difficulty())))
    }

    /// `get-chunk` only returns chunks that are already loaded.
    fn chunk_loaded(&mut self, world: &str, x: i32, z: i32) -> Option<bool> {
        let w = self.inner.server.get_world_by_name(world)?;
        Some(w.get_chunk(x, z).is_some())
    }

    delegate! {
        entity_fall_distance(entity: &carve_core::EntityRef, set: Option<f64>) -> Option<f64>;
        entity_damage(entity: &carve_core::EntityRef, amount: f64);
        damage_with(target: &Value, amount: f64, kind: &str);
        jukebox(op: &carve_core::jukebox::JukeOp, world: Option<&str>, x: i32, y: i32, z: i32) -> Result<Value, String>;
        item_cooldown(p: &PlayerRef, item: &str) -> Option<i64>;
        set_item_cooldown(p: &PlayerRef, item: &str, ticks: i64);
        solid_block_y(world: &str, x: i32, z: i32, highest: bool) -> Option<i32>;
        light_level(world: &str, x: i32, y: i32, z: i32, kind: u8) -> Option<u8>;
        set_list_order(p: &PlayerRef, order: i32);
        parity(op: carve_core::parity::HostOp) -> Result<Value, String>;
        teleport_facing(p: &PlayerRef, at: (f64, f64, f64), world: Option<&str>, rot: (f32, f32));
        say_as(p: &PlayerRef, message: &str);
    }

    fn recheck(&mut self, call: carve_core::recheck::Call<'_>) -> Value {
        if let carve_core::recheck::Call::SetLastDamage(Value::Player(p), n) = &call
            && let Some(hit) = self.hs.facts.hits.get_mut(&p.uuid)
        {
            hit.amount = *n;
        }
        self.inner.recheck(call)
    }

    fn last_death_location(&mut self, p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        self.hs.facts.deaths.get(&p.uuid).cloned()
    }

    fn last_damage(&mut self, p: &PlayerRef) -> Option<carve_core::expr_item_damage_facts::DamageInfo> {
        self.hs.facts.hits.get(&p.uuid).cloned()
    }

    fn join_message(&mut self) -> Option<String> {
        self.hs.facts.join_msg.clone()
    }

    fn set_join_message(&mut self, text: &str) {
        self.hs.facts.join_msg = Some(text.to_string());
        self.hs.facts.join_set = Some(text.to_string());
    }

    fn resource_pack_status(&mut self, p: &PlayerRef) -> Option<String> {
        self.hs.facts.packs.get(&p.uuid).cloned()
    }

    fn server_query(&mut self, q: Query<'_>) -> Option<Value> {
        self.inner.server_query(q)
    }

    fn entity_check(&mut self, c: carve_core::conditions_entity_checks::Check, v: &Value) -> Option<bool> {
        self.inner.entity_check(c, v)
    }

    fn flags_query(&mut self, q: carve_core::conditions_flags_metadata::Query<'_>) -> Option<Value> {
        self.inner.flags_query(q)
    }

    fn default_world(&mut self) -> Option<String> {
        self.inner.default_world()
    }

    fn potion_particle_query(&mut self, q: carve_core::potions_particles_queues::Q<'_>) -> Value {
        self.inner.potion_particle_query(q)
    }

    fn game_fact(&mut self, q: carve_core::parsing_loot_components::Q<'_>) -> Option<Value> {
        self.inner.game_fact(q)
    }

    fn mob_item_query(&mut self, q: carve_core::conditions_mobs_items::Q<'_>) -> Option<Value> {
        self.inner.mob_item_query(q)
    }

    fn protocol_get(&mut self, q: carve_core::quaternions_protocol::Get<'_>) -> Option<Value> {
        self.inner.protocol_get_impl(q)
    }

    fn protocol_set(&mut self, s: carve_core::quaternions_protocol::Set<'_>) -> bool {
        self.inner.protocol_set_impl(s)
    }

    fn mob_block_check(&mut self, q: carve_core::conditions_mob_block_state::Q<'_>) -> Option<Value> {
        self.inner.mob_block_check(q)
    }

    fn is_banned(&mut self, name: &str) -> bool {
        self.inner.is_banned(name)
    }

    fn show_dialog(&mut self, p: &PlayerRef, nbt: &[u8]) -> Result<(), String> {
        self.inner.show_dialog_impl(p, nbt)
    }

    fn property_get(&mut self, q: carve_core::entity_block_properties::Get<'_>) -> Option<Value> {
        self.inner.property_get_impl(q)
    }

    fn property_set(&mut self, s: carve_core::entity_block_properties::Set<'_>) -> bool {
        self.inner.property_set_impl(s)
    }

    fn block_state_prop(&mut self, at: &BlockPos) -> Option<carve_core::entity_block_properties::BlockState> {
        self.inner.block_state_prop_impl(at)
    }

    fn last_display(&mut self) -> Option<carve_core::EntityRef> {
        displays::take_last()
    }

    fn drops_query(&mut self, op: carve_core::drops_border_leashes::HostOp<'_>) -> Option<bool> {
        self.inner.drops_query(op)
    }

    fn entity_command(&mut self, op: carve_core::effects_entity_commands::HostOp<'_>) -> Option<bool> {
        self.inner.entity_command(op)
    }

    fn create_world(&mut self, name: &str, env: carve_core::skbee_raytrace_world::Env) -> Result<(), String> {
        self.inner.create_world(name, env)
    }

    fn unload_world(&mut self, name: &str) -> Result<(), String> {
        self.inner.unload_world(name)
    }

    fn world_loaded(&mut self, name: &str) -> bool {
        self.inner.world_loaded(name)
    }

    fn ban_for(&mut self, name: &str, reason: Option<&str>, ip: bool, seconds: u64) -> bool {
        self.inner.ban_for(name, reason, ip, seconds)
    }

    fn read_data_file(&mut self, path: &str) -> Option<Vec<u8>> {
        self.inner.read_data_file(path)
    }

    fn block_shape_query(&mut self, q: carve_core::block_shapes_ai::Q<'_>) -> Option<Value> {
        self.inner.block_shape_query(q)
    }

    sb::sb_host_methods!();

    fn addon_call(&mut self, addon: &str, message: &[u8]) -> Result<Vec<u8>, String> {
        self.inner.addon_call_now(addon, message)
    }

    fn show_bedrock_form(
        &mut self,
        player: &PlayerRef,
        form: &carve_core::bedrock::BedrockForm,
    ) -> Result<u32, String> {
        self.inner.show_bedrock_form_impl(player, form)
    }

    fn plugin_message(&mut self, plugin: &str, message: &[u8]) -> Result<Vec<u8>, carve_core::PluginError> {
        self.inner.plugin_message_now(plugin, message)
    }

    fn plugin_send(&mut self, plugin: &str, message: Vec<u8>) {
        self.inner.plugin_message_later(plugin, message);
    }

    fn pvault_call(&mut self, request: &[u8]) -> Result<Vec<u8>, String> {
        pvault::call(request)
    }

    fn addon_start(&mut self, addon: &str, message: Vec<u8>, can_wait: bool) -> carve_core::AddonStart {
        self.inner.addon_queue(addon, message, can_wait)
    }

    fn addon_result(&mut self, ticket: u64) -> Option<Result<Vec<u8>, String>> {
        addons::take_reply(ticket)
    }

    fn effect_at(&mut self, file: &Arc<str>, line: usize) {
        self.inner.origin = Some((file.clone(), line));
    }

    fn schedule_wait(&mut self, ticks: u64, token: u64) {
        if ticks == 0 && (pumpkin_plugin_api::deferred::has_deferred() || !self.inner.deferred.is_empty()) {
            // The run paused for a queued host call; resume it once that has run.
            RESUME.with(|r| r.borrow_mut().push(token));
        } else {
            self.hs.pending.push((self.hs.tick + ticks, token));
        }
    }

    fn backup_store(&mut self) -> Result<(String, usize), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let name = format!("{}.backup-{now}", store::FILE);
        let path = BACKUP_DIR.lock().map_err(|_| "busy")?.clone();
        let path = std::path::Path::new(&path).join(&name);
        store::with(|s| s.backup(&path))
            .ok_or("carve.redb is not open")?
            .map(|n| (name, n))
    }

    fn effects_pending(&mut self) -> bool {
        // Commands a script queued also run after it; the next line waits for them.
        pumpkin_plugin_api::deferred::has_deferred() || !self.inner.deferred.is_empty()
    }

    fn now(&mut self) -> u64 {
        self.hs.tick * 50
    }
}

impl State {
    fn scripts_dir(&self) -> String {
        format!("{}/{SCRIPTS_DIR}", self.data_dir)
    }
}

/// The data folder, where `backup_store` writes its copy.
static BACKUP_DIR: Mutex<String> = Mutex::new(String::new());

/// The error the last store write gave, so a failure that repeats every tick is logged once.
static STORE_ERROR: Mutex<String> = Mutex::new(String::new());

/// A row of the generic table as text.
fn saved_row(namespace: &str, key: &str) -> Option<String> {
    let bytes = store::with(|s| s.kv_get(namespace, key))?.ok()??;
    String::from_utf8(bytes).ok()
}

/// Queue what changed (if anything) and write everything queued in one transaction.
/// A failed write stays queued and is tried again at the next flush.
fn store_flush(changes: Option<carve_core::persist::Changes>) {
    let r = store::with(|s| {
        if let Some(c) = changes {
            s.queue(c);
        }
        s.flush()
    });
    let Ok(mut last) = STORE_ERROR.lock() else { return };
    match r {
        Some(Err(e)) => {
            if *last != e {
                plog(
                    ApiLevel::Error,
                    &format!("could not write {}: {e} (will try again)", store::FILE),
                );
                last.clone_from(&e);
            }
        }
        _ => last.clear(),
    }
}

/// Save everything that changed now (reload, unload, stop).
fn persist_now(st: &mut State) {
    let c = st.engine.persist_now();
    store_flush(c);
}

/// Put the example scripts, disabled, into a new scripts folder.
fn write_examples(dir: &str) {
    for (name, src) in carve_core::example_scripts::starter_files() {
        if let Err(e) = std::fs::write(format!("{dir}/{name}"), src) {
            plog(ApiLevel::Warn, &format!("can't write the example {name}: {e}"));
            return;
        }
    }
    plog(
        ApiLevel::Info,
        "Added example scripts, all turned off. Turn one on with /carve enable <name>",
    );
}

/// Nodes that allow effect commands. Skript-style names like
/// `carve.effectcommands` get the `carve:` namespace, so both are accepted.
const EFFECT_PERMS: [&str; 2] = ["carve:effectcommands", "carve:carve.effectcommands"];

/// Read `config.sk`, writing the default file when there is none.
fn load_config(data_dir: &str) -> carve_core::config::Config {
    let path = format!("{data_dir}/config.sk");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Err(e) = std::fs::write(&path, carve_core::config::DEFAULT) {
                plog(ApiLevel::Warn, &format!("can't write {path}: {e}"));
            }
            carve_core::config::DEFAULT.into()
        }
        Err(e) => {
            plog(ApiLevel::Warn, &format!("can't read {path}: {e}"));
            String::new()
        }
    };
    let (config, warnings) = carve_core::config::Config::parse(&text);
    for w in warnings {
        plog(ApiLevel::Warn, &w);
    }
    config
}

fn read_scripts(dir: &str) -> Result<Vec<(String, String)>, String> {
    let names = carve_core::admin::script_files(std::path::Path::new(dir))
        .map_err(|e| format!("can't read {dir}: {e}"))?;
    let mut files = Vec::new();
    for name in names {
        if !carve_core::admin::is_enabled_script(&name) {
            continue;
        }
        match std::fs::read_to_string(format!("{dir}/{name}")) {
            Ok(src) => files.push((name, src)),
            Err(e) => return Err(format!("can't read {name}: {e}")),
        }
    }
    Ok(files)
}

// ---------- events ----------

struct OnEvent<E>(EventKind, std::marker::PhantomData<fn() -> E>);

trait EventAccess: FromIntoEvent {
    fn ctx(data: &EventData<Self>) -> EventCtx;
    fn set_cancelled(data: &mut EventData<Self>);
    /// The uuid of a player who just left, for events that say so.
    fn left(_data: &EventData<Self>) -> Option<String> {
        None
    }
    /// Run the event as an effect command; true when it was one.
    fn effect_command(_data: &EventData<Self>, _st: &mut State, _host: &mut WasmHost) -> bool {
        false
    }
    /// Called for every event, even when no script listens.
    fn observe(_data: &EventData<Self>, _hs: &mut HostState) {}
    /// The player this event shows to be active (for `idle time of`).
    fn actor(_data: &EventData<Self>) -> Option<String> {
        None
    }
    /// A message a script set during the event (`set join message to`).
    fn set_message(_data: &mut EventData<Self>, _msg: &str) {}
    /// True when this server event is not the script event (no script runs).
    fn skip(_data: &EventData<Self>) -> bool {
        false
    }
    /// Values the script changed (`FireOutcome::set`), such as cancelled drops.
    fn apply_out(_data: &mut EventData<Self>, _out: &[(u8, Value)]) {}
    /// Fill in what the server leaves out, before anything reads the event.
    fn prepare(_server: &Server, _data: &mut EventData<Self>) {}
    /// What Carve does with the event after the scripts.
    fn finish(_data: &mut EventData<Self>) {}
}

impl EventAccess for PlayerJoinEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        EventCtx::player(player_ref(&d.player))
    }
    fn observe(d: &EventData<Self>, hs: &mut HostState) {
        hs.facts.join_msg = Some(d.join_message.get_text());
        hs.facts.join_set = None;
    }
    fn set_message(d: &mut EventData<Self>, msg: &str) {
        d.join_message = text(msg);
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerLeaveEvent {
    fn left(d: &EventData<Self>) -> Option<String> {
        Some(uuid::to_string(d.player.get_id()))
    }
    fn ctx(d: &EventData<Self>) -> EventCtx {
        if let Ok(mut p) = PACKS.lock() {
            let u = uuid::to_string(d.player.get_id());
            p.retain(|x| *x != u);
        }
        let mut c = EventCtx::player(player_ref(&d.player));
        c.message = Some(d.leave_message.get_text());
        c
    }
    fn set_message(d: &mut EventData<Self>, msg: &str) {
        d.leave_message = text(msg);
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerChatEvent {
    /// Pumpkin gives no recipients for a chat from a Java player, which means
    /// everyone.
    fn prepare(server: &Server, d: &mut EventData<Self>) {
        if d.recipients.is_empty() {
            d.recipients = server.get_all_players();
        }
    }
    /// A player with a prefix or suffix, and no script changed the format.
    fn finish(d: &mut EventData<Self>) {
        if d.cancelled {
            return;
        }
        let uuid = uuid::to_string(d.player.get_id());
        if !plugins::carve_affixes() {
            return;
        }
        let prefix = saved_row("prefix", &uuid).unwrap_or_default();
        let suffix = saved_row("suffix", &uuid).unwrap_or_default();
        let name = d.player.get_name();
        let Some((head, message)) = carve_core::affixes::default_chat(&prefix, &name, &suffix, &d.message)
        else {
            return;
        };
        d.cancelled = true;
        for p in &d.recipients {
            // The brackets are parts of their own, so no name reads as a tag.
            let line = TextComponent::text("<")
                .add_child(text(&head))
                .add_child(TextComponent::text("> "))
                .add_child(TextComponent::text(&message));
            p.send_system_message(line, false);
        }
        let head = carve_core::colors::strip(&head);
        plog(ApiLevel::Info, &format!("<{head}> {message}"));
    }
    fn effect_command(d: &EventData<Self>, st: &mut State, host: &mut WasmHost) -> bool {
        let Some(line) = st.config.effect_line(&d.message) else {
            return false;
        };
        let allowed = EFFECT_PERMS.iter().any(|n| d.player.has_permission(n))
            || (st.config.ops_effect_commands
                && !matches!(d.player.get_permission_level(), PermissionLevel::Zero));
        if !allowed {
            return false;
        }
        let line = line.to_string();
        let player = player_ref(&d.player);
        plog(
            ApiLevel::Info,
            &format!("{} issued effect command: {line}", player.name),
        );
        let to = Recipient::Player(player.clone());
        let mut th = TickHost {
            inner: host,
            hs: &mut st.hs,
        };
        if let Err(errors) = st.engine.run_effect_command(&line, player, &mut th) {
            for e in errors {
                th.send_message(&to, &format!("\u{a7}c{}", e.msg));
            }
        }
        true
    }
    fn actor(d: &EventData<Self>) -> Option<String> {
        Some(uuid::to_string(d.player.get_id()))
    }
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let mut ctx = EventCtx::chat(player_ref(&d.player), d.message.clone());
        ctx.recipients = Some(d.recipients.iter().map(player_ref).collect());
        ctx
    }
    fn apply_out(d: &mut EventData<Self>, out: &[(u8, Value)]) {
        use carve_core::skript_compat::{SLOT_CHAT_FORMAT, SLOT_CHAT_MESSAGE};
        let mut format = None;
        for (slot, v) in out {
            match (*slot, v) {
                (SLOT_CHAT_MESSAGE, Value::Text(t)) => d.message = t.clone(),
                (SLOT_CHAT_FORMAT, Value::Text(t)) => format = Some(t.clone()),
                _ => {}
            }
        }
        // The event has no format field: send the formatted line to the
        // recipients ourselves and cancel the original.
        if let Some(f) = format {
            d.cancelled = true;
            for p in &d.recipients {
                p.send_system_message(text(&f), false);
            }
            plog(ApiLevel::Info, &f);
        }
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for BlockBreakEvent {
    fn actor(d: &EventData<Self>) -> Option<String> {
        d.player.as_ref().map(|p| uuid::to_string(p.get_id()))
    }
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let mut ctx = match &d.player {
            Some(p) => EventCtx::player(player_ref(p)),
            None => EventCtx::console(),
        };
        ctx.block = Some(d.block.strip_prefix("minecraft:").unwrap_or(&d.block).to_string());
        ctx.item_hit = d
            .player
            .as_ref()
            .and_then(|p| custom_items::held_hit(p, carve_core::custom_items::ItemEv::Break));
        ctx.block_at = Some((
            f64::from(d.block_pos.x),
            f64::from(d.block_pos.y),
            f64::from(d.block_pos.z),
            d.player.as_ref().map(|p| world_name(&p.get_world())),
        ));
        ctx
    }
    fn apply_out(d: &mut EventData<Self>, out: &[(u8, Value)]) {
        use carve_core::drops_border_leashes::{SLOT_NO_ITEM_DROPS, SLOT_NO_XP_DROPS};
        for (slot, _) in out {
            match *slot {
                SLOT_NO_ITEM_DROPS => d.should_drop = false,
                SLOT_NO_XP_DROPS => d.exp = 0,
                _ => {}
            }
        }
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for BlockPlaceEvent {
    fn actor(d: &EventData<Self>) -> Option<String> {
        Some(uuid::to_string(d.player.get_id()))
    }
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let mut ctx = EventCtx::player(player_ref(&d.player));
        ctx.block = Some(
            d.block_placed
                .strip_prefix("minecraft:")
                .unwrap_or(&d.block_placed)
                .to_string(),
        );
        ctx.block_at = Some((
            f64::from(d.block_pos.x),
            f64::from(d.block_pos.y),
            f64::from(d.block_pos.z),
            Some(world_name(&d.player.get_world())),
        ));
        ctx
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerDeathEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let mut ctx = EventCtx::player(player_ref(&d.player));
        ctx.death_message = Some(d.death_message.get_text());
        ctx
    }
    fn observe(d: &EventData<Self>, hs: &mut HostState) {
        let (x, y, z) = d.player.get_position();
        hs.facts.deaths.insert(
            uuid::to_string(d.player.get_id()),
            (x, y, z, world_name(&d.player.get_world())),
        );
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerToggleSneakEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        EventCtx::player(player_ref(&d.player))
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerToggleSprintEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        EventCtx::player(player_ref(&d.player))
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerToggleFlightEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let p = player_ref(&d.player);
        if let Ok(mut f) = FLYING.lock() {
            f.retain(|u| *u != p.uuid);
            if d.is_flying {
                f.push(p.uuid.clone());
            }
        }
        EventCtx::player(p)
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
        // The flight change did not happen.
        if let Ok(mut f) = FLYING.lock() {
            let u = uuid::to_string(d.player.get_id());
            f.retain(|x| *x != u);
            if !d.is_flying {
                f.push(u);
            }
        }
    }
}

impl EventAccess for InventoryClickEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let mut c = EventCtx::player(player_ref(&d.player));
        c.inv = Some(Box::new(InvClick {
            slot: i32::from(d.slot),
            item: d.clicked_item.as_ref().map(inv::pair),
            custom: d
                .clicked_item
                .as_ref()
                .filter(|_| carve_core::custom_items::any())
                .and_then(custom_items::read_id),
            click: inv::click_name(d.click_type).to_string(),
            menu: inv::menu_info(&uuid::to_string(d.player.get_id())),
            cursor: d.cursor.as_ref().map(inv::pair),
            hotbar: u8::try_from(d.hotbar_button).ok().filter(|n| *n < 9),
        }));
        if c.inv.as_ref().is_some_and(|i| i.menu.is_none()) {
            let id = uuid::to_string(d.player.get_id());
            // No window type: the player's own inventory screen.
            c.window = match d.window_type {
                Some(_) => windows::get(&id),
                None => Some(carve_core::windows::Window::of(carve_core::windows::PLAYER, None)),
            }
            .map(Box::new);
        }
        c
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerAdvancementDoneEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        EventCtx::chat(player_ref(&d.player), d.advancement_id.clone())
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

/// A window closed: forget the menu, then run `on inventory close`.
struct OnInvClose;

impl EventHandler<InventoryCloseEvent> for OnInvClose {
    fn handle(&self, server: Server, data: EventData<InventoryCloseEvent>) -> EventData<InventoryCloseEvent> {
        let who = player_ref(&data.player);
        // `event-inventory` of a menu the scripts opened.
        let menu = inv::menu_info(&who.uuid);
        inv::forget(&who.uuid);
        let window = match (windows::forget(&who.uuid), data.window_type) {
            _ if menu.is_some() => None,
            (Some(w), _) => Some(w),
            (None, None) => Some(carve_core::windows::Window::of(carve_core::windows::PLAYER, None)),
            (None, Some(_)) => None,
        };
        with_state(&server, None, |st, host| {
            if !st.engine.table().has_event(EventKind::InventoryClose) && st.engine.gui_count() == 0 {
                return;
            }
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let mut ctx = EventCtx::player(who);
            ctx.inv = Some(Box::new(carve_core::inventories::InvClick {
                slot: -1,
                menu,
                ..Default::default()
            }));
            ctx.window = window.map(Box::new);
            st.engine.fire(EventKind::InventoryClose, ctx, &mut th);
        });
        data
    }
}

impl EventAccess for PlayerRecipeDiscoverEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        EventCtx::chat(player_ref(&d.player), d.recipe_id.clone())
    }
    fn set_cancelled(d: &mut EventData<Self>) {
        d.cancelled = true;
    }
}

impl EventAccess for PlayerRespawnEvent {
    fn ctx(d: &EventData<Self>) -> EventCtx {
        let mut ctx = EventCtx::player(player_ref(&d.player));
        // `respawn reason`: Pumpkin fires this after a death, `alive` when leaving the End.
        ctx.message = Some(if d.alive { "end_portal" } else { "death" }.to_string());
        ctx
    }
    fn set_cancelled(_d: &mut EventData<Self>) {}
}

/// Syntax that parses but this plugin API can't carry out; each load warns
/// at the lines that use it.
fn unsupported() -> Vec<(carve_core::support::Feature, String)> {
    Vec::new()
}

/// Left and right clicks: runs `on click` and `on right/left click`.
struct OnInteract;

impl EventHandler<PlayerInteractEvent> for OnInteract {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<PlayerInteractEvent>,
    ) -> EventData<PlayerInteractEvent> {
        expr_player_state::touch(&uuid::to_string(data.player.get_id()));
        let specific = match data.action {
            InteractAction::RightClickAir | InteractAction::RightClickBlock => EventKind::RightClick,
            InteractAction::LeftClickAir | InteractAction::LeftClickBlock => EventKind::LeftClick,
        };
        let cancelled = with_state(&server, None, |st, host| {
            let item_hit = custom_items::on_interact(st, &data);
            let t = st.engine.table();
            if !t.has_event(EventKind::Click) && !t.has_event(specific) {
                return false;
            }
            let mut ctx = EventCtx::player(player_ref(&data.player));
            ctx.item_hit = item_hit;
            let block = data.block.strip_prefix("minecraft:").unwrap_or(&data.block);
            ctx.block = Some(if block.is_empty() {
                "air".to_string()
            } else {
                block.to_string()
            });
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let a = st.engine.fire(specific, ctx.clone(), &mut th).cancelled;
            let b = st.engine.fire(EventKind::Click, ctx, &mut th).cancelled;
            a || b
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

impl State {
    /// The online player with this entity id, if any.
    fn player_by_entity(&mut self, host: &mut WasmHost, id: i32) -> Option<PlayerRef> {
        let find = |list: &[(i32, String)]| list.iter().find(|(e, _)| *e == id).map(|(_, u)| u.clone());
        let uuid = match find(&self.entity_players) {
            Some(u) => Some(u),
            None if self.entity_map_tick != self.hs.tick => {
                self.entity_map_tick = self.hs.tick;
                self.entity_players = host
                    .server
                    .get_all_players()
                    .iter()
                    .map(|p| (p.as_entity().get_id() as i32, uuid::to_string(p.get_id())))
                    .collect();
                find(&self.entity_players)
            }
            None => None,
        }?;
        let name = host.resolve_player(&uuid)?;
        Some(PlayerRef { uuid, name })
    }
}

impl<E: EventAccess> EventHandler<E> for OnEvent<E> {
    fn handle(&self, server: Server, mut data: EventData<E>) -> EventData<E> {
        let kind = self.0;
        if matches!(kind, EventKind::Chat | EventKind::Place | EventKind::Break) {
            if let Some(u) = E::actor(&data) {
                expr_player_state::touch(&u);
            }
        }
        E::prepare(&server, &mut data);
        let left = E::left(&data);
        if let Some(u) = &left {
            sb::forget(u);
        }
        let result = with_state(&server, None, |st, host| {
            E::observe(&data, &mut st.hs);
            // An effect command is not a chat message: no `on chat` for it.
            if E::effect_command(&data, st, host) {
                return (true, None, Vec::new());
            }
            let gui = carve_core::gui::wants(kind) && st.engine.gui_count() > 0;
            if !(st.engine.table().has_event(kind) || gui) || E::skip(&data) {
                return (false, None, Vec::new());
            }
            let ctx = E::ctx(&data);
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let o = st.engine.fire(kind, ctx, &mut th);
            st.hs.facts.join_msg = None;
            (o.cancelled, st.hs.facts.join_set.take(), o.set)
        });
        if let Some((cancelled, msg, out)) = result {
            if cancelled {
                E::set_cancelled(&mut data);
            }
            if !out.is_empty() {
                E::apply_out(&mut data, &out);
            }
            if let Some(m) = msg {
                E::set_message(&mut data, &m);
            }
        }
        E::finish(&mut data);
        if let Some(u) = &left {
            events_movement::left(u);
        }
        data
    }
}

/// Pumpkin runs the highest priority first and the lowest last; Skript runs
/// `lowest` first and `highest` / `monitor` last. So the order is turned around.
fn server_priority(prio: Option<u8>) -> EventPriority {
    match prio.unwrap_or(carve_core::compile::DEFAULT_PRIORITY) {
        0 => EventPriority::Highest,
        1 => EventPriority::High,
        2 => EventPriority::Normal,
        3 => EventPriority::Low,
        _ => EventPriority::Lowest,
    }
}

fn register_event<E: EventAccess + Send + Sync + 'static>(
    ctx: &Listeners,
    kind: EventKind,
    table: &carve_core::engine::ScriptTable,
) {
    let h = OnEvent::<E>(kind, std::marker::PhantomData);
    if let Err(e) = ctx.register_event_handler::<E, _>(h, server_priority(table.event_priority(kind)), true) {
        plog(
            ApiLevel::Error,
            &format!("could not listen to {} events: {e}", kind.name()),
        );
    }
}

// ---------- extra events (carve-core `events_blocks_players`) ----------

use carve_core::events_blocks_players::ExtEvent;
use pumpkin_plugin_api::events as ev;

/// Like `EventAccess`, but the event kind may depend on the data (a book
/// edit and a book signing are one server event).
trait ExtAccess: FromIntoEvent {
    fn kind(d: &EventData<Self>) -> ExtEvent;
    fn ctx(d: &EventData<Self>) -> EventCtx;
    fn set_cancelled(d: &mut EventData<Self>);
    /// Take values changed by `set event-...` back into the event.
    fn apply(_d: &mut EventData<Self>, _o: &carve_core::FireOutcome) {}
}

struct OnExt<E>(std::marker::PhantomData<fn() -> E>);

impl<E: ExtAccess> EventHandler<E> for OnExt<E> {
    fn handle(&self, server: Server, mut data: EventData<E>) -> EventData<E> {
        let cancelled = with_state(&server, None, |st, host| {
            let kind = EventKind::Ext(E::kind(&data));
            if !st.engine.table().has_event(kind) {
                return false;
            }
            let mut ctx = E::ctx(&data);
            events_step_jump::ext_fixup(st, host, E::kind(&data), &mut ctx);
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let o = st.engine.fire(kind, ctx, &mut th);
            if !o.set.is_empty() {
                E::apply(&mut data, &o);
            }
            o.cancelled
        });
        if cancelled == Some(true) {
            E::set_cancelled(&mut data);
        }
        data
    }
}

macro_rules! ext_event {
    ($ty:ty, |$k:ident| $kind:expr, |$d:ident| $ctx:expr, |$c:ident| $cancel:expr $(, apply = |$ad:ident, $out:ident| $apply:block)?) => {
        impl ExtAccess for $ty {
            $(fn apply($ad: &mut EventData<Self>, $out: &carve_core::FireOutcome) $apply)?
            fn kind($k: &EventData<Self>) -> ExtEvent {
                let _ = $k;
                $kind
            }
            fn ctx($d: &EventData<Self>) -> EventCtx {
                $ctx
            }
            fn set_cancelled($c: &mut EventData<Self>) {
                let _ = &$c;
                $cancel
            }
        }
    };
}

fn ev_ctx(player: Option<&Player>, ev: Vec<Value>) -> EventCtx {
    let mut c = match player {
        Some(p) => EventCtx::player(player_ref(p)),
        None => EventCtx::console(),
    };
    c.ev = ev;
    c
}

fn at_pos(world: Option<String>, p: &pumpkin_plugin_api::common::BlockPos) -> Value {
    Value::Location {
        x: f64::from(p.x),
        y: f64::from(p.y),
        z: f64::from(p.z),
        world,
        rot: None,
        block: false,
    }
}

fn ev_item(id: &str) -> Value {
    Value::Item {
        id: id.strip_prefix("minecraft:").unwrap_or(id).to_string(),
        count: 1,
        meta: None,
    }
}

ext_event!(
    ev::BlockPhysicsEvent,
    |d| ExtEvent::Physics,
    |d| ev_ctx(
        None,
        vec![at_pos(Some(world_name(&d.target_world)), &d.block_pos)]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::PrepareAnvilEvent,
    |d| ExtEvent::AnvilPrepare,
    |d| ev_ctx(
        Some(&d.player),
        vec![
            Value::Text(d.rename_text.clone()),
            Value::Num(f64::from(d.repair_cost))
        ]
    ),
    |d| {}
);
ext_event!(
    ev::PlayerAnimationEvent,
    |d| ExtEvent::ArmSwing,
    |d| ev_ctx(Some(&d.player), vec![Value::Text(d.animation_type.clone())]),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerBedEnterEvent,
    |d| ExtEvent::BedEnter,
    |d| ev_ctx(
        Some(&d.player),
        vec![at_pos(Some(world_name(&d.player.get_world())), &d.bed_pos)]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerBedLeaveEvent,
    |d| ExtEvent::BedLeave,
    |d| ev_ctx(
        Some(&d.player),
        vec![at_pos(Some(world_name(&d.player.get_world())), &d.bed_pos)]
    ),
    |d| {}
);
ext_event!(
    ev::BellRingEvent,
    |d| ExtEvent::BellRing,
    |d| ev_ctx(
        None,
        vec![
            at_pos(Some(world_name(&d.target_world)), &d.block_pos),
            Value::World(world_name(&d.target_world)),
            d.entity_id.map_or(Value::None, |i| Value::Num(f64::from(i))),
            d.direction.clone().map_or(Value::None, Value::Text),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BlockDamageEvent,
    |d| ExtEvent::BlockDamage,
    |d| ev_ctx(
        Some(&d.player),
        vec![
            at_pos(Some(world_name(&d.player.get_world())), &d.block_pos),
            Value::Bool(d.insta_break),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BlockDropItemEvent,
    |d| ExtEvent::BlockDrop,
    |d| ev_ctx(
        d.player.as_ref(),
        vec![
            at_pos(Some(world_name(&d.target_world)), &d.block_pos),
            Value::World(world_name(&d.target_world)),
            d.items.first().map_or(Value::None, |s| {
                let mut v = ev_item(&s.get_registry_key());
                if let Value::Item { count, .. } = &mut v {
                    *count = u32::from(s.get_count());
                }
                v
            }),
            Value::Num(d.items.len() as f64),
            Value::List(d.items.iter().map(gaps::value_of).collect()),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BlockFertilizeEvent,
    |d| ExtEvent::BlockFertilize,
    |d| ev_ctx(
        d.player.as_ref(),
        vec![
            at_pos(Some(world_name(&d.target_world)), &d.block_pos),
            Value::World(world_name(&d.target_world)),
            Value::Num(d.changed_blocks.len() as f64),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BlockGrowEvent,
    |d| ExtEvent::BlockGrowth,
    |d| ev_ctx(
        None,
        vec![
            at_pos(Some(world_name(&d.target_world)), &d.block_pos),
            Value::World(world_name(&d.target_world)),
            ev_item(&d.new_block),
            ev_item(&d.old_block),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerEditBookEvent,
    |d| if d.signing {
        ExtEvent::BookSign
    } else {
        ExtEvent::BookEdit
    },
    |d| ev_ctx(
        Some(&d.player),
        vec![
            d.title.clone().map_or(Value::None, Value::Text),
            Value::Num(f64::from(d.slot)),
            Value::Text(d.pages.join("\n")),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BrewEvent,
    |d| ExtEvent::BrewingComplete,
    |d| ev_ctx(
        None,
        vec![at_pos(None, &d.block_pos), Value::Num(f64::from(d.fuel_level))]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BrewingStandFuelEvent,
    |d| ExtEvent::BrewingFuel,
    |d| ev_ctx(
        None,
        vec![at_pos(None, &d.block_pos), Value::Num(f64::from(d.fuel_power))]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BrewingStartEvent,
    |d| ExtEvent::BrewingStart,
    |d| ev_ctx(
        None,
        vec![
            at_pos(Some(world_name(&d.target_world)), &d.block_pos),
            Value::World(world_name(&d.target_world)),
            Value::Num(f64::from(d.brewing_time)),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::ServerBroadcastEvent,
    |d| ExtEvent::Broadcast,
    |d| ev_ctx(
        None,
        vec![
            Value::Text(d.message.get_text()),
            Value::Text(d.sender.get_text())
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerBucketEntityEvent,
    |d| ExtEvent::BucketCatch,
    |d| ev_ctx(
        Some(&d.player),
        vec![ev_item(&d.bucket_item), Value::Num(f64::from(d.entity_id))]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerBucketEmptyEvent,
    |d| ExtEvent::BucketEmpty,
    |d| ev_ctx(
        Some(&d.player),
        vec![
            at_pos(Some(world_name(&d.player.get_world())), &d.block_pos),
            ev_item(&d.bucket),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerBucketFillEvent,
    |d| ExtEvent::BucketFill,
    |d| ev_ctx(
        Some(&d.player),
        vec![
            at_pos(Some(world_name(&d.player.get_world())), &d.block_pos),
            ev_item(&d.bucket),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BlockBurnEvent,
    |d| ExtEvent::Burn,
    |d| ev_ctx(
        None,
        vec![
            at_pos(Some(world_name(&d.target_world)), &d.block_pos),
            Value::World(world_name(&d.target_world)),
            ev_item(&d.block),
            ev_item(&d.igniting_block),
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::BlockCanBuildEvent,
    |d| ExtEvent::CanBuild,
    |d| ev_ctx(
        Some(&d.player),
        vec![
            ev_item(&d.block_to_build),
            ev_item(&d.block),
            Value::Bool(d.buildable),
        ]
    ),
    |d| {
        d.cancelled = true;
        d.buildable = false;
    },
    apply = |d, o| {
        if let Some((_, Value::Bool(b))) = o.set.iter().rev().find(|(s, _)| *s == 0) {
            d.buildable = *b;
        }
    }
);
ext_event!(
    ev::ChunkPopulateEvent,
    |d| ExtEvent::ChunkGenerate,
    |d| ev_ctx(
        None,
        vec![Value::Num(f64::from(d.chunk_x)), Value::Num(f64::from(d.chunk_z))]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::ChunkUnloadEvent,
    |d| ExtEvent::ChunkUnload,
    |d| ev_ctx(
        None,
        vec![Value::Num(f64::from(d.chunk_x)), Value::Num(f64::from(d.chunk_z))]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::EntityCombustEvent,
    |d| ExtEvent::Combust,
    |d| ev_ctx(
        None,
        vec![
            Value::Num(f64::from(d.entity_id)),
            Value::Timespan {
                millis: (f64::from(d.duration_secs) * 1000.0) as i64
            },
        ]
    ),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerLoginEvent,
    |d| ExtEvent::Connect,
    |d| ev_ctx(Some(&d.player), vec![]),
    |d| d.cancelled = true
);
ext_event!(
    ev::BlockDispenseEvent,
    |d| ExtEvent::Dispense,
    |d| ev_ctx(None, vec![at_pos(None, &d.block_pos), ev_item(&d.item_name)]),
    |d| d.cancelled = true
);
ext_event!(
    ev::PlayerEggThrowEvent,
    |d| ExtEvent::EggThrow,
    |d| ev_ctx(
        Some(&d.player),
        vec![
            Value::Bool(d.hatching),
            Value::Num(f64::from(d.num_hatches)),
            Value::Text(d.hatching_type.clone()),
            Value::Entity(carve_core::EntityRef {
                uuid: pumpkin_plugin_api::uuid::to_string(d.egg_uuid),
                kind: "egg".into(),
            }),
        ]
    ),
    |d| d.cancelled = true,
    apply = |d, o| {
        // `make the egg hatch` / `not hatch`.
        if let Some((_, Value::Bool(b))) = o.set.iter().rev().find(|(slot, _)| *slot == 0) {
            d.hatching = *b;
            // An egg that would not hatch has no number of chicks.
            if *b {
                d.num_hatches = d.num_hatches.max(1);
            }
        }
        if let Some((_, Value::Num(n))) = o.set.iter().rev().find(|(slot, _)| *slot == 1) {
            d.num_hatches = n.clamp(0.0, 255.0) as u8;
        }
        if let Some((_, Value::Text(kind))) = o.set.iter().rev().find(|(slot, _)| *slot == 2) {
            d.hatching_type = finish::hatch_kind(&d.hatching_type, kind);
        }
    }
);
ext_event!(
    ev::PlayerElytraBoostEvent,
    |d| ExtEvent::ElytraBoost,
    |d| ev_ctx(Some(&d.player), vec![Value::Num(f64::from(d.firework_id))]),
    |d| d.cancelled = true
);

/// Listen to the events Carve needs, and to the rarer ones the loaded scripts
/// use. Runs at startup and after every reload.
fn listen_all(ctx: &Listeners, engine: &Engine, data_dir: &str) {
    register_event::<PlayerJoinEvent>(ctx, EventKind::Join, engine.table());
    register_event::<PlayerLeaveEvent>(ctx, EventKind::Quit, engine.table());
    register_event::<PlayerChatEvent>(ctx, EventKind::Chat, engine.table());
    register_event::<BlockBreakEvent>(ctx, EventKind::Break, engine.table());
    register_event::<BlockPlaceEvent>(ctx, EventKind::Place, engine.table());
    register_event::<PlayerRespawnEvent>(ctx, EventKind::Respawn, engine.table());
    register_event::<PlayerToggleSneakEvent>(ctx, EventKind::SneakToggle, engine.table());
    register_event::<PlayerToggleSprintEvent>(ctx, EventKind::SprintToggle, engine.table());
    register_event::<PlayerToggleFlightEvent>(ctx, EventKind::FlightToggle, engine.table());
    events_items::register(ctx, engine.table());
    register_event::<InventoryClickEvent>(ctx, EventKind::InventoryClick, engine.table());
    register_event::<PlayerAdvancementDoneEvent>(ctx, EventKind::AdvancementDone, engine.table());
    register_event::<PlayerRecipeDiscoverEvent>(ctx, EventKind::RecipeDiscover, engine.table());
    events_game::register_all(ctx);
    events_player_server::register_all(ctx, &|ev| engine.table().has_event(EventKind::PlayerServer(ev)));
    events_world_vehicles::register_all(ctx);
    events_step_jump::register_all(ctx, &|k| engine.table().has_event(EventKind::WorldVehicles(k)));
    if carve_core::conditions_mob_block_state::keys_used() {
        let _ = ctx.register_event_handler::<pumpkin_plugin_api::events::PlayerInputEvent, _>(
            conditions_mob_block_state::OnInput,
            EventPriority::Normal,
            true,
        );
    }
    if carve_core::conditions_mob_block_state::spawner_used() {
        let _ = ctx.register_event_handler::<pumpkin_plugin_api::events::SpawnerSpawnEvent, _>(
            conditions_mob_block_state::OnSpawner,
            EventPriority::Normal,
            true,
        );
        let _ = ctx.register_event_handler::<pumpkin_plugin_api::events::TrialSpawnerSpawnEvent, _>(
            conditions_mob_block_state::OnTrialSpawner,
            EventPriority::Normal,
            true,
        );
    }
    events_movement::register_all(
        ctx,
        engine
            .table()
            .has_event(EventKind::Mv(carve_core::events_movement::MvEvent::Move))
            || engine
                .table()
                .has_event(EventKind::Mv(carve_core::events_movement::MvEvent::MoveOrRotate))
            || carve_core::expr_player_state::idle_used(),
    );
    for r in [
        ctx.register_event_handler::<pumpkin_plugin_api::events::DialogClickActionEvent, _>(
            dialogs::OnDialogClick,
            EventPriority::Normal,
            true,
        ),
        ctx.register_event_handler::<pumpkin_plugin_api::events::BedrockFormResponseEvent, _>(
            dialogs::OnFormResponse,
            EventPriority::Normal,
            false,
        ),
        ctx.register_event_handler::<PlayerLeaveEvent, _>(dialogs::OnLeave, EventPriority::Lowest, false),
        ctx.register_event_handler::<PlayerInteractEvent, _>(OnInteract, EventPriority::Normal, true),
        ctx.register_event_handler::<InventoryCloseEvent, _>(OnInvClose, EventPriority::Normal, true),
        // Last, so a cancelled open is known.
        ctx.register_event_handler::<pumpkin_plugin_api::events::InventoryOpenEvent, _>(
            windows::Tracker,
            EventPriority::Lowest,
            true,
        ),
        ctx.register_event_handler::<EntityDamageEvent, _>(
            combat::OnDamage,
            server_priority(engine.table().event_priority(EventKind::Damage)),
            true,
        ),
        ctx.register_event_handler::<PlayerDeathEvent, _>(
            combat::OnDeath,
            server_priority(engine.table().event_priority(EventKind::Death)),
            true,
        ),
        ctx.register_event_handler::<pumpkin_plugin_api::events::EntityDeathEvent, _>(
            gaps::OnMobDeath,
            EventPriority::Normal,
            true,
        ),
        ctx.register_event_handler::<pumpkin_plugin_api::events::PlayerResourcePackStatusEvent, _>(
            OnPackStatus,
            EventPriority::Lowest,
            false,
        ),
        ctx.register_event_handler::<EntityDamageByEntityEvent, _>(
            combat::OnDamageByEntity,
            server_priority(engine.table().event_priority(EventKind::Damage)),
            true,
        ),
    ] {
        if let Err(e) = r {
            plog(ApiLevel::Error, &format!("could not listen to an event: {e}"));
        }
    }

    register_ext_events(ctx, engine);
    recheck::register(ctx, engine.table());
    parity::register(ctx, engine.table(), data_dir);
    modern::register(ctx, engine.table());
    ctx.finish_pass();
}

/// Attach the listeners for the extra events that the loaded scripts use.
/// Listeners can only be added at load, so a trigger added by a later
/// `/carve reload` needs a restart (see [`missing_ext_listeners`]).
fn register_ext_events(ctx: &Listeners, engine: &Engine) {
    let table = engine.table();
    macro_rules! reg {
        ($ty:ty, $($k:expr),+) => {{
            let kinds = [$($k),+];
            if kinds.iter().any(|k| table.has_event(EventKind::Ext(*k))) {
                let h = OnExt::<$ty>(std::marker::PhantomData);
                if let Err(e) = ctx.register_event_handler::<$ty, _>(h, EventPriority::Normal, true) {
                    plog(ApiLevel::Error, &format!("could not listen to {}: {e}", kinds[0].name()));
                }
            }
        }};
    }
    reg!(ev::PrepareAnvilEvent, ExtEvent::AnvilPrepare);
    reg!(ev::BlockPhysicsEvent, ExtEvent::Physics);
    reg!(ev::PlayerAnimationEvent, ExtEvent::ArmSwing);
    reg!(ev::PlayerBedEnterEvent, ExtEvent::BedEnter);
    reg!(ev::PlayerBedLeaveEvent, ExtEvent::BedLeave);
    reg!(ev::BellRingEvent, ExtEvent::BellRing);
    reg!(ev::BlockDamageEvent, ExtEvent::BlockDamage);
    reg!(ev::BlockDropItemEvent, ExtEvent::BlockDrop);
    reg!(ev::BlockFertilizeEvent, ExtEvent::BlockFertilize);
    reg!(ev::BlockGrowEvent, ExtEvent::BlockGrowth);
    reg!(ev::PlayerEditBookEvent, ExtEvent::BookEdit, ExtEvent::BookSign);
    reg!(ev::BrewEvent, ExtEvent::BrewingComplete);
    reg!(ev::BrewingStandFuelEvent, ExtEvent::BrewingFuel);
    reg!(ev::BrewingStartEvent, ExtEvent::BrewingStart);
    reg!(ev::ServerBroadcastEvent, ExtEvent::Broadcast);
    reg!(ev::PlayerBucketEntityEvent, ExtEvent::BucketCatch);
    reg!(ev::PlayerBucketEmptyEvent, ExtEvent::BucketEmpty);
    reg!(ev::PlayerBucketFillEvent, ExtEvent::BucketFill);
    reg!(ev::BlockBurnEvent, ExtEvent::Burn);
    reg!(ev::BlockCanBuildEvent, ExtEvent::CanBuild);
    reg!(ev::ChunkPopulateEvent, ExtEvent::ChunkGenerate);
    reg!(ev::ChunkUnloadEvent, ExtEvent::ChunkUnload);
    reg!(ev::EntityCombustEvent, ExtEvent::Combust);
    reg!(ev::PlayerLoginEvent, ExtEvent::Connect);
    reg!(ev::BlockDispenseEvent, ExtEvent::Dispense);
    reg!(ev::PlayerEggThrowEvent, ExtEvent::EggThrow);
    reg!(ev::PlayerElytraBoostEvent, ExtEvent::ElytraBoost);
}

/// World clock handling for `at <time>:` triggers, once per tick.
fn tick_at_time(server: &Server, st: &mut State, host: &mut WasmHost) {
    if !st.engine.table().has_at() {
        return;
    }
    for (i, w) in server.get_all_worlds().into_iter().enumerate() {
        let name = world_name(&w);
        let cur = (w.get_time_of_day() % 24000) as i64;
        if let Some(prev) = st.at_prev.insert(name.clone(), cur) {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.fire_at_time(&name, i == 0, prev, cur, &mut th);
        }
    }
}

// ---------- commands ----------

fn raw_args(args: &ConsumedArgs) -> String {
    use pumpkin_plugin_api::command::Arg;
    match args.get_value("args") {
        Arg::Simple(s) | Arg::Msg(s) => s,
        _ => String::new(),
    }
}

struct ScriptCommand {
    name: String,
    with_args: bool,
}

impl CommandHandler for ScriptCommand {
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        let raw = if self.with_args {
            raw_args(&args)
        } else {
            String::new()
        };
        let recipient = match sender.as_player() {
            Some(p) => Recipient::Player(player_ref(&p)),
            None => Recipient::Console,
        };
        let outcome = with_state(&server, Some(&sender), |st, host| {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.run_command(&self.name, recipient, &raw, &mut th)
        });
        match outcome {
            Some(CommandOutcome::Ran) => Ok(1),
            Some(CommandOutcome::NoPermission(Some(msg))) => {
                sender.send_message(text(&msg));
                Ok(0)
            }
            Some(CommandOutcome::NoPermission(None)) => {
                sender.send_error(text("You don't have permission to use this command."));
                Ok(0)
            }
            Some(CommandOutcome::Usage(msg)) => {
                sender.send_error(text(&msg));
                Ok(0)
            }
            Some(CommandOutcome::NotFound) => {
                sender.send_error(text(&format!(
                    "/{} is no longer in any script. Restart the server to remove it.",
                    self.name
                )));
                Ok(0)
            }
            None => Err(CommandError::CommandFailed(text("Carve is busy, try again."))),
        }
    }
}

/// Tab completion of a script command's arguments.
struct ScriptSuggest {
    name: String,
}

impl CommandSuggestionHandler for ScriptSuggest {
    async fn suggest(
        &self,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions {
        let recipient = match sender.as_player() {
            Some(p) => Recipient::Player(player_ref(&p)),
            None => Recipient::Console,
        };
        let typed = request.remaining;
        let values = with_state(&server, Some(&sender), |st, host| {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.suggest(&self.name, recipient, &typed, &mut th)
        })
        .unwrap_or_default();
        // The server replaces the whole argument text with a suggestion (it
        // ignores `start`), so the words already typed go in front.
        let done = typed.rfind(' ').map_or("", |i| &typed[..=i]);
        CommandSuggestions {
            start: request.start,
            length: u32::try_from(typed.len()).unwrap_or(0),
            values: values
                .into_iter()
                .map(|v| CommandSuggestion {
                    value: format!("{done}{v}"),
                    tooltip: None,
                })
                .collect(),
        }
    }
}

/// The scripts folder, for `/carve`.
struct DirStore(String);

impl carve_core::admin::ScriptStore for DirStore {
    fn list(&mut self) -> Result<Vec<String>, String> {
        carve_core::admin::script_files(std::path::Path::new(&self.0))
            .map_err(|e| format!("can't read {}: {e}", self.0))
    }
    fn read(&mut self, name: &str) -> Result<String, String> {
        std::fs::read_to_string(format!("{}/{name}", self.0)).map_err(|e| format!("can't read {name}: {e}"))
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(format!("{}/{from}", self.0), format!("{}/{to}", self.0))
            .map_err(|e| format!("can't rename {from} to {to}: {e}"))
    }
}

/// Tab completion of `/carve <sub> ...`: script names and keywords.
struct AdminSuggest {
    sub: &'static str,
}

impl CommandSuggestionHandler for AdminSuggest {
    async fn suggest(
        &self,
        _sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions {
        let typed = request.remaining;
        let line = format!("{} {typed}", self.sub);
        let values = with_state(&server, None, |st, _| {
            carve_core::admin::suggest(&mut DirStore(st.scripts_dir()), &line).1
        })
        .unwrap_or_default();
        // The server replaces the whole argument text, so the words already
        // typed go in front.
        let done = typed.rfind(' ').map_or("", |i| &typed[..=i]);
        CommandSuggestions {
            start: request.start,
            length: u32::try_from(typed.len()).unwrap_or(0),
            values: values
                .into_iter()
                .map(|v| CommandSuggestion {
                    value: format!("{done}{v}"),
                    tooltip: None,
                })
                .collect(),
        }
    }
}

fn admin_args(args: &ConsumedArgs) -> String {
    use pumpkin_plugin_api::command::Arg;
    match args.get_value("args") {
        Arg::Simple(s) | Arg::Msg(s) => s,
        _ => String::new(),
    }
}

/// `/carve <sub> [args]` (alias `/cv`).
struct AdminCommand {
    sub: &'static str,
    with_args: bool,
}

impl CommandHandler for AdminCommand {
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        let raw = if self.with_args {
            format!("{} {}", self.sub, admin_args(&args))
        } else {
            self.sub.to_string()
        };
        let recipient = match sender.as_player() {
            Some(p) => Recipient::Player(player_ref(&p)),
            None => Recipient::Console,
        };
        let out = with_state(&server, Some(&sender), |st, host| {
            let allowed = |node: &str| sender.has_permission(node);
            if self.sub == "reload"
                && (sender.as_player().is_none() || allowed(ADMIN_PERM) || allowed("carve:reload"))
            {
                // Write what changed before the scripts are replaced.
                persist_now(st);
                st.config = load_config(&st.data_dir);
                st.engine.apply_config(&st.config);
                // The old scripts see `on unload` before they are replaced.
                events_step_jump::fire_unload_here(st, host, false);
            }
            if self.sub == "uuids" {
                // The backup copies what is saved, so save first.
                persist_now(st);
            }
            let mut store = DirStore(st.scripts_dir());
            let env = carve_core::admin::AdminEnv {
                sender: recipient,
                allowed: &allowed,
                version: env!("CARGO_PKG_VERSION"),
                api: API,
                data_folder: "plugins/data/carve",
            };
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            let out = carve_core::admin::admin(&mut st.engine, &mut store, &mut th, &env, &raw);
            let seen_by = sender.as_player().map(|p| player_ref(&p).uuid);
            st.engine.feed.load(&out.load_errors, seen_by);
            out
        });
        let Some(out) = out else {
            return Err(CommandError::CommandFailed(text("Carve is busy, try again.")));
        };
        if out.loaded {
            live::sync(&server);
            fire_load(&server);
        }
        for l in &out.lines {
            sender.send_message(text(l));
        }
        Ok(1)
    }
}

// ---------- plugin ----------

/// This tick's `send errors to ops` lines. They are sent once the state is free.
fn error_chat(server: &Server, st: &mut State) -> Vec<(Player, String)> {
    if st.engine.feed.is_empty() {
        return Vec::new();
    }
    let admins: Vec<(String, Player)> = server
        .get_all_players()
        .into_iter()
        .filter(|p| p.has_permission(ADMIN_PERM))
        .map(|p| (player_ref(&p).uuid, p))
        .collect();
    let ids: Vec<String> = admins.iter().map(|(id, _)| id.clone()).collect();
    st.engine
        .feed
        .flush(st.hs.tick, &ids)
        .into_iter()
        .filter_map(|(to, line)| {
            let (_, p) = admins.iter().find(|(id, _)| *id == to)?;
            Some((server.get_player_by_uuid(p.get_id())?, line))
        })
        .collect()
}

/// Compile the scripts again with the addons' new syntax.
fn reload_for_addons(server: &Server) {
    let done = with_state(server, None, |st, host| {
        let files = match read_scripts(&st.scripts_dir()) {
            Ok(files) => files,
            Err(e) => {
                plog(ApiLevel::Error, &e);
                return;
            }
        };
        persist_now(st);
        events_step_jump::fire_unload_here(st, host, false);
        let t0 = std::time::Instant::now();
        let (sum, errors) = st.engine.reload(&files);
        st.engine.feed.load(&errors, None);
        for line in carve_core::admin::warning_report(&st.engine.warnings) {
            plog(ApiLevel::Warn, &line);
        }
        for (is_err, line) in carve_core::admin::load_report(&sum, &errors, t0.elapsed().as_secs_f64()) {
            plog(if is_err { ApiLevel::Error } else { ApiLevel::Info }, &line);
        }
    });
    if done.is_some() {
        live::sync(server);
        fire_load(server);
    }
}

fn tick(server: Server) {
    let mut addons_changed = false;
    let mut errors = Vec::new();
    let reloaded = with_state(&server, None, |st, host| {
        st.flush_late(host, None);
        host.drops_tick();
        st.hs.tick += 1;
        custom_items::tick(&server, st, host);
        addons_changed = addons::tick(st);
        // A reload forgot these players' GUIs: their windows go too.
        for uuid in st.engine.take_gui_orphans() {
            host.close_inventory(&carve_core::PlayerRef {
                uuid,
                name: String::new(),
            });
        }
        let now = st.hs.tick;
        let mut due = Vec::new();
        st.hs.pending.retain(|(at, tok)| {
            if *at <= now {
                due.push((*at, *tok));
                false
            } else {
                true
            }
        });
        events_world_vehicles::poll_clock(st, host);
        due.sort();
        for (_, tok) in due {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.resume(tok, &mut th);
        }
        if st.engine.table().has_every() || st.engine.bounds_wanted() {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.tick(now, &mut th);
        }
        tick_at_time(&server, st, host);
        events_movement::poll_turns(&server, st, host);
        events_step_jump::tick(&server, st, host, now);
        parity::tick(&server, st, host, now);
        modern::tick(st, host, now);
        st.engine.pie_tick(
            now,
            &mut TickHost {
                inner: &mut *host,
                hs: &mut st.hs,
            },
        );
        if now % plugins::CHECK_AFFIXES_TICKS == 0 {
            plugins::set_carve_affixes(st.engine.carve_affixes(&mut TickHost {
                inner: &mut *host,
                hs: &mut st.hs,
            }));
        }
        errors = error_chat(&server, st);
        // One transaction per tick, and only when something changed.
        store_flush(st.engine.persist_due(now * 50));
        if now % functions_aliases::AUTO_RELOAD_TICKS == 0 {
            return functions_aliases::auto_reload(st, host);
        }
        false
    });
    for (p, line) in errors {
        // Plain text: a message must not turn into colors or click links.
        p.send_system_message(TextComponent::text(&line), false);
    }
    if reloaded == Some(true) {
        live::sync(&server);
        fire_load(&server);
    }
    if addons_changed {
        reload_for_addons(&server);
    }
}

/// Run `on load` triggers (after the first load and after each good reload).
fn fire_load(server: &Server) {
    plugins::forget_warnings();
    with_state(server, None, |st, host| {
        let th = &mut TickHost {
            inner: &mut *host,
            hs: &mut st.hs,
        };
        st.engine.pie_register(th);
        plugins::set_carve_affixes(st.engine.carve_affixes(th));
        if st.engine.table().has_event(EventKind::Load) {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.fire(EventKind::Load, EventCtx::console(), &mut th);
        }
    });
}

/// What `carve.redb` held at load.
#[derive(Default)]
struct Saved {
    vars: Variables,
    bounds: carve_core::skbee_bound::Bounds,
    balances: carve_core::economy::Balances,
    /// Everyone who joined before, with the name of their last join.
    players: Vec<PlayerRef>,
}

/// Open `carve.redb`, move the old files in on the first start, and read the saved state.
/// A store that can't be opened is reported and the run goes on without saving.
fn load_saved(data_dir: &str) -> Saved {
    let dir = std::path::Path::new(data_dir);
    let mut out = Saved::default();
    let mut seen = Vec::new();
    if let Ok(mut d) = BACKUP_DIR.lock() {
        data_dir.clone_into(&mut d);
    }
    match store::Store::open(&dir.join(store::FILE)) {
        Err(e) => plog(
            ApiLevel::Error,
            &format!("{e}; variables, bounds, balances and first joins will not be saved in this run"),
        ),
        Ok(mut s) => {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            match store::import_legacy(&mut s, dir, now_ms) {
                Ok(rep) => {
                    for l in rep.lines {
                        plog(ApiLevel::Info, &l);
                    }
                    for (file, why) in rep.broken {
                        plog(
                            ApiLevel::Error,
                            &format!(
                                "{why}; starting without {file}, the old file was moved to {file}.broken"
                            ),
                        );
                    }
                }
                Err(e) => plog(
                    ApiLevel::Error,
                    &format!("could not import the old data files: {e}; they stay where they are"),
                ),
            }
            match s.load() {
                Ok(l) => {
                    let (v, bad) = Variables::from_entries(l.vars);
                    if !bad.is_empty() {
                        plog(
                            ApiLevel::Warn,
                            &format!("{} saved variables could not be read and were skipped", bad.len()),
                        );
                    }
                    out.vars = v;
                    let (b, bad) = carve_core::skbee_bound::Bounds::from_entries(l.bounds);
                    if !bad.is_empty() {
                        plog(
                            ApiLevel::Warn,
                            &format!("{} saved bounds could not be read and were skipped", bad.len()),
                        );
                    }
                    out.bounds = b;
                    let (b, bad) = carve_core::economy::Balances::from_entries(l.balances);
                    if !bad.is_empty() {
                        plog(
                            ApiLevel::Warn,
                            &format!("{} saved balances could not be read and were skipped", bad.len()),
                        );
                    }
                    out.balances = b;
                    out.players = l
                        .seen
                        .iter()
                        .filter_map(|r| {
                            Some(PlayerRef {
                                uuid: r.uuid.clone(),
                                name: r.name.clone()?,
                            })
                        })
                        .collect();
                    seen = l.seen;
                }
                Err(e) => plog(ApiLevel::Error, &format!("could not read {}: {e}", store::FILE)),
            }
            store::install(s);
        }
    }
    events_movement::init_seen(seen);
    out
}

struct Carve;

impl Plugin for Carve {
    fn new() -> Self {
        Carve
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "carve".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            authors: vec!["Carve contributors".into()],
            description: "Skript-like scripting for Pumpkin.".into(),
            dependencies: vec![],
            permissions: vec![
                permissions::FS_READ_DATA.into(),
                permissions::FS_WRITE_DATA.into(),
            ],
        }
    }

    async fn on_load(&self, context: Context) -> Result<(), String> {
        let data_dir = context.get_data_folder();
        drops_border_leashes::set_data_dir(&data_dir);
        let scripts = format!("{data_dir}/{SCRIPTS_DIR}");
        let first_run = !std::path::Path::new(&scripts).exists();
        if let Err(e) = std::fs::create_dir_all(&scripts) {
            plog(ApiLevel::Error, &format!("can't create {scripts}: {e}"));
        } else if first_run {
            write_examples(&scripts);
        }
        let saved = load_saved(&data_dir);
        let mut engine = Engine::new(saved.vars);
        engine.bounds = saved.bounds;
        engine.balances = saved.balances;
        engine.remember_players(saved.players);
        let config = load_config(&data_dir);
        engine.apply_config(&config);
        let files = read_scripts(&scripts).unwrap_or_else(|e| {
            plog(ApiLevel::Error, &e);
            Vec::new()
        });
        let t0 = std::time::Instant::now();
        engine.set_unsupported(unsupported());
        engine.addons = addons::load(&data_dir);
        let (sum, errors) = engine.load(&files);
        engine.feed.load(&errors, None);
        for line in carve_core::admin::warning_report(&engine.warnings) {
            plog(ApiLevel::Warn, &line);
        }
        // Skript-style: errors and the summary go to the console only.
        for (is_err, line) in carve_core::admin::load_report(&sum, &errors, t0.elapsed().as_secs_f64()) {
            plog(if is_err { ApiLevel::Error } else { ApiLevel::Info }, &line);
        }

        for (node, desc, default) in [
            (
                ADMIN_PERM,
                "Use every /carve subcommand",
                PermissionDefault::Op(PermissionLevel::Two),
            ),
            (
                "carve:reload",
                "Use /carve reload",
                PermissionDefault::Op(PermissionLevel::Two),
            ),
            (
                "carve:enable",
                "Use /carve enable and disable",
                PermissionDefault::Op(PermissionLevel::Two),
            ),
            (
                "carve:vars",
                "Use /carve vars",
                PermissionDefault::Op(PermissionLevel::Two),
            ),
            (
                "carve:run",
                "Use /carve run",
                PermissionDefault::Op(PermissionLevel::Two),
            ),
            (
                COMMAND_PERM,
                "Use Carve script commands",
                PermissionDefault::Allow,
            ),
            (
                EFFECT_PERMS[0],
                "Run effect commands from chat (turned on in config.sk)",
                PermissionDefault::Deny,
            ),
            (
                EFFECT_PERMS[1],
                "Run effect commands from chat (turned on in config.sk)",
                PermissionDefault::Deny,
            ),
        ] {
            let p = Permission {
                node: node.into(),
                description: desc.into(),
                default,
                children: vec![],
            };
            if let Err(e) = context.register_permission(&p) {
                plog(ApiLevel::Warn, &format!("permission {node}: {e}"));
            }
        }

        // Everyone may run /carve (help); each subcommand checks its own permission.
        // Subcommands are literal nodes, so the client completes them by itself.
        let mut admin = Command::new(
            &["carve".to_string(), "cv".to_string()],
            "Carve scripts: /carve help",
        )
        .execute(AdminCommand {
            sub: "help",
            with_args: false,
        });
        for (name, ..) in carve_core::admin::SUBCOMMANDS {
            admin = admin.then(
                CommandNode::literal(name)
                    .execute(AdminCommand {
                        sub: name,
                        with_args: false,
                    })
                    .then(
                        CommandNode::argument("args", &ArgumentType::String(StringType::Greedy))
                            .execute(AdminCommand {
                                sub: name,
                                with_args: true,
                            })
                            .suggest(AdminSuggest { sub: name }),
                    ),
            );
        }
        context.register_command(admin, COMMAND_PERM.to_string()).await;

        let (server, for_ipc, shared) = (context.get_server(), context.get_server(), context.get_server());
        let ctx = std::rc::Rc::new(live::Listeners::new(context));
        listen_all(&ctx, &engine, &data_dir);
        let mut known = live::Known::default();
        live::plan(&engine, &mut known).register(&ctx).await;
        live::keep(ctx);
        modern::load(&mut engine, &data_dir);
        let loads = engine.loads();
        if let Ok(mut g) = STATE.try_lock() {
            *g = Some(State {
                config,
                addon_reload_at: None,
                at_prev: std::collections::HashMap::new(),
                engine,
                hs: HostState {
                    tick: 0,
                    pending: Vec::new(),
                    facts: expr_item_damage_facts::FactState::default(),
                },
                data_dir,
                known,
                synced: loads,
                entity_players: Vec::new(),
                entity_map_tick: u64::MAX,
                last_minute: 0,
                hit_direct: None,
                damage_pending: None,
                late_hit: None,
                wind_hit: None,
            });
        }
        schedule_repeating_task(1, 1, |server| async move { tick(server) });
        if carve_core::conditions_mob_block_state::version_used() {
            let _ = conditions_mob_block_state::version(&server);
        }
        PH_SERVER.with(|s| *s.borrow_mut() = Some(for_ipc));
        let _ = SERVER.set(SharedServer(shared));
        pumpkin_plugin_api::deferred::set_resume_hook(resume_paused);
        fire_load(&server);
        Ok(())
    }

    /// Other plugins ask for placeholders here (protocol: docs/placeholders.md).
    async fn handle_ipc_message(&self, sender: PluginId, message: IpcMessage) -> Result<IpcMessage, String> {
        PH_SERVER.with(|s| {
            let guard = s.borrow();
            let server = guard.as_ref().ok_or("Carve is not loaded yet")?;
            with_state(server, None, |st, host| {
                // Addons speak JSON, placeholder requests are plain lines.
                if message.first() == Some(&b'{') {
                    if sender == "PumpkinPIE" {
                        let mut th = TickHost {
                            inner: &mut *host,
                            hs: &mut st.hs,
                        };
                        if let Some(reply) = st.engine.pie_request(&message, &mut th) {
                            return Ok(reply);
                        }
                    }
                    return addons::message(st, host, &sender, &message);
                }
                let mut th = TickHost {
                    inner: host,
                    hs: &mut st.hs,
                };
                carve_core::placeholders::handle_ipc(&mut st.engine, &message, &mut th)
            })
            .unwrap_or_else(|| Err("Carve is busy, try again".to_string()))
        })
    }

    async fn on_unload(&self, _context: Context) -> Result<(), String> {
        PH_SERVER.with(|s| {
            if let Some(server) = s.borrow().as_ref() {
                events_step_jump::fire_unload(server, true);
            }
        });
        PH_SERVER.with(|s| {
            if let Some(server) = s.borrow().as_ref() {
                with_state(server, None, |st, host| {
                    st.engine.pie_unregister(&mut TickHost {
                        inner: host,
                        hs: &mut st.hs,
                    });
                });
            }
        });
        if let Ok(mut g) = STATE.try_lock()
            && let Some(st) = g.as_mut()
        {
            persist_now(st);
        }
        live::forget();
        Ok(())
    }
}

register_plugin!(Carve);

/// A vanilla game rule name to the API enum.
fn rule_enum(name: &str) -> Option<GameRule> {
    Some(match name {
        "advance_time" => GameRule::AdvanceTime,
        "advance_weather" => GameRule::AdvanceWeather,
        "allow_entering_nether_using_portals" => GameRule::AllowEnteringNetherUsingPortals,
        "block_drops" => GameRule::BlockDrops,
        "block_explosion_drop_decay" => GameRule::BlockExplosionDropDecay,
        "command_block_output" => GameRule::CommandBlockOutput,
        "command_blocks_work" => GameRule::CommandBlocksWork,
        "drowning_damage" => GameRule::DrowningDamage,
        "elytra_movement_check" => GameRule::ElytraMovementCheck,
        "ender_pearls_vanish_on_death" => GameRule::EnderPearlsVanishOnDeath,
        "entity_drops" => GameRule::EntityDrops,
        "fall_damage" => GameRule::FallDamage,
        "fire_damage" => GameRule::FireDamage,
        "fire_spread_radius_around_player" => GameRule::FireSpreadRadiusAroundPlayer,
        "forgive_dead_players" => GameRule::ForgiveDeadPlayers,
        "freeze_damage" => GameRule::FreezeDamage,
        "global_sound_events" => GameRule::GlobalSoundEvents,
        "immediate_respawn" => GameRule::ImmediateRespawn,
        "keep_inventory" => GameRule::KeepInventory,
        "lava_source_conversion" => GameRule::LavaSourceConversion,
        "limited_crafting" => GameRule::LimitedCrafting,
        "locator_bar" => GameRule::LocatorBar,
        "log_admin_commands" => GameRule::LogAdminCommands,
        "max_block_modifications" => GameRule::MaxBlockModifications,
        "max_command_forks" => GameRule::MaxCommandForks,
        "max_command_sequence_length" => GameRule::MaxCommandSequenceLength,
        "max_entity_cramming" => GameRule::MaxEntityCramming,
        "max_minecart_speed" => GameRule::MaxMinecartSpeed,
        "max_snow_accumulation_height" => GameRule::MaxSnowAccumulationHeight,
        "mob_drops" => GameRule::MobDrops,
        "mob_explosion_drop_decay" => GameRule::MobExplosionDropDecay,
        "mob_griefing" => GameRule::MobGriefing,
        "natural_health_regeneration" => GameRule::NaturalHealthRegeneration,
        "player_movement_check" => GameRule::PlayerMovementCheck,
        "players_nether_portal_creative_delay" => GameRule::PlayersNetherPortalCreativeDelay,
        "players_nether_portal_default_delay" => GameRule::PlayersNetherPortalDefaultDelay,
        "players_sleeping_percentage" => GameRule::PlayersSleepingPercentage,
        "projectiles_can_break_blocks" => GameRule::ProjectilesCanBreakBlocks,
        "pvp" => GameRule::Pvp,
        "raids" => GameRule::Raids,
        "random_tick_speed" => GameRule::RandomTickSpeed,
        "reduced_debug_info" => GameRule::ReducedDebugInfo,
        "respawn_radius" => GameRule::RespawnRadius,
        "send_command_feedback" => GameRule::SendCommandFeedback,
        "show_advancement_messages" => GameRule::ShowAdvancementMessages,
        "show_death_messages" => GameRule::ShowDeathMessages,
        "spawn_mobs" => GameRule::SpawnMobs,
        "spawn_monsters" => GameRule::SpawnMonsters,
        "spawn_patrols" => GameRule::SpawnPatrols,
        "spawn_phantoms" => GameRule::SpawnPhantoms,
        "spawn_wandering_traders" => GameRule::SpawnWanderingTraders,
        "spawn_wardens" => GameRule::SpawnWardens,
        "spawner_blocks_work" => GameRule::SpawnerBlocksWork,
        "spectators_generate_chunks" => GameRule::SpectatorsGenerateChunks,
        "spread_vines" => GameRule::SpreadVines,
        "tnt_explodes" => GameRule::TntExplodes,
        "tnt_explosion_drop_decay" => GameRule::TntExplosionDropDecay,
        "universal_anger" => GameRule::UniversalAnger,
        "water_source_conversion" => GameRule::WaterSourceConversion,
        _ => return None,
    })
}

/// Carve's item components as Pumpkin's data component ids.
fn data_component(
    c: carve_core::skbee_nbt::ItemComp,
) -> pumpkin_plugin_api::wit::pumpkin::plugin::data_components::DataComponent {
    use carve_core::skbee_nbt::ItemComp;
    use pumpkin_plugin_api::wit::pumpkin::plugin::data_components::DataComponent as D;
    match c {
        ItemComp::CustomData => D::CustomData,
        ItemComp::CustomModelData => D::CustomModelData,
        ItemComp::Unbreakable => D::Unbreakable,
        ItemComp::MaxStackSize => D::MaxStackSize,
        ItemComp::Rarity => D::Rarity,
        ItemComp::GlintOverride => D::EnchantmentGlintOverride,
        ItemComp::ItemModel => D::ItemModel,
        ItemComp::StoredEnchantments => D::StoredEnchantments,
        ItemComp::DyedColor => D::DyedColor,
    }
}

fn carve_block_pos(x: i32, y: i32, z: i32) -> pumpkin_plugin_api::common::BlockPos {
    pumpkin_plugin_api::common::BlockPos { x, y, z }
}
