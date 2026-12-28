//! Carrying messages between Carve and its addons, and the reloads and
//! start-up checks their registrations need.
//!
//! A blocking call keeps Carve busy: nothing can enter it until the addon
//! answers. So effects are queued and awaited (the addon may then fire events
//! or call Carve), and only expressions and conditions block.

use std::collections::BTreeMap;
use std::sync::Mutex;

use carve_core::addons::{Registry, clean_error};
use carve_core::{AddonStart, Engine, LogLevel};
use pumpkin_plugin_api::deferred::{defer, wait_for};
use pumpkin_plugin_api::ipc::send_ipc_message;
use pumpkin_plugin_api::logging::LogLevel as ApiLevel;

use crate::{State, WasmHost, plog};

const FILE: &str = "addons.json";
/// Calls into one addon that may run inside each other.
const MAX_NESTED: u8 = 4;
/// Replies kept for runs that have not resumed yet.
const MAX_REPLIES: usize = 1024;
/// Ticks after a change before the scripts reload, so addons that start
/// together share one reload.
const RELOAD_DELAY: u64 = 20;
/// Ticks after the start by which a saved addon must have said hello.
const MISSING_AFTER: u64 = 200;

type Reply = Result<Vec<u8>, String>;

/// Calls running now, by addon.
static BUSY: Mutex<BTreeMap<String, u8>> = Mutex::new(BTreeMap::new());
/// Replies of queued calls, by ticket.
static REPLIES: Mutex<(u64, BTreeMap<u64, Reply>)> = Mutex::new((0, BTreeMap::new()));

/// Counts a call into `addon` until dropped.
struct InCall(String);

impl InCall {
    fn enter(addon: &str) -> Result<InCall, String> {
        let mut busy = BUSY.lock().map_err(|_| "addon calls are broken".to_string())?;
        let n = busy.entry(addon.to_string()).or_insert(0);
        if *n >= MAX_NESTED {
            return Err(format!(
                "addon {addon} is busy: {MAX_NESTED} calls from Carve are already inside each other (does its effect start itself again?)"
            ));
        }
        *n += 1;
        Ok(InCall(addon.to_string()))
    }
}

impl Drop for InCall {
    fn drop(&mut self) {
        if let Ok(mut busy) = BUSY.lock()
            && let Some(n) = busy.get_mut(&self.0)
        {
            *n = n.saturating_sub(1);
        }
    }
}

fn answer(addon: &str, r: Result<Result<Vec<u8>, String>, ()>) -> Reply {
    match r {
        Err(()) => Err(format!("addon {addon} is not loaded")),
        Ok(Err(e)) if e.starts_with("Wasm plugin store driver") => Err(format!(
            "addon {addon} crashed (see the server log); restart the server to use it again"
        )),
        Ok(Err(e)) => Err(format!("addon {addon}: {}", clean_error(&e))),
        Ok(Ok(bytes)) => Ok(bytes),
    }
}

impl WasmHost<'_> {
    pub(crate) fn addon_call_now(&mut self, addon: &str, message: &[u8]) -> Reply {
        let _call = InCall::enter(addon)?;
        answer(
            addon,
            wait_for(send_ipc_message(addon.to_string(), message.to_vec())),
        )
    }

    pub(crate) fn addon_queue(&mut self, addon: &str, message: Vec<u8>, can_wait: bool) -> AddonStart {
        let ticket = match REPLIES.lock() {
            Ok(mut r) => {
                r.0 += 1;
                r.0
            }
            Err(_) => return AddonStart::Done(Err("addon calls are broken".into())),
        };
        let addon = addon.to_string();
        let origin = self.origin.clone();
        defer(move || async move {
            let reply = match InCall::enter(&addon) {
                Ok(_call) => answer(&addon, send_ipc_message(addon.clone(), message).await),
                Err(e) => Err(e),
            };
            if can_wait {
                if let Ok(mut r) = REPLIES.lock() {
                    // Runs that were dropped never ask: the oldest goes first.
                    while r.1.len() >= MAX_REPLIES {
                        r.1.pop_first();
                    }
                    r.1.insert(ticket, reply);
                }
            } else if let Err(e) = reply {
                let at = origin.map_or(String::new(), |(f, l)| format!("{f}:{l}: "));
                plog(ApiLevel::Error, &format!("{at}{e}"));
            }
        });
        AddonStart::Pending(ticket)
    }
}

pub(crate) fn take_reply(ticket: u64) -> Option<Reply> {
    REPLIES.lock().ok()?.1.remove(&ticket)
}

/// The registrations saved by an earlier run.
pub(crate) fn load(data_dir: &str) -> Registry {
    let Ok(text) = std::fs::read_to_string(format!("{data_dir}/{FILE}")) else {
        return Registry::default();
    };
    let (reg, problems) = Registry::load(&text);
    for p in problems {
        plog(ApiLevel::Warn, &p);
    }
    reg
}

pub(crate) fn save(data_dir: &str, engine: &Engine) {
    let path = format!("{data_dir}/{FILE}");
    let new = format!("{path}.new");
    let done = std::fs::write(&new, engine.addons.save()).and_then(|()| std::fs::rename(&new, &path));
    if let Err(e) = done {
        plog(ApiLevel::Error, &format!("could not save {path}: {e}"));
    }
}

/// A JSON message from another plugin.
pub(crate) fn message(st: &mut State, host: &mut WasmHost<'_>, sender: &str, bytes: &[u8]) -> Reply {
    let mut th = crate::TickHost {
        inner: host,
        hs: &mut st.hs,
    };
    let out = st.engine.addon_message(sender, bytes, &mut th)?;
    for (level, line) in &out.log {
        plog(
            match level {
                LogLevel::Error => ApiLevel::Error,
                LogLevel::Warn => ApiLevel::Warn,
                _ => ApiLevel::Info,
            },
            line,
        );
    }
    if out.reload {
        st.addon_reload_at = Some(st.hs.tick + RELOAD_DELAY);
        save(&st.data_dir, &st.engine);
    }
    Ok(out.reply)
}

/// Run from the tick. True when it is time to reload the scripts.
pub(crate) fn tick(st: &mut State) -> bool {
    if st.hs.tick == MISSING_AFTER {
        let missing = st.engine.addons.forget_missing();
        for name in &missing {
            let users = st.engine.addon_users(name);
            let users = if users.is_empty() {
                "no script uses it".to_string()
            } else {
                format!("used by {}", users.join(", "))
            };
            plog(
                ApiLevel::Warn,
                &format!("addon {name} did not show up and is forgotten ({users})"),
            );
        }
        if !missing.is_empty() {
            save(&st.data_dir, &st.engine);
        }
    }
    if st.addon_reload_at.is_some_and(|at| st.hs.tick >= at) {
        st.addon_reload_at = None;
        return true;
    }
    false
}
