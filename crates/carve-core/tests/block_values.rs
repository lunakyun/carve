use std::collections::HashMap;

use carve_core::block_ops::BlockPos;
use carve_core::{Engine, EventCtx, EventKind, Host, LogLevel, PlayerRef, Recipient, Value};

#[derive(Default)]
struct Mock {
    out: Vec<String>,
    blocks: HashMap<(i32, i32, i32), String>,
    given: Vec<String>,
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, text: &str) {
        self.out.push(text.into());
    }
    fn broadcast(&mut self, text: &str) {
        self.out.push(text.into());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, _: &str) -> Option<String> {
        Some("Ann".into())
    }
    fn find_player(&mut self, _: &str) -> Option<PlayerRef> {
        None
    }
    fn online_players(&mut self) -> Vec<PlayerRef> {
        vec![player()]
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _: LogLevel, _: &str) {}
    fn block_type(&mut self, at: &BlockPos) -> Option<String> {
        Some(
            self.blocks
                .get(&(at.x, at.y, at.z))
                .cloned()
                .unwrap_or_else(|| "air".into()),
        )
    }
    fn set_block(&mut self, at: &BlockPos, id: &str) {
        self.blocks.insert((at.x, at.y, at.z), id.into());
    }
    fn default_world(&mut self) -> Option<String> {
        Some("world".into())
    }
    fn give_item(&mut self, _: &PlayerRef, id: &str, n: u32) {
        self.given.push(format!("{n} {id}"));
    }
}

fn player() -> PlayerRef {
    PlayerRef {
        uuid: "u-1".into(),
        name: "Ann".into(),
    }
}

fn run_with(src: &str, ctx: EventCtx, kind: EventKind, blocks: &[((i32, i32, i32), &str)]) -> (Engine, Mock) {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), src.into())]);
    assert!(errs.is_empty(), "{errs:?}");
    let mut m = Mock::default();
    for (at, id) in blocks {
        m.blocks.insert(*at, (*id).into());
    }
    e.fire(kind, ctx, &mut m);
    (e, m)
}

fn run(body: &str) -> (Engine, Mock) {
    let src = format!("on join:\n{body}");
    let mut ctx = EventCtx::player(player());
    ctx.block = None;
    run_with(&src, ctx, EventKind::Join, &[((1, 2, 3), "stone")])
}

#[test]
fn a_block_value_is_live_and_prints_its_type() {
    let (_, m) = run(
        "    set {_b} to block at location(1, 2, 3)\n    send \"%{_b}%|%block at location(1, 2, 3)%\" to player\n    set block at {_b} to dirt\n    send \"%{_b}%\" to player\n    send \"%location of {_b}%\" to player\n    send \"%location of block at location(1, 2, 3)%\" to player\n",
    );
    assert_eq!(m.out[0], "stone|stone");
    assert_eq!(m.out[1], "dirt");
    assert!(m.out[2].starts_with("x: 1, y: 2, z: 3"), "{:?}", m.out);
}

#[test]
fn comparisons_items_and_the_type_snapshot() {
    let (_, m) = run(
        "    set {_b} to block at location(1, 2, 3)\n    if {_b} is stone:\n        send \"is\" to player\n    if {_b} is not dirt:\n        send \"not\" to player\n    if {_b} is block at location(1, 2, 3):\n        send \"same\" to player\n    if {_b} is block at location(9, 9, 9):\n        send \"wrong\" to player\n    set {_t} to type of {_b}\n    give {_b} to player\n    set block at location(5, 5, 5) to {_b}\n    set block at {_b} to air\n    send \"%{_t}%|%{_b}%\" to player\n",
    );
    assert_eq!(m.out, ["is", "not", "same", "stone|air"]);
    assert_eq!(m.given, ["1 stone"]);
    assert_eq!(m.blocks[&(5, 5, 5)], "stone");
}

#[test]
fn lists_and_variable_names_keep_the_place() {
    let (e, m) = run(
        "    set {list::1} to block at location(1, 2, 3)\n    add block at location(4, 5, 6) to {list::*}\n    send \"%{list::*}%\" to player\n    set {v::%block at location(1, 2, 3)%} to 1\n    set {global} to block at location(1, 2, 3)\n",
    );
    assert_eq!(m.out, ["stone and air"]);
    assert!(
        e.vars
            .entries()
            .iter()
            .any(|(k, _)| k.starts_with("v::x: 1, y: 2, z: 3")),
        "{:?}",
        e.vars.entries()
    );
    let Some(Value::Location { block: true, .. }) = e.vars.get_ref("global") else {
        panic!("{:?}", e.vars.get_ref("global"));
    };
}

#[test]
fn event_block_and_block_parameters() {
    let src = "function show(b: block):\n    set {p} to {_b}\n    broadcast \"%{_b}%\"\non break:\n    set {_b} to event-block\n    set {kept} to event-block\n    show(event-block)\n    show(dirt)\n    if {_b} is event-block:\n        broadcast \"same place\"\n    broadcast \"%{_b}% %type of {_b}%\"\n";
    let mut ctx = EventCtx::player(player());
    ctx.block = Some("stone".into());
    ctx.block_at = Some((1.0, 2.0, 3.0, Some("world".into())));
    let (e, m) = run_with(src, ctx, EventKind::Break, &[((1, 2, 3), "stone")]);
    assert_eq!(m.out, ["stone", "dirt", "same place", "stone stone"]);
    assert!(matches!(
        e.vars.get_ref("kept"),
        Some(Value::Location { block: true, .. })
    ));
}

#[test]
fn a_block_being_placed_reads_as_what_was_placed() {
    let mut ctx = EventCtx::player(player());
    ctx.block = Some("oak_log".into());
    ctx.block_at = Some((1.0, 2.0, 3.0, Some("world".into())));
    let src = "on place:\n    set {_b} to event-block\n    broadcast \"%{_b}%\"\n";
    let (_, m) = run_with(src, ctx, EventKind::Place, &[]);
    assert_eq!(m.out, ["oak log"]);
}

#[test]
fn a_function_returns_a_block() {
    let (_, m) = run(
        "    set {_b} to here()\n    broadcast \"%{_b}%\"\nfunction here() :: block:\n    return block at location(1, 2, 3)\n",
    );
    assert_eq!(m.out, ["stone"]);
}
