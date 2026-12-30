//! Block entity properties (banner patterns, command block command, beehive
//! flower and bees, buried item) and the other server-side values.

use std::collections::HashMap;

use carve_core::block_ops::BlockPos;
use carve_core::compile::EventKind;
use carve_core::parity::{Change, HostOp};
use carve_core::server_things::SrvOp;
use carve_core::skbee_nbt::{Compound, Tag};
use carve_core::*;

#[derive(Default)]
struct Mock {
    out: Vec<String>,
    logs: Vec<String>,
    /// x -> (block id, block entity data)
    blocks: HashMap<i32, (String, Compound)>,
    tags: Vec<String>,
    width: f64,
    /// The other server calls, as text.
    calls: Vec<String>,
}

impl Mock {
    fn with(blocks: &[(i32, &str)]) -> Self {
        let mut m = Mock::default();
        for (x, id) in blocks {
            m.blocks.insert(*x, ((*id).into(), Compound::default()));
        }
        m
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
    fn resolve_player(&mut self, _uuid: &str) -> Option<String> {
        Some("Steve".into())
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
        Vec::new()
    }
    fn default_world(&mut self) -> Option<String> {
        Some("world".into())
    }
    fn block_type(&mut self, at: &BlockPos) -> Option<String> {
        Some(
            self.blocks
                .get(&at.x)
                .map_or_else(|| "air".into(), |b| b.0.clone()),
        )
    }
    fn block_entity_nbt(&mut self, _w: &str, x: i32, _y: i32, _z: i32) -> Option<Vec<u8>> {
        self.blocks.get(&x).and_then(|b| b.1.to_bytes().ok())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        None.or_else(|| {
            (name == "Steve").then(|| PlayerRef {
                uuid: "u1".into(),
                name: "Steve".into(),
            })
        })
    }
    fn player_location(&mut self, _p: &PlayerRef) -> Option<(f64, f64, f64, String)> {
        Some((8.0, 64.0, 9.0, "world".into()))
    }
    fn server_op(&mut self, op: SrvOp<'_>) -> Option<Value> {
        match op {
            SrvOp::Tags(_) => Some(Value::List(self.tags.iter().cloned().map(Value::Text).collect())),
            SrvOp::Tag(_, t, true) => {
                self.tags.push(t.into());
                None
            }
            SrvOp::Tag(_, t, false) => {
                self.tags.retain(|x| x != t);
                None
            }
            SrvOp::Drops(at, tool, _) => {
                self.calls.push(format!("drops {} {}", at.x, tool.is_some()));
                Some(Value::List(vec![Value::Item {
                    id: "cobblestone".into(),
                    count: 1,
                    meta: None,
                }]))
            }
            SrvOp::DisplaySize(_, _, new) => {
                if let Some(n) = new {
                    self.width = f64::from(n);
                }
                Some(Value::Num(self.width))
            }
            SrvOp::Charge(_, on) => {
                self.calls.push(format!("charge {on}"));
                None
            }
            SrvOp::Sleep(_, at) => {
                self.calls
                    .push(at.map_or_else(|| "wake".into(), |a| format!("sleep {} {} {}", a.x, a.y, a.z)));
                None
            }
            SrvOp::Completions(_, change, words) => {
                let how = match change {
                    Change::Add => "add",
                    Change::Remove => "remove",
                    _ => "set",
                };
                self.calls.push(format!("{how} {}", words.join(",")));
                None
            }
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

fn run(script: &str, host: &mut Mock) -> Vec<String> {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), script.into())]);
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    let ctx = EventCtx::player(PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    });
    e.fire(EventKind::Join, ctx, host);
    assert!(host.logs.is_empty(), "{:?}", host.logs);
    std::mem::take(&mut host.out)
}

#[test]
fn banner_patterns_of_a_block() {
    let mut mock = Mock::with(&[(1, "white_banner")]);
    let out = run(
        r#"
on join:
    add a creeper banner pattern colored red to banner patterns of block at location(1, 2, 3)
    add a flow banner pattern colored blue to the banner patterns of block at location(1, 2, 3)
    send "%banner patterns of block at location(1, 2, 3)%"
    send "%1st banner pattern of block at location(1, 2, 3)%"
    set 2nd banner pattern of block at location(1, 2, 3) to a globe banner pattern colored black
    send "%2nd banner pattern of block at location(1, 2, 3)%"
    set {_b} to location(1, 2, 3)
    remove a creeper banner pattern colored red from banner patterns of {_b}
    send "%banner patterns of {_b}%"
    clear banner patterns of {_b}
    send "%size of banner patterns of {_b}%"
"#,
        &mut mock,
    );
    assert_eq!(
        out,
        [
            "red creeper banner pattern and blue flow banner pattern",
            "red creeper banner pattern",
            "black globe banner pattern",
            "black globe banner pattern",
            "0"
        ]
    );
}

