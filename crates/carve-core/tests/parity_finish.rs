//! The `finish` module: `'s` forms and changes that older properties lacked.

use std::collections::HashMap;

use carve_core::block_ops::BlockPos;
use carve_core::compile::EventKind;
use carve_core::finish::{FinOp, MobPart};
use carve_core::parity::HostOp;
use carve_core::potions_particles_queues::{Obj, PotionVal, Q};
use carve_core::quaternions_protocol::{Get, Vf};
use carve_core::recheck::Call;
use carve_core::server_things::SrvOp;
use carve_core::skbee_nbt::Compound;
use carve_core::world_effects::FxPos;
use carve_core::*;

#[derive(Default)]
struct Mock {
    out: Vec<String>,
    logs: Vec<String>,
    /// x -> (block id, block entity data)
    blocks: HashMap<i32, (String, Compound)>,
    /// Damage type and attacker of the last hit on the cow.
    hit: Option<(String, Value)>,
    /// Last damage in points.
    damage: f64,
    lived: i32,
    riding: Vec<Value>,
    data: Option<String>,
    effects: Vec<PotionVal>,
    spawned: u32,
    /// Villager level, experience, profession and dye of the mob.
    mob: HashMap<&'static str, Value>,
    /// Inventory slot -> item, for the mob and the player.
    gear: HashMap<i64, Value>,
}

