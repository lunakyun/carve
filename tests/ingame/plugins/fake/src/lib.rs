//! One crate, built once per name (`FAKE_PLUGIN_NAME`). It logs every message
//! it gets and answers like the plugin of that name.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use pumpkin_plugin_api::ipc::send_ipc_message;
use pumpkin_plugin_api::logging::{LogLevel, log};
use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, register_plugin};
use serde_json::{Value as Json, json};

const NAME: &str = env!("FAKE_PLUGIN_NAME");

/// PumpkinPIE: registered namespaces. Holograms: name -> lines. Skins: uuid ->
/// identifier. PumboAuth: uuids that logged in.
static NAMES: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static STORE: Mutex<BTreeMap<String, Json>> = Mutex::new(BTreeMap::new());

fn say(line: &str) {
    log(LogLevel::Info, &format!("[fake {NAME}] {line}"));
}

/// Call back into Carve from inside a handler: stops the server for good if
/// Carve is still waiting for this plugin.
async fn call_carve() {
    let reply = send_ipc_message("carve".to_string(), b"carve:parse\n\nback".to_vec()).await;
    let ok = matches!(&reply, Ok(Ok(r)) if r == b"back");
    say(&format!("called Carve back: {ok}"));
}

/// Replace `%ns_name%` of registered namespaces by asking their owner.
async fn fill(text: &str, viewer: &str) -> Json {
    let mut out = String::new();
    let mut unresolved = Vec::new();
    for (i, part) in text.split('%').enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
            continue;
        }
        let (ns, name) = part.split_once('_').unwrap_or((part, ""));
        let ns = ns.to_ascii_lowercase();
        let known = NAMES.lock().is_ok_and(|n| n.contains(&ns));
        let value = if part == "fake_rank" {
            Some(format!("Admin({viewer})"))
        } else if known {
            let request = json!({"op": "on_request", "namespace": ns, "id": part,
                "name": name.to_ascii_lowercase(), "viewer": viewer, "argument": null});
            let reply = send_ipc_message("carve".to_string(), request.to_string().into_bytes()).await;
            let body: Option<Json> = match reply {
                Ok(Ok(bytes)) => serde_json::from_slice(&bytes).ok(),
                other => {
                    say(&format!("on_request failed: {other:?}"));
                    None
                }
            };
            body.and_then(|b| b.pointer("/on_request/value")?.as_str().map(str::to_string))
        } else {
            None
        };
        match value {
            Some(v) => out.push_str(&v),
            None => {
                unresolved.push(part.to_string());
                out.push('%');
                out.push_str(part);
                out.push('%');
            }
        }
    }
    json!({"ok": true, "resolved": {"text": out, "unresolved": unresolved}})
}

