//! The 0.4.2 user feedback: list expressions, lists of entities and players,
//! setting targets, effect commands, enchantments, head and feet, safe
//! locations and `/carve` tab completion.

use std::collections::HashMap;

use carve_core::compile::EventKind;
use carve_core::conditions_entity_block::BlockTrait;
use carve_core::config::Config;
use carve_core::entity_block_properties::Set;
use carve_core::world_effects::FxPos;
use carve_core::*;

struct Ent {
    uuid: String,
    kind: String,
    pos: (f64, f64, f64),
    name: Option<String>,
}

/// Records calls and keeps a tiny world of entities.
#[derive(Default)]
struct Mock {
    calls: Vec<String>,
    msgs: Vec<String>,
    online: HashMap<String, String>,
    ents: Vec<Ent>,
    vel: HashMap<String, (f64, f64, f64)>,
    hp: HashMap<String, f64>,
    logs: Vec<(LogLevel, String)>,
    next: u32,
    held: Option<String>,
    meta: carve_core::item_meta::ItemMeta,
    /// Blocks by position; air everywhere else.
    blocks: HashMap<(i32, i32, i32), String>,
}

impl Mock {
    fn steve() -> Self {
        let mut m = Mock::default();
        m.online.insert("u1".into(), "Steve".into());
        m
    }

    fn with(mut self, kind: &str, pos: (f64, f64, f64)) -> Self {
        self.next += 1;
        self.ents.push(Ent {
            uuid: format!("e{}", self.next),
            kind: kind.into(),
            pos,
            name: None,
        });
        self
    }
}

