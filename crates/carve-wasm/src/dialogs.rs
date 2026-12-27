//! Host side of `carve_core::dialogs`: the show dialog packet, clearing, and
//! the click and quit events.

use carve_core::PlayerRef;
use pumpkin_plugin_api::deferred::{defer, has_deferred};
use pumpkin_plugin_api::events::{DialogClickActionEvent, EventData, EventHandler, PlayerLeaveEvent};
use pumpkin_plugin_api::{JavaMinecraftVersion, Server};

use super::{TickHost, WasmHost, player_ref, uuid, with_state};

/// The id of the clientbound play `show_dialog` packet by client version.
/// Source: `pumpkin_data::packet::clientbound::play::SHOW_DIALOG` of Pumpkin
/// 0.3.1, which accepts 26.4.1 clients (the plugin API calls them `v-26-4`).
/// A wrong id disconnects the player, so a version that is not listed gets
/// nothing.
fn show_dialog_id(version: JavaMinecraftVersion) -> Option<i32> {
    match version {
        JavaMinecraftVersion::V264 => Some(144),
        _ => None,
    }
}

impl WasmHost<'_> {
    pub(crate) fn show_dialog_impl(&mut self, p: &PlayerRef, nbt: &[u8]) -> Result<(), String> {
        let Some(player) = self.own_player(p) else {
            return Err(format!("no dialog: {} is not online", p.name));
        };
        let Some(java) = player.as_java() else {
            return Err(format!("no dialog: {} plays Bedrock Edition", p.name));
        };
        let Some(id) = show_dialog_id(java.get_version()) else {
            return Err(format!(
                "no dialog: the client version of {} is not supported",
                p.name
            ));
        };
        // `0` says the dialog is written here, not named from the registry.
        let mut payload = Vec::with_capacity(nbt.len() + 1);
        payload.push(0);
        payload.extend_from_slice(nbt);
        // Queued calls run first, so a queued close can't remove this dialog.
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

    pub(crate) fn clear_dialog(&mut self, p: &PlayerRef) {
        // Clearing fires an event, so it runs as a queued call.
        if let Some(player) = self.own_player(p) {
            defer(move || async move {
                if let Some(java) = player.as_java() {
                    java.clear_dialog();
                }
            });
        }
    }
}

pub(crate) struct OnDialogClick;

impl EventHandler<DialogClickActionEvent> for OnDialogClick {
    fn handle(
        &self,
        server: Server,
        mut data: EventData<DialogClickActionEvent>,
    ) -> EventData<DialogClickActionEvent> {
        let player = player_ref(&data.player);
        let cancelled = with_state(&server, None, |st, host| {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine
                .dialog_click(player, &data.id, data.payload.as_deref(), &mut th)
        });
        if cancelled == Some(true) {
            data.cancelled = true;
        }
        data
    }
}

/// Forget the dialog of a player who leaves, with or without an `on quit`.
pub(crate) struct OnLeave;

impl EventHandler<PlayerLeaveEvent> for OnLeave {
    fn handle(&self, server: Server, data: EventData<PlayerLeaveEvent>) -> EventData<PlayerLeaveEvent> {
        let id = uuid::to_string(data.player.get_id());
        let _ = with_state(&server, None, |st, _| st.engine.dialog_forget(&id));
        data
    }
}
