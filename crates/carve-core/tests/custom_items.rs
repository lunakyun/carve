//! `custom item` blocks: parsing, component bytes (checked against the codecs
//! in the server's `pumpkin-protocol/src/codec/data_component.rs`), limits,
//! duplicates, reload and identity.

use carve_core::custom_items::{self, Attr, Comp, ItemEv, ItemHit, ModSlot};
use carve_core::item_meta::ItemMeta;
use carve_core::*;

#[derive(Default)]
struct H {
    calls: Vec<String>,
    held: Option<Value>,
    bag: Vec<Value>,
}

impl Host for H {
    fn send_message(&mut self, _: &Recipient, text: &str) {
        self.calls.push(format!("send {text}"));
    }
    fn broadcast(&mut self, text: &str) {
        self.calls.push(format!("broadcast {text}"));
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, c: &str) {
        self.calls.push(format!("cmd {c}"));
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == "u1").then(|| "Steve".to_string())
    }
    fn find_player(&mut self, _: &str) -> Option<PlayerRef> {
        None
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _: LogLevel, msg: &str) {
        self.calls.push(format!("log {msg}"));
    }
    fn held_item(&mut self, _: &PlayerRef) -> Option<(String, u32)> {
        match &self.held {
            Some(Value::Item { id, count, .. }) => Some((id.clone(), *count)),
            _ => None,
        }
    }
    fn held_item_meta(&mut self, _: &PlayerRef) -> Option<ItemMeta> {
        match &self.held {
            Some(Value::Item { meta, .. }) => meta.as_deref().cloned(),
            _ => None,
        }
    }
    fn give_item(&mut self, _: &PlayerRef, id: &str, count: u32) {
        self.calls.push(format!("give {count} {id}"));
    }
    fn give_item_meta(&mut self, _: &PlayerRef, id: &str, count: u32, meta: &ItemMeta) {
        let custom = meta.custom.clone().unwrap_or_default();
        self.calls.push(format!("give {count} {id} [{custom}]"));
    }
    fn inv_items(&mut self, _: &PlayerRef) -> Vec<Value> {
        self.bag.clone()
    }
    fn custom_remove(&mut self, _: &PlayerRef, id: &str, count: u32) -> u32 {
        self.calls.push(format!("remove {count} [{id}]"));
        count
    }
    fn custom_refresh(&mut self, p: &PlayerRef) -> u32 {
        self.calls.push(format!("refresh {}", p.name));
        1
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

const SPEC: &str = r##"
custom item "ruby_sword":
    item: diamond sword named "&cRuby Sword"
    lore: "&7Burns whoever it hits", "&7Made of ruby"
    model: "myserver:ruby_sword"
    rarity: epic
    glint: true
    max stack: 1
    durability: 500
    attack damage: 9
    attack speed: 1.6
    cooldown: 2 seconds
    on hit:
        set victim on fire for 3 seconds
    on right click:
        send "The ruby glows"

custom item "apple_pie":
    item: paper named "&6Apple Pie"
    food:
        hunger: 6
        saturation: 8
        always edible: true
        eat time: 1 second
        effects: regeneration 2 for 5 seconds
    on eat:
        broadcast "%player% ate a pie"

custom item "ruby_helmet":
    item: paper named "&cRuby Helmet"
    wear: head
    armor: 4
    max health: 4
    glider: true
"##;

fn load(src: &str) -> (Engine, Vec<ScriptError>) {
    let mut e = Engine::default();
    let (_, errors) = e.load(&[("t.carve".to_string(), src.to_string())]);
    (e, errors)
}

fn loaded(src: &str) -> Engine {
    let (e, errors) = load(src);
    assert!(errors.is_empty(), "{errors:#?}");
    e
}

fn bytes(id: &str, c: Comp) -> Option<Vec<u8>> {
    custom_items::get(id)
        .unwrap()
        .components()
        .into_iter()
        .find(|(x, _)| *x == c)
        .map(|(_, b)| b)
}

/// Run one command body as Steve and return what the host saw.
fn run(e: &mut Engine, h: &mut H, line: &str) -> Vec<String> {
    h.calls.clear();
    e.run_line(line, Recipient::Player(steve()), h)
        .unwrap_or_else(|x| panic!("{line}: {x:#?}"));
    h.calls.clone()
}

#[test]
fn the_three_items_of_the_docs_parse() {
    loaded(SPEC);
    let sword = custom_items::get("ruby_sword").unwrap();
    assert_eq!(sword.base, "diamond_sword");
    assert_eq!(sword.name.as_deref(), Some("&cRuby Sword"));
    assert_eq!(sword.lore, ["&7Burns whoever it hits", "&7Made of ruby"]);
    assert_eq!(sword.model.as_deref(), Some("myserver:ruby_sword"));
    assert_eq!((sword.rarity, sword.glint), (Some(3), Some(true)));
    assert_eq!(sword.cooldown_ticks, Some(40));
    assert!(sword.has(ItemEv::Hit) && sword.has(ItemEv::RightClick) && !sword.has(ItemEv::Eat));
    let pie = custom_items::get("apple_pie").unwrap();
    let food = pie.food.as_ref().unwrap();
    assert_eq!(
        (food.hunger, food.saturation, food.always, food.eat_ticks),
        (6, 8.0, true, 20)
    );
    assert_eq!((food.effects[0].level, food.effects[0].ticks), (2, 100));
    let helmet = custom_items::get("ruby_helmet").unwrap();
    assert!(helmet.glider);
    assert_eq!((helmet.armor, helmet.max_health), (Some(4.0), Some(4.0)));
}

#[test]
fn component_bytes_match_the_server_codecs() {
    loaded(SPEC);
    // RarityImpl: var int id (epic = 3).
    assert_eq!(bytes("ruby_sword", Comp::Rarity), Some(vec![3]));
    // MaxStackSizeImpl / MaxDamageImpl / DamageImpl: var ints. 500 = f4 03.
    assert_eq!(bytes("ruby_sword", Comp::MaxStackSize), Some(vec![1]));
    assert_eq!(bytes("ruby_sword", Comp::MaxDamage), Some(vec![0xf4, 0x03]));
    assert_eq!(bytes("ruby_sword", Comp::Damage), Some(vec![0]));
    // UseCooldownImpl: f32 seconds, bool, group string. 2.0 = 40 00 00 00.
    let mut want = vec![0x40, 0, 0, 0, 1, 22];
    want.extend_from_slice(b"carve:item/ruby_sword");
    want[5] = b"carve:item/ruby_sword".len() as u8;
    assert_eq!(bytes("ruby_sword", Comp::UseCooldown), Some(want));
    // FoodImpl: var int nutrition, f32 saturation (8.0 = 41 00 00 00), bool.
    assert_eq!(bytes("apple_pie", Comp::Food), Some(vec![6, 0x41, 0, 0, 0, 1]));
    // ConsumableImpl: f32 seconds (1.0), animation (eat = 1), optional inline
    // sound (some, id 0, name, no range), particles, effects.
    let sound = b"minecraft:entity.generic.eat";
    let mut want = vec![0x3f, 0x80, 0, 0, 1, 1, 0, sound.len() as u8];
    want.extend_from_slice(sound);
    want.extend_from_slice(&[0, 1]);
    // One apply_effects (type 0) with one effect: regeneration is id 9,
    // amplifier 1, 100 ticks, not ambient, particles, icon, no hidden effect;
    // then the probability 1.0.
    want.extend_from_slice(&[1, 0, 1, 9, 1, 100, 0, 1, 1, 0, 0x3f, 0x80, 0, 0]);
    assert_eq!(bytes("apple_pie", Comp::Consumable), Some(want));
    // EquippableImpl: slot index (head = 4), sound, three absent options,
    // five bools, absent shearing sound.
    let sound = b"minecraft:item.armor.equip_generic";
    let mut want = vec![4, 1, 0, sound.len() as u8];
    want.extend_from_slice(sound);
    want.extend_from_slice(&[0, 0, 0, 0, 1, 1, 1, 0, 0, 0]);
    assert_eq!(bytes("ruby_helmet", Comp::Equippable), Some(want));
    // GliderImpl: nothing.
    assert_eq!(bytes("ruby_helmet", Comp::Glider), Some(vec![]));
}

#[test]
fn tool_bytes_match_the_server_codec() {
    loaded(
        "custom item \"pick\":\n    item: iron pickaxe\n    tool:\n        mining speed: 12\n        mines: stone, \"#minecraft:logs\"\n        damage per block: 2\n",
    );
    // ToolImpl: rules (block set, optional speed, optional correct), default
    // speed, damage per block, creative. An id set is `len + 1`, a tag set 0.
    // Stone is block id 1.
    let mut want = vec![2, 2, 1, 1, 0x41, 0x40, 0, 0, 1, 1, 0, 14];
    want.extend_from_slice(b"minecraft:logs");
    want.extend_from_slice(&[1, 0x41, 0x40, 0, 0, 1, 1, 0x3f, 0x80, 0, 0, 2, 1]);
    assert_eq!(bytes("pick", Comp::Tool), Some(want));
    loaded("custom item \"all\":\n    item: stick\n    tool:\n        mining speed: 2\n");
    assert_eq!(bytes("all", Comp::Tool), Some(vec![0, 0x40, 0, 0, 0, 0, 1]));
}

#[test]
fn attribute_modifiers_are_totals() {
    loaded(SPEC);
    let m = custom_items::get("ruby_sword").unwrap().modifiers();
    assert_eq!(
        (m[0].attr, m[0].amount, m[0].slot),
        (Attr::AttackDamage, 8.0, ModSlot::MainHand)
    );
    assert_eq!(m[1].attr, Attr::AttackSpeed);
    assert!((m[1].amount + 2.4).abs() < 1e-9);
    let m = custom_items::get("ruby_helmet").unwrap().modifiers();
    assert_eq!(
        (m[0].attr, m[0].amount, m[0].slot),
        (Attr::Armor, 4.0, ModSlot::Head)
    );
    assert_eq!((m[1].attr, m[1].amount), (Attr::MaxHealth, 4.0));
}

fn errors_of(body: &str) -> String {
    let src = format!("custom item \"x\":\n{body}");
    load(&src)
        .1
        .iter()
        .map(|e| format!("{}: {} {:?}", e.line, e.msg, e.suggestions))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn wrong_keys_and_values_are_load_errors() {
    for (body, want) in [
        (
            "    item: stick\n    raritty: epic\n",
            "3: unknown custom item key 'raritty' [\"rarity\"",
        ),
        (
            "    item: stick\n    rarity: epik\n",
            "unknown rarity 'epik' [\"epic\"",
        ),
        ("    item: nothing at all\n", "expected an item"),
        ("    lore: \"a\"\n", "needs 'item:"),
        ("    item: stick\n    max stack: 100\n", "from 1 to 99"),
        ("    item: stick\n    max stack: 0\n", "from 1 to 99"),
        (
            "    item: stick\n    max stack: 16\n    durability: 5\n",
            "can't stack",
        ),
        ("    item: stick\n    attack damage: NaN\n", "expected a number"),
        ("    item: stick\n    attack speed: inf\n", "expected a number"),
        ("    item: stick\n    armor: 4\n", "needs 'wear:'"),
        ("    item: stick\n    armor: 31\n    wear: head\n", "from 0 to 30"),
        ("    item: stick\n    glider: true\n", "needs 'wear:'"),
        ("    item: stick\n    model: \"Bad Model\"\n", "a model is one id"),
        ("    item: stick\n    lore: \"%player%\"\n", "fixed"),
        ("    item: stick\n    cooldown: soon\n", "expected a time"),
        (
            "    item: stick\n    food:\n        hungr: 1\n",
            "unknown food key 'hungr' [\"hunger\"",
        ),
        (
            "    item: stick\n    food:\n        effects: regen for 5 seconds\n",
            "unknown effect",
        ),
        (
            "    item: stick\n    tool:\n        mines: stonne\n",
            "did you mean 'stone'",
        ),
        (
            "    item: stick\n    tool:\n        mines: \"#minecraft:nope\"\n",
            "unknown block tag",
        ),
        (
            "    item: stick\n    on punch:\n        stop\n",
            "unknown item event 'punch'",
        ),
        ("    item: stick\n    on eat:\n        stop\n", "needs a 'food:'"),
        (
            "    item: apple\n    on eat:\n        cancel event\n",
            "can't be cancelled",
        ),
        ("    item: stick\n    on wear:\n        stop\n", "need 'wear:'"),
        ("    item: stick\n    item: stick\n", "written twice"),
        (
            "    item: stick\n    on right click:\n        fly to the moon\n",
            "4: can't understand",
        ),
    ] {
        let got = errors_of(body);
        assert!(got.contains(want), "{body}\ngot: {got}\nwant: {want}");
    }
    let lore = (0..65).map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(", ");
    assert!(errors_of(&format!("    item: stick\n    lore: {lore}\n")).contains("at most 64"));
    let fx = vec!["speed for 1 second"; 17].join(", ");
    assert!(
        errors_of(&format!("    item: stick\n    food:\n        effects: {fx}\n")).contains("at most 16")
    );
}

#[test]
fn ids_are_checked() {
    let long = "a".repeat(65);
    for bad in ["a b", "", "ü", long.as_str()] {
        let (_, errors) = load(&format!("custom item \"{bad}\":\n    item: stick\n"));
        assert!(errors[0].msg.contains("not an item id"), "{bad}: {errors:?}");
    }
    loaded("custom item \"My:pack/Ruby_1.2-a\":\n    item: stick\n");
    assert!(custom_items::get("my:pack/ruby_1.2-a").is_some());
}

#[test]
fn a_second_definition_is_an_error_and_is_left_out() {
    let mut e = Engine::default();
    let files = [
        (
            "a.carve".to_string(),
            "custom item \"x\":\n    item: stick\n".to_string(),
        ),
        (
            "b.carve".to_string(),
            "custom item \"x\":\n    item: paper\n    on right click:\n        broadcast \"b\"\n".to_string(),
        ),
    ];
    let (summary, errors) = e.load(&files);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].file == "b.carve" && errors[0].line == 1 && errors[0].msg.contains("defined twice"));
    assert_eq!(summary.triggers, 0);
    assert_eq!(custom_items::get("x").unwrap().base, "stick");
}