#[test]
fn numbered_patterns_of_an_item() {
    let out = run(
        r#"
on join:
    set {_b} to white banner
    set 2nd banner pattern of {_b} to a creeper banner pattern colored red
    send "%banner patterns of {_b}%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(out, ["gray base banner pattern and red creeper banner pattern"]);
}

#[test]
fn command_block_beehive_and_buried_item() {
    let mut mock = Mock::with(&[(1, "command_block"), (2, "beehive"), (3, "suspicious_sand")]);
    mock.blocks.get_mut(&2).map(|b| {
        b.1.insert("bees".into(), Tag::List(vec![Tag::Compound(Compound::default())]))
    });
    let out = run(
        r#"
on join:
    set command of block at location(1, 0, 0) to "/say hi"
    send "%command block command of block at location(1, 0, 0)%"
    reset command of block at location(1, 0, 0)
    if command of block at location(1, 0, 0) is not set:
        send "no command"
    set {_h} to location(2, 0, 0)
    set target flower of {_h} to location(4, 5, 6)
    send "%x of target flower of {_h}% %z of {_h}'s target flower%"
    delete target flower of {_h}
    if target flower of {_h} is not set:
        send "no flower"
    send "%stored entity count of {_h}% %maximum entity count of {_h}%"
    set brushable item of block at location(3, 0, 0) to emerald
    send "%buried item of block at location(3, 0, 0)%"
    clear brushable item of block at location(3, 0, 0)
    if brushable item of block at location(3, 0, 0) is not set:
        send "nothing buried"
"#,
        &mut mock,
    );
    assert_eq!(
        out,
        [
            "say hi",
            "no command",
            "4 6",
            "no flower",
            "1 3",
            "emerald",
            "nothing buried"
        ]
    );
}

#[test]
fn drops_tags_and_display_size() {
    let mut mock = Mock::with(&[(1, "stone")]);
    let out = run(
        r#"
on join:
    send "%drops of block at location(1, 2, 3)%"
    send "%all drops of block at location(1, 2, 3) using iron pickaxe%"
    add "vip" and "old" to scoreboard tags of player
    remove "old" from player's scoreboard tags
    send "%scoreboard tags of player%"
    if player has the scoreboard tag "vip":
        send "has"
    if player doesn't have scoreboard tag "old":
        send "not old"
    set scoreboard tags of player to "new"
    send "%scoreboard tags of player%"
    clear scoreboard tags of player
    send "%size of scoreboard tags of player%"
    set display width of player to 3
    add 1.5 to player's display width
    remove 1 from display width of player
    send "%display width of player%"
"#,
        &mut mock,
    );
    assert_eq!(
        out,
        [
            "cobblestone",
            "cobblestone",
            "vip",
            "has",
            "not old",
            "new",
            "0",
            "3.5"
        ]
    );
    assert_eq!(mock.calls, ["drops 1 false", "drops 1 true"]);
}

#[test]
fn charge_sleep_and_completions() {
    let mut mock = Mock::default();
    run(
        r#"
on join:
    make player charged
    uncharge player
    make player sleep
    make player go to sleep at location(1, 2, 3)
    make player wake up
    force player to stop sleeping
    add "Skript" and "Carve" to chat completions of player
    remove "Skript" from player's chat completions
    clear player's chat completions
"#,
        &mut mock,
    );
    assert_eq!(
        mock.calls,
        [
            "charge true",
            "charge false",
            "sleep 8 64 9",
            "sleep 1 2 3",
            "wake",
            "wake",
            "add Skript,Carve",
            "remove Skript",
            "set "
        ]
    );
}

#[test]
fn event_values_parse_in_their_events_only() {
    let load = |script: &str| {
        let mut e = Engine::default();
        let errs = e.load(&[("t.carve".into(), script.into())]).1;
        for x in &errs {
            println!("{x}");
        }
        errs.len()
    };
    assert_eq!(load("on unleash:\n    broadcast \"%unleash reason%\""), 0);
    assert_eq!(
        load("on entity breed:\n    broadcast \"%breeding mother% %breeding father% %bred offspring%\""),
        0
    );
    assert_eq!(load("on egg throw:\n    broadcast \"%the egg% %thrown egg%\""), 0);
    assert_eq!(
        load(
            "on send command list:\n    remove \"plugins\" from command list\n    broadcast \"%sent commands list%\""
        ),
        0
    );
    assert_eq!(
        load("on player picking a block:\n    broadcast \"%picked block% %picked item%\""),
        0
    );
    assert_eq!(load("on pick entity:\n    broadcast \"%the picked entity%\""), 0);
    assert_eq!(load("on player pick item:\n    cancel event"), 0);
    assert_ne!(load("on join:\n    broadcast \"%picked block%\""), 0);
    assert_ne!(load("on join:\n    broadcast \"%unleash reason%\""), 0);
}