fn cow() -> EntityRef {
    EntityRef {
        uuid: "m1".into(),
        kind: "cow".into(),
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

impl Host for Mock {
    fn send_message(&mut self, _to: &Recipient, text: &str) {
        self.out.push(text.to_string());
    }
    fn broadcast(&mut self, text: &str) {
        self.out.push(text.to_string());
    }
    fn send_title(&mut self, _p: &PlayerRef, _t: &str, _s: Option<&str>) {}
    fn send_action_bar(&mut self, _p: &PlayerRef, _t: &str) {}
    fn heal(&mut self, _p: &PlayerRef) {}
    fn set_health(&mut self, _p: &PlayerRef, _h: f64) {}
    fn kill(&mut self, _p: &PlayerRef) {}
    fn teleport(&mut self, _p: &PlayerRef, _x: f64, _y: f64, _z: f64) {}
    fn execute_command(&mut self, _c: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == "u1").then(|| "Steve".into())
    }
    fn has_permission(&mut self, _p: &PlayerRef, _n: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _t: u64, _k: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _level: LogLevel, msg: &str) {
        self.logs.push(msg.to_string());
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve()]
    }
    fn offline_players(&mut self) -> Vec<PlayerRef> {
        vec![PlayerRef {
            uuid: "u9".into(),
            name: "Gone".into(),
        }]
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        (name == "Steve").then(steve)
    }
    fn default_world(&mut self) -> Option<String> {
        Some("world".into())
    }
    fn block_type(&mut self, at: &BlockPos) -> Option<String> {
        self.blocks.get(&at.x).map(|b| b.0.clone())
    }
    fn block_entity_nbt(&mut self, _w: &str, x: i32, _y: i32, _z: i32) -> Option<Vec<u8>> {
        self.blocks.get(&x).and_then(|b| b.1.to_bytes().ok())
    }
    fn player_location(&mut self, _p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((8.0, 64.0, 9.0, "world".into()))
    }
    fn entity_by_uuid(&mut self, uuid: &str) -> Option<EntityRef> {
        (uuid == "m1").then(cow)
    }
    fn entity_location(&mut self, _e: &EntityRef) -> Option<(f64, f64, f64, String)> {
        Some((1.0, 2.0, 3.0, "world".into()))
    }
    fn spawn_entity(&mut self, kind: &str, _at: &FxPos) -> Option<EntityRef> {
        self.spawned += 1;
        Some(EntityRef {
            uuid: format!("s{}", self.spawned),
            kind: kind.into(),
        })
    }
    fn protocol_get(&mut self, q: Get<'_>) -> Option<Value> {
        match q {
            Get::Passengers(_) => Some(Value::List(self.riding.clone())),
            Get::Villager(_, f) => {
                let key = match f {
                    Vf::Level => "level",
                    Vf::Experience => "xp",
                    Vf::Profession => "job",
                };
                self.mob.get(key).cloned()
            }
            _ => None,
        }
    }
    fn recheck(&mut self, call: Call<'_>) -> Value {
        match call {
            Call::LastDamage(_) => Value::Num(self.damage),
            Call::SetLastDamage(_, n) => {
                self.damage = n;
                Value::Bool(true)
            }
            _ => Value::None,
        }
    }
    fn potion_particle_query(&mut self, q: Q<'_>) -> Value {
        match q {
            Q::Effects(_) => Value::List(
                self.effects
                    .iter()
                    .map(|p| Value::Obj(Box::new(Obj::Potion(p.clone()))))
                    .collect(),
            ),
            Q::AddEffect(_, p) => {
                self.effects.push(p.clone());
                Value::Bool(true)
            }
            _ => Value::None,
        }
    }
    fn inv_item(&mut self, _p: &PlayerRef, _c: bool, slot: i64) -> Option<Value> {
        self.gear.get(&slot).cloned()
    }
    fn inv_set_item(&mut self, _p: &PlayerRef, _c: bool, slot: i64, item: &Value) {
        self.gear.insert(slot, item.clone());
    }
    fn set_block(&mut self, at: &BlockPos, id: &str) {
        self.blocks.insert(at.x, (id.into(), Compound::default()));
    }
    fn clear_effects(&mut self, _p: &PlayerRef, effect: Option<&str>) {
        self.effects.retain(|p| effect.is_some_and(|e| e != p.effect));
    }
    fn server_op(&mut self, op: SrvOp<'_>) -> Option<Value> {
        let SrvOp::Fin(op) = op else { return None };
        match op {
            FinOp::LastHit(_) => {
                let (cause, by) = self.hit.clone()?;
                Some(Value::List(vec![Value::Text(cause), by]))
            }
            FinOp::SetCause(_, c) => {
                self.hit = Some((c.unwrap_or("custom").into(), Value::None));
                None
            }
            FinOp::Lived(_, new) => {
                self.lived = new.unwrap_or(self.lived);
                Some(Value::Num(f64::from(self.lived)))
            }
            FinOp::MaxFreeze(_) => Some(Value::Num(200.0)),
            FinOp::Passenger(_, r, true) => {
                self.riding.push(r.clone());
                None
            }
            FinOp::Passenger(_, r, false) => {
                self.riding.retain(|x| x != r);
                None
            }
            FinOp::Data(_, new) => {
                if let Some(t) = new {
                    self.data = Some(t.into());
                }
                self.data.clone().map(Value::Text)
            }
            FinOp::Gear(_, slot, new) => {
                if let Some(v) = new {
                    self.gear.insert(slot, v.clone());
                }
                let air = Value::Item {
                    id: "air".into(),
                    count: 1,
                    meta: None,
                };
                Some(self.gear.get(&slot).cloned().unwrap_or(air))
            }
            FinOp::Mob(_, part, new) => {
                let key = match part {
                    MobPart::Level => "level",
                    MobPart::Experience => "xp",
                    MobPart::Profession => "job",
                    MobPart::Color => "color",
                };
                if let Some(v) = new {
                    self.mob.insert(key, v.clone());
                }
                self.mob.get(key).cloned()
            }
            FinOp::Loaded(w) => Some(Value::List(vec![
                Value::Chunk {
                    x: 0,
                    z: 1,
                    world: Some(w.into()),
                };
                2
            ])),
            FinOp::InWorld(_) => None,
            FinOp::WorldUuid(w) => Some(Value::Text(format!("id-{w}"))),
            FinOp::WorldOfUuid(id) => id.strip_prefix("id-").map(|w| Value::World(w.into())),
        }
    }
    fn parity(&mut self, op: HostOp) -> Result<Value, String> {
        if let HostOp::BlockNbt(at, bytes) = op
            && let Some(b) = self.blocks.get_mut(&at.x)
        {
            b.1 = Compound::from_bytes(&bytes)?;
        }
        Ok(Value::None)
    }
}

