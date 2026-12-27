//! Dialogs: the syntax, what is sent to the client, the answers, and what a
//! client can't do with a click.

use carve_core::compile::EventKind;
use carve_core::*;

#[derive(Default)]
struct Mock {
    /// (player uuid, dialog NBT)
    shown: Vec<(String, Vec<u8>)>,
    cleared: Vec<String>,
    sent: Vec<String>,
    logs: Vec<String>,
    failures: Vec<String>,
    waits: Vec<u64>,
    refuse: bool,
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, m: &str) {
        self.sent.push(m.to_string());
    }
    fn broadcast(&mut self, m: &str) {
        self.sent.push(m.to_string());
    }
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, c: &str) {
        panic!("dialogs must not run commands: {c}");
    }
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        match uuid {
            "u1" => Some("Steve".into()),
            "u2" => Some("Alex".into()),
            _ => None,
        }
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        [steve(), alex()]
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _: u64, token: u64) {
        self.waits.push(token);
    }
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, _: LogLevel, msg: &str) {
        self.logs.push(msg.to_string());
    }
    fn fail(&mut self, msg: &str) {
        self.failures.push(msg.to_string());
    }
    fn take_failures(&mut self) -> Vec<String> {
        std::mem::take(&mut self.failures)
    }
    fn show_dialog(&mut self, p: &PlayerRef, nbt: &[u8]) -> Result<(), String> {
        if self.refuse {
            return Err("no dialog: Steve plays Bedrock Edition".into());
        }
        self.shown.push((p.uuid.clone(), nbt.to_vec()));
        Ok(())
    }
    fn clear_dialog(&mut self, p: &PlayerRef) {
        self.cleared.push(p.uuid.clone());
    }
}

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: "u1".into(),
        name: "Steve".into(),
    }
}

fn alex() -> PlayerRef {
    PlayerRef {
        uuid: "u2".into(),
        name: "Alex".into(),
    }
}

fn engine(src: &str) -> Engine {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("test.carve".into(), src.into())]);
    assert!(errs.is_empty(), "{errs:?}");
    e
}

fn errors(src: &str) -> Vec<String> {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("test.carve".into(), src.into())]);
    errs.iter().map(|e| format!("{}: {}", e.line, e.msg)).collect()
}

/// A dialog's NBT in a short text form: `{k:v,...}`, `[..]`, `"text"`.
fn show(data: &[u8]) -> String {
    fn take<const N: usize>(d: &mut &[u8]) -> [u8; N] {
        let (a, b) = d.split_at(N);
        *d = b;
        a.try_into().unwrap()
    }
    fn string(d: &mut &[u8]) -> String {
        let n = usize::from(u16::from_be_bytes(take(d)));
        let (a, b) = d.split_at(n);
        *d = b;
        String::from_utf8_lossy(a).into_owned()
    }
    fn value(kind: u8, d: &mut &[u8]) -> String {
        match kind {
            1 => format!("{}b", take::<1>(d)[0]),
            3 => i32::from_be_bytes(take(d)).to_string(),
            5 => format!("{:?}f", f32::from_be_bytes(take(d))),
            8 => format!("\"{}\"", string(d)),
            9 => {
                let item = take::<1>(d)[0];
                let n = i32::from_be_bytes(take(d));
                let v: Vec<String> = (0..n).map(|_| value(item, d)).collect();
                format!("[{}]", v.join(","))
            }
            10 => {
                let mut v = Vec::new();
                loop {
                    let k = take::<1>(d)[0];
                    if k == 0 {
                        break;
                    }
                    let name = string(d);
                    v.push(format!("{name}:{}", value(k, d)));
                }
                format!("{{{}}}", v.join(","))
            }
            other => panic!("tag {other}"),
        }
    }
    let mut d = data;
    let kind = take::<1>(&mut d)[0];
    let out = value(kind, &mut d);
    assert!(d.is_empty());
    out
}

/// The click ids of the last dialog that was shown.
fn ids(h: &Mock) -> Vec<String> {
    let text = show(&h.shown.last().unwrap().1);
    text.match_indices("id:\"carve:")
        .map(|(i, _)| {
            let rest = &text[i + 4..];
            rest[..rest.find('"').unwrap()].to_string()
        })
        .collect()
}

enum V<'a> {
    S(&'a str),
    F(f32),
    B(u8),
}

