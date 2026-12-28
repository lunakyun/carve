//! Host side of `carve_core::modern`: server links, raw packets, skins, the
//! tick rate and the events these need.

use std::sync::atomic::{AtomicBool, Ordering};

use carve_core::modern::{Link, LinkLabel, PlayPacket, TickInfo, icons, wire};
use carve_core::{EntityRef, EventKind, ModernEv, PlayerRef};
use pumpkin_plugin_api::common::EntityPose;
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::events::{
    EventData, EventHandler, EventPriority, PacketReceivedEvent, PlayerJoinEvent, PlayerRespawnEvent,
    PlayerTransferEvent,
};
use pumpkin_plugin_api::wit::pumpkin::plugin::player::{KnownServerLink, ServerLink, ServerLinkLabel};
use pumpkin_plugin_api::{Context, Player, Server, uuid};

use super::raw::Raw;
use super::{State, TickHost, WasmHost, player_ref, text, with_state};

/// `serverbound::play::COOKIE_RESPONSE` of Pumpkin 0.3.1.
const COOKIE_RESPONSE: i32 = 21;
const LOOKS_FILE: &str = "mannequins.tsv";

const KNOWN: [KnownServerLink; 10] = [
    KnownServerLink::BugReport,
    KnownServerLink::CommunityGuidelines,
    KnownServerLink::Support,
    KnownServerLink::Status,
    KnownServerLink::Feedback,
    KnownServerLink::Community,
    KnownServerLink::Website,
    KnownServerLink::Forums,
    KnownServerLink::News,
    KnownServerLink::Announcements,
];

fn server_link(l: &Link) -> ServerLink {
    ServerLink {
        label: match &l.label {
            LinkLabel::Known(i) => ServerLinkLabel::Known(KNOWN[(*i).min(KNOWN.len() - 1)]),
            LinkLabel::Text(t) => ServerLinkLabel::Custom(text(t)),
        },
        url: l.url.clone(),
    }
}

impl WasmHost<'_> {
    pub(crate) fn set_server_links_impl(&mut self, p: &PlayerRef, links: &[Link]) -> Result<(), String> {
        if let Some(player) = self.own_player(p) {
            // The server fires an event, so this runs as a queued call.
            let links: Vec<(LinkLabel, String)> =
                links.iter().map(|l| (l.label.clone(), l.url.clone())).collect();
            defer(move || async move {
                let links = links
                    .into_iter()
                    .map(|(label, url)| server_link(&Link { label, url }))
                    .collect();
                player.set_server_links(links);
            });
        }
        Ok(())
    }

    pub(crate) fn play_packet_impl(
        &mut self,
        p: &PlayerRef,
        packet: PlayPacket,
        data: Vec<u8>,
    ) -> Result<(), String> {
        let Some(player) = self.own_player(p) else {
            return Ok(());
        };
        let raw = match packet {
            PlayPacket::Waypoint => Raw::Waypoint,
            PlayPacket::EntityData => Raw::EntityData,
            PlayPacket::StoreCookie => Raw::StoreCookie,
            PlayPacket::CookieRequest => Raw::CookieRequest,
        };
        self.send_raw(player, raw, data)
            .map_err(|why| format!("nothing sent: {} {why}", p.name))
    }

    /// Chat with `<sprite:...>` is written here: the server's text components
    /// have no sprites. False: send it the usual way.
    pub(crate) fn send_sprites(&mut self, player: Option<Player>, msg: &str, action_bar: bool) -> bool {
        if !icons::may_have_icons(msg) || !msg.to_ascii_lowercase().contains("<sprite:") {
            return false;
        }
        let data = wire::system_chat(msg, action_bar);
        player.is_some_and(|p| self.send_raw(p, Raw::SystemChat, data).is_ok())
    }

    pub(crate) fn entity_network_impl(&mut self, e: &EntityRef) -> Option<(i32, String)> {
        let entity = self.find_entity(&e.uuid)?;
        let id = i32::try_from(entity.get_id()).ok()?;
        Some((id, super::world_name(&entity.get_world())))
    }

    pub(crate) fn player_skin_impl(&mut self, p: &PlayerRef) -> Option<(String, Option<String>)> {
        let skin = self.own_player(p)?.get_skin()?;
        (!skin.value.is_empty()).then_some((skin.value, skin.signature))
    }

    pub(crate) fn set_entity_pose_impl(&mut self, e: &EntityRef, pose: &str) {
        let pose = match pose {
            "crouching" => EntityPose::Crouching,
            "swimming" => EntityPose::Swimming,
            "fall_flying" => EntityPose::FallFlying,
            "sleeping" => EntityPose::Sleeping,
            _ => EntityPose::Standing,
        };
        // Looked up when the queued call runs: it may have just been spawned.
        let id = e.uuid.clone();
        defer(move || async move {
            if let Some(e) = super::ent_host::find_entity_late(&id) {
                e.set_pose(pose).await;
            }
        });
    }

    pub(crate) fn tick_info_impl(&mut self) -> Option<TickInfo> {
        let t = self.server.get_tick_info();
        Some(TickInfo {
            rate: f64::from(t.tick_rate),
            frozen: t.is_frozen,
            sprinting: t.is_sprinting,
            stepping: t.is_stepping,
        })
    }
}

