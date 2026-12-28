//! Syntax added after the 0.4 gap audit.

use carve_core::compile::{EventKind, compile_file};
use carve_core::entity_block_properties::{Get, Set};
use carve_core::inventories::InvClick;
use carve_core::live_props::{Lp, Step};
use carve_core::*;

#[derive(Default)]
struct Mock {
    sent: Vec<String>,
    errors: Vec<String>,
    set: Vec<(Lp, Value)>,
}

impl Host for Mock {
    fn send_message(&mut self, _to: &Recipient, text: &str) {
        self.sent.push(text.to_string());
    }
    fn broadcast(&mut self, text: &str) {
        self.sent.push(text.to_string());
    }
    fn send_title(&mut self, _p: &PlayerRef, _t: &str, _s: Option<&str>) {}
    fn send_action_bar(&mut self, _p: &PlayerRef, _t: &str) {}
    fn heal(&mut self, _p: &PlayerRef) {}
    fn set_health(&mut self, _p: &PlayerRef, _h: f64) {}
    fn kill(&mut self, _p: &PlayerRef) {}
    fn teleport(&mut self, _p: &PlayerRef, _x: f64, _y: f64, _z: f64) {}
    fn execute_command(&mut self, _c: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == "u1").then(|| "Steve".to_string())
    }
    fn find_player(&mut self, n: &str) -> Option<PlayerRef> {
        (n == "Steve").then(steve)
    }
    fn has_permission(&mut self, _p: &PlayerRef, _n: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _t: u64, _k: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn property_get(&mut self, q: Get<'_>) -> Option<Value> {
        match q {
            Get::Live(_, lp) => self
                .set
                .iter()
                .rev()
                .find(|(k, _)| *k == lp)
                .map(|(_, v)| v.clone()),
            Get::ExplodedBlocks => Some(Value::List(vec![Value::Num(1.0), Value::Num(2.0)])),
            _ => None,
        }
    }
    fn property_set(&mut self, s: Set<'_>) -> bool {
        match s {
            Set::Live(_, lp, v) => self.set.push((lp, v.clone())),
            _ => return false,
        }
        true
    }
    fn log(&mut self, level: LogLevel, msg: &str) {
        if level == LogLevel::Error {
            self.errors.push(msg.to_string());
        }
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn load(src: &str) -> Engine {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), src.to_string())]);
    assert!(
        errs.is_empty(),
        "{}",
        errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
    );
    e
}

fn run(body: &str) -> Mock {
    let body: String = body.lines().map(|l| format!("    {l}\n")).collect();
    let mut e = load(&format!("on join:\n{body}"));
    let mut h = Mock::default();
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    h
}

#[test]
fn entity_click_events_have_their_own_kinds() {
    let e = load(
        "on left click on zombie:\n    stop\non right click on a zombie:\n    stop\non click on entity:\n    stop\non left click:\n    stop\n",
    );
    for k in [
        EventKind::EntityAttack,
        EventKind::EntityClick,
        EventKind::EntityAnyClick,
        EventKind::LeftClick,
    ] {
        assert!(e.table().has_event(k), "{}", k.name());
    }
    assert!(!e.table().has_event(EventKind::Click));
    assert!(EventKind::EntityAttack.cancellable());
}

#[test]
fn speeds_set_add_and_reset() {
    let h = run(
        "set walk speed of player to 0.4\nadd 0.2 to player's walk speed\nsend \"%walk speed of player%\"\nreset walking speed of player\nsend \"%player's walk speed%\"\nset the flying speed of player to 5\nsend \"%fly speed of player%\"",
    );
    assert!(h.errors.is_empty(), "{:?}", h.errors);
    assert_eq!(h.sent, vec!["0.6", "0.2", "1"]);
}

#[test]
fn flight_mode_and_no_damage() {
    let h = run(
        "set flight mode of player to true\nsend \"%flight mode of player%\"\nreset player's fly mode\nsend \"%flight mode of player%\"\nset no damage ticks of player to 30\nremove 10 from player's invulnerability ticks\nsend \"%no damage ticks of player%\"\nset no damage time of player to 2 seconds",
    );
    assert!(h.errors.is_empty(), "{:?}", h.errors);
    assert_eq!(h.sent, vec!["true", "false", "20"]);
    assert_eq!(
        h.set.last(),
        Some(&(Lp::NoDamageTime, Value::Timespan { millis: 2000 }))
    );
}

#[test]
fn live_values_are_checked() {
    assert!(
        Lp::FlightMode
            .next(Some(Step::Add), None, &Value::Bool(true))
            .is_err()
    );
    assert!(
        Lp::WalkSpeed
            .next(Some(Step::Set), None, &Value::Text("fast".into()))
            .is_err()
    );
    assert_eq!(
        Lp::NoDamageTicks.next(Some(Step::Remove), Some(Value::Num(5.0)), &Value::Num(9.0)),
        Ok(Value::Num(0.0))
    );
}

#[test]
fn state_checks_compile() {
    for c in [
        "player is blocking",
        "player isn't defending with a shield",
        "player is sleeping",
        "player is climbing",
        "player is riptiding",
    ] {
        let src = format!("on join:\n    if {c}:\n        stop\n");
        assert!(compile_file("t.carve", &src).is_ok(), "{c}");
    }
}