fn payload(entries: &[(&str, V)]) -> Vec<u8> {
    fn string(out: &mut Vec<u8>, s: &str) {
        out.extend(u16::try_from(s.len()).unwrap().to_be_bytes());
        out.extend(s.as_bytes());
    }
    let mut out = vec![10];
    for (k, v) in entries {
        out.push(match v {
            V::S(_) => 8,
            V::F(_) => 5,
            V::B(_) => 1,
        });
        string(&mut out, k);
        match v {
            V::S(s) => string(&mut out, s),
            V::F(f) => out.extend(f.to_be_bytes()),
            V::B(b) => out.push(*b),
        }
    }
    out.push(0);
    out
}

fn run(e: &mut Engine, h: &mut Mock, name: &str) {
    e.run_command(name, Recipient::Player(steve()), "", h);
}

const SHOP: &str = r#"command /shop:
    trigger:
        set {_greet} to "Thanks"
        open dialog titled "&6Shop" to player:
            add text "Pick something nice"
            add item diamond sword with description "Sharp"
            add text input "name" labelled "Your name" with default "x" with max length 8
            add number input "amount" labelled "How many" from 1 to 64 with step 1 with default 1
            add checkbox "gift" labelled "Is it a gift?" checked
            add choice "color" labeled "Color" from "Red", "&9Blue" and "Green"
            add button "Buy" with tooltip "Costs 5":
                send "%{_greet}%: %dialog answer "amount"% in %answer "color"% for %answer "name"%"
                if dialog answer "gift" is true:
                    send "wrapped by %dialog button%"
                if dialog answer "nothing" is not set:
                    send "unset"
                set {_twice} to dialog answer "amount" * 2
                send "%{_twice}%" to player
            add link button "Website" to "https://example.com"
            add button "Close"
on dialog click:
    send "click %dialog button%"
"#;

fn good() -> Vec<u8> {
    payload(&[
        ("name", V::S("Notch")),
        ("amount", V::F(3.0)),
        ("gift", V::B(1)),
        ("color", V::S("1")),
    ])
}

#[test]
fn the_whole_dialog_is_built_as_typed_nbt() {
    let mut e = engine(SHOP);
    let mut h = Mock::default();
    run(&mut e, &mut h, "shop");
    assert_eq!(h.shown.len(), 1);
    assert_eq!(h.shown[0].0, "u1");
    let text = show(&h.shown[0].1);
    let ids = ids(&h);
    assert_eq!(ids.len(), 2);
    let want = concat!(
        r##"{type:"minecraft:multi_action",title:{text:"Shop",color:"#ffaa00"},"##,
        r#"body:[{type:"minecraft:plain_message",contents:{text:"Pick something nice"}},"#,
        r#"{type:"minecraft:item",item:{id:"minecraft:diamond_sword",count:1},description:{contents:{text:"Sharp"}}}],"#,
        r#"inputs:[{type:"minecraft:text",key:"name",label:{text:"Your name"},initial:"x",max_length:8},"#,
        r#"{type:"minecraft:number_range",key:"amount",label:{text:"How many"},start:1.0f,end:64.0f,step:1.0f,initial:1.0f},"#,
        r#"{type:"minecraft:boolean",key:"gift",label:{text:"Is it a gift?"},initial:1b},"#,
        r#"{type:"minecraft:single_option",key:"color",label:{text:"Color"},options:[{id:"0",display:{text:"Red"}},"#,
        r##"{id:"1",display:{text:"Blue",color:"#5555ff"}},{id:"2",display:{text:"Green"}}]}],"##,
        r#"actions:[{label:{text:"Buy"},tooltip:{text:"Costs 5"},action:{type:"minecraft:dynamic/custom",id:"A"}},"#,
        r#"{label:{text:"Website"},action:{type:"minecraft:open_url",url:"https://example.com"}},"#,
        r#"{label:{text:"Close"},action:{type:"minecraft:dynamic/custom",id:"B"}}],columns:2}"#,
    );
    assert_eq!(
        text,
        want.replace("\"A\"", &format!("\"{}\"", ids[0]))
            .replace("\"B\"", &format!("\"{}\"", ids[1]))
    );
}

