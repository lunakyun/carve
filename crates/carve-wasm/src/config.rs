//! `config.yml` in Carve's data folder.

use carve_core::engine::Engine;
use carve_core::pvault::{EcoMode, parse_config};
use pumpkin_plugin_api::logging::LogLevel as Level;

const DEFAULT: &str = "# Carve settings. Read at start and on /carve reload.

# Where script balances are kept:
#   carve   Carve's own economy (saved by Carve)
#   pvault  the PVault plugin
#   auto    PVault when it is installed, else Carve's own
economy: carve
";

/// Read the settings, writing the file first if there is none.
pub fn apply(data_dir: &str, engine: &mut Engine) {
    let path = format!("{data_dir}/config.yml");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Err(e) = std::fs::write(&path, DEFAULT) {
                crate::plog(Level::Warn, &format!("can't write {path}: {e}"));
            }
            String::new()
        }
        Err(e) => {
            crate::plog(Level::Warn, &format!("can't read {path}: {e}"));
            return;
        }
    };
    match parse_config(&text) {
        // Set only on a change, so a reload keeps what is known of PVault.
        Ok(mode) if mode != engine.economy_mode() => {
            engine.set_economy_mode(mode);
            if mode != EcoMode::Carve {
                crate::plog(Level::Info, "economy: balances come from PVault (config.yml)");
            }
        }
        Ok(_) => {}
        Err(e) => crate::plog(
            Level::Error,
            &format!("config.yml: {e}; the setting is unchanged"),
        ),
    }
}