impl Host for Mock {
    fn send_message(&mut self, _to: &Recipient, text: &str) {
        self.msgs.push(text.to_string());
    }
    fn broadcast(&mut self, text: &str) {
        self.msgs.push(text.to_string());
    }
    fn held_item(&mut self, _p: &PlayerRef) -> Option<(String, u32)> {
        self.held.clone().map(|i| (i, 1))
    }
    fn held_item_meta(&mut self, _p: &PlayerRef) -> Option<carve_core::item_meta::ItemMeta> {
        Some(self.meta.clone())
    }
    fn set_held_item_meta(&mut self, _p: &PlayerRef, m: &carve_core::item_meta::ItemMeta) -> bool {
        self.meta = m.clone();
        true
    }
    fn property_set(&mut self, s: Set<'_>) -> bool {
        if let Set::Target(e, to) = s {
            let to = to.map_or("none", |t| t.uuid.as_str());
            self.calls.push(format!("target {} {to}", e.uuid));
        }
        true
    }
    fn entity_eye_location(&mut self, e: &EntityRef) -> Option<(f64, f64, f64, String)> {
        let (x, y, z, w) = self.entity_location(e)?;
        Some((x, y + 0.5, z, w))
    }
    fn top_block_y(&mut self, _w: Option<&str>, x: i32, z: i32) -> Option<i32> {
        self.blocks
            .keys()
            .filter(|k| k.0 == x && k.2 == z)
            .map(|k| k.1)
            .max()
    }
    fn block_type(&mut self, at: &carve_core::block_ops::BlockPos) -> Option<String> {
        let id = self.blocks.get(&(at.x, at.y, at.z));
        Some(id.cloned().unwrap_or_else(|| "air".into()))
    }
    fn block_trait(&mut self, id: &str, t: BlockTrait) -> Option<bool> {
        Some(match t {
            BlockTrait::Solid => !matches!(id, "air" | "water" | "lava" | "short_grass"),
            _ => matches!(id, "air" | "short_grass"),
        })
    }
    fn send_title(&mut self, _p: &PlayerRef, _t: &str, _s: Option<&str>) {}
    fn send_action_bar(&mut self, _p: &PlayerRef, _t: &str) {}
    fn heal(&mut self, _p: &PlayerRef) {}
    fn set_health(&mut self, _p: &PlayerRef, _h: f64) {}
    fn kill(&mut self, p: &PlayerRef) {
        self.calls.push(format!("kill player {}", p.name));
    }
    fn teleport(&mut self, _p: &PlayerRef, _x: f64, _y: f64, _z: f64) {}
    fn execute_command(&mut self, c: &str) {
        self.calls.push(format!("cmd {c}"));
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        self.online.get(uuid).cloned()
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        self.online
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|(u, n)| PlayerRef {
                uuid: u.clone(),
                name: n.clone(),
            })
    }
    fn has_permission(&mut self, _p: &PlayerRef, _n: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _t: u64, _k: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        self.logs.push((level, msg.to_string()));
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        self.online
            .iter()
            .map(|(u, n)| PlayerRef {
                uuid: u.clone(),
                name: n.clone(),
            })
            .collect()
    }
    fn player_location(&mut self, p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        self.online
            .contains_key(&p.uuid)
            .then(|| (0.0, 64.0, 0.0, "world".to_string()))
    }
    fn spawn_entity(&mut self, kind: &str, at: &FxPos) -> Option<EntityRef> {
        self.next += 1;
        let uuid = format!("e{}", self.next);
        self.calls
            .push(format!("spawn {kind} {} {} {}", at.x, at.y, at.z));
        self.ents.push(Ent {
            uuid: uuid.clone(),
            kind: kind.into(),
            pos: (at.x, at.y, at.z),
            name: None,
        });
        Some(EntityRef {
            uuid,
            kind: kind.into(),
        })
    }
    fn entity_kill(&mut self, e: &EntityRef) {
        self.calls.push(format!("kill {}", e.uuid));
        self.ents.retain(|x| x.uuid != e.uuid);
    }
    fn entity_remove(&mut self, e: &EntityRef) {
        self.calls.push(format!("remove {}", e.uuid));
        self.ents.retain(|x| x.uuid != e.uuid);
    }
    fn entity_location(&mut self, e: &EntityRef) -> Option<(f64, f64, f64, String)> {
        self.ents
            .iter()
            .find(|x| x.uuid == e.uuid)
            .map(|x| (x.pos.0, x.pos.1, x.pos.2, "world".to_string()))
    }
    fn entity_name(&mut self, e: &EntityRef) -> Option<String> {
        self.ents.iter().find(|x| x.uuid == e.uuid)?.name.clone()
    }
    fn set_entity_name(&mut self, e: &EntityRef, name: Option<&str>) {
        if let Some(x) = self.ents.iter_mut().find(|x| x.uuid == e.uuid) {
            x.name = name.map(str::to_string);
        }
    }
    fn entities_near(&mut self, at: &FxPos, radius: f64, kind: Option<&str>) -> Vec<EntityRef> {
        self.ents
            .iter()
            .filter(|x| kind.is_none_or(|k| k == x.kind))
            .filter(|x| {
                let (dx, dy, dz) = (x.pos.0 - at.x, x.pos.1 - at.y, x.pos.2 - at.z);
                (dx * dx + dy * dy + dz * dz).sqrt() <= radius
            })
            .map(|x| EntityRef {
                uuid: x.uuid.clone(),
                kind: x.kind.clone(),
            })
            .collect()
    }
    fn entity_velocity(&mut self, e: &EntityRef) -> Option<(f64, f64, f64)> {
        Some(self.vel.get(&e.uuid).copied().unwrap_or((0.0, 0.0, 0.0)))
    }
    fn set_entity_velocity(&mut self, e: &EntityRef, v: (f64, f64, f64)) {
        self.calls.push(format!("vel {} {} {} {}", e.uuid, v.0, v.1, v.2));
        self.vel.insert(e.uuid.clone(), v);
    }
    fn entity_teleport(&mut self, e: &EntityRef, x: f64, y: f64, z: f64, _w: Option<&str>) {
        self.calls.push(format!("tp {} {x} {y} {z}", e.uuid));
    }
    fn entity_health(&mut self, e: &EntityRef) -> Option<f64> {
        Some(*self.hp.get(&e.uuid).unwrap_or(&10.0))
    }
    fn set_entity_health(&mut self, e: &EntityRef, h: f64) {
        self.calls.push(format!("hp {} {h}", e.uuid));
        self.hp.insert(e.uuid.clone(), h);
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn script(body: &str) -> String {
    let lines: String = body.lines().map(|l| format!("    {l}\n")).collect();
    format!("on join:\n{lines}")
}

fn world() -> Mock {
    Mock::steve()
        .with("wolf", (1.0, 64.0, 0.0))
        .with("wolf", (2.0, 64.0, 0.0))
        .with("pig", (3.0, 64.0, 0.0))
}

/// Run `body` in `on join`; a load or runtime error is the `Err`.
fn run_in(h: &mut Mock, body: &str) -> Result<(), String> {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("test.carve".into(), script(body))]);
    if !errs.is_empty() {
        return Err(errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "));
    }
    e.fire(EventKind::Join, EventCtx::player(steve()), h);
    match h.logs.iter().find(|(l, _)| *l == LogLevel::Error) {
        Some((_, m)) => Err(format!("runtime: {m}")),
        None => Ok(()),
    }
}

fn run(body: &str) -> Vec<String> {
    let mut h = world();
    if let Err(e) = run_in(&mut h, body) {
        panic!("{body}: {e}");
    }
    h.msgs
}

fn loads(line: &str) {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("test.carve".into(), script(line))]);
    assert!(errs.is_empty(), "{line}: {errs:?}");
}

const NEAR: &str = "all entities in radius 5 around player";

