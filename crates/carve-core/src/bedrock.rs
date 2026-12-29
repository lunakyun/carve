//! The dialog syntax for Bedrock players.
//!
//! Bedrock has no dialogs, only three kinds of forms. A dialog is shown as the
//! nearest one: with inputs a custom form, with two buttons and a text a modal
//! form, else a simple form (a list of buttons). The answer runs the same
//! button code and fills `dialog answer` the same way (see `dialogs`).

use crate::value::Value;

/// One line of a custom form.
#[derive(Debug, Clone, PartialEq)]
pub enum FormElement {
    Label(String),
    /// Text, on at first.
    Toggle(String, bool),
    /// Text, lowest, highest, step, start.
    Slider(String, f64, f64, f64, f64),
    /// Text and the choices; the first is picked at the start.
    Dropdown(String, Vec<String>),
    /// Text and what is written in it at the start.
    Input(String, String),
}

/// A form as the host sends it.
#[derive(Debug, Clone, PartialEq)]
pub enum BedrockForm {
    Simple {
        title: String,
        content: String,
        buttons: Vec<String>,
    },
    Modal {
        title: String,
        content: String,
        button1: String,
        button2: String,
    },
    Custom {
        title: String,
        elements: Vec<FormElement>,
    },
}

/// What a dialog input may hold.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Declared {
    Text { max: usize },
    Number { min: f64, max: f64 },
    Check,
    Choice { options: Vec<String> },
}

/// A dialog button, as far as the form needs it.
pub(crate) struct FormButton<'a> {
    pub label: &'a str,
    pub url: Option<&'a str>,
    pub has_code: bool,
}

