//! Config nodes over `config.sk`.

use carve_core::compile::EventKind;
use carve_core::config::Config;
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

#[test]
fn nodes_read_config_sk() {
    let mut mock = Mock::default();
    let mut e = Engine::default();
    let script = r#"
on join:
    set {_c} to the skript config
    set {_n} to node "economy" in the skript config
    send "%{_c}%/%name of {_n}%/%text value of {_n}%"
    send "%number value of node "number accuracy" of {_c}%"
    send "%boolean value at "send errors to ops" from {_c}%"
    send "%{_c}'s node "Economy"'s text value%"
    set {_all::*} to nodes of {_c}
    send "%size of {_all::*}%"
    if text value of node "nothing" of {_c} is not set:
        send "unset"
    send "%integer value of {_n}% end"
"#;
    let (_, errors) = e.load(&[("t.carve".into(), script.into())]);
    assert!(errors.is_empty(), "{errors:?}");
    let (config, warnings) =
        Config::parse("# c: d\neconomy: auto # why\nnumber accuracy: 3\nsend errors to ops: no\n");
    assert!(warnings.is_empty(), "{warnings:?}");
    e.apply_config(&config);
    let ctx = EventCtx::player(PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    });
    e.fire(EventKind::Join, ctx, &mut mock);
    assert_eq!(
        mock.out,
        [
            "config/economy/auto",
            "3",
            "false",
            "auto",
            "3",
            "unset",
            "<none> end"
        ]
    );
}

#[test]
fn value_at_a_path_and_node_parameters() {
    let mut mock = Mock::default();
    let mut e = Engine::default();
    let script = r#"
function show(n: node, c: config) :: text:
    return "%name of {_n}%,%{_c}%,%integer value at "number accuracy" in {_c}%"

on join:
    set {_c} to the skript config
    send show(node "economy" of {_c}, {_c})
    set {_v::*} to text values of nodes of {_c}
    send "%size of {_v::*}%"
    send "%{_c}'s node "economy"'s text value%"
"#;
    let (_, errors) = e.load(&[("t.carve".into(), script.into())]);
    assert!(errors.is_empty(), "{errors:?}");
    let ctx = EventCtx::player(PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    });
    e.fire(EventKind::Join, ctx, &mut mock);
    assert_eq!(mock.out, ["economy,config,4", "9", "carve"]);
}
