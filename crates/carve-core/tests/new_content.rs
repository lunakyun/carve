//! Every entity, item, block and sound id of Pumpkin 0.3.1 (Minecraft 26.4.1)
//! loads. The lists in `tests/data` come from the server's `assets` folder.

use carve_core::compile::{EventKind, TriggerKind, compile_file};
use carve_core::sounds::{SoundKind, classify};

fn list(text: &str) -> Vec<&str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect()
}

/// Compile a script; the errors (not warnings) as text.
fn errors(src: &str) -> Option<String> {
    compile_file("t.carve", src).err().map(|e| format!("{e:?}"))
}

fn plural(words: &str) -> String {
    if let Some(s) = words.strip_suffix("man") {
        format!("{s}men")
    } else if let Some(s) = words.strip_suffix("lf") {
        format!("{s}lves")
    } else if words.ends_with("ch") || words.ends_with('x') || words.ends_with("ss") || words.ends_with("us")
    {
        format!("{words}es")
    } else if words.ends_with('y') && !words.ends_with("ey") && !words.ends_with("ay") {
        format!("{}ies", &words[..words.len() - 1])
    } else if words.ends_with('s') || words.ends_with("sheep") {
        words.to_string()
    } else {
        format!("{words}s")
    }
}

#[test]
fn every_entity_type_loads_in_every_form() {
    let all = list(include_str!("data/entities.txt"));
    assert_eq!(all.len(), 163);
    let mut bad = Vec::new();
    for id in all {
        let name = id.replace('_', " ");
        let many = plural(&name);
        let a = if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "an"
        } else {
            "a"
        };
        for src in [
            format!("command /t:\n\ttrigger:\n\t\tspawn {a} {name} at location of player\n"),
            format!(
                "command /t:\n\ttrigger:\n\t\tset {{_e}} to target entity of player\n\t\tif {{_e}} is {a} {name}:\n\t\t\tstop\n"
            ),
            format!("command /t:\n\ttrigger:\n\t\tset {{_l::*}} to all {many}\n"),
            format!("command /t:\n\ttrigger:\n\t\tset {{_l::*}} to all {many} in radius 5 around player\n"),
            format!("on spawn of {name}:\n\tstop\n"),
            format!("on spawn of {a} {name}:\n\tstop\n"),
            format!("on death of {name}:\n\tstop\n"),
            format!("on damage of {a} {name}:\n\tstop\n"),
        ] {
            // These give a clear load error instead: see below.
            let refused = src.contains("spawn")
                && src.starts_with("command")
                && matches!(id, "player" | "fishing_bobber" | "block_display" | "item_display");
            if let Some(e) = errors(&src).filter(|_| !refused) {
                bad.push(format!("{src:?} -> {e}"));
            }
        }
        // Must be an entity click, not a click on a block or item of that name.
        for word in [&name, &many] {
            let src = format!("on rightclick on {a} {word}:\n\tstop\n");
            let entity_click = compile_file("t.carve", &src)
                .is_ok_and(|t| matches!(t[0].kind, TriggerKind::Event(EventKind::EntityClick)));
            // `tnt` is a block too: a click on the block wins.
            if !entity_click && id != "tnt" {
                bad.push(format!("{src:?} is not an entity click"));
            }
        }
    }
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_item_loads() {
    let all = list(include_str!("data/items.txt"));
    let mut bad = Vec::new();
    for id in all {
        if id == "air" {
            continue;
        }
        let name = id.replace('_', " ");
        let src = format!(
            "command /t:\n\ttrigger:\n\t\tgive 1 {name} to player\n\t\tgive 2 of {name} to player\n\t\tif player's tool is {name}:\n\t\t\tstop\n"
        );
        if let Some(e) = errors(&src) {
            bad.push(format!("{id}: {e}"));
        }
    }
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_block_loads() {
    let all = list(include_str!("data/blocks.txt"));
    let mut bad = Vec::new();
    for id in all {
        let name = id.replace('_', " ");
        let src = format!(
            "command /t:\n\ttrigger:\n\t\tset block at location of player to {name}\n\t\tif block at location of player is {name}:\n\t\t\tstop\n"
        );
        if let Some(e) = errors(&src) {
            bad.push(format!("{id}: {e}"));
        }
    }
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_sound_is_known() {
    let bad: Vec<_> = list(include_str!("data/sounds.txt"))
        .into_iter()
        .filter(|s| classify(s) != SoundKind::Vanilla)
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}