#[test]
fn reload_replaces_the_definitions() {
    let mut e = loaded(SPEC);
    assert!(custom_items::wants(ItemEv::Hit));
    e.reload(&[(
        "t.carve".to_string(),
        "custom item \"ruby_sword\":\n    item: stick\n".to_string(),
    )]);
    assert_eq!(custom_items::get("ruby_sword").unwrap().base, "stick");
    assert!(custom_items::get("apple_pie").is_none());
    assert!(!custom_items::wants(ItemEv::Hit));
    e.reload(&[]);
    assert!(!custom_items::any());
}

#[test]
fn item_values_give_count_and_compare_by_id() {
    let mut e = loaded(SPEC);
    let mut h = H::default();
    assert_eq!(
        run(&mut e, &mut h, "give custom item \"ruby_sword\" to player"),
        ["give 1 diamond_sword [ruby_sword]"]
    );
    assert_eq!(
        run(&mut e, &mut h, "give 3 of custom item \"APPLE_PIE\" to player"),
        ["give 3 paper [apple_pie]"]
    );
    assert_eq!(
        run(
            &mut e,
            &mut h,
            "add custom item \"apple_pie\" to player's inventory"
        ),
        ["give 1 paper [apple_pie]"]
    );
    assert_eq!(
        run(
            &mut e,
            &mut h,
            "remove custom item \"apple_pie\" from player's inventory"
        ),
        ["remove 1 [apple_pie]"]
    );
    assert_eq!(
        run(&mut e, &mut h, "refresh custom items of player"),
        ["refresh Steve"]
    );
    let real = |id: &str| custom_items::get(id).unwrap().value(false);
    let say = |e: &mut Engine, h: &mut H, cond: &str| {
        let src = format!(
            "command /c:\n    trigger:\n        if {cond}:\n            send \"yes\"\n        else:\n            send \"no\"\n"
        );
        let mut all = SPEC.to_string();
        all.push_str(&src);
        let (_, errors) = e.load(&[("t.carve".to_string(), all)]);
        assert!(errors.is_empty(), "{cond}: {errors:?}");
        h.calls.clear();
        e.run_command("c", Recipient::Player(steve()), "", h);
        h.calls.join(",")
    };
    h.held = Some(real("ruby_sword"));
    assert_eq!(
        say(&mut e, &mut h, "player's tool is custom item \"ruby_sword\""),
        "send yes"
    );
    assert_eq!(
        say(&mut e, &mut h, "player's tool is custom item \"apple_pie\""),
        "send no"
    );
    assert_eq!(say(&mut e, &mut h, "player's tool is diamond sword"), "send yes");
    assert_eq!(
        say(
            &mut e,
            &mut h,
            "custom item id of player's tool is \"ruby_sword\""
        ),
        "send yes"
    );
    // Same vanilla item, no id: not the custom item.
    h.held = Some(Value::Item {
        id: "diamond_sword".into(),
        count: 1,
        meta: Some(Box::new(ItemMeta {
            name: Some("&cRuby Sword".into()),
            ..ItemMeta::default()
        })),
    });
    assert_eq!(
        say(&mut e, &mut h, "player's tool is custom item \"ruby_sword\""),
        "send no"
    );
    assert_eq!(
        say(&mut e, &mut h, "custom id of player's tool is set"),
        "send no"
    );
    h.bag = vec![real("apple_pie"), real("ruby_sword")];
    assert_eq!(
        say(&mut e, &mut h, "player has custom item \"apple_pie\""),
        "send yes"
    );
    assert_eq!(
        say(&mut e, &mut h, "player has custom item \"ruby_helmet\""),
        "send no"
    );
    assert_eq!(
        say(&mut e, &mut h, "player doesn't have custom item \"ruby_helmet\""),
        "send yes"
    );
}

