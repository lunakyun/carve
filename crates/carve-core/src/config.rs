//! Carve's settings file, `config.sk` in the data folder. The setting names
//! are Skript's: one `name: value` per line, `#` starts a comment.

/// The file written on the first start.
pub const DEFAULT: &str = "\
# Carve settings. Reload them with /carve reload.

# Effect commands: a chat message that starts with the token runs as one
# line of code, for example: !give player diamond
# The player needs the permission carve.effectcommands.
enable effect commands: false
effect command token: !
# Also let server operators use them, without the permission.
allow ops to use effect commands: false

# Where script balances are kept:
#   carve   Carve's own economy (saved by Carve)
#   pvault  the PVault plugin
#   auto    PVault when it is installed, else Carve's own
economy: carve
";

use crate::pvault::EcoMode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub effect_commands: bool,
    pub effect_token: String,
    pub ops_effect_commands: bool,
    pub economy: EcoMode,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            effect_commands: false,
            effect_token: "!".into(),
            ops_effect_commands: false,
            economy: EcoMode::Carve,
        }
    }
}

impl Config {
    /// Read the file's text. A line that can't be used keeps the default and
    /// is reported.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let mut c = Config::default();
        let mut warnings = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut bad = |why: &str| warnings.push(format!("config.sk line {}: {why}", n + 1));
            let Some((key, value)) = line.split_once(':') else {
                bad("expected 'name: value'");
                continue;
            };
            let value = value.split(" #").next().unwrap_or_default().trim();
            let value = value.trim_matches(['"', '\'']);
            let flag = match value.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Some(true),
                "false" | "no" | "off" => Some(false),
                _ => None,
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "enable effect commands" => match flag {
                    Some(b) => c.effect_commands = b,
                    None => bad("use true or false"),
                },
                "allow ops to use effect commands" => match flag {
                    Some(b) => c.ops_effect_commands = b,
                    None => bad("use true or false"),
                },
                "effect command token" => {
                    // `/` would never arrive: the client sends it as a command.
                    if value.is_empty() || value.starts_with('/') {
                        bad("the token can't be empty or start with '/'");
                    } else {
                        c.effect_token = value.to_string();
                    }
                }
                "economy" => match value.to_ascii_lowercase().as_str() {
                    "carve" => c.economy = EcoMode::Carve,
                    "pvault" => c.economy = EcoMode::PVault,
                    "auto" => c.economy = EcoMode::Auto,
                    _ => bad("use carve, pvault or auto"),
                },
                other => bad(&format!("unknown setting '{other}'")),
            }
        }
        (c, warnings)
    }

    /// The code of a chat message that is an effect command, if it is one.
    /// The caller still has to check who sent it.
    pub fn effect_line<'a>(&self, message: &'a str) -> Option<&'a str> {
        if !self.effect_commands {
            return None;
        }
        let line = message.strip_prefix(&self.effect_token)?.trim();
        // `!!!` and a lone token are just chat.
        (!line.is_empty() && !line.starts_with(&self.effect_token)).then_some(line)
    }
}