/// Run one tick of the module and save changed mannequin looks.
pub(crate) fn tick(st: &mut State, host: &mut WasmHost, now: u64) {
    let mut th = TickHost {
        inner: host,
        hs: &mut st.hs,
    };
    st.engine.modern_tick(now, &mut th);
    if st.engine.modern.take_looks_changed() {
        let path = format!("{}/{LOOKS_FILE}", st.data_dir);
        if let Err(e) = std::fs::write(&path, st.engine.modern.save_looks()) {
            super::plog(
                super::ApiLevel::Warn,
                &format!("could not save mannequin skins: {e}"),
            );
        }
    }
}

/// Read the mannequin looks of the last run.
pub(crate) fn load(engine: &mut carve_core::Engine, data_dir: &str) {
    if let Ok(t) = std::fs::read_to_string(format!("{data_dir}/{LOOKS_FILE}")) {
        engine.modern.load_looks(&t);
    }
}

struct OnModern;

impl EventHandler<PlayerJoinEvent> for OnModern {
    fn handle(&self, server: Server, data: EventData<PlayerJoinEvent>) -> EventData<PlayerJoinEvent> {
        let player = player_ref(&data.player);
        with_state(&server, None, |st, host| {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.modern_join(&player, &mut th);
        });
        data
    }
}

impl EventHandler<PlayerRespawnEvent> for OnModern {
    fn handle(&self, server: Server, data: EventData<PlayerRespawnEvent>) -> EventData<PlayerRespawnEvent> {
        let id = uuid::to_string(data.player.get_id());
        with_state(&server, None, |st, _| st.engine.modern_respawn(&id));
        data
    }
}

impl EventHandler<PlayerTransferEvent> for OnModern {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<PlayerTransferEvent>,
    ) -> EventData<PlayerTransferEvent> {
        let player = player_ref(&data.player);
        let cancelled = with_state(&server, None, |st, host| {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine.player_transfer(player, &data.host, data.port, &mut th)
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

impl EventHandler<PacketReceivedEvent> for OnModern {
    fn handle(&self, server: Server, data: EventData<PacketReceivedEvent>) -> EventData<PacketReceivedEvent> {
        // The server does not decode this packet for plugins, so the bytes are read
        // here. They are in the current version's format for every client.
        if data.packet_id == COOKIE_RESPONSE
            && let Some((key, value)) = wire::cookie_response(&data.raw_payload)
        {
            let player = player_ref(&data.player);
            with_state(&server, None, |st, host| {
                let mut th = TickHost {
                    inner: host,
                    hs: &mut st.hs,
                };
                st.engine.cookie_response(player, key, value, &mut th);
            });
        }
        data
    }
}

/// Which of the events below got a listener at load.
static TRANSFER_HEARD: AtomicBool = AtomicBool::new(false);
static COOKIE_HEARD: AtomicBool = AtomicBool::new(false);

/// Events a script uses that need a restart: added by `/carve reload`.
pub(crate) fn missing_listeners(table: &carve_core::engine::ScriptTable) -> Vec<&'static str> {
    [
        (ModernEv::Transfer, &TRANSFER_HEARD),
        (ModernEv::Cookie, &COOKIE_HEARD),
    ]
    .into_iter()
    .filter(|(e, heard)| table.has_event(EventKind::Modern(*e)) && !heard.load(Ordering::Relaxed))
    .map(|(e, _)| e.name())
    .collect()
}

/// Listen to the events this module needs. Transfer and packet events only
/// when a script uses them (every packet of a player passes the last one).
pub(crate) fn register(context: &Context, table: &carve_core::engine::ScriptTable) {
    let mut results = vec![
        context
            .register_event_handler::<PlayerJoinEvent, _>(OnModern, EventPriority::Low, false)
            .map(drop),
        context
            .register_event_handler::<PlayerRespawnEvent, _>(OnModern, EventPriority::Lowest, false)
            .map(drop),
    ];
    if table.has_event(EventKind::Modern(ModernEv::Transfer)) {
        TRANSFER_HEARD.store(true, Ordering::Relaxed);
        results.push(
            context
                .register_event_handler::<PlayerTransferEvent, _>(OnModern, EventPriority::Normal, true)
                .map(drop),
        );
    }
    if table.has_event(EventKind::Modern(ModernEv::Cookie)) {
        COOKIE_HEARD.store(true, Ordering::Relaxed);
        results.push(
            context
                .register_event_handler::<PacketReceivedEvent, _>(OnModern, EventPriority::Lowest, false)
                .map(drop),
        );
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
