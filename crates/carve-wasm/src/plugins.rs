//! Carrying messages to the plugins of `carve_core::plugins`.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use carve_core::PluginError;
use pumpkin_plugin_api::deferred::{defer, wait_at_most};
use pumpkin_plugin_api::ipc::send_ipc_message;
use pumpkin_plugin_api::logging::LogLevel;

use crate::{WasmHost, plog};

/// How long a script line waits for another plugin.
const ANSWER_MS: u64 = 500;

/// Script lines whose queued message already failed once.
static WARNED: Mutex<BTreeSet<(Arc<str>, usize, String)>> = Mutex::new(BTreeSet::new());

/// How often `prefixes: auto` looks for PumboPerms again.
pub(crate) const CHECK_AFFIXES_TICKS: u64 = 100;

/// Whether chat shows Carve's own prefixes (not so when PumboPerms has them).
static CARVE_AFFIXES: AtomicBool = AtomicBool::new(true);

pub(crate) fn carve_affixes() -> bool {
    CARVE_AFFIXES.load(Ordering::Relaxed)
}

pub(crate) fn set_carve_affixes(on: bool) {
    CARVE_AFFIXES.store(on, Ordering::Relaxed);
}

/// Forget the warnings: the scripts were loaded again.
pub(crate) fn forget_warnings() {
    if let Ok(mut w) = WARNED.lock() {
        w.clear();
    }
}

fn answer(r: Result<Result<Vec<u8>, String>, ()>) -> Result<Vec<u8>, PluginError> {
    match r {
        Err(()) => Err(PluginError::NotLoaded),
        Ok(Err(e)) if e.starts_with("Wasm plugin store driver") => Err(PluginError::Refused(
            "the plugin crashed (see the server log); restart the server to use it again".into(),
        )),
        Ok(Err(e)) => Err(PluginError::Refused(carve_core::addons::clean_error(&e))),
        Ok(Ok(bytes)) => Ok(bytes),
    }
}

impl WasmHost<'_> {
    pub(crate) fn plugin_message_now(
        &mut self,
        plugin: &str,
        message: &[u8],
    ) -> Result<Vec<u8>, PluginError> {
        // While Carve waits, nothing can enter it. A plugin that asks Carve
        // something before it answers would stop the server, so the wait ends.
        wait_at_most(ANSWER_MS, send_ipc_message(plugin.to_string(), message.to_vec()))
            .map_or(Err(PluginError::NoAnswer), answer)
    }

    pub(crate) fn plugin_message_later(&mut self, plugin: &str, message: Vec<u8>) {
        let plugin = plugin.to_string();
        let origin = self.origin.clone();
        defer(move || async move {
            let reply = answer(send_ipc_message(plugin.clone(), message).await);
            let why = match reply {
                Err(PluginError::NotLoaded) => format!("the plugin {plugin} is not loaded"),
                Err(PluginError::NoAnswer) => format!("{plugin} did not answer"),
                Err(PluginError::Refused(why)) => format!("{plugin}: {why}"),
                // Plugins that answer in JSON say so when they refuse.
                Ok(bytes) => match carve_core::plugins::refusal(&bytes) {
                    Some(why) => format!("{plugin}: {why}"),
                    None => return,
                },
            };
            let (file, line) = origin.unwrap_or_else(|| (Arc::from("?"), 0));
            let new = WARNED
                .lock()
                .is_ok_and(|mut w| w.len() < 4096 && w.insert((file.clone(), line, plugin)));
            if new {
                plog(LogLevel::Warn, &format!("{file}:{line}: {why}"));
            }
        });
    }
}
