//! Raw packets: the ids by client version and sending in order.
//!
//! The ids are `pumpkin_data::packet::clientbound::play` of Pumpkin 0.3.1,
//! which accepts 26.4.1 clients (the plugin API calls them `v-26-4`). A wrong
//! id disconnects the player, so a version that is not listed, and Bedrock,
//! get nothing.

use pumpkin_plugin_api::deferred::{defer, has_deferred};
use pumpkin_plugin_api::{JavaMinecraftVersion, Player};

use super::WasmHost;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Raw {
    ShowDialog,
    Waypoint,
    EntityData,
    StoreCookie,
    CookieRequest,
    SystemChat,
    HeldSlot,
    Sound,
    SoundEntity,
}

fn packet_id(version: JavaMinecraftVersion, packet: Raw) -> Option<i32> {
    match version {
        JavaMinecraftVersion::V264 => Some(match packet {
            Raw::ShowDialog => 144,
            Raw::Waypoint => 142,
            Raw::EntityData => 102,
            Raw::StoreCookie => 123,
            Raw::CookieRequest => 22,
            Raw::SystemChat => 125,
            Raw::HeldSlot => 108,
            Raw::Sound => 120,
            Raw::SoundEntity => 119,
        }),
        _ => None,
    }
}

impl WasmHost<'_> {
    /// Send `payload` as `packet`. `Err` says why this player can't get it.
    pub(crate) fn send_raw(
        &mut self,
        player: Player,
        packet: Raw,
        payload: Vec<u8>,
    ) -> Result<(), &'static str> {
        let Some(java) = player.as_java() else {
            return Err("plays Bedrock Edition");
        };
        let Some(id) = packet_id(java.get_version(), packet) else {
            return Err("has a client version that is not supported");
        };
        // Queued calls run first, so a queued call can't undo this packet.
        if has_deferred() || !self.deferred.is_empty() {
            drop(java);
            defer(move || async move {
                if let Some(java) = player.as_java() {
                    java.send_raw_packet(id, &payload);
                }
            });
        } else {
            java.send_raw_packet(id, &payload);
        }
        Ok(())
    }
}
