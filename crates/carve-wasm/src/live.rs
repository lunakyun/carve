//! What a reload may add to the running server: commands, permission nodes and
//! event listeners. Pumpkin lets a plugin register these at any time, so Carve
//! keeps its context after `on_load` and registers what is new after each load
//! of the scripts. Nothing can be taken off again: a command that left the
//! scripts stays known to the server (its handler then says so).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use carve_core::engine::Engine;
use pumpkin_plugin_api::command::{ArgumentType, Command, CommandNode, StringType};
use pumpkin_plugin_api::deferred::defer;
use pumpkin_plugin_api::events::{EventHandler, EventPriority, FromIntoEvent};
use pumpkin_plugin_api::permission::{Permission, PermissionDefault, PermissionLevel};
use pumpkin_plugin_api::{Context, Server};

use super::{ApiLevel, COMMAND_PERM, ScriptCommand, ScriptSuggest, full_node, plog, with_state};

/// The plugin's context. A listener that an earlier pass registered is skipped,
/// so the same registering code runs at startup and after every reload.
pub(crate) struct Listeners {
    ctx: Context,
    /// Listener types of the finished passes.
    heard: RefCell<BTreeSet<&'static str>>,
    /// Listener types of this pass. One type may listen for several events in one pass.
    pass: RefCell<BTreeSet<&'static str>>,
}

impl Listeners {
    pub fn new(ctx: Context) -> Self {
        Self {
            ctx,
            heard: RefCell::default(),
            pass: RefCell::default(),
        }
    }

    pub fn register_event_handler<E, H>(
        &self,
        handler: H,
        priority: EventPriority,
        blocking: bool,
    ) -> Result<(), String>
    where
        E: FromIntoEvent + Send + Sync + 'static,
        H: EventHandler<E> + Send + Sync + 'static,
    {
        let key = std::any::type_name::<(E, H)>();
        if self.heard.borrow().contains(key) {
            return Ok(());
        }
        self.ctx
            .register_event_handler::<E, H>(handler, priority, blocking)?;
        self.pass.borrow_mut().insert(key);
        Ok(())
    }

    /// End of a pass: from now on its listeners are not registered again.
    pub fn finish_pass(&self) {
        self.heard.borrow_mut().append(&mut self.pass.borrow_mut());
    }
}

global! {
    static CTX: RefCell<Option<Rc<Listeners>>> = RefCell::new(None);
}

/// Keep the context for later reloads.
pub(crate) fn keep(ctx: Rc<Listeners>) {
    CTX.with(|c| *c.borrow_mut() = Some(ctx));
}

/// Let go of the context when the plugin unloads.
pub(crate) fn forget() {
    CTX.with(|c| c.borrow_mut().take());
}

/// What the server already knows of the scripts.
#[derive(Default)]
pub(crate) struct Known {
    /// Command name, and whether it is the form with arguments.
    forms: BTreeSet<(String, bool)>,
    nodes: BTreeSet<String>,
}

/// Commands and permission nodes to register.
pub(crate) struct Plan {
    perms: Vec<Permission>,
    cmds: Vec<Command>,
}

/// The commands and nodes of the loaded scripts that the server does not know
/// yet. They count as known from here on.
pub(crate) fn plan(engine: &Engine, known: &mut Known) -> Plan {
    let mut plan = Plan {
        perms: Vec::new(),
        cmds: Vec::new(),
    };
    for name in engine.table().command_names() {
        let Some(def) = engine.table().command(&name) else {
            continue;
        };
        // Unregistered nodes are always denied by Pumpkin, so register ours.
        if let Some(node) = def.permission.as_deref().map(full_node)
            && node.starts_with("carve:")
            && known.nodes.insert(node.clone())
        {
            plan.perms.push(Permission {
                node,
                description: format!("Use /{name}"),
                default: PermissionDefault::Op(PermissionLevel::Two),
                children: vec![],
            });
        }
        let bare = def.args.iter().all(|a| a.optional);
        let args = !def.args.is_empty();
        let new_bare = bare && known.forms.insert((name.clone(), false));
        let new_args = args && known.forms.insert((name.clone(), true));
        if !new_bare && !new_args {
            continue;
        }
        // The server merges this into a command it already has under the name.
        let desc = def.description.clone().unwrap_or_else(|| def.usage());
        let mut cmd = Command::new(std::slice::from_ref(&name), &desc);
        if new_bare {
            cmd = cmd.execute(ScriptCommand {
                name: name.clone(),
                with_args: false,
            });
        }
        if new_args {
            // Always with completions: they can't be added to the argument later.
            cmd = cmd.then(
                CommandNode::argument("args", &ArgumentType::String(StringType::Greedy))
                    .execute(ScriptCommand {
                        name: name.clone(),
                        with_args: true,
                    })
                    .suggest(ScriptSuggest { name: name.clone() }),
            );
        }
        plan.cmds.push(cmd);
    }
    plan
}

impl Plan {
    /// Waits with a real `.await`: the server may call into the plugin while it
    /// sends every player the new command list. A blocking call would hang it.
    pub async fn register(self, ctx: &Listeners) {
        for p in &self.perms {
            if let Err(e) = ctx.ctx.register_permission(p) {
                plog(ApiLevel::Warn, &format!("permission {}: {e}", p.node));
            }
        }
        for cmd in self.cmds {
            ctx.ctx.register_command(cmd, COMMAND_PERM.to_string()).await;
        }
    }
}

/// After a load of the scripts: register what they added. Does nothing when
/// this load was handled already.
pub(crate) fn sync(server: &Server) {
    let Some(ctx) = CTX.with(|c| c.borrow().clone()) else {
        return;
    };
    let plan = with_state(server, None, |st, _| {
        if st.synced == st.engine.loads() {
            return None;
        }
        st.synced = st.engine.loads();
        super::listen_all(&ctx, &st.engine, &st.data_dir);
        Some(plan(&st.engine, &mut st.known))
    });
    if let Some(Some(plan)) = plan {
        defer(move || async move { plan.register(&ctx).await });
    }
}