#[test]
fn answers_reach_the_button_code_and_the_event() {
    let mut e = engine(SHOP);
    let mut h = Mock::default();
    run(&mut e, &mut h, "shop");
    let id = ids(&h)[0].clone();
    e.dialog_click(steve(), &id, Some(&good()), &mut h);
    assert_eq!(
        h.sent,
        [
            "click Buy",
            "Thanks: 3 in Blue for Notch",
            "wrapped by Buy",
            "unset",
            "6"
        ]
    );
    assert!(h.logs.is_empty(), "{:?}", h.logs);
}

#[test]
fn a_click_counts_once() {
    let mut e = engine(SHOP);
    let mut h = Mock::default();
    run(&mut e, &mut h, "shop");
    let ids = ids(&h);
    e.dialog_click(steve(), &ids[1], Some(&good()), &mut h);
    assert_eq!(h.sent, ["click Close"]);
    e.dialog_click(steve(), &ids[1], Some(&good()), &mut h);
    e.dialog_click(steve(), &ids[0], Some(&good()), &mut h);
    assert_eq!(h.sent, ["click Close"]);
}

#[test]
fn forged_ids_and_other_players_do_nothing() {
    let mut e = engine(SHOP);
    let mut h = Mock::default();
    run(&mut e, &mut h, "shop");
    let id = ids(&h)[0].clone();
    let base = id.rsplit_once('/').unwrap().0;
    let forged = [
        format!("carve:dlg/{}/0", "0".repeat(32)),
        // The link button, a button that is not there, and odd numbers.
        format!("{base}/1"),
        format!("{base}/3"),
        format!("{base}/00"),
        format!("{base}/+0"),
        format!("{base}/"),
        base.to_string(),
        "carve:dlg/".to_string(),
    ];
    for f in &forged {
        e.dialog_click(steve(), f, Some(&good()), &mut h);
    }
    e.dialog_click(alex(), &id, Some(&good()), &mut h);
    assert!(h.sent.is_empty(), "{:?}", h.sent);
    // The real click still works afterwards.
    e.dialog_click(steve(), &id, Some(&good()), &mut h);
    assert_eq!(h.sent[0], "click Buy");
}

#[test]
fn a_bad_payload_is_ignored_and_does_not_use_up_the_click() {
    let mut e = engine(SHOP);
    let mut h = Mock::default();
    run(&mut e, &mut h, "shop");
    let id = ids(&h)[0].clone();
    let good = good();
    let bad: [&[u8]; 4] = [&good[..good.len() - 1], &[10, 99], &[8, 0, 0], &[10; 100]];
    for p in bad {
        e.dialog_click(steve(), &id, Some(p), &mut h);
    }
    assert!(h.sent.is_empty());
    e.dialog_click(steve(), &id, Some(&good), &mut h);
    assert!(!h.sent.is_empty());
}

#[test]
fn values_are_checked_against_the_declaration() {
    let mut e = engine(SHOP);
    let mut h = Mock::default();
    run(&mut e, &mut h, "shop");
    let id = ids(&h)[0].clone();
    let p = payload(&[
        ("name", V::S("a very long name")),
        ("amount", V::F(1.0e9)),
        ("gift", V::S("true")),
        ("color", V::S("3")),
        ("extra", V::S("x")),
    ]);
    e.dialog_click(steve(), &id, Some(&p), &mut h);
    assert_eq!(h.sent[1], "Thanks: 64 in <none> for a very l");
    assert!(!h.sent.iter().any(|m| m.starts_with("wrapped")));

    for bad in [f32::NAN, f32::INFINITY] {
        h.sent.clear();
        run(&mut e, &mut h, "shop");
        let id = ids(&h)[0].clone();
        e.dialog_click(steve(), &id, Some(&payload(&[("amount", V::F(bad))])), &mut h);
        assert!(h.sent[1].starts_with("Thanks: <none> in"), "{:?}", h.sent);
    }
}

