//! The dialog syntax for Bedrock players: which form each dialog becomes and
//! what the answer does.

use carve_core::bedrock::{BedrockForm, FormElement};
use carve_core::player_flags::PlayerFlag;
use carve_core::*;

#[derive(Default)]
struct Mock {
    sent: Vec<String>,
    warnings: Vec<String>,
    forms: Vec<BedrockForm>,
    java: u32,
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, m: &str) {
        self.sent.push(m.to_string());
    }
    fn broadcast(&mut self, _: &str) {}
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, _: &str) -> Option<String> {
        Some("Bea".into())
    }
    fn find_player(&mut self, _: &str) -> Option<PlayerRef> {
        Some(bea())
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        false
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        0
    }
    fn log(&mut self, level: LogLevel, m: &str) {
        match level {
            LogLevel::Warn => self.warnings.push(m.to_string()),
            LogLevel::Error => panic!("{m}"),
            LogLevel::Info => {}
        }
    }
    fn player_flag(&mut self, p: &PlayerRef, flag: PlayerFlag) -> bool {
        flag == PlayerFlag::Bedrock && p.uuid == "b"
    }
    fn show_dialog(&mut self, _: &PlayerRef, _: &[u8]) -> Result<(), String> {
        self.java += 1;
        Ok(())
    }
    fn show_bedrock_form(&mut self, _: &PlayerRef, form: &BedrockForm) -> Result<u32, String> {
        self.forms.push(form.clone());
        Ok(self.forms.len() as u32 - 1)
    }
}

fn bea() -> PlayerRef {
    PlayerRef {
        uuid: "b".into(),
        name: "Bea".into(),
    }
}

const SCRIPT: &str = r#"command /menu:
    trigger:
        if player is a bedrock player:
            send "bedrock"
        if player is not on bedrock:
            send "java"
        open dialog titled "Menu" to player:
            add button "Heal":
                send "healed"
            add link button "Site" to "https://example.com"
            add button "Close"

command /ask:
    trigger:
        open dialog titled "Sure?" to player:
            add text "Really?"
            add button "Yes":
                send "yes"
            add button "No":
                send "no %dialog button%"

command /form:
    trigger:
        set {_gift} to "cake"
        open dialog titled "Form" to player:
            add text "Fill this in"
            add text input "name" labeled "Name" with default "Bea" with max length 5
            add number input "n" labeled "Amount" from 1 to 10
            add checkbox "ok" labeled "Agree"
            add choice "c" labeled "Colour" from "red", "green" and "blue"
            add button "Send":
                send "%dialog answer "name"%|%dialog answer "n"%|%dialog answer "ok"%|%dialog answer "c"%|%{_gift}%"
            add button "Close"

command /two:
    trigger:
        open dialog titled "Two" to player:
            add checkbox "ok" labeled "Agree"
            add button "Save" with tooltip "keeps it":
                send "save %dialog answer "ok"%"
            add button "Delete":
                send "delete"
"#;

fn setup() -> (Engine, Mock) {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), SCRIPT.into())]);
    assert!(errs.is_empty(), "{errs:?}");
    (e, Mock::default())
}

/// Open the dialog of a command and answer it.
fn answer(e: &mut Engine, h: &mut Mock, cmd: &str, data: Option<&str>) -> Vec<String> {
    e.run_command(cmd, Recipient::Player(bea()), "", h);
    h.sent.clear();
    let id = h.forms.len() as u32 - 1;
    assert!(e.form_response(bea(), id, data, h));
    // A form can be answered once.
    assert!(!e.form_response(bea(), id, data, h));
    std::mem::take(&mut h.sent)
}

#[test]
fn buttons_only_is_a_simple_form() {
    let (mut e, mut h) = setup();
    e.run_command("menu", Recipient::Player(bea()), "", &mut h);
    assert_eq!(h.sent, ["bedrock"]);
    assert_eq!(h.java, 0);
    let BedrockForm::Simple { title, buttons, .. } = &h.forms[0] else {
        panic!("{:?}", h.forms)
    };
    assert_eq!(title, "Menu");
    assert_eq!(buttons, &["Heal", "Site", "Close"]);
    assert_eq!(answer(&mut e, &mut h, "menu", Some("0")), ["healed"]);
    assert_eq!(
        answer(&mut e, &mut h, "menu", Some("1")),
        ["Site: https://example.com"]
    );
    assert!(answer(&mut e, &mut h, "menu", Some("2")).is_empty());
    assert!(answer(&mut e, &mut h, "menu", Some("7")).is_empty());
    assert!(answer(&mut e, &mut h, "menu", None).is_empty());
}

#[test]
fn two_buttons_and_a_text_is_a_modal_form() {
    let (mut e, mut h) = setup();
    assert_eq!(answer(&mut e, &mut h, "ask", Some("true")), ["yes"]);
    assert!(
        matches!(&h.forms[0], BedrockForm::Modal { content, button1, button2, .. }
        if content == "Really?" && button1 == "Yes" && button2 == "No")
    );
    assert_eq!(answer(&mut e, &mut h, "ask", Some("false")), ["no No"]);
}

#[test]
fn inputs_are_a_custom_form_and_fill_the_answers() {
    let (mut e, mut h) = setup();
    e.run_command("form", Recipient::Player(bea()), "", &mut h);
    let BedrockForm::Custom { elements, .. } = &h.forms[0] else {
        panic!("{:?}", h.forms)
    };
    assert_eq!(elements[0], FormElement::Label("Fill this in".into()));
    assert_eq!(elements[1], FormElement::Input("Name".into(), "Bea".into()));
    assert_eq!(
        elements[2],
        FormElement::Slider("Amount".into(), 1.0, 10.0, 1.0, 1.0)
    );
    assert_eq!(elements[3], FormElement::Toggle("Agree".into(), false));
    assert!(matches!(&elements[4], FormElement::Dropdown(_, o) if o.len() == 3));
    assert_eq!(elements[5], FormElement::Label("Submit: Send".into()));
    // With and without a null for the labels.
    for data in [r#"[null,"Robert\n",7.0,true,2,null]"#, r#"["Robert\n",7,true,2]"#] {
        assert_eq!(
            answer(&mut e, &mut h, "form", Some(data)),
            ["Rober|7|true|blue|cake"],
            "{data}"
        );
    }
    // Values the dialog never offered are dropped or clamped.
    assert_eq!(
        answer(&mut e, &mut h, "form", Some(r#"[5,99,"yes",9]"#)),
        ["<none>|10|<none>|<none>|cake"]
    );
    assert!(answer(&mut e, &mut h, "form", Some("[1,2]")).is_empty());
    assert!(answer(&mut e, &mut h, "form", Some("junk")).is_empty());
}

#[test]
fn several_buttons_with_inputs_get_an_action_dropdown() {
    let (mut e, mut h) = setup();
    assert_eq!(answer(&mut e, &mut h, "two", Some("[true,0]")), ["save true"]);
    assert_eq!(answer(&mut e, &mut h, "two", Some("[false,1]")), ["delete"]);
    assert!(answer(&mut e, &mut h, "two", Some("[false,5]")).is_empty());
    // Said once, not on every open.
    assert_eq!(h.warnings.len(), 1, "{:?}", h.warnings);
    assert!(h.warnings[0].contains("tooltips"));
}