/// How an answer maps back to the dialog.
#[derive(Debug, Clone)]
pub(crate) enum FormMap {
    /// The dialog button behind each form button (`None`: the added "Close").
    Buttons(Vec<Option<usize>>),
    /// The dialog button behind "yes" and "no".
    Modal(usize, usize),
    Custom {
        /// The input behind each element of the form.
        inputs: Vec<CustomSlot>,
        /// The buttons Submit can stand for.
        buttons: Vec<usize>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CustomSlot {
    Label,
    Input(usize),
    /// The dropdown that says which button Submit means.
    Action,
}

/// What the player did with a form.
pub(crate) enum Pressed {
    /// Closed, or an answer that fits no part of the form.
    Nothing,
    /// A dialog button, with the answers of the inputs.
    Button(usize, Vec<(usize, Value)>),
    /// Submitted a form that has inputs but no button.
    Submit,
}

/// "Close" and "Cancel" without code do what the X of a form does.
fn only_closes(b: &FormButton) -> bool {
    let label = crate::colors::strip(b.label).to_ascii_lowercase();
    !b.has_code && b.url.is_none() && matches!(label.trim(), "close" | "cancel")
}

/// The form for a dialog. `inputs` pairs each input's element with its kind.
pub(crate) fn build(
    title: &str,
    texts: &[String],
    inputs: &[FormElement],
    buttons: &[FormButton],
) -> (BedrockForm, FormMap) {
    let title = title.to_string();
    let content = texts.join("\n\n");
    if !inputs.is_empty() {
        let mut elements: Vec<FormElement> = texts.iter().map(|t| FormElement::Label(t.clone())).collect();
        let mut slots = vec![CustomSlot::Label; elements.len()];
        for (i, e) in inputs.iter().enumerate() {
            elements.push(e.clone());
            slots.push(CustomSlot::Input(i));
        }
        for b in buttons {
            if let Some(url) = b.url {
                elements.push(FormElement::Label(format!("{}: {url}", b.label)));
                slots.push(CustomSlot::Label);
            }
        }
        let choices: Vec<usize> = (0..buttons.len())
            .filter(|&i| buttons[i].url.is_none() && !only_closes(&buttons[i]))
            .collect();
        match choices.as_slice() {
            [] => {}
            [one] => {
                let label = format!("Submit: {}", buttons[*one].label);
                elements.push(FormElement::Label(label));
                slots.push(CustomSlot::Label);
            }
            many => {
                let names = many.iter().map(|&i| buttons[i].label.to_string()).collect();
                elements.push(FormElement::Dropdown("Action".into(), names));
                slots.push(CustomSlot::Action);
            }
        }
        let map = FormMap::Custom {
            inputs: slots,
            buttons: choices,
        };
        return (BedrockForm::Custom { title, elements }, map);
    }
    if let [a, b] = buttons
        && a.url.is_none()
        && b.url.is_none()
        && !content.is_empty()
    {
        let form = BedrockForm::Modal {
            title,
            content,
            button1: a.label.to_string(),
            button2: b.label.to_string(),
        };
        return (form, FormMap::Modal(0, 1));
    }
    let (labels, map) = if buttons.is_empty() {
        (vec!["Close".to_string()], vec![None])
    } else {
        (
            buttons.iter().map(|b| b.label.to_string()).collect(),
            (0..buttons.len()).map(Some).collect(),
        )
    };
    let form = BedrockForm::Simple {
        title,
        content,
        buttons: labels,
    };
    (form, FormMap::Buttons(map))
}

/// Read the JSON of a form response. The client is not trusted: every value is
/// checked against what the dialog declared.
pub(crate) fn read(map: &FormMap, declared: &[&Declared], data: &str) -> Pressed {
    use serde_json::Value as Json;
    let Ok(json) = serde_json::from_str::<Json>(data) else {
        return Pressed::Nothing;
    };
    match (map, json) {
        (FormMap::Buttons(map), Json::Number(n)) => n
            .as_u64()
            .and_then(|i| map.get(usize::try_from(i).ok()?).copied().flatten())
            .map_or(Pressed::Nothing, |i| Pressed::Button(i, Vec::new())),
        (FormMap::Modal(yes, no), Json::Bool(b)) => Pressed::Button(if b { *yes } else { *no }, Vec::new()),
        (FormMap::Custom { inputs, buttons }, Json::Array(mut values)) => {
            // Some clients send a null for each label, some leave them out.
            let labels = inputs.iter().filter(|s| **s == CustomSlot::Label).count();
            if values.len() + labels == inputs.len() {
                let mut full = Vec::with_capacity(inputs.len());
                let mut rest = values.into_iter();
                for slot in inputs {
                    full.push(match slot {
                        CustomSlot::Label => Json::Null,
                        _ => rest.next().unwrap_or(Json::Null),
                    });
                }
                values = full;
            }
            if values.len() != inputs.len() {
                return Pressed::Nothing;
            }
            let mut answers = Vec::new();
            let mut chosen = buttons.first().copied();
            for (slot, v) in inputs.iter().zip(values) {
                match slot {
                    CustomSlot::Label => {}
                    CustomSlot::Action => {
                        chosen = v
                            .as_u64()
                            .and_then(|i| buttons.get(usize::try_from(i).ok()?).copied());
                    }
                    CustomSlot::Input(i) => {
                        if let Some(value) = declared.get(*i).and_then(|d| answer(d, &v)) {
                            answers.push((*i, value));
                        }
                    }
                }
            }
            match chosen {
                Some(b) => Pressed::Button(b, answers),
                None if buttons.is_empty() => Pressed::Submit,
                None => Pressed::Nothing,
            }
        }
        _ => Pressed::Nothing,
    }
}

fn answer(declared: &Declared, v: &serde_json::Value) -> Option<Value> {
    match declared {
        Declared::Text { max } => Some(Value::Text(
            v.as_str()?
                .chars()
                .filter(|c| !c.is_control() && *c != '§')
                .take(*max)
                .collect(),
        )),
        Declared::Number { min, max } => v
            .as_f64()
            .filter(|n| n.is_finite())
            // Sliders work in f32: 0.1 must not read as 0.10000000149.
            .map(|n| Value::Num(f64::from(n as f32).clamp(*min, *max)))
            .map(|v| match v {
                Value::Num(n) => Value::Num((n * 1e6).round() / 1e6),
                v => v,
            }),
        Declared::Check => v.as_bool().map(Value::Bool),
        Declared::Choice { options } => {
            let i = usize::try_from(v.as_u64()?).ok()?;
            options.get(i).map(|o| Value::Text(o.clone()))
        }
    }
}
