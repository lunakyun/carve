//! Requests to the PVault plugin over IPC.
//!
//! The call waits for the reply: PVault only reads and writes its own database
//! while it answers, and fires no events that could lead back into Carve.

use pumpkin_plugin_api::deferred::wait_for;
use pumpkin_plugin_api::ipc::send_ipc_message;

pub fn call(request: &[u8]) -> Result<Vec<u8>, String> {
    match wait_for(send_ipc_message("PVault".to_string(), request.to_vec())) {
        Err(()) => Err(carve_core::pvault::NOT_LOADED.into()),
        Ok(Err(e)) if e.starts_with("Wasm plugin store driver") => {
            Err("PVault crashed (see the server log); restart the server to use it again".into())
        }
        Ok(Err(e)) => Err(format!("PVault: {e}")),
        Ok(Ok(bytes)) => Ok(bytes),
    }
}
