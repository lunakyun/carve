//! Write Carve addons: Pumpkin plugins that add effects, expressions,
//! conditions and events to Carve scripts. See docs/addons.md.
//!
//! ```ignore
//! use carve_addon::{Addon, Type};
//!
//! fn addon() -> Addon {
//!     Addon::new("hello", "0.1.0")
//!         .expression("greeting of %player%", Type::Text, |args, _| {
//!             Ok(format!("hello {}", args.player_name(0)?))
//!         })
//! }
//! carve_addon::plugin!(addon);
//! ```
//!
//! Effects and `set` handlers are `async`: they may use every server call.
//! Expression and condition handlers are not: Carve waits for them in the
//! middle of a script line, so they may only read. Calling Carve or changing
//! the world there can fire an event that Carve has to answer, and the server
//! hangs. Do not force an `async` call with `block_on`; hand it to [`later`],
//! which runs it after the answer.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::OnceLock;

pub use pumpkin_plugin_api;
use pumpkin_plugin_api::logging::{LogLevel, log};
use pumpkin_plugin_api::{Context, Player, Server, ipc, scheduler};

mod wire;
pub use wire::{Request, Syntax, Type, Value};

type Done = Pin<Box<dyn Future<Output = Result<(), String>>>>;
type Effect = Rc<dyn Fn(Args, Ctx) -> Done>;
type Set = Rc<dyn Fn(Args, Ctx, Value) -> Done>;
type Get = Rc<dyn Fn(Args, Ctx) -> Result<Value, String>>;

enum Handler {
    Effect(Effect),
    Expression(Get, Option<Set>),
    Condition(Get),
    Event,
}

/// An addon: its name and the syntax it adds.
pub struct Addon {
    pub name: String,
    pub version: String,
    syntax: Vec<Syntax>,
    handlers: Vec<Handler>,
}

/// One pattern (`"a %text%"`) or several (`["a %text%", "b %text%"]`).
pub trait Patterns {
    fn into_patterns(self) -> Vec<String>;
}
impl Patterns for &str {
    fn into_patterns(self) -> Vec<String> {
        vec![self.to_string()]
    }
}
impl<const N: usize> Patterns for [&str; N] {
    fn into_patterns(self) -> Vec<String> {
        self.iter().map(|s| s.to_string()).collect()
    }
}

impl Addon {
    /// `name` is also the plugin name, so it must be unique on the server.
    pub fn new(name: &str, version: &str) -> Self {
        Addon {
            name: name.into(),
            version: version.into(),
            syntax: Vec::new(),
            handlers: Vec::new(),
        }
    }

    fn add(mut self, kind: &'static str, patterns: impl Patterns, returns: Type, handler: Handler) -> Self {
        let n = self.syntax.iter().filter(|s| s.kind == kind).count() + 1;
        self.syntax.push(Syntax {
            id: format!("{kind}{n}"),
            kind,
            patterns: patterns.into_patterns(),
            returns,
            settable: matches!(handler, Handler::Expression(_, Some(_))),
            description: String::new(),
            example: String::new(),
        });
        self.handlers.push(handler);
        self
    }

    /// A line that does something.
    pub fn effect<F, Fut>(self, patterns: impl Patterns, run: F) -> Self
    where
        F: Fn(Args, Ctx) -> Fut + 'static,
        Fut: Future<Output = Result<(), String>> + 'static,
    {
        let run: Effect = Rc::new(move |a, c| Box::pin(run(a, c)));
        self.add("effect", patterns, Type::Object, Handler::Effect(run))
    }

    /// A value. The handler only reads.
    pub fn expression<F, V>(self, patterns: impl Patterns, returns: Type, get: F) -> Self
    where
        F: Fn(Args, Ctx) -> Result<V, String> + 'static,
        V: Into<Value>,
    {
        let get: Get = Rc::new(move |a, c| get(a, c).map(Into::into));
        self.add("expression", patterns, returns, Handler::Expression(get, None))
    }

    /// A value that scripts can also `set ... to`.
    pub fn settable<F, V, S, Fut>(self, patterns: impl Patterns, returns: Type, get: F, set: S) -> Self
    where
        F: Fn(Args, Ctx) -> Result<V, String> + 'static,
        V: Into<Value>,
        S: Fn(Args, Ctx, Value) -> Fut + 'static,
        Fut: Future<Output = Result<(), String>> + 'static,
    {
        let get: Get = Rc::new(move |a, c| get(a, c).map(Into::into));
        let set: Set = Rc::new(move |a, c, v| Box::pin(set(a, c, v)));
        self.add(
            "expression",
            patterns,
            returns,
            Handler::Expression(get, Some(set)),
        )
    }

