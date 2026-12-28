//! Server links, transfer, waypoints, mannequins, heads, cookies and the tick
//! rate: parsing, limits, packet bytes and tags typed by players.

use carve_core::compile::compile_file;
use carve_core::modern::wire::{self, WaypointOp};
use carve_core::modern::{
    Link, LinkLabel, MAX_LINKS, MAX_WAYPOINTS, Skin, TickInfo, Waypoint, icons, valid_host,
};
use carve_core::*;

#[derive(Default)]
struct Mock {
    calls: Vec<String>,
    packets: Vec<(PlayPacket, Vec<u8>)>,
    links: Vec<Vec<Link>>,
    world: String,
    rate: f64,
    frozen: bool,
    spawned: usize,
}

impl Host for Mock {
    fn send_message(&mut self, _to: &Recipient, text: &str) {
        self.calls.push(text.to_string());
    }
    fn broadcast(&mut self, text: &str) {
        self.calls.push(text.to_string());
    }
    fn send_title(&mut self, _p: &PlayerRef, _t: &str, _s: Option<&str>) {}
    fn send_action_bar(&mut self, _p: &PlayerRef, _t: &str) {}
    fn heal(&mut self, _p: &PlayerRef) {}
    fn set_health(&mut self, _p: &PlayerRef, _h: f64) {}
    fn kill(&mut self, _p: &PlayerRef) {}
    fn teleport(&mut self, _p: &PlayerRef, _x: f64, _y: f64, _z: f64) {}
    fn execute_command(&mut self, _c: &str) {}
    fn resolve_player(&mut self, _uuid: &str) -> Option<String> {
        Some("Steve".into())
    }
    fn find_player(&mut self, _name: &str) -> Option<PlayerRef> {
        None
    }
    fn has_permission(&mut self, _p: &PlayerRef, _node: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _ticks: u64, _token: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _level: LogLevel, msg: &str) {
        self.calls.push(format!("log {msg}"));
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![steve()]
    }
    fn player_location(&mut self, _p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((1.0, 64.0, 1.0, self.world.clone()))
    }
    fn set_server_links(&mut self, _p: &PlayerRef, links: &[Link]) -> Result<(), String> {
        self.links.push(links.to_vec());
        Ok(())
    }
    fn play_packet(&mut self, _p: &PlayerRef, k: PlayPacket, data: Vec<u8>) -> Result<(), String> {
        self.packets.push((k, data));
        Ok(())
    }
    fn transfer(&mut self, p: &PlayerRef, host: &str, port: u16) {
        self.calls.push(format!("transfer {} {host} {port}", p.name));
    }
    fn tick_info(&mut self) -> Option<TickInfo> {
        Some(TickInfo {
            rate: self.rate,
            frozen: self.frozen,
            sprinting: false,
            stepping: false,
        })
    }
    fn set_tick_rate(&mut self, rate: f32) {
        self.rate = f64::from(rate);
    }
    fn set_tick_frozen(&mut self, f: bool) {
        self.frozen = f;
    }
    fn spawn_entity(&mut self, kind: &str, _at: &carve_core::world_effects::FxPos) -> Option<EntityRef> {
        self.spawned += 1;
        Some(EntityRef {
            uuid: format!("e{}", self.spawned),
            kind: kind.to_string(),
        })
    }
    fn entity_network(&mut self, _e: &EntityRef) -> Option<(i32, String)> {
        Some((7, self.world.clone()))
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "00000000-0000-0000-0000-000000000001".into(),
        name: "Steve".into(),
    }
}

/// Load `body` as `on join`, run it and give back the mock.
fn run(body: &str) -> (Engine, Mock) {
    let mut e = Engine::default();
    let src = format!("on join:\n    {}\n", body.replace('\n', "\n    "));
    let (_, errors) = e.load(&[("a.carve".into(), src)]);
    assert!(errors.is_empty(), "{errors:?}");
    let mut h = Mock {
        world: "world".into(),
        rate: 20.0,
        ..Mock::default()
    };
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    (e, h)
}