fn run(body: &str, host: &mut Mock) -> Vec<String> {
    let mut e = Engine::default();
    let mut script = String::from("on join:\n    set {_e} to entity from uuid \"m1\"\n");
    for l in body.lines().filter(|l| !l.trim().is_empty()) {
        script.push_str("    ");
        script.push_str(l);
        script.push('\n');
    }
    let (_, errs) = e.load(&[("t.carve".into(), script)]);
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    e.fire(EventKind::Join, EventCtx::player(steve()), host);
    assert!(host.logs.is_empty(), "{:?}", host.logs);
    std::mem::take(&mut host.out)
}

#[test]
fn last_hit_of_an_entity() {
    let mut m = Mock {
        hit: Some(("mob_attack".into(), Value::Player(steve()))),
        damage: 6.0,
        ..Mock::default()
    };
    let out = run(
        r#"
send "%last attacker of {_e}% %{_e}'s last attacker%"
send "%last damage cause of {_e}% %{_e}'s last damage reason% %last damage type of {_e}%"
set last damage cause of {_e} to fire tick
send "%{_e}'s last damage cause%"
if last attacker of {_e} is not set:
    send "nobody"
reset {_e}'s last damage cause
send "%last damage cause of {_e}%"
send "%{_e}'s last damage%"
add 1 to last damage of {_e}
send "%last damage of {_e}%"
remove 3.5 from {_e}'s last damage
send "%last damage of {_e}%"
"#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "Steve Steve",
            "mob_attack mob_attack mob_attack",
            "fire_tick",
            "nobody",
            "custom",
            "3",
            "4",
            "0.5"
        ]
    );
}

#[test]
fn time_lived_and_freeze() {
    let mut m = Mock {
        lived: 100,
        ..Mock::default()
    };
    let out = run(
        r#"
send "%time lived of {_e}% %{_e}'s time alive%"
add 10 seconds to time lived of {_e}
send "%{_e}'s time lived%"
remove 1 second from {_e}'s time lived
send "%time alive of {_e}%"
set time alive of {_e} to 1 minute
send "%time alive of {_e}%"
reset time lived of {_e}
send "%max freeze time of {_e}% %{_e}'s maximum freeze time%"
"#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "5 seconds 5 seconds",
            "15 seconds",
            "14 seconds",
            "1 minute",
            "10 seconds 10 seconds"
        ]
    );
    assert_eq!(m.lived, 1);
}

#[test]
fn passengers_change() {
    let mut m = Mock::default();
    let out = run(
        r#"
add player to passengers of {_e}
add a cow and a zombie to {_e}'s passengers
send "%size of passengers of {_e}%"
remove player from passengers of {_e}
send "%size of {_e}'s passengers%"
remove all zombies from {_e}'s passengers
loop passengers of {_e}:
    send "%type of loop-value%"
set {_e}'s passenger to player
send "%passengers of {_e}%"
clear passengers of {_e}
send "%size of passengers of {_e}%"
"#,
        &mut m,
    );
    assert_eq!(out, ["3", "2", "cow", "Steve", "0"]);
}

#[test]
fn potion_effects_of_an_entity() {
    let mut m = Mock::default();
    let out = run(
        r#"
add speed to potion effects of {_e}
add potion effect of haste of tier 2 for 10 seconds to {_e}'s potion effects
send "%size of {_e}'s active potion effects%"
loop potion effects of {_e}:
    send "%type of loop-value%"
remove speed from {_e}'s active potion effects
send "%size of potion effects of {_e}%"
add 5 seconds to haste effect of {_e}
send "%potion duration of {_e}'s active haste effect%"
remove 12 seconds from {_e}'s haste effect
send "%potion duration of active haste effect of {_e}%"
clear {_e}'s haste effects
send "%size of potion effects of {_e}%"
add speed to potion effects of {_e}
reset {_e}'s potion effects
send "%size of potion effects of {_e}%"
"#,
        &mut m,
    );
    assert_eq!(
        out,
        ["2", "speed", "haste", "1", "15 seconds", "3 seconds", "0", "0"]
    );
}