    /// A check for `if`. The handler only reads.
    pub fn condition<F>(self, patterns: impl Patterns, check: F) -> Self
    where
        F: Fn(Args, Ctx) -> Result<bool, String> + 'static,
    {
        let check: Get = Rc::new(move |a, c| check(a, c).map(Value::Boolean));
        self.add("condition", patterns, Type::Boolean, Handler::Condition(check))
    }

    /// An event: scripts write `on <pattern>:`, the addon calls [`fire`].
    pub fn event(mut self, id: &str, patterns: impl Patterns) -> Self {
        self = self.add("event", patterns, Type::Object, Handler::Event);
        if let Some(s) = self.syntax.last_mut() {
            s.id = id.to_string();
        }
        self
    }

    /// A description and an example for the syntax added last.
    pub fn describe(mut self, description: &str, example: &str) -> Self {
        if let Some(s) = self.syntax.last_mut() {
            s.description = description.to_string();
            s.example = example.to_string();
        }
        self
    }

    fn handler(&self, kind: &str, id: &str) -> Option<&Handler> {
        let i = self.syntax.iter().position(|s| s.kind == kind && s.id == id)?;
        self.handlers.get(i)
    }
}

/// The values in the pattern's `%...%` places, in order.
#[derive(Debug, Clone, Default)]
pub struct Args {
    values: Vec<Value>,
    named: Vec<(String, Value)>,
}

impl Args {
    /// By position, from 0. [`Value::None`] for a place in an optional part
    /// that the script left out.
    pub fn at(&self, i: usize) -> &Value {
        self.values.get(i).unwrap_or(&Value::None)
    }

    /// By name: `%amount:number%` is `amount`, a plain `%number%` is `number`.
    pub fn get(&self, name: &str) -> &Value {
        self.named
            .iter()
            .find(|(n, _)| n == name)
            .map_or(&Value::None, |(_, v)| v)
    }

    pub fn number(&self, i: usize) -> Result<f64, String> {
        match self.at(i) {
            Value::Number(n) => Ok(*n),
            _ => Err(format!("value {} must be a number", i + 1)),
        }
    }

    pub fn text(&self, i: usize) -> Result<&str, String> {
        match self.at(i) {
            Value::Text(t) => Ok(t),
            _ => Err(format!("value {} must be a text", i + 1)),
        }
    }

    /// The name of a player value.
    pub fn player_name(&self, i: usize) -> Result<&str, String> {
        match self.at(i) {
            Value::Player { name, .. } => Ok(name),
            _ => Err(format!("value {} must be an online player", i + 1)),
        }
    }
}

/// Where a call comes from.
pub struct Ctx {
    pub server: &'static Server,
    /// Which of the syntax's patterns matched, from 0.
    pub pattern: usize,
    /// Name and UUID of the player the script runs for.
    pub player: Option<(String, String)>,
    /// `on join` and the like; `None` in commands.
    pub event: Option<String>,
}

impl Ctx {
    /// The online player with this name.
    pub fn online(&self, name: &str) -> Option<Player> {
        self.server.get_player_by_name(name)
    }
}

struct Shared<T>(T);
// SAFETY: a plugin runs on one thread.
unsafe impl<T> Sync for Shared<T> {}
unsafe impl<T> Send for Shared<T> {}

struct Running {
    addon: Addon,
    server: Server,
    /// Carve answered the last registration.
    known: Cell<bool>,
    /// The last thing Carve said about it, to log it once.
    said: RefCell<String>,
    beats: Cell<u32>,
}

static RUNNING: OnceLock<Shared<Running>> = OnceLock::new();

/// Call from `on_load`. Tells Carve about the addon now, or as soon as Carve
/// is loaded. [`plugin!`] does this for you.
pub async fn start(addon: Addon, context: &Context) {
    let running = Running {
        addon,
        server: context.get_server(),
        known: Cell::new(false),
        said: RefCell::new(String::new()),
        beats: Cell::new(0),
    };
    if RUNNING.set(Shared(running)).is_err() {
        return;
    }
    register().await;
    // Every second until Carve has answered, then every five seconds so that a
    // reloaded Carve hears of the addon again.
    scheduler::schedule_repeating_task(20, 20, |_| async {
        let Some(Shared(r)) = RUNNING.get() else { return };
        r.beats.set(r.beats.get().wrapping_add(1));
        if !r.known.get() || r.beats.get() % 5 == 0 {
            register().await;
        }
    });
}