async fn answer(m: &Json) -> Json {
    let text = |k: &str| m.get(k).and_then(Json::as_str).unwrap_or_default().to_string();
    let op = text("op");
    let uuid = text("uuid");
    match (NAME, op.as_str()) {
        // Not part of any protocol: the test's way to steer the stand-in.
        (_, "fake_forget") => {
            if let Ok(mut n) = NAMES.lock() {
                n.clear();
            }
            json!({"ok": true})
        }
        // Asks Carve something before it answers.
        (_, "fake_callback") => {
            call_carve().await;
            json!({"ok": true})
        }
        (_, "fake_login") => {
            if let Ok(mut n) = NAMES.lock() {
                n.insert(uuid);
            }
            json!({"ok": true})
        }
        ("PumpkinPIE", "register_expansion") => {
            if let Ok(mut n) = NAMES.lock() {
                n.insert(text("namespace"));
            }
            json!({"ok": true, "registered_expansion": {"namespace": text("namespace")}})
        }
        ("PumpkinPIE", "unregister_expansion") => {
            if let Ok(mut n) = NAMES.lock() {
                n.clear();
            }
            json!({"ok": true, "unregistered": {"namespaces": []}})
        }
        ("PumpkinPIE", "get_registered_placeholders") => {
            let list: Vec<Json> = NAMES
                .lock()
                .map(|n| n.iter().map(|ns| json!({"id": ns, "namespace": ns})).collect())
                .unwrap_or_default();
            json!({"ok": true, "registered": {"placeholders": list}})
        }
        ("PumpkinPIE", "set_placeholders") => fill(&text("text"), &text("viewer")).await,
        // Asked by the test: resolve a line the way another plugin would.
        ("PumpkinPIE", "fake_resolve") => {
            let reply = fill(&text("text"), &text("viewer")).await;
            say(&format!(
                "resolved: {}",
                reply.pointer("/resolved/text").unwrap_or(&Json::Null)
            ));
            json!({"ok": true})
        }
        ("pumboperms", "hello") => json!({"ok": true, "plugin": "PumboPerms", "protocol": 1}),
        ("pumboperms", "info") => json!({"ok": true, "name": "", "rank": "admin",
            "rank_display": "Admin", "prefix": "[Fake] ", "suffix": " *",
            "groups": ["admin", "default"], "meta": {}, "weight": 10}),
        ("SimpleHolograms", "get") => {
            let found = STORE.lock().ok().and_then(|s| s.get(&text("name")).cloned());
            match found {
                Some(lines) => json!({"ok": true, "exists": true, "name": text("name"), "lines": lines}),
                None => json!({"ok": true, "exists": false}),
            }
        }
        ("SimpleHolograms", "upsert") => {
            call_carve().await;
            if let Ok(mut s) = STORE.lock() {
                let lines = m.get("lines").cloned();
                let old = s.get(&text("name")).cloned();
                s.insert(text("name"), lines.or(old).unwrap_or_else(|| json!([])));
            }
            json!({"ok": true, "name": text("name")})
        }
        ("SimpleHolograms", "remove") => {
            if let Ok(mut s) = STORE.lock() {
                s.remove(&text("name"));
            }
            json!({"ok": true})
        }
        ("PumpkinSkins", "get_skin_id_of_player") => {
            let skin = STORE.lock().ok().and_then(|s| s.get(&uuid).cloned());
            json!({"ok": true, "skin": skin})
        }
        ("PumpkinSkins", "set_skin_id_of_player") => {
            if let (Ok(mut s), Some(skin)) = (STORE.lock(), m.get("skin")) {
                s.insert(uuid, skin.clone());
            }
            json!({"ok": true})
        }
        ("PumpkinSkins", "remove_skin_id_of_player") => {
            if let Ok(mut s) = STORE.lock() {
                s.remove(&uuid);
            }
            json!({"ok": true})
        }
        ("PumpkinSkins", "get_skin_data_by_identifier") => {
            json!({"ok": true, "property": {"value": "v", "signature": "s"}})
        }
        ("PumpkinSkins", "apply_skin") => {
            call_carve().await;
            json!({"ok": true, "queued": true, "pending": true})
        }
        ("pumboauth", "holding") => {
            let free = NAMES.lock().is_ok_and(|n| n.contains(&uuid));
            json!({"ok": true, "state": if free { "free" } else { "holding" }})
        }
        (_, "ping") => json!({"ok": true}),
        _ => json!({"ok": false, "error": "unsupported op"}),
    }
}

struct Fake;

impl Plugin for Fake {
    fn new() -> Self {
        Fake
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: NAME.into(),
            version: "0.0.0".into(),
            authors: vec!["Carve tests".into()],
            description: "Stand-in for a plugin Carve talks to".into(),
            dependencies: vec![],
            permissions: vec![],
        }
    }

    async fn on_load(&self, _context: Context) -> Result<(), String> {
        say("loaded");
        Ok(())
    }

    async fn handle_ipc_message(&self, sender: String, message: Vec<u8>) -> Result<Vec<u8>, String> {
        let raw = String::from_utf8_lossy(&message).into_owned();
        say(&format!("from {sender}: {raw}"));
        // The plugin check of `plugin "x" is loaded`.
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        match serde_json::from_str::<Json>(&raw) {
            Ok(m) => Ok(answer(&m).await.to_string().into_bytes()),
            Err(_) => Ok(format!("echo {raw}").into_bytes()),
        }
    }
}

register_plugin!(Fake);