#[test]
fn from_uuid_and_names() {
    let out = run(
        r#"
send "%uuid of world "world"% %world from uuid "id-nether"%"
send "%name of offline player from uuid "u9"% %name of offline player from uuid "u1"%"
send "%type of entity from uuid "m1"%"
set {_id} to "u1"
set {_p} to player from {_id}
send "%{_p}%"
send "%name of world "world"%"
send "%type of chest inventory with 1 row%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(
        out,
        ["id-world nether", "Gone Steve", "cow", "Steve", "world", "chest"]
    );
}

#[test]
fn location_keeps_its_rotation() {
    let out = run(
        r#"
set {_l} to location(1, 2, 3, world "world", 90, 45)
send "%yaw of {_l}% %pitch of {_l}%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(out, ["90 45"]);
}

#[test]
fn data_of_entities_and_blocks() {
    let mut m = Mock::default();
    let out = run(
        r#"
set persistent data value "boss" of {_e} to 5
set persistent data value "home" of {_e} to location(1, 2, 3)
send "%persistent data value "boss" of {_e}% %x of persistent data value "home" of {_e}%"
if {_e} has persistent data tag "boss":
    send "has it"
send "%persistent data keys of {_e}%"
delete persistent data value "home" of {_e}
send "%persistent data keys of {_e}%"
set metadata value "a" of {_e} to "x"
set {_b} to location(5, 6, 7)
set metadata value "a" of {_b} to "block"
send "%metadata value "a" of {_e}% %metadata value "a" of location(5.4, 6, 7)%"
if {_b} has metadata "a":
    send "marked"
if metadata value "a" of location(5, 6, 8) is not set:
    send "not that one"
"#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "5 1",
            "has it",
            "boss and home",
            "boss",
            "x block",
            "marked",
            "not that one"
        ]
    );
    // It lives on the entity, not in the script variables.
    assert_eq!(m.data.as_deref(), Some(r#"{"boss":5.0}"#));
}

#[test]
fn loot_tables_of_blocks() {
    let mut m = Mock::default();
    m.blocks.insert(1, ("chest".into(), Compound::default()));
    let out = run(
        r#"
set {_b} to location(1, 0, 0)
if loot table of {_b} is not set:
    send "none"
set loot table of {_b} to "chests/simple_dungeon"
set loot table seed of {_b} to 77
send "%loot table of {_b}% %{_b}'s loot table% %{_b}'s loot table seed% %seed of loot table of {_b}%"
if {_b} has a loot table:
    send "has one"
set {_b}'s loot table to loot table from key "chests/igloo_chest"
send "%loot table of {_b}%"
delete loot table of {_b}
if {_b}'s loot table is not set:
    send "gone"
set {_c} to loot context at {_b} with luck 2 with looter player with looted entity {_e}
send "%looter of {_c}% %type of looted entity of {_c}%"
"#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "none",
            "minecraft:chests/simple_dungeon minecraft:chests/simple_dungeon 77 77",
            "has one",
            "minecraft:chests/igloo_chest",
            "gone",
            "Steve cow"
        ]
    );
}

#[test]
fn model_data_flags_and_model_of_items() {
    let mut m = Mock::default();
    let out = run(
        r#"set {_i} to diamond sword
set custom model data of {_i} to 5
add 2 to custom model data of {_i}
send "%custom model data of {_i}%"
set custom model data floats of {_i} to 1.5 and 2
add true to custom model data flags of {_i}
set {_i}'s model data strings to "a", "b"
add red to custom model data colours of {_i}
send "%custom model data floats of {_i}% %size of model data strings of {_i}%"
send "%complete custom model data of {_i}%"
remove "a" from model data strings of {_i}
send "%{_i}'s custom model data strings%"
reset complete custom model data of {_i}
send "%size of full custom model data of {_i}%"
add hide enchants and hide dye to item flags of {_i}
send "%item flags of {_i}%"
remove hide dye from {_i}'s item flags
send "%{_i}'s item flags%"
set item flags of {_i} to hide unbreakable
send "%item flags of {_i}%"
delete item flags of {_i}
send "%size of item flags of {_i}%"
set item model of {_i} to "my:blade"
send "%item model of {_i}%"
reset {_i}'s item model
send "%{_i}'s item model%""#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "7",
            "1.5 and 2 2",
            "1.5, 2, true, a, b and #b02e26",
            "b",
            "0",
            "hide enchants and hide dye",
            "hide enchants",
            "hide unbreakable",
            "0",
            "my:blade",
            "<none>",
        ]
    );
}