#[test]
fn list_expressions_as_arguments() {
    // The user's lines, in the event they came from.
    let mut e = Engine::default();
    let src = "on spawn of wolf:\n    set {_p} to random element of all players in radius 5 around event-location\n    set {_q} to a random element of all entities in radius 5 around event-location\n";
    let (_, errs) = e.load(&[("test.carve".into(), src.into())]);
    assert!(errs.is_empty(), "{errs:?}");
    for line in [
        "set {_p} to random element out of all players",
        "set {_p} to first element of all players in radius 5 around player",
        "set {_p} to last element of all entities in radius 5 around player",
        "set {_p} to element 2 of all wolves in radius 5 around player",
        "set {_n} to size of all players in radius 5 around player",
        "set {_n} to size of all entities in radius 5 around player",
        "send \"%join all online players with \", \"%\"",
    ] {
        loads(line);
    }
    let out = run(&format!(
        "send \"%size of {NEAR}%\"\nsend \"%first element of {NEAR}%\"\n\
         if last element of {NEAR} is a pig:\n    send \"pig\""
    ));
    assert_eq!(out, ["4", "Steve", "pig"]);
}

#[test]
fn lists_of_entities_keep_their_items() {
    for set in [
        format!("set {{_p::*}} to {NEAR}"),
        format!("add {NEAR} to {{_p::*}}"),
    ] {
        let out = run(&format!(
            "{set}\nsend \"%size of {{_p::*}}%\"\nsend \"%random element out of {{_p::*}}%\"\n\
             send \"%{{_p::1}}%\"\nset {{_i}} to 3\nsend \"%{{_p::%{{_i}}%}}%\""
        ));
        assert_eq!(out.first().map(String::as_str), Some("4"), "{set}");
        assert!(
            matches!(out.get(1).map(String::as_str), Some("Steve" | "wolf" | "pig")),
            "{out:?}"
        );
        assert_eq!(out.get(2..), Some(&["Steve".to_string(), "wolf".to_string()][..]));
    }
    let out = run(&format!(
        "set {{_p::*}} to {NEAR}\nremove {{_p::3}} from {{_p::*}}\nsend \"%size of {{_p::*}}%\"\n\
         add all players to {{_q::*}}\nsend \"%{{_q::1}}%\"\nif {{_q::*}} contains player:\n    send \"yes\""
    ));
    assert_eq!(out, ["3", "Steve", "yes"]);
}

#[test]
fn all_online_players_is_a_list() {
    for words in ["all online players", "online players", "all players"] {
        let out = run(&format!(
            "set {{_p::*}} to {words}\nsend \"%size of {words}% %{{_p::*}}%\"\nloop {words}:\n    send \"%loop-value%\""
        ));
        assert_eq!(out, ["1 Steve", "Steve"], "{words}");
    }
}

#[test]
fn set_target_of_every_entity_in_a_list() {
    let mut h = world();
    run_in(&mut h, "set target of all wolves to player").unwrap();
    assert_eq!(h.calls, ["target e1 u1", "target e2 u1"]);
}

#[test]
fn one_enchantment_can_be_removed() {
    let sword = "set {_i} to diamond sword of sharpness 3 and unbreaking 2";
    let show = "send \"%enchantments of {_i}%\"";
    for (change, left) in [
        ("remove sharpness from enchantments of {_i}", "unbreaking 2"),
        ("remove sharpness from {_i}'s enchantments", "unbreaking 2"),
        (
            "remove sharpness 1 from enchantments of {_i}",
            "sharpness 3 and unbreaking 2",
        ),
        (
            "remove sharpness and unbreaking from enchantments of {_i}",
            "<none>",
        ),
        ("disenchant {_i}", "<none>"),
        (
            "set enchantment level of sharpness of {_i} to 5",
            "sharpness 5 and unbreaking 2",
        ),
        ("set {_i}'s unbreaking enchantment level to 0", "sharpness 3"),
        (
            "add mending to enchantments of {_i}",
            "sharpness 3, unbreaking 2 and mending 1",
        ),
    ] {
        assert_eq!(run(&format!("{sword}\n{change}\n{show}")), [left], "{change}");
    }
    let out = run(&format!(
        "{sword}\nsend \"%enchantment level of unbreaking of {{_i}}%\""
    ));
    assert_eq!(out, ["2"]);

    let mut h = world();
    h.held = Some("diamond_sword".into());
    h.meta.enchant("sharpness", 3);
    h.meta.enchant("unbreaking", 2);
    run_in(&mut h, "remove sharpness from enchantments of player's tool").unwrap();
    assert_eq!(h.meta.enchants, [("unbreaking".to_string(), 2)]);
    run_in(&mut h, "set level of sharpness of player's tool to 4").unwrap();
    assert_eq!(h.meta.level_of("sharpness"), 4);
}