#[test]
fn a_new_dialog_close_quit_and_reload_forget_the_old_one() {
    let src = r#"command /a:
    trigger:
        open dialog titled "A" to player:
            add button "Go":
                send "ran"
command /shut:
    trigger:
        close dialog of player
command /shut2:
    trigger:
        close player's dialog
"#;
    let mut e = engine(src);
    let mut h = Mock::default();
    run(&mut e, &mut h, "a");
    let first = ids(&h)[0].clone();
    run(&mut e, &mut h, "a");
    let second = ids(&h)[0].clone();
    assert_ne!(first, second);
    e.dialog_click(steve(), &first, None, &mut h);
    assert!(h.sent.is_empty());

    run(&mut e, &mut h, "shut");
    assert_eq!(h.cleared, ["u1"]);
    e.dialog_click(steve(), &second, None, &mut h);

    run(&mut e, &mut h, "a");
    run(&mut e, &mut h, "shut2");
    assert_eq!(h.cleared.len(), 2);
    assert_eq!(e.open_dialogs(), 0);

    run(&mut e, &mut h, "a");
    e.fire(EventKind::Quit, EventCtx::player(steve()), &mut h);
    assert_eq!(e.open_dialogs(), 0);

    run(&mut e, &mut h, "a");
    e.dialog_forget("u1");
    assert_eq!(e.open_dialogs(), 0);

    run(&mut e, &mut h, "a");
    let before = ids(&h)[0].clone();
    e.reload(&[("test.carve".into(), src.into())]);
    e.dialog_click(steve(), &before, None, &mut h);
    assert!(h.sent.is_empty(), "{:?}", h.sent);
}

#[test]
fn cancelling_the_event_stops_the_button_and_other_ids_pass_through() {
    let src = r#"command /a:
    trigger:
        open a new dialog titled "A" with 3 columns that can't be closed with escape to player:
            add button "Go":
                send "ran"
on dialog click:
    send "%dialog click id%|%dialog button%|%dialog answer "x"%"
    cancel event
"#;
    let mut e = engine(src);
    let mut h = Mock::default();
    run(&mut e, &mut h, "a");
    let text = show(&h.shown[0].1);
    assert!(text.contains("can_close_with_escape:0b"), "{text}");
    assert!(text.ends_with("columns:3}"), "{text}");
    let id = ids(&h)[0].clone();
    assert!(e.dialog_click(steve(), &id, None, &mut h));
    assert_eq!(h.sent, [format!("{id}|Go|<none>")]);
    h.sent.clear();
    let other = payload(&[("x", V::S("y"))]);
    assert!(e.dialog_click(steve(), "mypack:hello", Some(&other), &mut h));
    assert_eq!(h.sent, ["mypack:hello|mypack:hello|<none>"]);
}

#[test]
fn each_button_keeps_the_local_variables_it_was_added_with() {
    let src = r#"command /a:
    trigger:
        show dialog to player titled "Warps":
            loop "a", "b" and "c":
                set {_w} to loop-value
                add button "%{_w}%":
                    send "to %{_w}%"
                    wait 1 tick
                    send "done %{_w}%"
            set {_w} to "changed"
"#;
    let mut e = engine(src);
    let mut h = Mock::default();
    run(&mut e, &mut h, "a");
    let ids = ids(&h);
    assert_eq!(ids.len(), 3);
    e.dialog_click(steve(), &ids[1], None, &mut h);
    assert_eq!(h.sent, ["to b"]);
    let token = h.waits.pop().unwrap();
    e.resume(token, &mut h);
    assert_eq!(h.sent, ["to b", "done b"]);
}

#[test]
fn a_dialog_with_no_buttons_is_a_notice_with_close() {
    let mut e = engine(
        "command /a:\n    trigger:\n        open dialog titled \"Hi\" to player:\n            add text \"there\"\n",
    );
    let mut h = Mock::default();
    run(&mut e, &mut h, "a");
    let text = show(&h.shown[0].1);
    assert!(text.starts_with("{type:\"minecraft:notice\""), "{text}");
    assert!(text.ends_with("action:{label:{text:\"Close\"}}}"), "{text}");
}