#[test]
fn durability_rarity_and_unbreakable_of_items() {
    let mut m = Mock::default();
    let out = run(
        r#"set {_i} to iron sword
set max durability of {_i} to 10
add 5 to {_i}'s max damage
send "%max durability of {_i}%"
set durability of {_i} to 5
send "%damage of {_i}%"
reset max durability of {_i}
send "%max durability of {_i}%"
set item rarity of {_i} to epic
send "%item rarity of {_i}%"
make {_i} unbreakable
if {_i} is unbreakable:
    send "yes"
make {_i} breakable
if {_i} is not unbreakable:
    send "no"
set {_u} to unbreakable {_i}
set {_b} to breakable {_u}
if {_u} is unbreakable:
    if {_b} is not unbreakable:
        send "both"
set {_g} to stick with enchantment glint true
if {_g} has enchantment glint overridden:
    if {_i} doesn't have enchantment glint overridden:
        send "glint"
if {_i} doesn't have custom model data:
    set custom model data flags of {_i} to true
    if {_i} has custom model data flags:
        if {_i} has custom model data:
            if {_i} doesn't have model data strings:
                send "model"
hide tooltip of {_i}
if tooltip of {_i} is hidden:
    send "hidden"
send "%max item use time of crossbow% %max item use time of dried kelp% %max item use time of iron spear%""#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "15",
            "10",
            "250",
            "epic",
            "yes",
            "no",
            "both",
            "glint",
            "model",
            "hidden",
            "1 hour 0.8 seconds 1 hour"
        ]
    );
}

#[test]
fn potion_effects_and_owner_of_items() {
    let mut m = Mock::default();
    let out = run(
        r#"set {_i} to potion of strength
send "%size of potion effects of {_i}% %type of {_i}'s strength effect%"
add potion effect of speed of tier 2 for 10 seconds to potion effects of {_i}
add 5 seconds to {_i}'s speed effect
send "%potion duration of {_i}'s speed effect% %potion tier of speed effect of {_i}%"
remove speed from potion effects of {_i}
send "%size of {_i}'s potion effects%"
set {_h} to player head
set skull owner of {_h} to player
send "%{_h}'s head owner%"
set {_h}'s skull texture to "abc"
send "%skull texture of {_h}% %skull owner of {_h}%"
delete skull texture of {_h}
send "%skull texture of {_h}%""#,
        &mut m,
    );
    assert_eq!(
        out,
        ["1 strength", "15 seconds 2", "1", "Steve", "abc <none>", "<none>"]
    );
}

fn block(id: &str) -> (String, Compound) {
    (id.into(), Compound::default())
}

#[test]
fn villager_parts_change() {
    let mut m = Mock::default();
    m.mob.insert("level", Value::Num(2.0));
    m.mob.insert("xp", Value::Num(10.0));
    let out = run(
        r#"add 9 to villager level of {_e}
send "%villager level of {_e}%"
reset {_e}'s villager level
remove 4 from villager experience of {_e}
send "%{_e}'s villager level% %{_e}'s villager experience%"
set villager profession of {_e} to librarian
send "%villager profession of {_e}%"
delete {_e}'s villager profession
send "%{_e}'s villager profession%""#,
        &mut m,
    );
    assert_eq!(out, ["5", "1 6", "librarian", "none"]);
}