#[test]
fn hotbar_button_reads_the_click() {
    let mut e = load("on inventory click:\n    send \"%the hotbar button%\"\n");
    for (hotbar, want) in [(Some(4), "4"), (None, "-1")] {
        let mut ctx = EventCtx::player(steve());
        ctx.inv = Some(Box::new(InvClick {
            custom: None,
            slot: 0,
            item: None,
            click: "number key".into(),
            menu: None,
            cursor: None,
            hotbar,
        }));
        let mut h = Mock::default();
        e.fire(EventKind::InventoryClick, ctx, &mut h);
        assert_eq!(h.sent, vec![want]);
    }
}

fn player_recipient() -> Recipient {
    Recipient::Player(steve())
}

#[test]
fn suggestions_section_fills_the_argument_being_typed() {
    let mut e = load(
        "command /warp [<text>] [<text>]:\n    suggestions:\n        set suggestions of arg-1 to \"home\", \"hub\" and \"shop\"\n        if arg-1 is \"home\":\n            set tab completions for position 2 to \"set\" and \"go\"\n        else:\n            add \"there\" to arg 2's suggestions\n    trigger:\n        stop\n",
    );
    let mut h = Mock::default();
    let mut ask = |typed: &str| e.suggest("warp", player_recipient(), typed, &mut h);
    assert_eq!(ask(""), ["home", "hub", "shop"]);
    assert_eq!(ask("H"), ["home", "hub"]);
    assert_eq!(ask("home "), ["set", "go"]);
    assert_eq!(ask("hub t"), ["there"]);
    assert!(ask("home set x").is_empty());
    assert!(h.errors.is_empty(), "{:?}", h.errors);
}

#[test]
fn on_tab_complete_of_one_command() {
    let mut e = load(
        "command /a [<text>]:\n    trigger:\n        stop\ncommand /b [<text>]:\n    trigger:\n        stop\non tab complete of \"/a\":\n    set tab completions to \"x\" and \"y\"\n    remove \"x\" from tab completions\n    add \"z\" to tab completions for position 1\n",
    );
    let mut h = Mock::default();
    assert_eq!(e.suggest("a", player_recipient(), "", &mut h), ["y", "z"]);
    assert!(e.suggest("b", player_recipient(), "", &mut h).is_empty());
    assert!(e.suggest("nothing", player_recipient(), "", &mut h).is_empty());
    assert!(e.has_suggestions("b"));
}

#[test]
fn current_input_is_the_word_being_typed() {
    let mut e = load(
        "command /c [<text>]:\n    suggestions:\n        set suggestions of arg-1 to \"%current input%x\"\n    trigger:\n        stop\n",
    );
    let mut h = Mock::default();
    assert_eq!(e.suggest("c", player_recipient(), "ab", &mut h), ["abx"]);
}

#[test]
fn several_word_suggestions_continue_what_is_typed() {
    let mut e = load(
        "command /bots [<text>] [<text>]:\n    suggestions:\n        set arg-1's suggestions to \"alone on\", \"alone off\" and \"auto\"\n    trigger:\n        stop\n",
    );
    let mut h = Mock::default();
    assert_eq!(
        e.suggest("bots", player_recipient(), "alone o", &mut h),
        ["on", "off"]
    );
    assert!(e.suggest("bots", player_recipient(), "auto ", &mut h).is_empty());
}

#[test]
fn suggestion_lists_are_bounded() {
    let mut e = load(
        "command /many [<text>]:\n    suggestions:\n        loop 1000 times:\n            add \"v%loop-number%\" to suggestions of arg-1\n    trigger:\n        stop\n",
    );
    let mut h = Mock::default();
    let got = e.suggest("many", player_recipient(), "", &mut h);
    assert_eq!(got.len(), carve_core::tab::MAX_VALUES);
}

#[test]
fn item_tooltips_and_item_flags() {
    use carve_core::item_meta::{TooltipOp, tooltip_shown, with_tooltip};
    let item = |ops: &[TooltipOp]| {
        with_tooltip(
            Value::Item {
                id: "diamond_sword".into(),
                count: 1,
                meta: None,
            },
            ops,
        )
    };
    let hidden = item(&[TooltipOp::Entire { hide: true }]);
    assert!(!tooltip_shown(&hidden, false));
    let extra = item(&[TooltipOp::Additional { hide: true }]);
    assert!(tooltip_shown(&extra, false));
    assert!(!tooltip_shown(&extra, true));
    let back = with_tooltip(hidden, &[TooltipOp::Entire { hide: false }]);
    assert!(tooltip_shown(&back, true));
    let mut e = load(
        "command /tip:\n    trigger:\n        set {_a} to diamond sword without entire tool tip\n        set {_b} to diamond sword with item flags hide enchants and hide_dye\n        set {_c} to stick with all item flags\n        set {_d} to stick\n        hide tooltip of {_d}\n        if tooltip of {_a} is hidden:\n            send \"a\" to player\n        if tooltip of {_b} is shown:\n            send \"b\" to player\n        if additional tooltip of {_c} is hidden:\n            send \"c\" to player\n        if tooltip of {_d} is hidden:\n            send \"d\" to player\n        reveal {_d}'s tooltip\n        if tooltip of {_d} is shown:\n            send \"e\" to player\n        give player {_b}\n",
    );
    let mut h = Mock::default();
    e.run_command("tip", player_recipient(), "", &mut h);
    assert_eq!(h.sent, vec!["a", "b", "c", "d", "e"]);
    assert!(h.errors.is_empty(), "{:?}", h.errors);
}

