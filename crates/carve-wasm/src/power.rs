//! Is a block powered by redstone, directly or through a block next to it?
//! Pumpkin has no call for it, so the blocks around are looked at.

use super::conditions_mob_block_state::{prop, st_props};
use pumpkin_plugin_api::common::BlockPos;
use pumpkin_plugin_api::world::World;

/// A step to a neighbour and its name.
const SIDES: [(i32, i32, i32, &str); 6] = [
    (0, -1, 0, "down"),
    (0, 1, 0, "up"),
    (0, 0, -1, "north"),
    (0, 0, 1, "south"),
    (-1, 0, 0, "west"),
    (1, 0, 0, "east"),
];

fn opposite(side: &str) -> &'static str {
    match side {
        "down" => "up",
        "up" => "down",
        "north" => "south",
        "south" => "north",
        "west" => "east",
        _ => "west",
    }
}

fn step(p: BlockPos, (x, y, z, _): (i32, i32, i32, &str)) -> BlockPos {
    BlockPos {
        x: p.x.saturating_add(x),
        y: p.y.saturating_add(y),
        z: p.z.saturating_add(z),
    }
}

/// What the block at `at` gives to its neighbour on `side`: (any power, power
/// strong enough to go on through a solid block).
fn gives(w: &World, at: BlockPos, side: &str) -> (bool, bool) {
    let name = w.get_block(at).name;
    let name = name.strip_prefix("minecraft:").unwrap_or(&name);
    if name == "redstone_block" {
        return (true, false);
    }
    let props = st_props(w.get_block_state(at).id);
    let p = |k: &str| prop(&props, k);
    let on = p("powered") == Some("true")
        || p("power")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|n| n > 0);
    let facing = p("facing");
    let facing = facing.unwrap_or("north");
    match name {
        "redstone_torch" | "redstone_wall_torch" => {
            let lit = p("lit") == Some("true");
            let holder = if name == "redstone_torch" {
                "down"
            } else {
                opposite(facing)
            };
            (lit && side != holder, lit && side == "up")
        }
        "redstone_wire" => {
            let there = side == "down" || (side != "up" && p(side).is_some_and(|v| v != "none"));
            (on && there, on && there)
        }
        // `facing` of these points at their input.
        "repeater" | "comparator" | "observer" => {
            let out = side == opposite(facing);
            (on && out, on && out)
        }
        "lever" => {
            let holder = held_by(p("face"), facing);
            (on, on && side == holder)
        }
        "lightning_rod" => (on, on && side == opposite(facing)),
        "tripwire_hook" => (on, on && side == opposite(facing)),
        "daylight_detector" | "target" | "sculk_sensor" | "calibrated_sculk_sensor" => (on, false),
        "detector_rail" | "lectern" => (on, on && side == "down"),
        n if n.ends_with("_button") => {
            let holder = held_by(p("face"), facing);
            (on, on && side == holder)
        }
        n if n.ends_with("_pressure_plate") => (on, on && side == "down"),
        // Doors, lamps and rails take power and give none.
        _ => (false, false),
    }
}

/// The side a lever or button hangs on.
fn held_by(face: Option<&str>, facing: &str) -> &'static str {
    match face {
        Some("floor") => "down",
        Some("ceiling") => "up",
        _ => opposite(facing),
    }
}

pub(super) fn powered(w: &World, at: BlockPos) -> bool {
    SIDES.iter().any(|s| {
        let near = step(at, *s);
        let to_us = opposite(s.3);
        if gives(w, near, to_us).0 {
            return true;
        }
        // A solid block passes on what strongly powers it.
        w.get_block_state(near).is_full_cube
            && SIDES
                .iter()
                .any(|t| t.3 != to_us && gives(w, step(near, *t), opposite(t.3)).1)
    })
}