#[test]
fn signs_spawners_and_heads_change() {
    let mut m = Mock::default();
    m.blocks.insert(1, block("oak_sign"));
    m.blocks.insert(2, block("spawner"));
    m.blocks.insert(3, block("player_head"));
    let out = run(
        r#"set {_s} to block at location(1, 0, 0)
set line 1 of {_s} to "&aHello &lthere"
set 2nd line of the back side of {_s} to "behind"
set line 4 of front of {_s} to "&llast"
send "%line 1 of {_s}%|%1st line of {_s}%|%line 2 of the back side of {_s}%|%line 2 of {_s}%"
send "%size of lines of the back side of {_s}%"
delete first line of {_s}
send "%line 1 of {_s}%|%line 4 of {_s}%"
set spawner type of block at location(2, 0, 0) to zombie
send "%spawner type of block at location(2, 0, 0)%"
set {_b} to block at location(2, 0, 0)
reset {_b}'s spawner type
send "%{_b}'s spawner type%"
set {_h} to block at location(3, 0, 0)
set head owner of {_h} to player
send "%skull owner of {_h}%"
set {_h}'s skull texture to "abc"
send "%{_h}'s skull texture%""#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "Hello there|Hello there|behind|",
            "4",
            "|last",
            "zombie",
            "pig",
            "Steve",
            "abc"
        ]
    );
    let sign = m.blocks[&1].1.to_snbt();
    assert!(sign.contains("bold:1b"), "{sign}");
}

#[test]
fn colours_of_mobs_and_blocks() {
    let mut m = Mock::default();
    m.mob.insert("color", Value::Text("light_blue".into()));
    m.blocks.insert(1, block("light_gray_wool"));
    m.blocks.insert(2, block("red_sand"));
    let out = run(
        r#"send "%colour of {_e}%"
set {_e}'s color to red
send "%{_e}'s colour%"
set {_b} to block at location(1, 0, 0)
send "%colour of {_b}%"
set colour of block at location(1, 0, 0) to blue
send "%colour of block at location(1, 0, 0)% %colour of block at location(2, 0, 0)%""#,
        &mut m,
    );
    assert_eq!(out, ["#3ab3da", "#b02e26", "#9d9d97", "#3c44aa <none>"]);
    assert_eq!(m.blocks[&1].0, "blue_wool");
}

#[test]
fn armour_of_players_and_mobs() {
    let mut m = Mock::default();
    let out = run(
        r#"set helmet of {_e} to iron helmet
set {_e}'s boots to golden boots
set item flags of {_e}'s helmet to hide enchants
send "%{_e}'s helmet% %helmet of {_e}% %armour of {_e}%"
send "%item flags of {_e}'s helmet%"
clear armour of {_e}
send "%{_e}'s armor%"
set player's leggings to iron leggings
send "%size of armour of player% %leggings of player%""#,
        &mut m,
    );
    assert_eq!(
        out,
        [
            "iron helmet iron helmet iron helmet, air, air and golden boots",
            "hide enchants",
            "air, air, air and air",
            "4 iron leggings",
        ]
    );
}

#[test]
fn chunks_and_colour_channels() {
    let out = run(
        r#"send "%player's chunk% %chunk of {_e}%"
set {_l::1} to location(20, 0, 0)
set {_l::2} to location(0, 0, 40)
set {_c::*} to chunks of {_l::*}
send "%{_c::*}% %size of {_c::*}%"
set {_w} to world of player
set {_c::*} to all of the loaded chunks of {_w}
send "%size of {_c::*}%"
loop loaded chunks in {_w}:
    send "%loop-value%"
set {_red} to rgb(1, 2, 3)
send "%{_red}'s red value% %{_red}'s blue component% %alpha value of {_red}% %green value of {_red}%""#,
        &mut Mock::default(),
    );
    assert_eq!(
        out,
        [
            "chunk 0, 0 in 'world' chunk 0, 0 in 'world'",
            "chunk 1, 0 and chunk 0, 2 2",
            "2",
            "chunk 0, 1 in 'world'",
            "chunk 0, 1 in 'world'",
            "1 3 255 2"
        ]
    );
}

#[test]
fn whether_takes_conditions() {
    let out = run(
        r#"set {_n} to 5
send "%whether {_n} is 5% %whether {_n} is greater than 9%"
send "%whether {_n} is between 1 and 9% %whether {_missing} is set%"
send "%whether ""abc"" contains ""b""% %whether player is online%"
set {_b} to whether {_n} is not 5 or player is online
send "%{_b}%"
if (whether {_n} is 5) is true:
    send "yes""#,
        &mut Mock::default(),
    );
    assert_eq!(out, ["true false", "true false", "true true", "true", "yes"]);
}