fn errors(body: &str) -> String {
    let src = format!("on join:\n    {body}\n");
    match compile_file("a.carve", &src) {
        Ok(_) => String::new(),
        Err(errors) => errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

#[test]
fn syntax_that_loads() {
    for line in [
        "add server link \"Discord\" to \"https://example.com\"",
        "add server link bug report to \"https://example.com/bugs\" for player",
        "remove server link \"Discord\"",
        "remove server link website for player",
        "clear server links",
        "clear all server links for player",
        "transfer player to \"play.example.com\"",
        "transfer player to server \"play.example.com\" on port 25566",
        "show waypoint \"home\" at location(1, 2, 3) to player",
        "show waypoint \"home\" at player to player coloured dark red with icon \"bowtie\"",
        "show waypoint \"home\" at player to player colored \"#ff8800\"",
        "remove waypoint \"home\" from player",
        "clear waypoints of player",
        "spawn mannequin at player",
        "spawn a mannequin named \"Shop\" with skin of player at player",
        "spawn mannequin with skin of \"Notch\" with description \"Seller\" with pose crouching at player",
        "spawn mannequin at player\nset skin of last spawned entity to \"Notch\"",
        "spawn mannequin at player\nset mannequin description of last spawned entity to \"Hi\"",
        "spawn mannequin at player\nreset skin of last spawned entity",
        "spawn mannequin at player\nset pose of last spawned entity to sleeping",
        "spawn mannequin at player\nsend \"%skin of last spawned entity%\"",
        "send \"%head of player% hello <head:Notch> <sprite:block/stone>\"",
        "set {_x} to head of \"Notch\"",
        "set server tick rate to 40",
        "reset server tick rate",
        "send \"%server tick rate%\"",
        "freeze server",
        "unfreeze the server",
        "if server is frozen:\n    stop",
        "if server is not sprinting:\n    stop",
        "set cookie \"seen\" of player to \"yes\"",
        "request cookie \"seen\" from player",
    ] {
        run(line);
    }
    for src in [
        "on player transfer:\n    send \"%transfer host% %transfer port%\"\n    cancel event\n",
        "on cookie receive:\n    send \"%cookie key% %cookie value%\"\n",
        "on rightclick on a mannequin:\n    send \"%mannequin description of clicked mannequin%\"\n",
    ] {
        let out = compile_file("a.carve", src);
        assert!(out.is_ok(), "{src}: {:?}", out.err());
    }
}

#[test]
fn what_can_not_work_says_why() {
    for (line, part) in [
        ("hide player from locator bar", "locator bar"),
        ("show player on locator bar", "locator bar"),
        ("set locator bar range of player to 5", "locator bar"),
        ("reset locator bar range of player", "locator bar"),
        ("send \"%locator bar range of player%\"", "locator bar"),
        ("spawn immovable mannequin at player", "immovable"),
        ("spawn mannequin immovable at player", "immovable"),
        ("step server", "step or sprint"),
        ("sprint the server", "step or sprint"),
        ("if player was transferred:\n        stop", "transfer"),
        ("add server link \"x\" to \"ftp://a.b\"", "http"),
        ("set pose of player to flying", "pose"),
        ("show waypoint \"a\" at player to player coloured mauve", "color"),
    ] {
        let e = errors(line);
        assert!(e.contains(part), "{line}: {e}");
    }
    // Player values are only there in their own events.
    assert!(!errors("send \"%cookie value%\"").is_empty());
    assert!(!errors("send \"%transfer host%\"").is_empty());
}

#[test]
fn hosts_and_ports() {
    for ok in ["play.example.com", "localhost", "10.0.0.1", "::1", "a-b.c_d.net."] {
        assert!(valid_host(ok), "{ok}");
    }
    for bad in [
        "",
        "a b",
        "a/b",
        "a:1",
        "-a.com",
        "a..b",
        "999.999",
        "a\n",
        &"a".repeat(300),
    ] {
        assert!(!valid_host(bad), "{bad}");
    }
    let (_, h) = run("transfer player to \"a.net\" on port 25566");
    assert_eq!(h.calls, ["transfer Steve a.net 25566"]);
    for port in ["0", "65536", "1 / 0"] {
        let (_, h) = run(&format!("transfer player to \"a.net\" on port {port}"));
        assert!(!h.calls.iter().any(|c| c.starts_with("transfer")), "{port}");
    }
    // A host taken from text is checked at run time.
    let (_, h) = run("set {_h} to \"a.net; op me\"\ntransfer player to {_h}");
    assert!(
        !h.calls.iter().any(|c| c.starts_with("transfer")),
        "{:?}",
        h.calls
    );
}

#[test]
fn links_are_merged_and_capped() {
    let (_, h) = run(
        "add server link \"A\" to \"https://a.com\"\nadd server link \"B\" to \"https://b.com\" for player\nadd server link \"A\" to \"https://a2.com\"",
    );
    let last = h.links.last().expect("sent");
    let urls: Vec<&str> = last.iter().map(|l| l.url.as_str()).collect();
    assert_eq!(urls, ["https://a2.com", "https://b.com"]);
    let (_, h) = run("loop 100 times:\n    add server link \"l%loop-number%\" to \"https://a.com\"");
    assert_eq!(h.links.last().map(Vec::len), Some(MAX_LINKS));
    let (_, h) = run("add server link news to \"https://a.com\"\nremove server link news");
    assert_eq!(h.links.last().map(Vec::len), Some(0));
    assert_eq!(h.links[0][0].label, LinkLabel::Known(8));
}

#[test]
fn waypoint_bytes() {
    let w = Waypoint {
        name: "a".into(),
        world: "world".into(),
        x: 1,
        y: -1,
        z: 300,
        color: Some((1, 2, 3)),
        style: "minecraft:bowtie".into(),
        sent: false,
    };
    let mut want = vec![0, 0, 7];
    want.extend(b"carve:a");
    want.push(16);
    want.extend(b"minecraft:bowtie");
    want.extend([1, 1, 2, 3, 1, 1, 0xff, 0xff, 0xff, 0xff, 0x0f, 0xac, 0x02]);
    assert_eq!(wire::waypoint(WaypointOp::Track, &w), want);
    let mut gone = vec![1, 0, 7];
    gone.extend(b"carve:a");
    gone.push(17);
    gone.extend(b"minecraft:default");
    gone.extend([0, 0]);
    assert_eq!(wire::waypoint(WaypointOp::Untrack, &w), gone);
}

#[test]
fn waypoints_add_update_remove_and_follow_the_world() {
    let (mut e, mut h) = run(
        "show waypoint \"home\" at location(1, 64, 1) to player\nshow waypoint \"home\" at location(2, 64, 1) to player\nshow waypoint \"home\" at location(2, 64, 1) to player coloured red",
    );
    let ops: Vec<u8> = h.packets.iter().map(|(_, d)| d[0]).collect();
    assert_eq!(ops, [0, 2, 0]);
    h.packets.clear();
    h.world = "world_nether".into();
    e.modern_tick(5, &mut h);
    assert_eq!(h.packets.iter().map(|(_, d)| d[0]).collect::<Vec<_>>(), [1]);
    h.packets.clear();
    h.world = "world".into();
    e.modern_tick(10, &mut h);
    assert_eq!(h.packets.iter().map(|(_, d)| d[0]).collect::<Vec<_>>(), [0]);
    h.packets.clear();
    e.modern_respawn(&steve().uuid);
    e.modern_tick(15, &mut h);
    assert_eq!(h.packets.iter().map(|(_, d)| d[0]).collect::<Vec<_>>(), [0]);
    e.modern_quit(&steve().uuid);
    assert_eq!(e.modern.waypoint_count(&steve().uuid), 0);
}

#[test]
fn waypoints_are_capped() {
    let (e, _) = run("loop 500 times:\n    show waypoint \"w%loop-number%\" at player to player");
    assert_eq!(e.modern.waypoint_count(&steve().uuid), MAX_WAYPOINTS);
    // Bad numbers stop the line, no panic.
    let (e, _) = run("show waypoint \"w\" at location(1 / 0, 1, 1) to player");
    assert_eq!(e.modern.waypoint_count(&steve().uuid), 0);
}

#[test]
fn mannequin_bytes() {
    let skin = Skin {
        name: Some("Notch".into()),
        ..Skin::default()
    };
    let got = wire::mannequin(7, Some(&skin), Some(""));
    let mut want = vec![7, 17, 41, 0, 1, 5];
    want.extend(b"Notch");
    want.extend([0, 0, 0, 0, 0, 0, 19, 6, 0, 0xff]);
    assert_eq!(got, want);
    let full = Skin {
        name: Some("N".into()),
        id: Some([9; 16]),
        textures: Some(("v".into(), Some("s".into()))),
    };
    let got = wire::mannequin(7, Some(&full), None);
    let mut want = vec![7, 17, 41, 1];
    want.extend([9; 16]);
    want.extend([1, b'N', 1, 8]);
    want.extend(b"textures");
    want.extend([1, b'v', 1, 1, b's', 0, 0, 0, 0, 19, 6, 1, 10]);
    assert_eq!(&got[..want.len()], want);
}

#[test]
fn mannequin_looks_are_sent_and_kept() {
    let (mut e, mut h) = run("spawn mannequin with skin of \"Notch\" with description \"a\tb\" at player");
    e.modern_tick(1, &mut h);
    assert_eq!(h.packets.len(), 1);
    assert_eq!(h.packets[0].0, PlayPacket::EntityData);
    // Again only every second.
    e.modern_tick(2, &mut h);
    assert_eq!(h.packets.len(), 1);
    e.modern_tick(20, &mut h);
    assert_eq!(h.packets.len(), 2);
    assert!(e.modern.take_looks_changed());
    let saved = e.modern.save_looks();
    let mut other = Engine::default();
    other.modern.load_looks(&saved);
    other.modern.load_looks("junk\n\t\t\n");
    assert_eq!(other.modern.save_looks(), saved);
}

#[test]
fn tick_rate_is_clamped() {
    for (set, want) in [("40", 40.0), ("0", 1.0), ("-5", 1.0), ("1000000", 10_000.0)] {
        let (_, h) = run(&format!("set server tick rate to {set}"));
        assert_eq!(h.rate, want, "{set}");
    }
    let (_, h) = run("set server tick rate to 1 / 0");
    assert_eq!(h.rate, 20.0);
    let (_, h) = run("set server tick rate to 40\nsend \"%server tick rate%\"\nreset server tick rate");
    assert!(h.calls.contains(&"40".to_string()), "{:?}", h.calls);
    assert_eq!(h.rate, 20.0);
    let (_, h) = run("freeze server\nif server is frozen:\n    send \"yes\"");
    assert!(h.frozen && h.calls.contains(&"yes".to_string()));
}

#[test]
fn head_and_sprite_tags() {
    let (_, h) = run("send \"%head of player% hi %head of \"Notch\"%\"\nsend \"a%head of \"no space\"%b\"");
    assert_eq!(h.calls, ["<head:Steve> hi <head:Notch>", "ab"]);
    assert_eq!(colors::strip("a <head:Notch><sprite:block/stone>b"), "a b");
    assert!(icons::head_tag("x>\"}").is_empty());
    let parts = skbee_text::parse("<red><head:Notch> <sprite:item/diamond>");
    assert!(matches!(&parts[0].kind, skbee_text::Kind::Head(n) if n == "Notch"));
    assert!(parts[0].style.color.is_some());
    // Not tags: they stay as text.
    for s in ["<head:a b>", "<sprite:../x>", "<sprite:gui/x>", "<head:>"] {
        assert_eq!(skbee_text::plain(s), s, "{s}");
    }
    // Text a player typed, escaped, never becomes a head.
    let typed = skbee_text::escape("<head:Notch> <sprite:block/stone>");
    assert!(
        skbee_text::parse(&typed)
            .iter()
            .all(|p| matches!(p.kind, skbee_text::Kind::Text(_)))
    );
    let (_, h) = run("send \"%text component from \"<head:Notch>\"%\"");
    assert!(h.calls[0].starts_with("\\<"), "{:?}", h.calls);
}

#[test]
fn sprite_chat_bytes() {
    let got = wire::system_chat("<sprite:block/stone>", true);
    let text = String::from_utf8_lossy(&got);
    for part in ["extra", "sprite", "block/stone", "atlas", "minecraft:blocks"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(got[0], 10);
    assert_eq!(got.last(), Some(&1));
}

#[test]
fn cookie_answer_bytes() {
    assert_eq!(
        wire::cookie_response(b"\x03a:b\x01\x02hi"),
        Some(("a:b", Some(&b"hi"[..])))
    );
    assert_eq!(wire::cookie_response(b"\x03a:b\x00"), Some(("a:b", None)));
    for bad in [&b""[..], b"\x09a", b"\x01a\x01\x05x", b"\xff\xff\xff\xff"] {
        assert_eq!(wire::cookie_response(bad), None, "{bad:?}");
    }
}

#[test]
fn cookie_answers_only_for_asked_keys() {
    let mut e = Engine::default();
    let src = "on join:\n    set cookie \"seen\" of player to \"yes\"\n    request cookie \"seen\" from player\non cookie receive:\n    send \"%cookie key%=%cookie value%\"\n";
    let (_, errors) = e.load(&[("a.carve".into(), src.into())]);
    assert!(errors.is_empty(), "{errors:?}");
    let mut h = Mock::default();
    e.fire(EventKind::Join, EventCtx::player(steve()), &mut h);
    assert_eq!(h.packets[0].0, PlayPacket::StoreCookie);
    assert_eq!(h.packets[0].1, wire::store_cookie("carve:seen", b"yes"));
    assert_eq!(h.packets[1].1, wire::cookie_request("carve:seen"));
    e.cookie_response(steve(), "carve:other", Some(b"x"), &mut h);
    assert!(h.calls.is_empty());
    e.cookie_response(steve(), "carve:seen", Some(b"yes"), &mut h);
    e.cookie_response(steve(), "carve:seen", Some(b"again"), &mut h);
    assert_eq!(h.calls, ["seen=yes"]);
}