#[test]
fn entity_values_are_checked() {
    use carve_core::live_props::Step;
    let set = |lp: Lp, v: Value| lp.next(Some(Step::Set), None, &v);
    assert_eq!(set(Lp::SlimeSize, Value::Num(500.0)), Ok(Value::Num(127.0)));
    assert_eq!(
        set(Lp::PickupDelay, Value::Timespan { millis: 1_000_000 }),
        Ok(Value::Timespan { millis: 12_750 })
    );
    assert_eq!(
        set(Lp::Billboard, Value::Text("CENTER".into())),
        Ok(Value::Text("center".into()))
    );
    assert!(set(Lp::Billboard, Value::Text("up".into())).is_err());
    assert_eq!(set(Lp::BlockLight, Value::Num(99.0)), Ok(Value::Num(15.0)));
    assert_eq!(
        Lp::Brightness.next(None, None, &Value::None),
        Ok(Value::Num(-1.0))
    );
    assert!(Lp::SlimeSize.next(None, None, &Value::None).is_err());
    assert!(
        Lp::Charged
            .next(Some(Step::Add), None, &Value::Bool(true))
            .is_err()
    );
}

#[test]
fn entity_value_syntax_loads() {
    load(
        "command /e:\n    trigger:\n        set {_e} to last spawned entity\n        set age of {_e} to -24000\n        set {_e}'s entity size to 3\n        make {_e} charged\n        make {_e} not powered\n        set tamer of {_e} to player\n        delete owner of {_e}\n        set pickup delay of {_e} to 2 seconds\n        set item inside of {_e} to emerald\n        set billboard of {_e} to center\n        set glow color override of {_e} to \"red\"\n        set block light override of {_e} to 4\n        reset view range of {_e}\n        send \"%age of {_e}% %item inside of {_e}%\" to player\n",
    );
}

#[test]
fn world_events_load_with_their_values() {
    let e = load(
        "on tree grow:\n    broadcast \"%event-species% %event-bone-meal%\"\non creeper power:\n    broadcast \"%event-cause%\"\non aoe cloud effect:\n    set {_e::*} to event-affected-entities\non bell resonate:\n    broadcast \"%event-block%\"\non sign change:\n    broadcast \"%event-side%\"\non explode:\n    set {_b::*} to exploded blocks\n",
    );
    drop(e);
}

#[test]
fn exploded_blocks_needs_an_explode_event() {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[(
        "t.carve".into(),
        "on join:\n    set {_b::*} to exploded blocks\n".to_string(),
    )]);
    assert_eq!(errs.len(), 1);
}

#[test]
fn exploded_blocks_fill_a_list_variable() {
    let mut e = load(
        "on explode:\n    set {_b::*} to exploded blocks\n    broadcast \"%size of {_b::*}%\"\n    set {out} to size of {_b::*}\n",
    );
    let mut h = Mock::default();
    e.fire(
        EventKind::Game(carve_core::events_game::Ev::Explode),
        carve_core::events_game::make_ctx(carve_core::events_game::Ev::Explode, None, &[0.0; 5], &[], &[]),
        &mut h,
    );
    assert_eq!(h.errors, Vec::<String>::new());
    assert_eq!(h.sent, ["2"]);
}

#[test]
fn affected_entities_fill_a_list_variable() {
    let ev = carve_core::events_world_vehicles::ExtEvent::AreaCloudEffect;
    let mut e = load(
        "on aoe cloud effect:\n    set {_e::*} to event-affected-entities\n    broadcast \"%size of {_e::*}%\"\n",
    );
    let mut h = Mock::default();
    let mut ctx = EventCtx::player(steve());
    ctx.args = vec![
        Value::Num(1.0),
        Value::List(vec![Value::Num(2.0), Value::Num(3.0)]),
    ];
    e.fire(EventKind::WorldVehicles(ev), ctx, &mut h);
    assert_eq!(h.sent, ["2"]);
}

#[test]
fn server_and_block_facts_load() {
    drop(load(
        "on break:\n    broadcast \"%hardness of stone% %block hardness of dirt%\"\n    broadcast \"%break speed of event-block% %break speed of event-block for player%\"\n    broadcast \"%seed of player's world% %server tick rate% %server frozen state%\"\n    set {_p::*} to all permissions of player\n    loop permissions of player:\n        broadcast \"%loop-value%\"\n    if server is frozen:\n        stop\n    if the game isn't currently sprinting:\n        stop\n    if server is running normally:\n        stop\n    if chunk at player is a slime chunk:\n        stop\n",
    ));
}