#[test]
fn values_within_and_input() {
    let out = run(
        r#"set {_l::a} to "text"
set {_l::b} to 5
set {_l::c} to player
set {_l::d} to {_e}
set {_l::e} to diamond
set {_l::f} to 5 seconds
set {_l::g} to rgb(1, 2, 3)
set {_l::h} to location(1, 2, 3)
set {_l::i} to chunk of player
send "%players within {_l::*}%|%size of entities within {_l::*}%|%items within {_l::*}%|%timespans within {_l::*}%"
send "%colors within {_l::*}%|%the size of locations in {_l::*}%|%chunks within {_l::*}%|%entity within {_e}%|%player within {_e}%"
set {_n::x} to 1
set {_n::y} to 2
set {_n::z} to 3
set {_m::*} to {_n::*} transformed using ["%input index%:%input * 2%"]
send "%{_m::*}%|%{_m::1}%"
set {_k::*} to keyed {_n::*} transformed using [input * 10]
send "%{_k::x}% %{_k::z}%"
set {_k::*} to keyed {_n::*}
send "%{_k::y}% %size of {_k::*}%"
send "%{_n::*} where [input index is ""y""]%"
send "%{_l::*} where [number input is 5]%"
send "%sorted {_n::*} by input index%"
set {_w::1} to "ccc"
set {_w::2} to "a"
set {_w::3} to "bb"
sort {_w::*} based on length of input
send "%{_w::*}%"
sort {_w::*} in descending order by length of input
send "%{_w::1}%"
delete entity within {_e}"#,
        &mut Mock::default(),
    );
    assert_eq!(
        out,
        [
            "Steve|2|diamond|5 seconds",
            "#010203|1|chunk 0, 0 in 'world'|cow|<none>",
            "x:2, y:4 and z:6|x:2",
            "10 30",
            "2 3",
            "2",
            "5",
            "1, 2 and 3",
            "a, bb and ccc",
            "ccc",
        ]
    );
}

#[test]
fn saddles_and_body_armour() {
    let out = run(
        r#"set saddle of {_e} to saddle
set {_e}'s body armour to iron horse armor
send "%{_e}'s saddle% %body armor of {_e}%"
clear saddle of {_e}
send "%saddle of {_e}%""#,
        &mut Mock::default(),
    );
    assert_eq!(out, ["saddle iron horse armor", "air"]);
}

#[test]
fn kinds_of_items_and_blocks() {
    let out = run(
        r#"set {_b::*} to all blocks
if size of {_b::*} is greater than 900:
    send "many"
set {_i::*} to items of type sword
if {_i::*} contains diamond sword:
    send "sword"
set {_x::1} to stone
set {_x::2} to diamond
send "%all of the blocks of types {_x::*}%|%size of items of types {_x::*}%"
loop every block:
    set {_last} to loop-value
if {_last} is set:
    send "loop""#,
        &mut Mock::default(),
    );
    assert_eq!(out, ["many", "sword", "stone|2", "loop"]);
}

#[test]
fn event_words_load() {
    let mut e = Engine::default();
    let script = r#"on egg throw:
    set hatching number to 3
    set the hatching entity type to zombie
    broadcast "%hatching number% %hatching entity type%"
on smelt:
    broadcast "%smelted item% %the result item%"
on start smelt:
    broadcast "%smelting item%"
on fuel burn:
    broadcast "%burned fuel%"
on furnace extract:
    broadcast "%extracted items%"
on server list ping:
    broadcast "%hostname%"
on explode:
    broadcast "%block yield%"
on explosion prime:
    broadcast "%explosion yield%"
on item mend:
    broadcast "%mending repair amount%"
on heal:
    broadcast "%heal amount%"
"#;
    let (_, errs) = e.load(&[("t.carve".into(), script.into())]);
    assert!(errs.is_empty(), "{errs:?}");
}
