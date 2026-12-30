//! `within` and `transformed using`.

use carve_core::compile::EventKind;
use carve_core::item_meta::ItemMeta;
use carve_core::*;

#[derive(Default)]
struct Mock {
    out: Vec<String>,
    held: Option<(String, ItemMeta)>,
    logs: Vec<String>,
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
    fn find_player(&mut self, _name: &str) -> Option<PlayerRef> {
        None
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
    fn held_item(&mut self, _p: &PlayerRef) -> Option<(String, u32)> {
        self.held.as_ref().map(|(id, _)| (id.clone(), 1))
    }
    fn held_item_meta(&mut self, _p: &PlayerRef) -> Option<ItemMeta> {
        self.held.as_ref().map(|(_, m)| m.clone())
    }
    fn set_held_item_meta(&mut self, _p: &PlayerRef, m: &ItemMeta) -> bool {
        match &mut self.held {
            Some(h) => {
                h.1 = m.clone();
                true
            }
            None => false,
        }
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
fn values_within_a_list_are_picked_by_type() {
    let out = run(
        r#"
on join:
    set {_l::*} to "something", 10, "test", 2.5 and true
    send "%strings within {_l::*}%"
    send "%numbers within {_l::*}%"
    send "%integers within {_l::*}%"
    send "%booleans within {_l::*}%"
    send "%size of values within {_l::*}%"
    set {_v} to "x"
    send "%the value within {_v}%"
    set {_s::*} to strings within {_l::*}
    send "%size of {_s::*}%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(
        out,
        ["something and test", "10 and 2.5", "10", "true", "5", "x", "2"]
    );
}

#[test]
fn a_list_is_transformed_with_input() {
    let out = run(
        r#"
on join:
    set {_a::*} to 1, 2 and 3
    set {_b::*} to {_a::*} transformed using [input * 2 - 1]
    send "%{_b::*}%"
    set {_c::*} to {_b::*} mapped with ("n%input%")
    send "%{_c::*}%"
    send "%{_a::*} transformed using [input + 1]%"
    loop {_a::*} transformed using [input * 10]:
        send "%loop-value%"
"#,
        &mut Mock::default(),
    );
    assert_eq!(
        out,
        ["1, 3 and 5", "n1, n3 and n5", "2, 3 and 4", "10", "20", "30"]
    );
}
