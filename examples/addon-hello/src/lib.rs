//! A Carve addon with one of each kind: an effect, an expression (that can be
//! set), a condition and an event. `hello.carve` uses them all.

use std::collections::BTreeMap;
use std::sync::Mutex;

use carve_addon::{Addon, Type, Value, fire};

/// Mana by player name. It is forgotten at a restart.
static MANA: Mutex<BTreeMap<String, f64>> = Mutex::new(BTreeMap::new());

fn mana(name: &str) -> f64 {
    MANA.lock().map_or(0.0, |m| m.get(name).copied().unwrap_or(10.0))
}

fn set_mana(name: &str, to: f64) {
    if let Ok(mut m) = MANA.lock() {
        m.insert(name.to_string(), to.max(0.0));
    }
}

fn addon() -> Addon {
    Addon::new("addon-hello", env!("CARGO_PKG_VERSION"))
        .effect("cast %text% (on|at) %player%", |args, _ctx| async move {
            let (spell, name) = (args.text(0)?.to_string(), args.player_name(1)?.to_string());
            if mana(&name) < 5.0 {
                return Err(format!("{name} has no mana left"));
            }
            set_mana(&name, mana(&name) - 5.0);
            // The script's `on spell cast:` runs now; it may cancel the spell.
            let values = [("player", args.at(1).clone()), ("spell", Value::Text(spell))];
            if fire("cast", &values).await? {
                set_mana(&name, mana(&name) + 5.0);
            }
            Ok(())
        })
        .describe("Casts a spell for 5 mana.", "cast \"spark\" on player")
        .settable(
            ["mana of %player%", "%player%'s mana"],
            Type::Number,
            |args, _ctx| Ok(mana(args.player_name(0)?)),
            |args, _ctx, value| async move {
                let Value::Number(n) = value else {
                    return Err("mana must be a number".to_string());
                };
                set_mana(args.player_name(0)?, n);
                Ok(())
            },
        )
        .condition("%player% (has|have) mana", |args, _ctx| {
            Ok(mana(args.player_name(0)?) > 0.0)
        })
        .event("cast", "spell cast")
}

carve_addon::plugin!(addon);