async fn register() {
    let Some(Shared(r)) = RUNNING.get() else { return };
    let msg = wire::register_message(&r.addon.name, &r.addon.version, &r.addon.syntax);
    let (known, said) = match ipc::send_ipc_message("carve".into(), msg).await {
        // Carve is not loaded (yet).
        Err(()) => (false, String::new()),
        Ok(Err(e)) => (false, format!("Carve refused the registration: {e}")),
        Ok(Ok(reply)) => (true, String::from_utf8_lossy(&reply).into_owned()),
    };
    r.known.set(known);
    if *r.said.borrow() != said {
        if !known && !said.is_empty() {
            log(LogLevel::Warn, &said);
        }
        *r.said.borrow_mut() = said;
    }
}

/// Run the scripts' `on <event>:` triggers. True when a script cancelled it.
///
/// Only from async code (an effect, a `set`, a task or an event handler).
pub async fn fire(event: &str, values: &[(&str, Value)]) -> Result<bool, String> {
    let msg = wire::fire_message(event, values);
    let reply = ipc::send_ipc_message("carve".into(), msg)
        .await
        .map_err(|()| "Carve is not loaded".to_string())??;
    Ok(reply.windows(16).any(|w| w == b"\"cancelled\":true"))
}

/// Run `work` on the next server tick, after the current handler has answered.
///
/// This is how an expression or condition handler changes something:
///
/// ```ignore
/// carve_addon::later(async move {
///     world.drop_item(position, item).await;
/// });
/// ```
pub fn later(work: impl Future<Output = ()> + 'static) {
    // A plugin runs on one thread.
    let work = Shared(work);
    scheduler::schedule_delayed_task(1, move |_| {
        let work = work;
        work.0
    });
}

/// Answer a message. Call from `handle_ipc_message`; [`plugin!`] does this for you.
pub async fn handle(sender: String, message: Vec<u8>) -> Result<Vec<u8>, String> {
    if sender != "carve" {
        return Err("this addon only answers Carve".into());
    }
    let Some(Shared(r)) = RUNNING.get() else {
        return Err("the addon is not loaded yet".into());
    };
    let req = wire::parse_request(&message)?;
    let kind = match req.verb.as_str() {
        "run" => "effect",
        "get" | "set" => "expression",
        "check" => "condition",
        other => return Err(format!("unknown message type '{other}'")),
    };
    let args = Args {
        values: req.args,
        named: req.named,
    };
    let ctx = Ctx {
        server: &r.server,
        pattern: req.pattern,
        player: req.player,
        event: req.event,
    };
    let value = match (r.addon.handler(kind, &req.id), req.verb.as_str()) {
        (Some(Handler::Effect(run)), "run") => run.clone()(args, ctx).await.map(|()| Value::None)?,
        (Some(Handler::Expression(_, Some(set))), "set") => {
            set.clone()(args, ctx, req.value).await.map(|()| Value::None)?
        }
        (Some(Handler::Expression(get, _)), "get") => get(args, ctx)?,
        (Some(Handler::Condition(check)), "check") => check(args, ctx)?,
        _ => {
            return Err(format!(
                "no {kind} '{}' here (restart the server after updating the addon)",
                req.id
            ));
        }
    };
    Ok(wire::value_reply(&value))
}

/// The whole plugin for an addon that needs nothing else: metadata, loading
/// and messages. `plugin!(my_addon)` takes a `fn() -> Addon`.
#[macro_export]
macro_rules! plugin {
    ($addon:path) => {
        struct CarveAddonPlugin;

        impl $crate::pumpkin_plugin_api::Plugin for CarveAddonPlugin {
            fn new() -> Self {
                CarveAddonPlugin
            }

            fn metadata(&self) -> $crate::pumpkin_plugin_api::PluginMetadata {
                let addon: $crate::Addon = $addon();
                $crate::pumpkin_plugin_api::PluginMetadata {
                    name: addon.name,
                    version: addon.version,
                    authors: ::std::vec::Vec::new(),
                    description: "A Carve addon.".into(),
                    dependencies: ::std::vec::Vec::new(),
                    permissions: ::std::vec::Vec::new(),
                }
            }

            async fn on_load(
                &self,
                context: $crate::pumpkin_plugin_api::Context,
            ) -> ::core::result::Result<(), ::std::string::String> {
                $crate::start($addon(), &context).await;
                Ok(())
            }

            async fn handle_ipc_message(
                &self,
                sender: ::std::string::String,
                message: ::std::vec::Vec<u8>,
            ) -> ::core::result::Result<::std::vec::Vec<u8>, ::std::string::String> {
                $crate::handle(sender, message).await
            }
        }

        $crate::pumpkin_plugin_api::register_plugin!(CarveAddonPlugin);
    };
}