#[test]
fn choices_from_a_list_and_item_names() {
    let src = r#"command /a:
    trigger:
        set {_c::*} to "x" and "y"
        set {_i} to diamond named "&bShiny"
        open dialog titled "A" to player:
            add item {_i}
            add choice "c" labelled "C" from {_c::*}
            add text input "t" labelled "T"
            add number input "n" labelled "N" from 0.5 to 2
"#;
    let mut e = engine(src);
    let mut h = Mock::default();
    run(&mut e, &mut h, "a");
    let text = show(&h.shown[0].1);
    assert!(
        text.contains(r##"components:{minecraft:custom_name:{text:"Shiny",color:"#55ffff"}}"##),
        "{text}"
    );
    assert!(
        text.contains(r#"options:[{id:"0",display:{text:"x"}},{id:"1",display:{text:"y"}}]"#),
        "{text}"
    );
    assert!(text.contains(r#"label:{text:"T"},max_length:32}"#), "{text}");
    // No step for a range that is not whole.
    assert!(text.contains("start:0.5f,end:2.0f}"), "{text}");
}

#[test]
fn hostile_text_stays_text() {
    let mut e = engine(
        "command /a <text>:\n    trigger:\n        open dialog titled \"%arg-1%\" to player:\n            add button \"%arg-1%\"\n",
    );
    let mut h = Mock::default();
    let evil = "x\"}],action:{type:\"run_command\"\\";
    e.run_command("a", Recipient::Player(steve()), evil, &mut h);
    let text = show(&h.shown[0].1);
    assert!(
        text.starts_with(&format!(
            "{{type:\"minecraft:multi_action\",title:{{text:\"{evil}\"}}"
        )),
        "{text}"
    );
}

#[test]
fn problems_name_the_line() {
    let mut e = engine(
        "command /a <text> <number>:\n    trigger:\n        open dialog titled \"A\" to player:\n            add text input arg-1 labelled \"K\"\n            add number input \"n\" labelled \"N\" from 5 to arg-2\n",
    );
    let mut h = Mock::default();
    e.run_command("a", Recipient::Player(steve()), "bad-key 9", &mut h);
    assert!(h.logs.iter().any(|l| l.contains("test.carve:4")), "{:?}", h.logs);
    h.logs.clear();
    e.run_command("a", Recipient::Player(steve()), "k 1", &mut h);
    assert!(h.logs.iter().any(|l| l.contains("test.carve:5")), "{:?}", h.logs);
    assert!(h.shown.is_empty());

    // A player who can't see dialogs: a warning with the line, nothing kept.
    let mut e = engine(
        "command /a:\n    trigger:\n        open dialog titled \"A\" to player:\n            add button \"B\"\n",
    );
    let mut h = Mock {
        refuse: true,
        ..Mock::default()
    };
    run(&mut e, &mut h, "a");
    assert_eq!(h.logs, ["test.carve:3: no dialog: Steve plays Bedrock Edition"]);
    assert_eq!(e.open_dialogs(), 0);
}

#[test]
fn load_errors() {
    let head = "command /a:\n    trigger:\n";
    let inside = |line: &str| {
        errors(&format!(
            "{head}        open dialog titled \"A\" to player:\n            {line}\n"
        ))
    };
    for (line, want) in [
        ("add text input \"a b\" labelled \"x\"", "may only use letters"),
        ("add link button \"x\" to \"javascript:alert(1)\"", "http://"),
        ("add checkbox \"a\"", "key and a label"),
        ("add choice \"a\" labelled \"x\"", "a choice needs"),
        (
            "open dialog titled \"B\" to player:\n                add text \"x\"",
            "inside another",
        ),
    ] {
        let got = inside(line);
        assert!(
            got.len() == 1 && got[0].starts_with("4: ") && got[0].contains(want),
            "{line}: {got:?}"
        );
    }
    let got = errors(&format!(
        "{head}        open dialog to player:\n            add text \"x\"\n"
    ));
    assert!(got[0].starts_with("3: a dialog needs a title"), "{got:?}");
    let got = errors(&format!("{head}        add button \"x\"\n"));
    assert!(got[0].contains("only works inside"), "{got:?}");
    let got = errors(&format!("{head}        open dialog titled \"x\" to player\n"));
    assert!(got[0].contains("needs ':'"), "{got:?}");
    let got = errors(&format!("{head}        send \"%answer \"x\"%\"\n"));
    assert!(!got.is_empty(), "'answer' alone only works in a click");
    let got = inside("add button \"b\":\n                cancel event");
    assert!(got[0].contains("dialog button"), "{got:?}");
}

#[test]
fn a_variable_named_answer_still_works_and_add_to_lists_stays() {
    let src = r#"command /a:
    trigger:
        open dialog titled "A" to player:
            set {_l::*} to "q"
            add "text" to {_l::*}
            loop {_l::*}:
                add text loop-value
"#;
    let mut e = engine(src);
    let mut h = Mock::default();
    run(&mut e, &mut h, "a");
    assert_eq!(show(&h.shown[0].1).matches("plain_message").count(), 2);
}