#[test]
fn supported_and_preferred_enchantments() {
    let out = run("set {_a::*} to supported enchantments of diamond axe\n\
         set {_b::*} to diamond axe's preferred enchantments\n\
         if {_a::*} contains \"sharpness\":\n    send \"supported\"\n\
         if {_b::*} contains \"sharpness\":\n    send \"preferred\"\n\
         send \"%size of supported enchantments of dirt%\"");
    // An axe takes sharpness, but the table does not offer it.
    assert_eq!(out, ["supported", "0"]);
}

#[test]
fn head_feet_and_eye_locations() {
    let out = run("send \"%y of player's feet% %y of feet location of player%\"\n\
         send \"%y of player's head%\"\n\
         send \"%y of eye location of first element of all wolves%\"");
    assert_eq!(out.first().map(String::as_str), Some("64 64"), "{out:?}");
    for line in [
        "set {_b} to block at player's feet",
        "set {_x} to player's head named \"x\"",
        "set {_x} to player's skull",
        "give player's head to player",
        "teleport player to head location of player",
        "set {_x} to player's eye location",
    ] {
        loads(line);
    }
}

fn safe(blocks: &[(i32, &str)]) -> Vec<String> {
    let mut h = world();
    for (y, id) in blocks {
        h.blocks.insert((0, *y, 0), id.to_string());
    }
    run_in(
        &mut h,
        "set {_s} to safe location at location(0.2, 60, 0.7)\nsend \"%y of {_s}%\"",
    )
    .unwrap();
    h.msgs
}

#[test]
fn safe_location_needs_ground_and_room() {
    assert_eq!(safe(&[(59, "stone")]), ["60"]);
    // Lava can't be stood on; the stone above it can.
    assert_eq!(safe(&[(59, "lava"), (63, "stone")]), ["64"]);
    // One free block is not enough.
    assert_eq!(safe(&[(59, "stone"), (61, "stone")]), ["62"]);
    assert_eq!(safe(&[(59, "cactus")]), ["<none>"]);
    assert_eq!(safe(&[]), ["<none>"]);
    let mut h = world();
    run_in(&mut h, "teleport player safely to location(1, 2, 3)").unwrap();
}

#[test]
fn effect_command_config_and_run() {
    let (off, _) = Config::parse(carve_core::config::DEFAULT);
    assert_eq!(off.effect_line("!heal player"), None);
    let (on, warns) = Config::parse("enable effect commands: true\neffect command token: !\n");
    assert!(warns.is_empty(), "{warns:?}");
    assert_eq!(
        on.effect_line("!send \"hi\" to player"),
        Some("send \"hi\" to player")
    );
    assert_eq!(on.effect_line("hello!"), None);
    assert_eq!(on.effect_line("!"), None);

    let mut h = world();
    let mut e = Engine::default();
    e.run_effect_command("send \"hi %player%\" to player", steve(), &mut h)
        .unwrap();
    assert_eq!(h.msgs, ["hi Steve"]);
    assert!(e.run_effect_command("frobnicate", steve(), &mut h).is_err());
    // A runtime error goes back to the player who typed the line.
    h.msgs.clear();
    e.run_effect_command("teleport player to {nothing}", steve(), &mut h)
        .unwrap();
    assert!(h.msgs.iter().any(|m| m.starts_with("\u{a7}c")), "{:?}", h.msgs);
}

#[test]
fn script_names_complete_with_folders() {
    let dir = std::env::temp_dir().join(format!("carve-feedback-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("games")).unwrap();
    std::fs::create_dir_all(dir.join("-old")).unwrap();
    for f in [
        "a.carve",
        "-b.sk",
        "games/tag.carve",
        "games/-ctf.carve",
        "-old/x.carve",
        "notes.txt",
    ] {
        std::fs::write(dir.join(f), "").unwrap();
    }
    let files = carve_core::admin::script_files(&dir).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(files, ["-b.sk", "a.carve", "games/-ctf.carve", "games/tag.carve"]);
    assert!(!carve_core::admin::is_enabled_script("games/-ctf.carve"));
    assert!(carve_core::admin::is_enabled_script("games/tag.carve"));

    struct Store(Vec<String>);
    impl carve_core::admin::ScriptStore for Store {
        fn list(&mut self) -> Result<Vec<String>, String> {
            Ok(self.0.clone())
        }
        fn read(&mut self, _f: &str) -> Result<String, String> {
            Ok(String::new())
        }
        fn rename(&mut self, _a: &str, _b: &str) -> Result<(), String> {
            Ok(())
        }
    }
    let mut store = Store(files);
    let mut tab = |args: &str| carve_core::admin::suggest(&mut store, args).1;
    assert_eq!(tab("reload "), ["all", "a", "games/tag"]);
    assert_eq!(tab("disable g"), ["games/tag"]);
    assert_eq!(tab("enable "), ["all", "b", "games/ctf"]);
}