#[test]
fn all_custom_items_and_unknown_ids() {
    let mut e = loaded(SPEC);
    let mut h = H::default();
    let src = format!(
        "{SPEC}\ncommand /c:\n    trigger:\n        loop all custom items:\n            send custom item id of loop-value\n"
    );
    e.load(&[("t.carve".to_string(), src)]);
    h.calls.clear();
    e.run_command("c", Recipient::Player(steve()), "", &mut h);
    assert_eq!(h.calls, ["send apple_pie", "send ruby_helmet", "send ruby_sword"]);
    let got = run(&mut e, &mut h, "give custom item \"ruby_swrd\" to player");
    assert!(got[0].contains("did you mean \"ruby_sword\""), "{got:?}");
}

#[test]
fn item_triggers_run_only_for_their_item() {
    let mut e = loaded(&format!("{SPEC}\non right click:\n    broadcast \"any\"\n"));
    let mut h = H::default();
    let mut fire = |id: Option<&str>, ev, only| {
        h.calls.clear();
        let mut ctx = EventCtx::player(steve());
        ctx.item_hit = id.map(|id| {
            Box::new(ItemHit {
                id: id.into(),
                ev,
                only,
            })
        });
        e.fire(EventKind::RightClick, ctx, &mut h);
        h.calls.join(",")
    };
    assert_eq!(fire(None, ItemEv::RightClick, false), "broadcast any");
    assert_eq!(
        fire(Some("apple_pie"), ItemEv::RightClick, false),
        "broadcast any"
    );
    let both = fire(Some("ruby_sword"), ItemEv::RightClick, false);
    assert!(
        both.contains("send The ruby glows") && both.contains("broadcast any"),
        "{both}"
    );
    assert_eq!(
        fire(Some("ruby_sword"), ItemEv::RightClick, true),
        "send The ruby glows"
    );
}

#[test]
fn recipes_refuse_custom_items() {
    for (line, want) in [
        ("for stick using custom item \"apple_pie\"", "ingredient"),
        ("for custom item \"apple_pie\" using stick", "recipe result"),
    ] {
        let src = format!("{SPEC}\non load:\n    register shapeless recipe \"p\" {line}\n");
        let (_, errors) = load(&src);
        assert!(errors[0].msg.contains(want), "{errors:?}");
    }
}

#[test]
fn the_id_is_saved_with_a_variable() {
    loaded(SPEC);
    let v = custom_items::get("ruby_sword").unwrap().value(true);
    let Value::Item { meta: Some(m), .. } = v else {
        panic!()
    };
    let back = ItemMeta::from_json(&m.to_json()).unwrap();
    assert_eq!(back, m);
}

#[test]
fn the_in_game_script_loads() {
    loaded(include_str!(
        "../../../tests/ingame/areas/custom-items/custom-items.carve"
    ));
}

#[test]
fn the_example_loads() {
    loaded(include_str!("../../../examples/custom-items.carve"));
}
