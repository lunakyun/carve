//! The messages between Carve and an addon, as Rust types. No Pumpkin code
//! here: docs/addons.md describes the same JSON for other languages.

use serde_json::{Map, Value as Json, json};

/// The protocol version every message carries as `"carve"`.
pub const PROTOCOL: u64 = 1;

/// A value of a script.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Value {
    #[default]
    None,
    Text(String),
    Number(f64),
    Boolean(bool),
    Player {
        name: String,
        uuid: String,
    },
    Entity {
        uuid: String,
        kind: String,
    },
    Location {
        x: f64,
        y: f64,
        z: f64,
        world: Option<String>,
    },
    Item {
        id: String,
        count: u32,
        name: Option<String>,
        lore: Vec<String>,
    },
    /// A length of time in milliseconds.
    Timespan(i64),
    List(Vec<Value>),
}

impl Value {
    pub fn to_json(&self) -> Json {
        match self {
            Value::None => Json::Null,
            Value::Text(s) => json!(s),
            Value::Number(n) if n.fract() == 0.0 && n.abs() < 9e15 => json!(*n as i64),
            // NaN and infinity have no JSON form and become `null`.
            Value::Number(n) => json!(n),
            Value::Boolean(b) => json!(b),
            Value::Player { name, uuid } => json!({"player": {"name": name, "uuid": uuid}}),
            Value::Entity { uuid, kind } => json!({"entity": {"uuid": uuid, "type": kind}}),
            Value::Location { x, y, z, world } => {
                json!({"location": {"x": x, "y": y, "z": z, "world": world}})
            }
            Value::Item {
                id,
                count,
                name,
                lore,
            } => {
                json!({"item": {"id": id, "count": count, "name": name, "lore": lore}})
            }
            Value::Timespan(ms) => json!({"timespan": ms}),
            Value::List(l) => Json::Array(l.iter().map(Value::to_json).collect()),
        }
    }

    pub fn from_json(v: &Json) -> Value {
        let text = |o: &Json, k: &str| o.get(k).and_then(Json::as_str).unwrap_or("").to_string();
        let num = |o: &Json, k: &str| o.get(k).and_then(Json::as_f64).unwrap_or(0.0);
        match v {
            Json::Null => Value::None,
            Json::Bool(b) => Value::Boolean(*b),
            Json::Number(n) => Value::Number(n.as_f64().unwrap_or(0.0)),
            Json::String(s) => Value::Text(s.clone()),
            Json::Array(a) => Value::List(a.iter().map(Value::from_json).collect()),
            Json::Object(o) => {
                if let Some(p) = o.get("player") {
                    Value::Player {
                        name: text(p, "name"),
                        uuid: text(p, "uuid"),
                    }
                } else if let Some(e) = o.get("entity") {
                    Value::Entity {
                        uuid: text(e, "uuid"),
                        kind: text(e, "type"),
                    }
                } else if let Some(l) = o.get("location") {
                    Value::Location {
                        x: num(l, "x"),
                        y: num(l, "y"),
                        z: num(l, "z"),
                        world: l.get("world").and_then(Json::as_str).map(str::to_string),
                    }
                } else if let Some(i) = o.get("item") {
                    Value::Item {
                        id: text(i, "id"),
                        count: num(i, "count") as u32,
                        name: i.get("name").and_then(Json::as_str).map(str::to_string),
                        lore: i
                            .get("lore")
                            .and_then(Json::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(|l| l.as_str().map(str::to_string))
                            .collect(),
                    }
                } else if let Some(t) = o.get("timespan") {
                    Value::Timespan(t.as_i64().unwrap_or(0))
                } else {
                    Value::None
                }
            }
        }
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Number(n)
    }
}
impl From<i64> for Value {
    fn from(n: i64) -> Self {
        Value::Number(n as f64)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Boolean(b)
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Text(s)
    }
}
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.to_string())
    }
}

/// The result type of an expression, for Carve's type checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Object,
    Number,
    Text,
    Boolean,
    Player,
    Entity,
    Location,
    Item,
    Timespan,
    List,
}

impl Type {
    pub fn name(self) -> &'static str {
        match self {
            Type::Object => "object",
            Type::Number => "number",
            Type::Text => "text",
            Type::Boolean => "boolean",
            Type::Player => "player",
            Type::Entity => "entity",
            Type::Location => "location",
            Type::Item => "item",
            Type::Timespan => "timespan",
            Type::List => "list",
        }
    }
}

/// One piece of syntax in a `register` message.
#[derive(Debug, Clone, PartialEq)]
pub struct Syntax {
    pub id: String,
    /// `effect`, `expression`, `condition` or `event`.
    pub kind: &'static str,
    pub patterns: Vec<String>,
    pub returns: Type,
    pub settable: bool,
    pub description: String,
    pub example: String,
}

pub fn register_message(name: &str, version: &str, syntax: &[Syntax]) -> Vec<u8> {
    let syntax: Vec<Json> = syntax
        .iter()
        .map(|s| {
            json!({"id": s.id, "kind": s.kind, "patterns": s.patterns, "returns": s.returns.name(),
                   "settable": s.settable, "description": s.description, "example": s.example})
        })
        .collect();
    json!({"carve": PROTOCOL, "type": "register", "name": name, "version": version, "syntax": syntax})
        .to_string()
        .into_bytes()
}

pub fn fire_message(event: &str, values: &[(&str, Value)]) -> Vec<u8> {
    let values: Map<String, Json> = values.iter().map(|(k, v)| (k.to_string(), v.to_json())).collect();
    json!({"carve": PROTOCOL, "type": "fire", "event": event, "values": values})
        .to_string()
        .into_bytes()
}

/// A `run`, `get`, `set` or `check` message from Carve.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub verb: String,
    pub id: String,
    pub pattern: usize,
    pub args: Vec<Value>,
    pub named: Vec<(String, Value)>,
    /// Name and UUID of the player the script runs for.
    pub player: Option<(String, String)>,
    /// `on join` and the like; `None` in commands and functions.
    pub event: Option<String>,
    /// The new value of a `set`.
    pub value: Value,
}

pub fn parse_request(message: &[u8]) -> Result<Request, String> {
    let m: Json = serde_json::from_slice(message).map_err(|e| format!("bad message: {e}"))?;
    if m.get("carve").and_then(Json::as_u64) != Some(PROTOCOL) {
        return Err("this addon speaks a different protocol version than Carve".into());
    }
    let text = |k: &str| m.get(k).and_then(Json::as_str).map(str::to_string);
    let value = |k: &str| m.get(k).map_or(Value::None, Value::from_json);
    let player = m.get("player").filter(|p| !p.is_null()).map(|p| {
        let s = |k: &str| p.get(k).and_then(Json::as_str).unwrap_or("").to_string();
        (s("name"), s("uuid"))
    });
    Ok(Request {
        verb: text("type").ok_or("message without a type")?,
        id: text("id").ok_or("message without an id")?,
        pattern: m.get("pattern").and_then(Json::as_u64).unwrap_or(0) as usize,
        args: m
            .get("args")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .map(Value::from_json)
            .collect(),
        named: m
            .get("named")
            .and_then(Json::as_object)
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), Value::from_json(v)))
            .collect(),
        player,
        event: text("event"),
        value: value("value"),
    })
}

/// The reply that carries a value.
pub fn value_reply(value: &Value) -> Vec<u8> {
    json!({"value": value.to_json()}).to_string().into_bytes()
}
