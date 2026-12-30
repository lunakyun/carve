//! Host side of `carve_core::dialogs`: the show dialog packet, clearing, and
//! the click and quit events.

use carve_core::PlayerRef;
use carve_core::bedrock::{BedrockForm, FormElement};
use pumpkin_plugin_api::Server;
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::events::{
    BedrockFormResponseEvent, DialogClickActionEvent, EventData, EventHandler, PlayerLeaveEvent,
};
use pumpkin_plugin_api::forms::{CustomFormBuilder, ModalFormBuilder, SimpleFormBuilder};

use super::raw::Raw;
use super::{TickHost, WasmHost, player_ref, uuid, with_state};

impl WasmHost<'_> {
    pub(crate) fn show_dialog_impl(&mut self, p: &PlayerRef, nbt: &[u8]) -> Result<(), String> {
        let Some(player) = self.own_player(p) else {
            return Err(format!("no dialog: {} is not online", p.name));
        };
        // `0` says the dialog is written here, not named from the registry.
        let mut payload = Vec::with_capacity(nbt.len() + 1);
        payload.push(0);
        payload.extend_from_slice(nbt);
        self.send_raw(player, Raw::ShowDialog, payload)
            .map_err(|why| format!("no dialog: {} {why}", p.name))
    }

    pub(crate) fn show_bedrock_form_impl(
        &mut self,
        p: &PlayerRef,
        form: &BedrockForm,
    ) -> Result<u32, String> {
        let gone = || format!("no dialog: {} is not online", p.name);
        let bedrock = self.own_player(p).and_then(|p| p.as_bedrock()).ok_or_else(gone)?;
        let t = |s: &str| super::text(s);
        let form = match form {
            BedrockForm::Simple {
                title,
                content,
                buttons,
            } => buttons
                .iter()
                .fold(SimpleFormBuilder::new(t(title), t(content)), |f, b| {
                    f.button(t(b), None)
                })
                .build(),
            BedrockForm::Modal {
                title,
                content,
                button1,
                button2,
            } => ModalFormBuilder::new(t(title), t(content))
                .button1(t(button1))
                .button2(t(button2))
                .build(),
            BedrockForm::Custom { title, elements } => elements
                .iter()
                .fold(CustomFormBuilder::new(t(title)), |f, e| match e {
                    FormElement::Label(s) => f.label(t(s)),
                    FormElement::Toggle(s, on) => f.toggle(t(s), *on),
                    FormElement::Slider(s, min, max, step, start) => {
                        f.slider(t(s), *min as f32, *max as f32, *step as f32, *start as f32)
                    }
                    FormElement::Dropdown(s, options) => f.dropdown(t(s), options.clone(), 0),
                    FormElement::Input(s, start) => f.input(t(s), "", start.as_str()),
                })
                .build(),
        };
        // Sending a form fires no events, and the id is needed now.
        Ok(bedrock.open_form(form))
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

pub(crate) struct OnFormResponse;

impl EventHandler<BedrockFormResponseEvent> for OnFormResponse {
    fn handle(
        &self,
        server: Server,
        data: EventData<BedrockFormResponseEvent>,
    ) -> EventData<BedrockFormResponseEvent> {
        let player = player_ref(&data.player);
        let _ = with_state(&server, None, |st, host| {
            let mut th = TickHost {
                inner: host,
                hs: &mut st.hs,
            };
            st.engine
                .form_response(player, data.form_id, data.response_data.as_deref(), &mut th)
        });
        data
    }
}

/// Forget the dialog of a player who leaves, with or without an `on quit`.
pub(crate) struct OnLeave;

impl EventHandler<PlayerLeaveEvent> for OnLeave {
    fn handle(&self, server: Server, data: EventData<PlayerLeaveEvent>) -> EventData<PlayerLeaveEvent> {
        let id = uuid::to_string(data.player.get_id());
        crate::windows::forget(&id);
        let _ = with_state(&server, None, |st, _| {
            st.engine.dialog_forget(&id);
            st.engine.modern_quit(&id);
        });
        data
    }
}
