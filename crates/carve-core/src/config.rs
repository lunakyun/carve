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

# Where player prefixes and suffixes come from:
#   carve       set by scripts, saved by Carve
#   pumboperms  the PumboPerms plugin (scripts can only read them: use /pp)
#   auto        PumboPerms when it is installed, else Carve's own
prefixes: carve

# Players with carve:admin also get script errors in chat (the console always
# gets them all).
send errors to ops: true

# The most decimals numbers show in text (0 to 10). Math and saved variables
# keep every decimal.
number accuracy: 4

# How dates show without 'formatted as'. Java-style letters, such as
# dd/MM/yyyy HH:mm, or default for yyyy-MM-dd HH:mm:ss.
date format: default

# %player% inside a variable name writes the player's UUID instead of the
# name. Old variables are not renamed by themselves: see /carve uuids.
use player UUIDs in variable names: false
";

use crate::plugins::perms::PrefixMode;
use crate::pvault::EcoMode;
use crate::time_dates::DEFAULT_FORMAT;
use crate::value::DEFAULT_ACCURACY;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub effect_commands: bool,
    pub effect_token: String,
    pub ops_effect_commands: bool,
    pub economy: EcoMode,
    pub prefixes: PrefixMode,
    pub errors_to_ops: bool,
    pub number_accuracy: u8,
    pub date_format: String,
    pub uuid_names: bool,
    /// Every `name: value` line, for `the skript config`.
    pub nodes: Vec<(String, String)>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            effect_commands: false,
            effect_token: "!".into(),
            ops_effect_commands: false,
            economy: EcoMode::Carve,
            prefixes: PrefixMode::Carve,
            errors_to_ops: true,
            number_accuracy: DEFAULT_ACCURACY,
            date_format: DEFAULT_FORMAT.into(),
            uuid_names: false,
            nodes: crate::config_nodes::settings(DEFAULT),
        }
    }
}

impl Config {
    /// Read the file's text. A line that can't be used keeps the default and
    /// is reported.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let mut c = Config {
            nodes: crate::config_nodes::settings(text),
            ..Config::default()
        };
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
            let raw = value;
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
                "prefixes" => match value.to_ascii_lowercase().as_str() {
                    "carve" => c.prefixes = PrefixMode::Carve,
                    "pumboperms" => c.prefixes = PrefixMode::PumboPerms,
                    "auto" => c.prefixes = PrefixMode::Auto,
                    _ => bad("use carve, pumboperms or auto"),
                },
                "send errors to ops" => match flag {
                    Some(b) => c.errors_to_ops = b,
                    None => bad("use true or false"),
                },
                "use player uuids in variable names" => match flag {
                    Some(b) => c.uuid_names = b,
                    None => bad("use true or false"),
                },
                "number accuracy" => match value.parse::<u8>() {
                    Ok(n) if n <= 10 => c.number_accuracy = n,
                    _ => bad("use a whole number from 0 to 10"),
                },
                "date format" => {
                    // Quotes can be part of a pattern, so only `"` around all of it go.
                    let raw = raw
                        .strip_prefix('"')
                        .and_then(|r| r.strip_suffix('"'))
                        .unwrap_or(raw);
                    if raw.eq_ignore_ascii_case("default") {
                        c.date_format = DEFAULT_FORMAT.into();
                    } else if crate::time_dates::is_pattern(raw) {
                        c.date_format = raw.into();
                    } else {
                        bad("not a date pattern (letters y M d H h m s S a E, other text in 'quotes')");
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;
    use crate::value::Value;

    #[test]
    fn default_file_is_the_default() {
        assert_eq!(Config::parse(DEFAULT), (Config::default(), Vec::new()));
    }

    #[test]
    fn display_and_error_settings() {
        let (c, w) =
            Config::parse("send errors to ops: false\nnumber accuracy: 1\ndate format: dd/MM 'at' HH");
        assert!(w.is_empty(), "{w:?}");
        assert!(!c.errors_to_ops);
        assert_eq!((c.number_accuracy, c.date_format.as_str()), (1, "dd/MM 'at' HH"));
    }

    #[test]
    fn bad_values_warn_and_keep_the_default() {
        let (c, w) = Config::parse(
            "send errors to ops: maybe\nnumber accuracy: 11\nnumber accuracy: -1\ndate format: qq\ndate format: 'open",
        );
        // Every setting is the default; the nodes still hold what the file says.
        let nodes = c.nodes.clone();
        assert_eq!(
            c,
            Config {
                nodes,
                ..Config::default()
            }
        );
        assert_eq!(w.len(), 5, "{w:?}");
        assert!(w[3].starts_with("config.sk line 4:"), "{w:?}");
    }

    #[test]
    fn applying_again_changes_the_text() {
        let show = |n: f64| Value::Num(n).to_string();
        let date = || Value::Date(0).to_string();
        let mut e = Engine::new(Default::default());
        assert_eq!(
            (show(1.234567), date()),
            ("1.2346".into(), "1970-01-01 00:00:00".into())
        );
        e.apply_config(
            &Config::parse("number accuracy: 1\ndate format: dd/MM/yyyy\nsend errors to ops: no").0,
        );
        assert_eq!(
            (show(1.25001), show(10.0), date()),
            ("1.3".into(), "10".into(), "01/01/1970".into())
        );
        assert!(!e.feed.enabled);
        e.apply_config(&Config::parse("number accuracy: 0").0);
        assert_eq!((show(10.4), show(0.5001)), ("10".into(), "1".into()));
        e.apply_config(&Config::default());
        assert_eq!(
            (show(1.234567), date()),
            ("1.2346".into(), "1970-01-01 00:00:00".into())
        );
        assert!(e.feed.enabled);
    }
}
