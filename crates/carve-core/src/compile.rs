//! Compiles a script file into triggers holding flat instruction lists.

use std::sync::{Arc, OnceLock};

use crate::blocks::{Line, parse_blocks};
use crate::error::ScriptError;
use crate::expr::{Env, Expr, LoopKind, Sig, Ty, VarRef, parse_expr, parse_template, parse_varref};
use crate::lexer::{Tok, lex};
use crate::list_ops::ListSrc;
use crate::op_kick_ban::{AdminCond, AdminEff};
use crate::pattern::{Capture, Memo, Pattern, closest};
use crate::player_flags::{PLAYER_FLAG_PATTERNS, PlayerFlag};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Join,
    Quit,
    Chat,
    Break,
    Place,
    Death,
    Damage,
    Respawn,
    /// Any click (left or right).
    Click,
    RightClick,
    LeftClick,
    /// After scripts load or reload.
    Load,
    SneakToggle,
    SprintToggle,
    FlightToggle,
    Drop,
    PickUp,
    Consume,
    ProjectileHit,
    MobSpawn,
    /// A player right-clicks an entity (`on rightclick on a creature`).
    EntityClick,
    /// A player left-clicks (attacks) an entity (`on left click on zombie`).
    EntityAttack,
    /// Either button on an entity (`on click on zombie`).
    EntityAnyClick,
    GamemodeChange,
    Craft,
    LevelChange,
    /// A player clicks a slot in an open inventory.
    InventoryClick,
    InventoryClose,
    /// A player walks into a bound.
    BoundEnter,
    /// A player walks out of a bound.
    BoundExit,
    /// `on advancement done`: `advancement id` is the advancement.
    AdvancementDone,
    /// `on recipe discover`: `recipe id` is the recipe.
    RecipeDiscover,
    /// Events and `at <time>:` triggers of `events_blocks_players`.
    Ext(crate::events_blocks_players::ExtEvent),
    /// An event of an addon (see `addons::event_number`).
    Addon(u16),
    /// The extra events of `events_game`.
    Game(crate::events_game::Ev),
    /// Extra events, see `events_player_server`.
    PlayerServer(crate::events_player_server::PlayerServerEvent),
    /// Events of `events_world_vehicles`.
    WorldVehicles(crate::events_world_vehicles::ExtEvent),
    /// Movement and command events of `events_movement`.
    Mv(crate::events_movement::MvEvent),
    /// `on dialog click` (see `dialogs`).
    DialogClick,
    /// Transfer and cookie events (see `modern`).
    Modern(crate::modern::ModernEv),
}

impl EventKind {
    pub fn name(self) -> &'static str {
        match self {
            EventKind::Join => "join",
            EventKind::Quit => "quit",
            EventKind::Chat => "chat",
            EventKind::Break => "break",
            EventKind::Place => "place",
            EventKind::Death => "death",
            EventKind::Damage => "damage",
            EventKind::Respawn => "respawn",
            EventKind::Click => "click",
            EventKind::RightClick => "right click",
            EventKind::LeftClick => "left click",
            EventKind::Load => "load",
            EventKind::SneakToggle => "sneak toggle",
            EventKind::SprintToggle => "sprint toggle",
            EventKind::FlightToggle => "flight toggle",
            EventKind::Drop => "drop",
            EventKind::PickUp => "pick up",
            EventKind::Consume => "consume",
            EventKind::ProjectileHit => "projectile hit",
            EventKind::MobSpawn => "mob spawn",
            EventKind::EntityClick => "entity click",
            EventKind::EntityAttack => "left click on entity",
            EventKind::EntityAnyClick => "click on entity",
            EventKind::GamemodeChange => "gamemode change",
            EventKind::Craft => "craft",
            EventKind::LevelChange => "level change",
            EventKind::InventoryClick => "inventory click",
            EventKind::InventoryClose => "inventory close",
            EventKind::BoundEnter => "bound enter",
            EventKind::BoundExit => "bound exit",
            EventKind::AdvancementDone => "advancement done",
            EventKind::RecipeDiscover => "recipe discover",
            EventKind::Ext(e) => e.name(),
            // Not a string here: gen_docs lists the literal names as built-in events.
            EventKind::Addon(_) => crate::addons::EVENT_NAME,
            EventKind::Game(e) => crate::events_game::spec(e).names[0],
            EventKind::PlayerServer(e) => e.name(),
            EventKind::WorldVehicles(e) => e.name(),
            EventKind::Mv(e) => e.name(),
            EventKind::DialogClick => "dialog click",
            EventKind::Modern(e) => e.name(),
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "join" | "player join" | "login" => EventKind::Join,
            "quit" | "leave" | "disconnect" | "player quit" => EventKind::Quit,
            "chat" | "player chat" => EventKind::Chat,
            "break" | "block break" | "mine" => EventKind::Break,
            "place" | "block place" => EventKind::Place,
            "death" | "death of player" | "player death" => EventKind::Death,
            "damage" | "damage of player" | "player damage" => EventKind::Damage,
            "respawn" | "player respawn" => EventKind::Respawn,
            "click" | "rightclick" | "right click" => {
                if s == "click" {
                    EventKind::Click
                } else {
                    EventKind::RightClick
                }
            }
            "leftclick" | "left click" => EventKind::LeftClick,
            "load" | "script load" | "script init" | "script enable" | "init" | "enable" | "server start"
            | "server load" | "server enable" | "skript start" | "skript load" | "skript enable" => {
                EventKind::Load
            }
            "sneak toggle" | "toggle sneak" | "player toggle sneak" => EventKind::SneakToggle,
            "sprint toggle" | "toggle sprint" | "player toggle sprint" => EventKind::SprintToggle,
            "flight toggle" | "toggle flight" | "player toggle flight" => EventKind::FlightToggle,
            "inventory click" | "inventory-click" | "inventory clicking" | "inventory click event" => {
                EventKind::InventoryClick
            }
            "inventory close" | "inventory closing" | "inventory close event" | "close inventory" => {
                EventKind::InventoryClose
            }
            "dialog click" => EventKind::DialogClick,
            _ if crate::modern::ModernEv::parse(s).is_some() => {
                EventKind::Modern(crate::modern::ModernEv::parse(s)?)
            }
            "advancement done"
            | "advancement"
            | "player advancement"
            | "advancement complete"
            | "advancement completed"
            | "advancement get" => EventKind::AdvancementDone,
            "recipe discover" | "recipe discovered" | "player recipe discover" | "recipe unlock" => {
                EventKind::RecipeDiscover
            }
            _ => {
                return crate::events_items::parse_kind(s)
                    .or_else(|| crate::skbee_bound::parse_event(s))
                    .or_else(|| {
                        crate::events_world_vehicles::ExtEvent::parse(s).map(EventKind::WorldVehicles)
                    })
                    .or_else(|| crate::events_blocks_players::ExtEvent::parse(s).map(EventKind::Ext))
                    .or_else(|| crate::events_game::parse(s).map(EventKind::Game))
                    .or_else(|| {
                        crate::events_player_server::PlayerServerEvent::parse(s).map(EventKind::PlayerServer)
                    })
                    .or_else(|| crate::events_movement::MvEvent::parse(s).map(EventKind::Mv));
            }
        })
    }

    /// Whether `cancel event` means anything here.
    pub fn cancellable(self) -> bool {
        match self {
            EventKind::Ext(e) => e.cancellable(),
            EventKind::Game(e) => crate::events_game::spec(e).cancel,
            EventKind::WorldVehicles(e) => e.cancellable(),
            EventKind::Mv(e) => e.cancellable(),
            _ => !matches!(
                self,
                EventKind::Respawn
                    | EventKind::Load
                    | EventKind::LevelChange
                    | EventKind::InventoryClose
                    | EventKind::BoundEnter
                    | EventKind::BoundExit
                    | EventKind::Modern(crate::modern::ModernEv::Cookie)
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgTy {
    Text,
    Number,
    Integer,
    Player,
    OfflinePlayer,
    Boolean,
    World,
    Item,
    Timespan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArgDef {
    pub ty: ArgTy,
    /// `<items>`: several values, typed with commas or `and`.
    pub plural: bool,
    /// `<name: text>`: the value is also the local variable `{_name}`.
    pub name: Option<String>,
    pub optional: bool,
    /// `<number=5>`, `<player=%player%>`: used when the argument is left out.
    pub default: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandDef {
    pub name: String,
    pub permission: Option<String>,
    /// `permission message:`: sent to a player who lacks the permission.
    pub permission_message: Option<String>,
    pub description: Option<String>,
    pub args: Vec<ArgDef>,
    /// Other names for the command (`aliases: /h, /hi`).
    pub aliases: Vec<String>,
    /// Message for wrong arguments instead of the generated usage.
    pub usage_msg: Option<String>,
    /// `executable by: players` (true) or `console` (false).
    pub players_only: Option<bool>,
    /// `cooldown:`, `cooldown message:` and `cooldown bypass:`.
    pub cooldown: Option<Box<crate::drops_border_leashes::Cooldown>>,
}

impl CommandDef {
    pub fn usage(&self) -> String {
        let mut s = format!("/{}", self.name);
        for a in &self.args {
            let s_end = if a.plural { "s" } else { "" };
            let t = match &a.name {
                Some(n) => format!("{n}: {}{s_end}", a.ty.name()),
                None => format!("{}{s_end}", a.ty.name()),
            };
            if a.optional {
                s.push_str(&format!(" [<{t}>]"));
            } else {
                s.push_str(&format!(" <{t}>"));
            }
        }
        s
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TriggerKind {
    Event(EventKind),
    Command(CommandDef),
    /// `every 5 seconds:`, period in ticks.
    Every(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    /// An addon's condition (see `addons`).
    Addon(Box<crate::addons::Call>),
    PlayerFlag {
        player: Expr,
        flag: PlayerFlag,
        negate: bool,
    },
    Cmp(Expr, CmpOp, Expr),
    /// `server is frozen` (see `modern`).
    Modern(Box<crate::modern::Check>),
    /// Rare conditions, boxed so this enum stays small.
    EntityBlock(Box<crate::conditions_entity_block::EntityBlockCond>),
    EntityChecks(Box<crate::conditions_entity_checks::EntityCheckCond>),
    /// Conditions from `conditions_flags_metadata`.
    FlagsMetadata(Box<crate::conditions_flags_metadata::FlagsCond>),
    /// Tag and loaded checks (`skbee_raytrace_world`).
    Rtw(Box<crate::skbee_raytrace_world::RtwCond>),
    /// Mob, item, block and effect checks (`conditions_mobs_items`).
    MobsItems(Box<crate::conditions_mobs_items::MobItemCond>),
    /// Mob, block and server state conditions (`conditions_mob_block_state`).
    MobBlockState(Box<crate::conditions_mob_block_state::MobBlockCond>),
    /// `can age` (`drops_border_leashes`).
    CanAge(Box<crate::drops_border_leashes::CanAge>),
    /// `jukebox at <block> is playing` (`jukebox`).
    Jukebox(Box<crate::jukebox::Playing>),
    /// Value syntax (`vals`); the flag negates.
    Vals(Box<(crate::vals::VCond, bool)>),
    /// `player has a gui`, `gui is locked` (see `gui`).
    Gui(Box<crate::gui::GuiCond>),
    /// `{_gui} contains diamond` (see `gaps`).
    Gap(Box<crate::gaps::GapCond>),
    /// Scoreboard tags (see `recheck`).
    Recheck(Box<crate::recheck::RcCond>),
    /// What another plugin knows (see `plugins`).
    Plugin(Box<crate::plugins::PCond>),
    HasPerm {
        player: Expr,
        node: Expr,
        negate: bool,
    },
    IsSet(Expr, bool),
    /// Rare conditions (boxed to keep this enum small).
    Rare(Box<crate::conditions_values::Rare>),
    /// Checks of `popular_syntax` (`loop-value is a location`).
    Popular(Box<crate::popular_syntax::PopCond>),
    /// `chance of 25%`
    Chance(Expr),
    /// `player has 2 diamonds`, `player's inventory contains stone`.
    HasItem {
        player: Expr,
        item: Expr,
        negate: bool,
    },
    /// `item is enchanted [with sharpness 5]`; `ench` is `None` for any enchantment.
    ItemEnch {
        item: Expr,
        ench: Option<Expr>,
        negate: bool,
    },
    /// Every part is true (`a and b`).
    All(Vec<Cond>),
    /// At least one part is true (`a or b`).
    Any(Vec<Cond>),
    /// `x is a or b`: equal to any of the values (negated: equal to none).
    AnyOf {
        value: Expr,
        options: Vec<Expr>,
        negate: bool,
    },
    Text {
        left: Expr,
        op: TextOp,
        right: Expr,
        negate: bool,
    },
    Between {
        value: Expr,
        low: Expr,
        high: Expr,
        negate: bool,
    },
    /// `sender is a player` / `sender is console` (and the negations).
    SenderIs {
        value: Expr,
        console: bool,
        negate: bool,
    },
    /// `player is op`, `player is banned`.
    Admin(AdminCond, Expr, bool),
    /// `player has potion effect speed`.
    World(Box<crate::world_effects::WorldCond>),
    /// `block at loc is stone`.
    Block(Box<crate::block_ops::BlockCond>),
    /// Bound conditions (`is within bound`, `bound exists`, ...).
    Bound(Box<crate::skbee_bound::BoundCond>),
    /// `it is raining`, `it is night`, `weather is clear`.
    Wt(Box<crate::weather_time::WtCond>),
    /// `team "x" exists`, `player is in team "x"`; the bool is negation.
    Sb(Box<crate::skbee_scoreboard_teams::SbCond>, bool),
    /// `{_nbt} has tag "x"`.
    Nbt(Box<crate::skbee_nbt::NbtCond>),
    /// `last spawned entity is a zombie`.
    Ent(Box<crate::entities::EntCond>),
    /// `player has advancement "x"`.
    Skb(Box<crate::skbee_recipes_advancements::SkbCond>),
    /// `player is whitelisted`.
    Server(Box<crate::server_misc::ServerCond>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextOp {
    Contains,
    StartsWith,
    EndsWith,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// GUIs (see `gui`).
    Gui(Box<crate::gui::GuiFx>),
    /// An addon's effect, or `set <addon expression> to <value>`.
    Addon(Box<crate::addons::Call>, Option<Box<Expr>>),
    Send {
        text: Expr,
        to: Option<Expr>,
    },
    Broadcast(Expr),
    Title {
        title: Expr,
        subtitle: Option<Expr>,
        to: Expr,
    },
    ActionBar {
        text: Expr,
        to: Expr,
    },
    Heal(Expr),
    Hf(Box<crate::health_food::HfEffect>),
    /// Balance changes (`economy`).
    Economy(Box<crate::economy::EcoEffect>),
    /// NBT and item component changes.
    Nbt(Box<crate::skbee_nbt::NbtEffect>),
    PlayerVisibility(Box<crate::effects_player_visibility::VisibilityEffect>),
    PlayerActions(Box<crate::effects_player_actions::ActionEffect>),
    /// A change to command suggestions (see `tab`).
    Tab(Box<crate::tab::TabEffect>),
    TextDirections(crate::expr_text_directions::TextEffOp, Box<(Expr, Expr)>),
    /// `set exhaustion of player to 2` and friends.
    PlayerStat(Box<crate::expr_player_state::StatEffect>),
    ItemDamageFacts(Box<crate::expr_item_damage_facts::FactEffect>),
    PlayerState(Box<crate::effects_player_state::StateEffect>),
    PlayerTransform(Box<crate::effects_player_state::Transform>),
    RandomTernary(Box<crate::expr_random_ternary::RandomEffect>),
    /// `create world`, `unload world` (`skbee_raytrace_world`).
    Rtw(Box<crate::skbee_raytrace_world::RtwEffect>),
    /// Potion effect, particle and weather effects (`potions_particles_queues`).
    PotionsParticles(Box<crate::potions_particles_queues::PotionEffect>),
    /// Barter drop changes (`conditions_mobs_items`).
    MobsItems(Box<crate::conditions_mobs_items::MobItemEffect>),
    /// Chat message edits, look at and the warn-only lines (`skript_compat`).
    Compat(Box<crate::skript_compat::Fx>),
    /// `set player's prefix to ...` (see `affixes`).
    Affix(Box<crate::affixes::AffixFx>),
    /// Something another plugin does (see `plugins`).
    Plugin(Box<crate::plugins::PEff>),
    /// Changes of `entity_block_properties` expressions (scale, target, sea pickles, ...).
    EntityBlockProps(Box<crate::entity_block_properties::PropertyEffect>),
    /// Changes of `block_state_lists` block properties.
    BlockStateLists(Box<crate::block_state_lists::StateEffect>),
    /// Changes of `quaternions_protocol` (portal cooldown, whitelist, rotation, ...).
    Quaternions(Box<crate::quaternions_protocol::QuatEffect>),
    /// Effects of `drops_border_leashes` (cooldowns, drops, creepers, leashes, ...).
    DropsBorder(Box<crate::drops_border_leashes::Fx>),
    /// Putting a music disc in a jukebox or taking it out (`jukebox`).
    Jukebox(Box<crate::jukebox::Fx>),
    /// Value syntax (`vals`).
    Vals(Box<crate::vals::VFx>),
    /// See `parity`.
    Parity(Box<crate::parity::PFx>),
    /// Effects of `effects_entity_commands` (horns, silence, trees, script switching, ...).
    EntityCommands(Box<crate::effects_entity_commands::Fx>),
    SetHealth(Expr, Expr),
    SetGamemode(Expr, Expr),
    /// Experience change; the two expressions are in pattern order.
    Xp(crate::xp_level::XpOp, Expr, Expr),
    /// Effects of `events_world_vehicles`.
    WorldVehicles(Box<crate::events_world_vehicles::ExtEffect>),
    NumbersMetadata(Box<crate::expr_numbers_metadata::NumberEffect>),
    Kill(Expr),
    Teleport(Expr, Expr, Expr, Expr),
    TeleportTo(Expr, Expr),
    /// player, amount (None: the item's own amount), item
    Give(Expr, Option<Expr>, Expr),
    ConsoleCommand(Expr),
    /// who, command (`make player execute command "/x"`)
    ExecAs(Expr, Expr),
    Cancel,
    /// amount times ticks-per-unit
    Wait(Expr, u64),
    Set(VarRef, Expr),
    /// `set {x::*} to split <text> at <sep>`.
    SetSplit(VarRef, Expr, Expr),
    /// `replace all <from> in {var} with <to>`: var, from, to, all.
    Replace(VarRef, Expr, Expr, bool),
    Add(VarRef, Expr),
    Remove(VarRef, Expr),
    Delete(VarRef),
    /// `add x to {list::*}`: append at the next free number index.
    ListAdd(VarRef, Expr),
    /// `remove x from {list::*}`: remove every item equal to x.
    ListRemove(VarRef, Expr),
    PlaySound(Box<PlaySound>),
    /// sound (None: all sounds), player (None: the event player)
    StopSound(Option<Expr>, Option<Expr>),
    /// `set {x::*} to a, b and c`.
    ListSet(VarRef, Vec<Expr>),
    /// `add a, b and c to {x::*}`.
    ListAddAll(VarRef, Vec<Expr>),
    /// `remove a, b from {x::*}`.
    ListRemoveAll(VarRef, Vec<Expr>),
    /// `set {x::*} to sorted {y::*}` and other list expressions.
    SetList(VarRef, ListSrc),
    /// `sort {x::*}` (true: descending).
    SortList(VarRef, bool),
    /// op, kick, ban, names: target and an optional text (reason or name).
    Admin(AdminEff, Expr, Option<Expr>),
    /// Lightning, explosions, particles, potion effects, fire.
    World(Box<crate::world_effects::WorldFx>),
    /// `set block at loc to stone`, `break block at loc`.
    Block(Box<crate::block_ops::BlockFx>),
    /// Chest menus, slots, clear, add and remove items.
    Inv(Box<crate::inventories::InvEff>),
    /// Dialogs (see `dialogs`).
    Dialog(Box<crate::dialogs::Fx>),
    /// Links, transfer, waypoints, mannequins, tick rate (see `modern`).
    Modern(Box<crate::modern::Fx>),
    /// Inventory values, held item edits and the other `gaps` effects.
    Gap(Box<crate::gaps::GapEff>),
    Recheck(Box<crate::recheck::RcEff>),
    /// Effects of `block_shapes_ai` (set block data, apply a potion effect value, ...).
    BlockShapes(Box<crate::block_shapes_ai::ShapeEffect>),
    /// Create, delete and change bounds.
    Bound(Box<crate::skbee_bound::BoundEff>),
    /// Time, weather, game rule and difficulty changes.
    Wt(Box<crate::weather_time::WtEffect>),
    /// Scoreboards, boss bars, timed titles, tab list.
    Sb(Box<crate::scoreboards_bossbars::SbFx>),
    /// Scoreboard objectives, scores, teams and boards.
    Sbt(Box<crate::skbee_scoreboard_teams::SbFx>),
    /// Spawn, kill, push and name entities.
    Ent(Box<crate::entities::EntFx>),
    /// Recipes, advancements, statistics.
    Skb(Box<crate::skbee_recipes_advancements::SkbFx>),
    /// Whitelist, world broadcast, world border, teleport to spawn.
    Server(Box<crate::server_misc::ServerFx>),
    /// `set damage to`, `set death message to` (see `combat`).
    Combat(Box<crate::combat::CombatFx>),
    /// `refresh custom items of <player>`.
    CustomRefresh(Box<Expr>),
}

/// What a `loop` goes over.
/// `play sound`, boxed to keep [`Effect`] small.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaySound {
    pub sound: Vec<Expr>,
    pub volume: Option<Expr>,
    pub pitch: Option<Expr>,
    pub to: Option<Expr>,
    pub at: Option<Expr>,
    pub category: &'static str,
    pub seed: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoopSrc {
    Times(Expr),
    /// `loop split <text> at <sep>`.
    Split(Expr, Expr),
    List(VarRef),
    /// `loop sorted {x::*}:` and other list expressions.
    Items(ListSrc),
    Players,
    /// `loop all offline players`.
    OfflinePlayers,
    Values(Vec<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Instr {
    Eff(Effect),
    /// Jump to target when the condition is false.
    JumpIfNot(Cond, usize),
    Jump(usize),
    /// Start a loop: take a snapshot of its items. Falls through to `LoopNext`.
    LoopInit(LoopSrc),
    /// Move to the next item, or end the loop and jump to the target.
    LoopNext(usize),
    /// `exit loop`: end the innermost loop and jump to the target.
    LoopBreak(usize),
    /// Drop the innermost loop frame without jumping (`exit 2 loops`).
    LoopPop,
    /// `stop`: end the trigger, or return from a function.
    Stop,
    /// A function call used as a statement (its result is dropped).
    Call(usize, Vec<Expr>),
    /// `return [value]` from a function.
    Return(Option<Expr>),
    /// A condition on its own line: stop here when it is false (Skript style).
    StopUnless(Cond),
    /// Start of `catch runtime errors:`; an error inside jumps to the target.
    CatchBegin(usize),
    /// End of the section (also emitted before a jump that leaves it).
    CatchEnd,
}

/// A compiled body: a trigger's or a function's instructions.
#[derive(Debug, Clone)]
pub struct Code {
    pub file: Arc<str>,
    pub line: usize,
    pub instrs: Vec<Instr>,
    /// Source line of each instruction.
    pub lines: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct Trigger {
    pub file: Arc<str>,
    pub line: usize,
    pub kind: TriggerKind,
    /// `with priority ...` of an event: 0 lowest ... 2 normal ... 4 highest, 5 monitor.
    pub prio: u8,
    pub code: Arc<Code>,
    /// Set for a trigger inside a `custom item` block.
    pub item: Option<crate::custom_items::ItemTrigger>,
    /// The `suggestions:` section of a command.
    pub suggest: Option<Arc<Code>>,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub sig: Sig,
    /// Default value of each parameter, if any.
    pub defaults: Vec<Option<Expr>>,
    pub code: Arc<Code>,
}

/// Everything compiled from a set of files.
#[derive(Debug, Default)]
pub struct Compiled {
    /// Triggers per file: every trigger whose header parsed (broken lines are left out).
    pub files: Vec<(String, Vec<Trigger>)>,
    /// By function id; `None` when the function's header had errors.
    pub functions: Vec<Option<Arc<Function>>>,
    pub errors: Vec<ScriptError>,
    /// `custom item` definitions: (file, line, definition).
    pub items: Vec<(Arc<str>, usize, Arc<crate::custom_items::CustomItem>)>,
    /// `variables:` defaults: (applies per player, code). See `structures`.
    pub var_defaults: Vec<(bool, Trigger)>,
}

// ---- syntax registry ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffKind {
    Title,
    ActionBar,
    Send,
    Broadcast,
    Heal,
    Hf(crate::health_food::HfOp),
    /// `set/add/remove ... player's balance` (`economy`).
    Economy(crate::economy::EcoOp),
    PlayerVisibility(crate::effects_player_visibility::VisibilityOp),
    PlayerActions(crate::effects_player_actions::ActionOp),
    TextDirections(crate::expr_text_directions::TextEffOp),
    PlayerStat(crate::expr_player_state::PStat, crate::expr_player_state::Mode),
    ItemDamageFacts(crate::expr_item_damage_facts::FactSetOp),
    PlayerState(crate::effects_player_state::StateOp),
    RandomTernary(crate::expr_random_ternary::RandomOp),
    Rtw(crate::skbee_raytrace_world::EOp),
    PotionsParticles(crate::potions_particles_queues::EOp),
    MobsItems(crate::conditions_mobs_items::EOp),
    Compat(crate::skript_compat::EOp),
    SetHealth,
    SetGamemode,
    Xp(crate::xp_level::XpOp),
    NumbersMetadata(crate::expr_numbers_metadata::NumberOp),
    Kill,
    Teleport,
    TeleportTo,
    Give,
    GiveCount,
    GiveTo,
    ConsoleCommand,
    ExecAs,
    ExecAsBy,
    /// `player command "x"`: the event player runs it.
    ExecAsPlayer,
    /// `send "x" to all players`.
    SendAllPlayers,
    Cancel,
    WaitTicks,
    WaitSeconds,
    Set,
    ReplaceAllIn,
    ReplaceAllWith,
    ReplaceFirstIn,
    ReplaceFirstWith,
    Add,
    Remove,
    Delete,
    PlaySound,
    /// `play sound ... at <location> to <players>`.
    PlaySoundAtTo,
    StopSound,
    StopAllSounds,
    Admin(AdminEff),
    /// `refresh custom items of <player>`.
    CustomRefresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CondKind {
    IsSet,
    NotSet,
    Ne,
    Eq,
    Ge,
    Le,
    Gt,
    Lt,
    HasPerm,
    NotHasPerm,
    InGamemode,
    NotInGamemode,
    Contains,
    NotContains,
    StartsWith,
    NotStartsWith,
    EndsWith,
    NotEndsWith,
    Between,
    NotBetween,
    HasItem,
    NotHasItem,
    /// `item is enchanted [with x]`.
    ItemEnchanted {
        any: bool,
        negate: bool,
    },
    InvContains,
    IsPlayer,
    IsNotPlayer,
    IsConsole,
    IsNotConsole,
    /// `player is sneaking`; the bool is negation.
    Flag(PlayerFlag, bool),
    /// negated
    Admin(AdminCond, bool),
    /// Rare checks from `conditions_values`; the bool is negation.
    Values(crate::conditions_values::ValueKind, bool),
    /// Rare conditions from `conditions_entity_block`.
    EntityBlock(crate::conditions_entity_block::EntityBlockKind),
    /// Conditions from `conditions_entity_checks`; the bool is negation.
    EntityChecks(crate::conditions_entity_checks::Kind, bool),
    /// Tag and loaded checks from `skbee_raytrace_world`; the bool is negation.
    Rtw(crate::skbee_raytrace_world::CKind, bool),
    /// Conditions from `conditions_mobs_items`; the bool is negation.
    MobsItems(crate::conditions_mobs_items::Kind, bool),
}

/// Text effects (`replace ...`). Kept apart from `EFFECT_PATTERNS` so the
/// text slice stays self-contained; tried after the main list.
pub const TEXT_EFFECT_PATTERNS: &[(&str, EffKind)] = &[
    (
        "replace first %text% in %variable% with %text%",
        EffKind::ReplaceFirstIn,
    ),
    (
        "replace first %text% with %text% in %variable%",
        EffKind::ReplaceFirstWith,
    ),
    (
        "replace [all] %text% in %variable% with %text%",
        EffKind::ReplaceAllIn,
    ),
    (
        "replace [all] %text% with %text% in %variable%",
        EffKind::ReplaceAllWith,
    ),
];

/// Effect patterns, tried in order (more specific first).
pub const EFFECT_PATTERNS: &[(&str, EffKind)] = &[
    (
        "send title %text% [with subtitle %text%] to %player%",
        EffKind::Title,
    ),
    ("send action bar %text% to %player%", EffKind::ActionBar),
    ("send %text% [to %player%]", EffKind::Send),
    ("broadcast %text%", EffKind::Broadcast),
    ("heal %player%", EffKind::Heal),
    ("set health of %player% to %number%", EffKind::SetHealth),
    ("kill %player%", EffKind::Kill),
    (
        "[(force|forcibly)] teleport %player% to %number%, %number%, %number%",
        EffKind::Teleport,
    ),
    (
        "[(force|forcibly)] teleport %player% to %location%",
        EffKind::TeleportTo,
    ),
    ("give %number% [of] %item% to %player%", EffKind::GiveCount),
    ("give %item% to %player%", EffKind::GiveTo),
    ("give %player% %item%", EffKind::Give),
    ("execute console command %text%", EffKind::ConsoleCommand),
    ("cancel [the] event", EffKind::Cancel),
    ("wait %number% (tick|ticks)", EffKind::WaitTicks),
    ("wait %number% (second|seconds)", EffKind::WaitSeconds),
    ("set %variable% to %object%", EffKind::Set),
    ("add %object% to %variable%", EffKind::Add),
    ("remove %object% from %variable%", EffKind::Remove),
    ("delete %variable%", EffKind::Delete),
];

pub const CONDITION_PATTERNS: &[(&str, CondKind)] = &[
    ("%object% is set", CondKind::IsSet),
    ("%object% is not set", CondKind::NotSet),
    ("%object% (exist|exists|are set)", CondKind::IsSet),
    ("%object% (does not|doesn't|do not|don't) exist", CondKind::NotSet),
    ("%object% (isn't|aren't|are not) set", CondKind::NotSet),
    ("%object% (is not|isn't|are not|aren't|!=) %object%", CondKind::Ne),
    ("%object% (is|are|=) %object%", CondKind::Eq),
    ("%number% >= %number%", CondKind::Ge),
    ("%number% <= %number%", CondKind::Le),
    ("%number% > %number%", CondKind::Gt),
    ("%number% < %number%", CondKind::Lt),
    ("%player% has permission %text%", CondKind::HasPerm),
    ("%player% does not have permission %text%", CondKind::NotHasPerm),
    ("%player%'s inventory contains %item%", CondKind::InvContains),
    ("inventory of %player% contains %item%", CondKind::InvContains),
    ("%player% has %item%", CondKind::HasItem),
    ("%player% (does not|doesn't) have %item%", CondKind::NotHasItem),
    ("%number% is between %number% and %number%", CondKind::Between),
    (
        "%number% is not between %number% and %number%",
        CondKind::NotBetween,
    ),
    ("%text% (contains|contain) %text%", CondKind::Contains),
    ("%text% (does not|doesn't) contain %text%", CondKind::NotContains),
    ("%text% starts with %text%", CondKind::StartsWith),
    (
        "%text% (does not|doesn't) start with %text%",
        CondKind::NotStartsWith,
    ),
    ("%text% ends with %text%", CondKind::EndsWith),
    ("%text% (does not|doesn't) end with %text%", CondKind::NotEndsWith),
];

struct Registry {
    effects: Vec<Pattern<EffKind>>,
    conditions: Vec<Pattern<CondKind>>,
}

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(|| Registry {
        // The pattern strings are constants covered by tests; a bad one is skipped.
        effects: crate::skript_compat::EFFECT_PATTERNS
            .iter()
            .chain(crate::custom_items::EFFECT_PATTERNS)
            .chain(crate::skbee_text::EFFECT_PATTERNS)
            .chain(crate::op_kick_ban::EFFECT_PATTERNS)
            .filter_map(|(s, k)| Pattern::new(s, *k).ok())
            .chain(
                crate::xp_level::XP_EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, o)| Pattern::new(s, EffKind::Xp(*o)).ok()),
            )
            .chain(
                crate::senders::SENDER_EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::gamemode::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::sounds::SOUND_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                TEXT_EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::health_food::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::economy::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::effects_player_visibility::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::effects_player_actions::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::expr_text_directions::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::expr_player_state::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::expr_item_damage_facts::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::effects_player_state::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::expr_numbers_metadata::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::expr_random_ternary::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::skbee_raytrace_world::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::potions_particles_queues::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .chain(
                crate::conditions_mobs_items::EFFECT_PATTERNS
                    .iter()
                    .filter_map(|(s, k)| Pattern::new(s, *k).ok()),
            )
            .collect(),
        conditions: crate::skript_compat::CONDITION_PATTERNS
            .iter()
            .chain(crate::op_kick_ban::CONDITION_PATTERNS)
            .chain(crate::conditions_values::CONDITION_PATTERNS)
            .chain(crate::senders::SENDER_CONDITION_PATTERNS)
            .chain(crate::gamemode::CONDITION_PATTERNS)
            .chain(crate::item_meta::CONDITION_PATTERNS)
            .chain(PLAYER_FLAG_PATTERNS)
            .chain(crate::conditions_values::FLAG_PATTERNS)
            .chain(crate::conditions_entity_block::CONDITION_PATTERNS)
            .chain(crate::conditions_entity_checks::CONDITION_PATTERNS)
            .chain(crate::skbee_raytrace_world::CONDITION_PATTERNS)
            .chain(crate::conditions_mobs_items::CONDITION_PATTERNS)
            .chain(CONDITION_PATTERNS)
            .filter_map(|(s, k)| Pattern::new(s, *k).ok())
            .collect(),
    })
}

/// Checks every registered pattern compiles. Used by tests.
pub fn check_registry() -> Result<(), String> {
    for (s, k) in crate::skbee_text::EFFECT_PATTERNS
        .iter()
        .chain(crate::skript_compat::EFFECT_PATTERNS)
        .chain(crate::op_kick_ban::EFFECT_PATTERNS)
        .chain(crate::senders::SENDER_EFFECT_PATTERNS)
        .chain(crate::gamemode::EFFECT_PATTERNS)
        .chain(EFFECT_PATTERNS)
        .chain(crate::sounds::SOUND_PATTERNS)
        .chain(TEXT_EFFECT_PATTERNS)
        .chain(crate::health_food::EFFECT_PATTERNS)
        .chain(crate::economy::EFFECT_PATTERNS)
        .chain(crate::effects_player_visibility::EFFECT_PATTERNS)
        .chain(crate::effects_player_actions::EFFECT_PATTERNS)
        .chain(crate::expr_text_directions::EFFECT_PATTERNS)
        .chain(crate::expr_player_state::EFFECT_PATTERNS)
        .chain(crate::expr_item_damage_facts::EFFECT_PATTERNS)
        .chain(crate::effects_player_state::EFFECT_PATTERNS)
        .chain(crate::expr_numbers_metadata::EFFECT_PATTERNS)
        .chain(crate::expr_random_ternary::EFFECT_PATTERNS)
        .chain(crate::skbee_raytrace_world::EFFECT_PATTERNS)
        .chain(crate::potions_particles_queues::EFFECT_PATTERNS)
        .chain(crate::conditions_mobs_items::EFFECT_PATTERNS)
    {
        Pattern::new(s, *k)?;
    }
    for (s, o) in crate::xp_level::XP_EFFECT_PATTERNS {
        Pattern::new(s, EffKind::Xp(*o))?;
    }
    for (s, k) in crate::op_kick_ban::CONDITION_PATTERNS
        .iter()
        .chain(crate::skript_compat::CONDITION_PATTERNS)
        .chain(crate::senders::SENDER_CONDITION_PATTERNS)
        .chain(crate::gamemode::CONDITION_PATTERNS)
        .chain(crate::item_meta::CONDITION_PATTERNS)
        .chain(PLAYER_FLAG_PATTERNS)
        .chain(crate::conditions_values::CONDITION_PATTERNS)
        .chain(crate::conditions_values::FLAG_PATTERNS)
        .chain(crate::conditions_entity_block::CONDITION_PATTERNS)
        .chain(crate::conditions_entity_checks::CONDITION_PATTERNS)
        .chain(crate::skbee_raytrace_world::CONDITION_PATTERNS)
        .chain(crate::conditions_mobs_items::CONDITION_PATTERNS)
        .chain(CONDITION_PATTERNS)
    {
        Pattern::new(s, *k)?;
    }
    Ok(())
}

/// Normalized text for "did you mean" distance: values become `x`.
fn norm_line(toks: &[Tok]) -> String {
    toks.iter()
        .map(|t| match t {
            Tok::Word(w) => w.to_ascii_lowercase(),
            Tok::Sym(s) => s.to_string(),
            _ => "x".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn norm_pattern(src: &str) -> String {
    let mut out = String::new();
    let mut in_slot = false;
    for c in src.chars() {
        match c {
            '%' => {
                if !in_slot {
                    out.push('x');
                }
                in_slot = !in_slot;
            }
            _ if in_slot => {}
            '[' | ']' | '(' | ')' => {}
            '|' => out.push(' '),
            _ => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn suggest(toks: &[Tok], srcs: &[&'static str]) -> Vec<String> {
    let line = norm_line(toks);
    let normed: Vec<(String, &str)> = srcs.iter().map(|s| (norm_pattern(s), *s)).collect();
    let best = closest(&line, normed.iter().map(|(n, _)| n.as_str()), 3);
    best.iter()
        .filter_map(|b| normed.iter().find(|(n, _)| n == b).map(|(_, s)| s.to_string()))
        .collect()
}

// ---- compiler ----

/// A loop being compiled: where `continue` jumps and which jumps `exit loop` patches.
struct LoopCx {
    /// Has a runtime frame (every loop except `while`).
    frame: bool,
    next: usize,
    breaks: Vec<usize>,
    /// `catch runtime errors` sections open around the loop itself.
    catch: usize,
}

/// An `if` branch or a loop being compiled, for `exit N sections`.
struct SecCx {
    /// Index into `Cx::loops` when the section is a loop.
    loop_idx: Option<usize>,
    /// Jumps out of an `if` branch, patched to the end of its chain.
    jumps: Vec<usize>,
    catch: usize,
}

pub(crate) struct Cx<'a> {
    pub(crate) file: &'a str,
    pub(crate) env: Env,
    pub(crate) is_command: bool,
    /// Return type of the function being compiled (`Some(None)`: returns nothing).
    pub(crate) func_ret: Option<Option<Ty>>,
    /// Why `cancel event` is not allowed here, if it isn't.
    pub(crate) no_cancel: Option<String>,
    pub(crate) code: Vec<Instr>,
    pub(crate) lines: Vec<usize>,
    pub(crate) errors: Vec<ScriptError>,
    loops: Vec<LoopCx>,
    /// The `if` and loop sections open around the current line (`exit 2 sections`).
    secs: Vec<SecCx>,
    /// `catch runtime errors` sections open around the current line.
    pub(crate) catch_depth: usize,
    /// Inside an `open dialog ...:` section.
    pub(crate) in_dialog: bool,
}

impl<'a> Cx<'a> {
    /// An empty compile state for a body that is not a trigger or function.
    pub(crate) fn new(file: &'a str, env: Env) -> Self {
        Cx {
            file,
            env,
            is_command: false,
            func_ret: None,
            no_cancel: None,
            code: Vec::new(),
            lines: Vec::new(),
            errors: Vec::new(),
            loops: Vec::new(),
            secs: Vec::new(),
            catch_depth: 0,
            in_dialog: false,
        }
    }
}

impl Cx<'_> {
    pub(crate) fn err(&mut self, line: usize, msg: impl Into<String>) {
        let msg = note_gone(msg.into());
        self.errors.push(ScriptError::new(self.file, line, msg));
    }

    pub(crate) fn emit(&mut self, i: Instr, line: usize) -> usize {
        for w in crate::error::take_compile_warns() {
            let dup = self
                .errors
                .iter()
                .any(|e| e.warning && e.line == line && e.msg == w);
            if !dup {
                self.errors.push(ScriptError::warning(self.file, line, w));
            }
        }
        self.code.push(i);
        self.lines.push(line);
        self.code.len() - 1
    }

    /// Code that runs later, on its own, with a copy of the local variables: it
    /// can't see the loops and sections around it, or `return` from a function.
    pub(crate) fn body(&mut self, lines: &[Line], env: Env) {
        let env_gui = env.gui;
        let env = std::mem::replace(&mut self.env, env);
        let loops = std::mem::take(&mut self.loops);
        let secs = std::mem::take(&mut self.secs);
        let catch = std::mem::replace(&mut self.catch_depth, 0);
        let func_ret = self.func_ret.take();
        let is_command = std::mem::replace(&mut self.is_command, false);
        let in_dialog = std::mem::replace(&mut self.in_dialog, false);
        // GUI clicks are cancelled already, so `cancel event` there is allowed.
        let gui = env_gui;
        let no_cancel = std::mem::replace(
            &mut self.no_cancel,
            (!gui).then(|| "'cancel event' does nothing in a dialog button (use 'on dialog click')".into()),
        );
        self.block(lines);
        self.env = env;
        self.loops = loops;
        self.secs = secs;
        self.catch_depth = catch;
        self.func_ret = func_ret;
        self.is_command = is_command;
        self.in_dialog = in_dialog;
        self.no_cancel = no_cancel;
    }

    pub(crate) fn block(&mut self, lines: &[Line]) {
        let mut i = 0;
        while i < lines.len() {
            let line = &lines[i];
            let _ = crate::error::take_compile_warns();
            let lower = line.text.to_ascii_lowercase();
            if lower.starts_with("if ") && line.opens_block() {
                if !self.if_chain(lines, &mut i, 3) {
                    skip_elses(lines, &mut i);
                }
                i += 1;
                continue;
            }
            if (lower.starts_with("for each ")
                || lower.starts_with("for {")
                || lower.starts_with("for key {"))
                && line.opens_block()
                && let Some(l) = crate::functions_aliases::for_each_line(line)
            {
                self.loop_block(&l);
                i += 1;
                continue;
            }
            if (lower.starts_with("loop ") || lower.starts_with("while ")) && line.opens_block() {
                self.loop_block(line);
                i += 1;
                continue;
            }
            if line.opens_block() && crate::structures::section(self, line, &lower) {
                i += 1;
                continue;
            }
            // A header that is only a condition works like `if`.
            if line.opens_block() && self.implicit_if(line, &lower) {
                if !self.if_chain(lines, &mut i, 0) {
                    skip_elses(lines, &mut i);
                }
                i += 1;
                continue;
            }
            if lower.starts_with("else") {
                self.err(
                    line.num,
                    "'else' has to be placed just after another 'if' or 'else if' section",
                );
                i += 1;
                continue;
            }
            if line.opens_block() {
                self.err(
                    line.num,
                    format!(
                        "unknown section '{}' (only 'if', 'else if' and 'else' open blocks here)",
                        line.head()
                    ),
                );
                // One broken line, one error: its `else` goes with it.
                skip_elses(lines, &mut i);
                i += 1;
                continue;
            }
            if crate::structures::inline_if(self, line) {
                i += 1;
                continue;
            }
            if self.control(line.num, &line.text, &lower) {
                i += 1;
                continue;
            }
            self.effect(line.num, &line.text);
            i += 1;
        }
    }

    /// A section header that is not a keyword but reads as a condition
    /// (`{x} was less than a minute ago:`) works like `if`.
    fn implicit_if(&self, line: &Line, lower: &str) -> bool {
        const KEYWORDS: &[&str] = &[
            "else",
            "loop ",
            "while ",
            "for each ",
            "try",
            "catch",
            "parallel",
            "async",
            "delay",
            "every ",
            "on ",
            "command /",
            "function",
            "options",
            "variables",
            "at ",
        ];
        if KEYWORDS.iter().any(|k| lower.starts_with(k)) {
            return false;
        }
        let Ok(toks) = lex(line.head()) else {
            return false;
        };
        self.parse_cond(&toks).is_some() || crate::sk_more::condition(self, &toks).is_some()
    }

    /// The `if` / `else if` / `else` chain starting at `lines[*i]`. `prefix` is
    /// the length of the `if ` keyword (0 when it is left out). False when a
    /// condition (or a missing `then:`) broke the chain.
    fn if_chain(&mut self, lines: &[Line], i: &mut usize, prefix: usize) -> bool {
        let Some(line) = lines.get(*i) else { return true };
        let mut ends = Vec::new();
        let mut cur = line;
        let mut cond_text = line.head().get(prefix..).unwrap_or("");
        let mut whole = true;
        loop {
            // `if any:` / `if all:`: the conditions are the lines inside, the
            // code is in the `then:` that follows.
            let (cond, body) = match multi_cond(cond_text) {
                Some(any) => {
                    let mut parts = Vec::new();
                    let mut broken = cur.children.is_empty();
                    if broken {
                        self.err(cur.num, "this section needs conditions inside it");
                    }
                    for c in &cur.children {
                        match self.cond(c.num, &c.text) {
                            Some(c) => parts.push(c),
                            None => broken = true,
                        }
                    }
                    let then = lines.get(*i + 1).filter(|n| is_then(n));
                    if then.is_some() {
                        *i += 1;
                    } else {
                        self.err(
                            cur.num,
                            format!("'{}' needs a 'then:' section after it", cur.text),
                        );
                    }
                    match then.filter(|_| !broken) {
                        Some(then) => {
                            let c = if any { Cond::Any(parts) } else { Cond::All(parts) };
                            (c, then)
                        }
                        None => {
                            whole = false;
                            break;
                        }
                    }
                }
                None => match self.cond(cur.num, cond_text) {
                    Some(c) => (c, cur),
                    // Like Skript: a section whose condition fails to parse is
                    // reported and its whole block skipped.
                    None => {
                        whole = false;
                        break;
                    }
                },
            };
            let jif = self.emit(Instr::JumpIfNot(cond, usize::MAX), cur.num);
            self.secs.push(SecCx {
                loop_idx: None,
                jumps: Vec::new(),
                catch: self.catch_depth,
            });
            self.block(&body.children);
            if let Some(sec) = self.secs.pop() {
                ends.extend(sec.jumps);
            }
            let next = lines.get(*i + 1);
            let next_lower = next.map(|l| l.text.to_ascii_lowercase()).unwrap_or_default();
            let has_more = next.is_some_and(|l| l.opens_block())
                && (next_lower.starts_with("else if ") || next_lower == "else:");
            if has_more {
                ends.push(self.emit(Instr::Jump(usize::MAX), cur.num));
            }
            let here = self.code.len();
            if let Some(Instr::JumpIfNot(_, t)) = self.code.get_mut(jif) {
                *t = here;
            }
            if !has_more {
                break;
            }
            *i += 1;
            let Some(n) = lines.get(*i) else { break };
            if next_lower == "else:" {
                self.secs.push(SecCx {
                    loop_idx: None,
                    jumps: Vec::new(),
                    catch: self.catch_depth,
                });
                self.block(&n.children);
                if let Some(sec) = self.secs.pop() {
                    ends.extend(sec.jumps);
                }
                break;
            }
            cur = n;
            cond_text = n.head().get(8..).unwrap_or("");
        }
        let end = self.code.len();
        for e in ends {
            if let Some(Instr::Jump(t)) = self.code.get_mut(e) {
                *t = end;
            }
        }
        whole
    }

    /// `stop`, `stop loop` / `exit loop`, `continue`. Returns true if handled.
    pub(crate) fn control(&mut self, num: usize, text: &str, lower: &str) -> bool {
        // Most lines are effects: check the first word before collecting all.
        let first = lower.split_whitespace().next().unwrap_or("");
        if !matches!(first, "stop" | "exit" | "break" | "continue" | "return") {
            return false;
        }
        let words: Vec<&str> = lower.split_whitespace().collect();
        match words.as_slice() {
            ["stop"] | ["stop", "trigger"] | ["exit"] | ["exit", "trigger"] | ["exit", "the", "trigger"] => {
                self.emit(Instr::Stop, num);
            }
            ["exit", "all", "sections"] | ["exit", "all", "loops"] | ["stop", "all", "sections"] => {
                self.emit(Instr::Stop, num);
            }
            ["exit", n, what] | ["stop", n, what]
                if matches!(*what, "section" | "sections" | "loop" | "loops")
                    && n.parse::<usize>().is_ok() =>
            {
                let n = n.parse::<usize>().unwrap_or(1);
                self.exit_sections(num, n, matches!(*what, "loop" | "loops"));
            }
            ["stop", "loop"] | ["exit", "loop"] | ["exit", "this", "loop"] | ["break"] => {
                let Some(lp) = self.loops.last() else {
                    self.err(num, "'exit loop' only works inside a loop");
                    return true;
                };
                let (frame, open) = (lp.frame, self.catch_depth - lp.catch);
                for _ in 0..open {
                    self.emit(Instr::CatchEnd, num);
                }
                let instr = if frame {
                    Instr::LoopBreak(usize::MAX)
                } else {
                    Instr::Jump(usize::MAX)
                };
                let at = self.emit(instr, num);
                if let Some(lp) = self.loops.last_mut() {
                    lp.breaks.push(at);
                }
            }
            ["return", ..] => {
                self.return_stmt(num, text);
            }
            ["continue"] | ["continue", "loop"] => {
                let Some((next, open)) = self.loops.last().map(|l| (l.next, self.catch_depth - l.catch))
                else {
                    self.err(num, "'continue' only works inside a loop");
                    return true;
                };
                for _ in 0..open {
                    self.emit(Instr::CatchEnd, num);
                }
                self.emit(Instr::Jump(next), num);
            }
            _ => return false,
        }
        true
    }

    /// `exit 2 sections` / `exit 2 loops`: leave the innermost `n` sections
    /// (`if` branches and loops; with `loops_only` only loops count).
    fn exit_sections(&mut self, num: usize, n: usize, loops_only: bool) {
        if n == 0 {
            self.err(num, "'exit 0 sections' does nothing; use a number of 1 or more");
            return;
        }
        let idxs: Vec<usize> = (0..self.secs.len())
            .rev()
            .filter(|i| !loops_only || self.secs.get(*i).is_some_and(|s| s.loop_idx.is_some()))
            .take(n)
            .collect();
        if idxs.len() < n {
            self.emit(Instr::Stop, num);
            return;
        }
        let Some(&target) = idxs.last() else { return };
        // Frames of loops that are left on the way are dropped.
        for &i in idxs.iter().take(idxs.len().saturating_sub(1)) {
            if let Some(l) = self
                .secs
                .get(i)
                .and_then(|s| s.loop_idx)
                .and_then(|l| self.loops.get(l))
                && l.frame
            {
                self.emit(Instr::LoopPop, num);
            }
        }
        let (catch, loop_idx) = match self.secs.get(target) {
            Some(s) => (s.catch, s.loop_idx),
            None => return,
        };
        for _ in 0..self.catch_depth.saturating_sub(catch) {
            self.emit(Instr::CatchEnd, num);
        }
        match loop_idx {
            Some(l) => {
                let frame = self.loops.get(l).is_some_and(|x| x.frame);
                let at = self.emit(
                    if frame {
                        Instr::LoopBreak(usize::MAX)
                    } else {
                        Instr::Jump(usize::MAX)
                    },
                    num,
                );
                if let Some(lp) = self.loops.get_mut(l) {
                    lp.breaks.push(at);
                }
            }
            None => {
                let at = self.emit(Instr::Jump(usize::MAX), num);
                if let Some(s) = self.secs.get_mut(target) {
                    s.jumps.push(at);
                }
            }
        }
    }

    fn return_stmt(&mut self, num: usize, text: &str) {
        let Some(ret) = self.func_ret else {
            self.err(
                num,
                "'return' only works inside a function (use 'stop' to end a trigger)",
            );
            return;
        };
        let rest = text.get(6..).unwrap_or("").trim();
        if rest.is_empty() {
            if ret.is_some() {
                self.err(num, "this function must return a value");
            }
            self.emit(Instr::Return(None), num);
            return;
        }
        let Some(want) = ret else {
            self.err(
                num,
                "this function has no return type; add ':: <type>' to its first line",
            );
            return;
        };
        let toks = match lex(rest) {
            Ok(t) => t,
            Err(e) => {
                self.err(num, expr_error(rest, e, "the returned value"));
                return;
            }
        };
        if want == Ty::List {
            match crate::list_ops::parse_src_all(&toks, &self.env, true) {
                Ok(s) => {
                    self.emit(Instr::Return(Some(Expr::Items(Box::new(s)))), num);
                }
                Err(e) => self.err(num, format!("can't understand the returned list: {e}")),
            }
            return;
        }
        match parse_expr(&toks, &self.env) {
            Ok(e) if want.accepts(e.ty(&self.env)) => {
                let e = if want == Ty::Object { kept_block(e) } else { e };
                self.emit(Instr::Return(Some(e)), num);
            }
            Ok(e) => self.err(
                num,
                format!(
                    "this function returns a {}, not a {}",
                    want.name(),
                    e.ty(&self.env).name()
                ),
            ),
            Err(e) => self.err(num, expr_error(rest, e, "the returned value")),
        }
    }

    /// A line that is just `name(args)`.
    fn call_stmt(&mut self, num: usize, toks: &[Tok]) -> bool {
        let is_call = match toks {
            [Tok::Word(w), Tok::Sym("("), .., Tok::Sym(")")] => {
                self.env.functions.iter().any(|f| f.name.eq_ignore_ascii_case(w))
            }
            _ => false,
        };
        if !is_call {
            return false;
        }
        match parse_expr(toks, &self.env) {
            Ok(Expr::Call(id, args)) => {
                self.emit(Instr::Call(id, args), num);
            }
            Ok(_) => return false,
            Err(e) => self.err(num, e),
        }
        true
    }

    fn loop_block(&mut self, line: &Line) {
        let head = line.head();
        let lower = head.to_ascii_lowercase();
        if let Some(cond_text) = head.get(6..).filter(|_| lower.starts_with("while ")) {
            let start = self.code.len();
            // A `while` whose condition fails to parse skips its block.
            let Some(c) = self.cond(line.num, cond_text) else {
                return;
            };
            let jif = self.emit(Instr::JumpIfNot(c, usize::MAX), line.num);
            self.loops.push(LoopCx {
                frame: false,
                next: start,
                breaks: Vec::new(),
                catch: self.catch_depth,
            });
            self.secs.push(SecCx {
                loop_idx: Some(self.loops.len() - 1),
                jumps: Vec::new(),
                catch: self.catch_depth,
            });
            self.block(&line.children);
            self.secs.pop();
            self.emit(Instr::Jump(start), line.num);
            let end = self.code.len();
            if let Some(Instr::JumpIfNot(_, t)) = self.code.get_mut(jif) {
                *t = end;
            }
            self.finish_loop(end);
            return;
        }
        let rest = head.get(5..).unwrap_or("").trim();
        let Some((src, kind)) = self.loop_source(line.num, rest) else {
            return;
        };
        self.emit(Instr::LoopInit(src), line.num);
        let next = self.emit(Instr::LoopNext(usize::MAX), line.num);
        self.loops.push(LoopCx {
            frame: true,
            next,
            breaks: Vec::new(),
            catch: self.catch_depth,
        });
        self.env.loops.push(kind);
        self.secs.push(SecCx {
            loop_idx: Some(self.loops.len() - 1),
            jumps: Vec::new(),
            catch: self.catch_depth,
        });
        self.block(&line.children);
        self.secs.pop();
        self.env.loops.pop();
        self.emit(Instr::Jump(next), line.num);
        let end = self.code.len();
        if let Some(Instr::LoopNext(t)) = self.code.get_mut(next) {
            *t = end;
        }
        self.finish_loop(end);
    }

    fn finish_loop(&mut self, end: usize) {
        if let Some(lp) = self.loops.pop() {
            for b in lp.breaks {
                if let Some(Instr::LoopBreak(t) | Instr::Jump(t)) = self.code.get_mut(b) {
                    *t = end;
                }
            }
        }
    }

    fn loop_source(&mut self, num: usize, rest: &str) -> Option<(LoopSrc, LoopKind)> {
        let lower = rest.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "all players" | "all online players" | "players" | "online players"
        ) {
            return Some((LoopSrc::Players, LoopKind::Players));
        }
        if matches!(
            lower.as_str(),
            "all offline players" | "offline players" | "all offlineplayers"
        ) {
            return Some((LoopSrc::OfflinePlayers, LoopKind::Values));
        }
        let toks = match lex(rest) {
            Ok(t) => t,
            Err(e) => {
                self.err(num, e);
                return None;
            }
        };
        if let Some((last, body)) = toks.split_last()
            && last.is_lit("times")
        {
            return match parse_expr(body, &self.env) {
                Ok(e) if Ty::Number.accepts(e.ty(&self.env)) => Some((LoopSrc::Times(e), LoopKind::Times)),
                Ok(e) => {
                    self.err(
                        num,
                        format!("'loop ... times' needs a number, got {}", e.ty(&self.env).name()),
                    );
                    None
                }
                Err(e) => {
                    let body_text = rest.rsplit_once(' ').map_or(rest, |(b, _)| b).trim();
                    self.err(num, expr_error(body_text, e, "the loop count"));
                    None
                }
            };
        }
        if toks.first().is_some_and(|t| t.is_lit("split")) {
            return match parse_expr(&toks, &self.env) {
                Ok(Expr::Split(a, b)) => Some((LoopSrc::Split(*a, *b), LoopKind::Values)),
                Ok(_) => {
                    self.err(num, "can't understand 'loop split ...'".to_string());
                    None
                }
                Err(e) => {
                    self.err(num, e);
                    None
                }
            };
        }
        if let Some(e) = crate::entities::parse_list(&toks, &self.env) {
            return Some((LoopSrc::Items(ListSrc::One(e)), LoopKind::List));
        }
        // `loop player's inventory:` is `loop items in player's inventory:`.
        if toks.iter().any(|t| t.is_lit("inventory")) {
            let mut whole = vec![Tok::Word("items".into()), Tok::Word("in".into())];
            whole.extend_from_slice(&toks);
            if let Ok(e @ Expr::Gap(_)) = parse_expr(&whole, &self.env) {
                return Some((LoopSrc::Items(ListSrc::One(e)), LoopKind::List));
            }
        }
        // `loop items in {_gui}:`
        if toks.first().is_some_and(|t| t.is_lit("items") || t.is_lit("all"))
            && let Ok(e @ Expr::Gap(_)) = parse_expr(&toks, &self.env)
        {
            return Some((LoopSrc::Items(ListSrc::One(e)), LoopKind::List));
        }
        // `loop blocks in radius 3 of player:`, `loop ender chest of player:`
        if let Ok(e @ (Expr::BlockShapes(_) | Expr::Custom(_) | Expr::Plugin(_))) =
            parse_expr(&toks, &self.env)
            && e.ty(&self.env) == Ty::List
        {
            return Some((LoopSrc::Items(ListSrc::One(e)), LoopKind::List));
        }
        if crate::list_ops::looks_like_list_op(&toks, &self.env) {
            return match crate::list_ops::parse_src_all(&toks, &self.env, true) {
                Ok(s) => Some((LoopSrc::Items(s), LoopKind::List)),
                Err(e) => {
                    self.err(num, format!("can't understand 'loop {rest}': {e}"));
                    None
                }
            };
        }
        if let [Tok::Var(raw)] = toks.as_slice() {
            return match parse_varref(raw, &self.env) {
                Ok(v) if v.is_list() => Some((LoopSrc::List(v), LoopKind::List)),
                Ok(_) => {
                    self.err(num, format!("'loop {rest}' needs a list variable like {{x::*}}"));
                    None
                }
                Err(e) => {
                    self.err(num, e);
                    None
                }
            };
        }
        // `loop 1, 2 and 3:` / `loop "a" and "b":` / `loop indices of {x::*}:`
        let Some(items) = crate::list_literals::split_items(&toks, &self.env) else {
            self.err(
                num,
                format!("can't understand 'loop {rest}' (use 'loop N times', 'loop {{x::*}}', 'loop all players' or 'loop a, b and c')"),
            );
            return None;
        };
        Some((LoopSrc::Values(items), LoopKind::Values))
    }

    pub(crate) fn cond(&mut self, num: usize, text: &str) -> Option<Cond> {
        let toks = match lex(text) {
            Ok(t) => t,
            Err(e) => {
                self.err(num, e);
                return None;
            }
        };
        if let Some(c) = self.parse_cond(&toks) {
            return Some(c);
        }
        if let Some(c) = crate::sk_more::condition(self, &toks) {
            return Some(c);
        }
        if let Some(why) = crate::modern::unsupported_cond(&toks) {
            self.err(num, why);
            return None;
        }
        let mut type_err = None;
        let mut memo = Memo::default();
        let rtw = crate::skbee_raytrace_world::line_may_match(&toks);
        let mobs_items_possible = crate::conditions_mobs_items::line_may_match(&toks);
        for p in &registry().conditions {
            if !rtw && matches!(p.kind, CondKind::Rtw(..))
                || !mobs_items_possible && matches!(p.kind, CondKind::MobsItems(..))
            {
                continue;
            }
            match p.matches_memo(&toks, &self.env, &mut memo) {
                Ok(caps) => return Some(build_cond(p.kind, caps)),
                Err(Some(e)) if type_err.is_none() => type_err = Some(e),
                Err(_) => {}
            }
        }
        // A broken template or variable explains the failure best.
        let type_err = inner_error(&toks, &self.env).or(type_err);
        let srcs: Vec<&'static str> = crate::op_kick_ban::CONDITION_PATTERNS
            .iter()
            .chain(crate::skript_compat::CONDITION_PATTERNS)
            .chain(PLAYER_FLAG_PATTERNS)
            .chain(crate::conditions_values::CONDITION_PATTERNS)
            .chain(crate::conditions_values::FLAG_PATTERNS)
            .chain(crate::conditions_entity_block::CONDITION_PATTERNS)
            .chain(crate::conditions_entity_checks::CONDITION_PATTERNS)
            .chain(crate::skbee_raytrace_world::CONDITION_PATTERNS)
            .chain(crate::conditions_mobs_items::CONDITION_PATTERNS)
            .chain(CONDITION_PATTERNS)
            .map(|(s, _)| *s)
            .collect();
        let mut e = ScriptError::new(
            self.file,
            num,
            note_gone(match type_err {
                Some(t) => format!("can't understand this condition: '{text}' ({t})"),
                None => format!("can't understand this condition: '{text}'"),
            }),
        );
        e.suggestions = suggest(&toks, &srcs);
        self.errors.push(e);
        None
    }

    /// `a or b`, `a and b`, `a, b and c`, `(a or b) and c`, `x is a or b`, or one condition.
    pub(crate) fn parse_cond(&self, toks: &[Tok]) -> Option<Cond> {
        let toks = strip_parens(toks);
        if let Some(c) = crate::logic::simple(self, toks) {
            return Some(c);
        }
        if let Some(c) = crate::skript_compat::damage_cause_cond(toks, &self.env) {
            return Some(c);
        }
        // `chance of 25%`
        if let [first, second, mid @ .., last] = toks
            && first.is_lit("chance")
            && second.is_lit("of")
            && last.is_lit("%")
        {
            return parse_expr(mid, &self.env)
                .ok()
                .filter(|e| Ty::Number.accepts(e.ty(&self.env)))
                .map(Cond::Chance);
        }
        // Most conditions are a single check: try that first when there is
        // nothing to split on.
        let joins = toks
            .iter()
            .any(|t| t.is_lit("or") || t.is_lit("and") || t.is_lit(","));
        if !joins {
            return self.single_cond(toks);
        }
        if let Some(parts) = self.split_conds(toks, &["or"]) {
            return Some(Cond::Any(parts));
        }
        if let Some(parts) = self.split_conds(toks, &["and", ","]) {
            return Some(Cond::All(parts));
        }
        if let Some(c) = self.single_cond(toks) {
            return Some(c);
        }
        self.alternatives(toks).or_else(|| crate::logic::list(self, toks))
    }

    pub(crate) fn single_cond(&self, toks: &[Tok]) -> Option<Cond> {
        self.single_cond_builtin(toks)
            .or_else(|| crate::addons::condition(toks, &self.env).map(|c| Cond::Addon(Box::new(c))))
    }

    fn single_cond_builtin(&self, toks: &[Tok]) -> Option<Cond> {
        if let Some(c) = crate::modern::parse_cond(toks) {
            return Some(c);
        }
        if let Some(c) = crate::popular_syntax::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::expr_vectors_server::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::plugins::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::pvault::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::gui::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::gaps::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::recheck::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::inventories::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if self.env.event_vals != 0
            && let Some(c) = crate::events_items::parse_entity_cond(toks, &self.env)
        {
            return Some(c);
        }
        if let Some(c) = crate::world_effects::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::server_misc::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::block_ops::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::skbee_bound::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::weather_time::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::skbee_scoreboard_teams::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::skbee_nbt::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::entities::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::skbee_recipes_advancements::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::conditions_flags_metadata::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::vals::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::jukebox::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::drops_border_leashes::parse_cond(toks, &self.env) {
            return Some(c);
        }
        if let Some(c) = crate::conditions_mob_block_state::parse_cond(toks, &self.env) {
            return Some(c);
        }
        let mut memo = Memo::default();
        let mobs_items_possible = crate::conditions_mobs_items::line_may_match(toks);
        registry()
            .conditions
            .iter()
            .filter(|p| mobs_items_possible || !matches!(p.kind, CondKind::MobsItems(..)))
            .find_map(|p| {
                p.matches_memo(toks, &self.env, &mut memo)
                    .ok()
                    .map(|caps| build_cond(p.kind, caps))
            })
            .or_else(|| self.span_cmp(toks))
    }

    /// `time since {d} > 5 minutes`: ordering for spans and dates.
    fn span_cmp(&self, toks: &[Tok]) -> Option<Cond> {
        let (at, op) = toks.iter().enumerate().find_map(|(i, t)| match t {
            Tok::Sym(">=") => Some((i, CmpOp::Ge)),
            Tok::Sym("<=") => Some((i, CmpOp::Le)),
            Tok::Sym(">") => Some((i, CmpOp::Gt)),
            Tok::Sym("<") => Some((i, CmpOp::Lt)),
            _ => None,
        })?;
        let a = parse_expr(toks.get(..at)?, &self.env).ok()?;
        let b = parse_expr(toks.get(at + 1..)?, &self.env).ok()?;
        let timey = |t: Ty| matches!(t, Ty::Timespan | Ty::Date);
        let (ta, tb) = (a.ty(&self.env), b.ty(&self.env));
        let ok = (timey(ta) || timey(tb)) && (ta == tb || ta == Ty::Object || tb == Ty::Object);
        ok.then_some(Cond::Cmp(a, op, b))
    }

    /// `wait 5 minutes`, `wait {span}`: the pattern table only has number forms.
    fn wait_span(&self, toks: &[Tok]) -> Option<Effect> {
        if !toks.first()?.is_lit("wait") {
            return None;
        }
        let e = parse_expr(toks.get(1..)?, &self.env).ok()?;
        matches!(e.ty(&self.env), Ty::Timespan | Ty::Object).then_some(Effect::Wait(e, 0))
    }

    /// Split at top-level separators so that every part is a condition.
    /// Tries split points in order, so `x is between 1 and 5 and y is 2` works.
    fn split_conds(&self, toks: &[Tok], seps: &[&str]) -> Option<Vec<Cond>> {
        let cuts = top_level(toks, seps);
        if cuts.is_empty() {
            return None;
        }
        self.split_from(toks, &cuts, 0, seps)
    }

    fn split_from(&self, toks: &[Tok], cuts: &[usize], start: usize, seps: &[&str]) -> Option<Vec<Cond>> {
        for (i, &cut) in cuts.iter().enumerate() {
            if cut <= start {
                continue;
            }
            let Some(first) = toks.get(start..cut).and_then(|t| self.parse_part(t, seps)) else {
                continue;
            };
            let rest_cuts = cuts.get(i + 1..).unwrap_or_default();
            let tail_start = cut + 1;
            // The rest as one condition, or split further.
            if let Some(last) = toks.get(tail_start..).and_then(|t| self.parse_part(t, seps)) {
                return Some(vec![first, last]);
            }
            if let Some(mut more) = self.split_from(toks, rest_cuts, tail_start, seps) {
                more.insert(0, first);
                return Some(more);
            }
        }
        None
    }

    /// A part of an `or` may itself hold `and`; a part of an `and` is one condition.
    fn parse_part(&self, toks: &[Tok], seps: &[&str]) -> Option<Cond> {
        if toks.is_empty() {
            return None;
        }
        if seps.contains(&"or")
            && let Some(parts) = self.split_conds(strip_parens(toks), &["and", ","])
        {
            return Some(Cond::All(parts));
        }
        let inner = strip_parens(toks);
        if inner.len() != toks.len() {
            return self.parse_cond(inner);
        }
        self.single_cond(toks).or_else(|| self.alternatives(toks))
    }

    /// `x is "a" or "b"`, `x is not 1, 2 or 3`.
    fn alternatives(&self, toks: &[Tok]) -> Option<Cond> {
        let pos = toks
            .iter()
            .position(|t| t.is_lit("is") || t.is_lit("=") || t.is_lit("!="))?;
        let (negate, rest_at) = match toks.get(pos) {
            Some(t) if t.is_lit("!=") => (true, pos + 1),
            Some(t) if t.is_lit("=") => (false, pos + 1),
            _ if toks.get(pos + 1).is_some_and(|t| t.is_lit("not")) => (true, pos + 2),
            _ => (false, pos + 1),
        };
        let value = parse_expr(toks.get(..pos)?, &self.env).ok()?;
        let rest = toks.get(rest_at..)?;
        let mut options = Vec::new();
        for part in rest.split(|t| t.is_lit("or") || t.is_lit(",") || t.is_lit("and")) {
            match parse_expr(part, &self.env) {
                Ok(e) => options.push(e),
                // `victim is not warden or wither`: a name that is no value, so each
                // alternative is a condition of its own.
                Err(_) => return self.each_alternative(toks, pos, rest, negate),
            }
        }
        (options.len() >= 2).then_some(Cond::AnyOf {
            value,
            options,
            negate,
        })
    }

    /// `x is [not] a or b or c` where the alternatives are checks, not values:
    /// `x is a`, `x is b` joined with `or` (with `not`, every one must fail).
    fn each_alternative(&self, toks: &[Tok], pos: usize, rest: &[Tok], negate: bool) -> Option<Cond> {
        if !toks.get(pos).is_some_and(|t| t.is_lit("is")) {
            return None;
        }
        let mut conds = Vec::new();
        for part in rest.split(|t| t.is_lit("or") || t.is_lit(",")) {
            let mut t: Vec<Tok> = toks.get(..=pos)?.to_vec();
            if negate {
                t.push(Tok::Word("not".into()));
            }
            // `is not a warden` and `is a warden` read the same with or without the article.
            t.extend(part.iter().cloned());
            conds.push(self.single_cond(&t)?);
        }
        if conds.len() < 2 {
            return None;
        }
        Some(if negate {
            Cond::All(conds)
        } else {
            Cond::Any(conds)
        })
    }

    pub(crate) fn effect(&mut self, num: usize, text: &str) {
        if !crate::addons::active() {
            return self.effect_builtin(num, text);
        }
        // Built-in syntax first. Only when it does not compile the line are the
        // addons asked, and then their reading replaces its errors.
        let (errors, code) = (self.errors.len(), self.code.len());
        let _ = crate::addons::take_gone();
        self.effect_builtin(num, text);
        if !self.errors.iter().skip(errors).any(|e| !e.warning) {
            return;
        }
        let Ok(toks) = lex(text) else { return };
        if let Some(eff) = self.addon_effect(&toks) {
            self.errors.truncate(errors);
            self.code.truncate(code);
            self.lines.truncate(code);
            self.emit(Instr::Eff(eff), num);
        } else if let Some(a) = crate::addons::take_gone() {
            for e in self.errors.iter_mut().skip(errors).filter(|e| !e.warning) {
                e.msg = format!("{} (it needs the addon {a}, which is not loaded)", e.msg);
            }
        }
    }

    fn addon_effect(&self, toks: &[Tok]) -> Option<Effect> {
        if let Some(c) = crate::addons::effect(toks, &self.env) {
            return Some(Effect::Addon(Box::new(c), None));
        }
        if let [first, rest @ ..] = toks
            && first.is_lit("set")
        {
            for (i, t) in rest.iter().enumerate() {
                if !t.is_lit("to") {
                    continue;
                }
                let Ok(value) = parse_expr(rest.get(i + 1..)?, &self.env) else {
                    continue;
                };
                if let Some(c) = crate::addons::settable(rest.get(..i)?, &self.env) {
                    return Some(Effect::Addon(Box::new(c), Some(Box::new(value))));
                }
            }
        }
        None
    }

    /// The line as written; only when that does not compile, the other
    /// wordings of `sk_effects`, `sk_world` and `sk_items`. So no line that
    /// already had a meaning gets another one.
    fn effect_builtin(&mut self, num: usize, text: &str) {
        let toks = match lex(text) {
            Ok(t) => t,
            Err(e) => {
                self.err(num, e);
                return;
            }
        };
        let (errors, code) = (self.errors.len(), self.code.len());
        self.effect_line(num, text, toks.clone());
        if self.errors.iter().skip(errors).any(|e| !e.warning) {
            self.effect_wording(num, text, &toks, errors, code);
        }
    }

    /// Replace the errors of a line by its reading in another wording, if one
    /// compiles. Otherwise the first errors stay.
    fn effect_wording(&mut self, num: usize, text: &str, toks: &[Tok], errors: usize, code: usize) {
        let first: Vec<ScriptError> = self.errors.split_off(errors);
        self.code.truncate(code);
        self.lines.truncate(code);
        let rewrite = crate::sk_effects::parse_effect(toks, &self.env);
        let done = match rewrite {
            Ok(Some(crate::sk_effects::Rewrite::Effects(all))) => Ok(all),
            Ok(Some(crate::sk_effects::Rewrite::Line(line))) => {
                self.effect_line(num, text, line.clone());
                if !self.errors.iter().skip(errors).any(|e| !e.warning) {
                    return;
                }
                self.errors.truncate(errors);
                self.code.truncate(code);
                self.lines.truncate(code);
                self.place_wording(&line)
            }
            Ok(None) => self.place_wording(toks),
            Err(msg) => Err(msg),
        };
        match done {
            Ok(all) if !all.is_empty() => {
                for eff in all {
                    self.emit(Instr::Eff(eff), num);
                }
            }
            Ok(_) => {
                if !crate::sk_more::effect(self, num, toks) {
                    self.errors.extend(first);
                }
            }
            // A wording that was recognized says what is wrong with it.
            Err(msg) => self.err(num, msg),
        }
    }

    fn place_wording(&mut self, toks: &[Tok]) -> Result<Vec<Effect>, String> {
        let found = match crate::sk_world::parse_effect(toks, &self.env)? {
            Some(eff) => Some(eff),
            None => crate::sk_items::parse_effect(toks, &self.env)?,
        };
        Ok(found.into_iter().collect())
    }

    /// Where the errors and the code are now, to go back there.
    pub(crate) fn mark(&self) -> (usize, usize) {
        (self.errors.len(), self.code.len())
    }

    /// Whether everything since `mark` compiled; if not, it is taken back.
    pub(crate) fn keep_if_ok(&mut self, (errors, code): (usize, usize)) -> bool {
        if !self.errors.iter().skip(errors).any(|e| !e.warning) {
            return true;
        }
        self.errors.truncate(errors);
        self.code.truncate(code);
        self.lines.truncate(code);
        false
    }

    pub(crate) fn effect_line(&mut self, num: usize, text: &str, toks: Vec<Tok>) {
        match crate::vals::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::plugins::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::recheck::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        if self.call_stmt(num, &toks)
            || crate::dialogs::effect(self, num, &toks)
            || crate::gui::effect(self, num, &toks)
            || crate::modern::effect(self, num, &toks)
        {
            return;
        }
        let toks = crate::popular_syntax::rewrite_effect(&toks).unwrap_or(toks);
        let toks = crate::expr_player_state::rewrite_safe_teleport(&toks).unwrap_or(toks);
        let toks = crate::live_props::rewrite_charge_effect(&toks).unwrap_or(toks);
        let toks = crate::item_meta::rewrite_tooltip_effect(&toks).unwrap_or(toks);
        if self.env.tab
            && let Some(r) = crate::tab::parse_effect(&toks, &self.env)
        {
            match r {
                Ok(eff) => {
                    self.emit(Instr::Eff(eff), num);
                }
                Err(msg) => self.err(num, msg),
            }
            return;
        }
        match crate::parity::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::effects_entity_commands::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::block_shapes_ai::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::jukebox::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::drops_border_leashes::parse_effect(&toks, &self.env, self.is_command) {
            Ok(Some((eff, stop))) => {
                self.emit(Instr::Eff(eff), num);
                if stop {
                    self.emit(Instr::Stop, num);
                }
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::gaps::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::block_state_lists::parse_effect(&toks, &self.env) {
            Some(Ok(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Some(Err(msg)) => {
                self.err(num, msg);
                return;
            }
            None => {}
        }
        match crate::quaternions_protocol::parse_effect(&toks, &self.env) {
            Some(Ok(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Some(Err(msg)) => {
                self.err(num, msg);
                return;
            }
            None => {}
        }
        match crate::entity_block_properties::parse_effect(&toks, &self.env) {
            Some(Ok(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Some(Err(msg)) => {
                self.err(num, msg);
                return;
            }
            None => {}
        }
        if self.env.has_attacker {
            match crate::combat::parse_effect(&toks, &self.env) {
                Some(Ok(eff)) => {
                    self.emit(Instr::Eff(eff), num);
                    return;
                }
                Some(Err(e)) => {
                    self.err(num, e);
                    return;
                }
                None => {}
            }
        }
        if !self.env.ev_fields.is_empty() {
            match crate::events_step_jump::parse_can_build_set(&toks, &self.env) {
                Some(Ok(eff)) => {
                    self.emit(Instr::Eff(eff), num);
                    return;
                }
                Some(Err(e)) => {
                    self.err(num, e);
                    return;
                }
                None => {}
            }
        }
        if self.env.world_event.is_some() {
            match crate::events_world_vehicles::parse_effect(&toks, &self.env) {
                Some(Ok(eff)) => {
                    self.emit(Instr::Eff(eff), num);
                    return;
                }
                Some(Err(e)) => {
                    self.err(num, e);
                    return;
                }
                None => {}
            }
        }
        let ops_first = toks.first().is_some_and(|t| t.is_lit("sort"))
            || (toks.first().is_some_and(|t| t.is_lit("set"))
                && toks
                    .get(3..)
                    .is_some_and(|r| crate::list_ops::looks_like_list_op(r, &self.env)));
        let parsed = if let Some(t) = crate::effects_player_state::parse_transform(&toks, &self.env) {
            Some(t)
        } else if ops_first {
            crate::list_ops::parse_effect(&toks, &self.env)
                .or_else(|| crate::list_literals::parse_list_effect(&toks, &self.env))
        } else {
            crate::list_literals::parse_list_effect(&toks, &self.env)
                .or_else(|| crate::list_ops::parse_effect(&toks, &self.env))
        };
        match parsed {
            Some(Ok(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Some(Err(e)) => {
                self.err(num, e);
                return;
            }
            None => {}
        }
        match crate::inventories::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::block_ops::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::weather_time::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::skbee_scoreboard_teams::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::skbee_nbt::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::world_effects::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::server_misc::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::skbee_bound::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::skbee_text::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::scoreboards_bossbars::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::affixes::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::skript_compat::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::entities::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        match crate::skbee_recipes_advancements::parse_effect(&toks, &self.env) {
            Ok(Some(eff)) => {
                self.emit(Instr::Eff(eff), num);
                return;
            }
            Ok(None) => {}
            Err(msg) => {
                self.err(num, msg);
                return;
            }
        }
        let mut type_err = None;
        let mut memo = Memo::default();
        for p in &registry().effects {
            match p.matches_memo(&toks, &self.env, &mut memo) {
                Ok(caps) => {
                    if p.kind == EffKind::Cancel && self.is_command {
                        self.err(num, "commands have no event to cancel");
                        return;
                    }
                    if p.kind == EffKind::Cancel && self.func_ret.is_some() {
                        self.err(num, "functions have no event to cancel");
                        return;
                    }
                    if p.kind == EffKind::Cancel
                        && let Some(why) = self.no_cancel.clone()
                    {
                        self.err(num, why);
                        return;
                    }
                    if matches!(p.kind, EffKind::Add | EffKind::Remove) {
                        let not_list_ty = matches!(caps.get(1), Some(Some(Capture::Var(v))) if !v.is_list());
                        let t = match caps.first() {
                            Some(Some(Capture::Expr(e))) => e.ty(&self.env),
                            _ => Ty::Object,
                        };
                        if not_list_ty && matches!(t, Ty::Timespan | Ty::Date) {
                            // `subtract 1 minute from {x}`: the time math of `set`.
                            let mut caps = caps;
                            if let (Some(v), Some(e)) = (take_var(&mut caps, 1), take_expr(&mut caps, 0)) {
                                let op = if p.kind == EffKind::Add {
                                    crate::expr::BinOp::Add
                                } else {
                                    crate::expr::BinOp::Sub
                                };
                                let sum = Expr::TBin(Box::new(Expr::Var(v.clone())), op, Box::new(e));
                                self.emit(Instr::Eff(Effect::Set(v, sum)), num);
                            }
                            return;
                        }
                        let not_list = matches!(caps.get(1), Some(Some(Capture::Var(v))) if !v.is_list());
                        let ty = match caps.first() {
                            Some(Some(Capture::Expr(e))) => e.ty(&self.env),
                            _ => Ty::Object,
                        };
                        if not_list && !Ty::Number.accepts(ty) {
                            self.err(num, format!("can't add a {} to a single variable (only numbers; use a list like {{x::*}} for other values)", ty.name()));
                            return;
                        }
                    }
                    if let Some(eff) = build_effect(p.kind, caps) {
                        self.emit(Instr::Eff(eff), num);
                    }
                    return;
                }
                Err(Some(e)) if type_err.is_none() => type_err = Some(e),
                Err(_) => {}
            }
        }
        if let Some(eff) = self.wait_span(&toks) {
            self.emit(Instr::Eff(eff), num);
            return;
        }
        // A condition on its own line stops the trigger when false.
        if let Some(c) = self.parse_cond(&toks) {
            self.emit(Instr::StopUnless(c), num);
            return;
        }
        let type_err = inner_error(&toks, &self.env).or(type_err);
        let srcs: Vec<&'static str> = EFFECT_PATTERNS
            .iter()
            .chain(crate::skript_compat::EFFECT_PATTERNS)
            .chain(TEXT_EFFECT_PATTERNS)
            .chain(crate::health_food::EFFECT_PATTERNS)
            .chain(crate::economy::EFFECT_PATTERNS)
            .chain(crate::effects_player_visibility::EFFECT_PATTERNS)
            .chain(crate::effects_player_actions::EFFECT_PATTERNS)
            .chain(crate::expr_text_directions::EFFECT_PATTERNS)
            .chain(crate::expr_player_state::EFFECT_PATTERNS)
            .chain(crate::expr_item_damage_facts::EFFECT_PATTERNS)
            .chain(crate::effects_player_state::EFFECT_PATTERNS)
            .chain(crate::expr_random_ternary::EFFECT_PATTERNS)
            .chain(crate::skbee_raytrace_world::EFFECT_PATTERNS)
            .chain(crate::potions_particles_queues::EFFECT_PATTERNS)
            .chain(crate::conditions_mobs_items::EFFECT_PATTERNS)
            .map(|(s, _)| *s)
            .collect();
        let mut e = ScriptError::new(
            self.file,
            num,
            note_gone(match type_err {
                Some(t) => format!("can't understand this effect: '{text}' ({t})"),
                None => format!("can't understand this effect: '{text}'"),
            }),
        );
        e.suggestions = suggest(&toks, &srcs);
        self.errors.push(e);
    }
}

/// `any` / `all` of `if any:` and `if all:`: true for any.
fn multi_cond(text: &str) -> Option<bool> {
    let words: Vec<String> = text.split_whitespace().map(str::to_ascii_lowercase).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["any"] | ["any", "of"] | ["at", "least", "one"] | ["at", "least", "one", "of"] => Some(true),
        ["all"] | ["all", "of"] => Some(false),
        _ => None,
    }
}

fn is_then(line: &Line) -> bool {
    let head = line.head().trim().to_ascii_lowercase();
    line.opens_block() && matches!(head.as_str(), "then" | "then run")
}

/// Move past the `else` sections that belong to a section that was refused.
fn skip_elses(lines: &[Line], i: &mut usize) {
    while let Some(next) = lines.get(*i + 1).filter(|l| l.opens_block()) {
        let lower = next.text.to_ascii_lowercase();
        if !(lower == "else:" || lower.starts_with("else if ") || is_then(next)) {
            break;
        }
        *i += 1;
    }
}

/// Says that a line matched the syntax of an addon that is not loaded.
fn note_gone(msg: String) -> String {
    if !crate::addons::active() {
        return msg;
    }
    match crate::addons::take_gone() {
        Some(a) => format!("{msg} (it needs the addon {a}, which is not loaded)"),
        None => msg,
    }
}

/// Skript's wording for an expression that doesn't parse at all; specific
/// errors (unknown function, wrong type, ...) keep their own text.
fn expr_error(text: &str, e: String, what: &str) -> String {
    if e.starts_with("unexpected") {
        format!("can't understand this expression: '{text}'")
    } else {
        format!("can't understand {what}: {e}")
    }
}

/// `( ... )` around the whole token list, removed.
fn strip_parens(toks: &[Tok]) -> &[Tok] {
    let mut t = toks;
    while let (Some(first), Some(last)) = (t.first(), t.last()) {
        if !(first.is_lit("(") && last.is_lit(")")) {
            break;
        }
        // The first '(' must close at the very end.
        let mut depth = 0i32;
        let mut closes_at_end = true;
        for (i, tok) in t.iter().enumerate() {
            if tok.is_lit("(") {
                depth += 1;
            } else if tok.is_lit(")") {
                depth -= 1;
                if depth == 0 && i + 1 != t.len() {
                    closes_at_end = false;
                    break;
                }
            }
        }
        if !closes_at_end {
            break;
        }
        t = t.get(1..t.len() - 1).unwrap_or_default();
    }
    t
}

/// Positions of separator words outside brackets.
fn top_level(toks: &[Tok], seps: &[&str]) -> Vec<usize> {
    let mut depth = 0i32;
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.is_lit("(") {
            depth += 1;
        } else if t.is_lit(")") {
            depth -= 1;
        } else if depth == 0 && seps.iter().any(|s| t.is_lit(s)) {
            out.push(i);
        }
    }
    out
}

/// A broken text template or variable name inside the line, if any.
fn inner_error(toks: &[Tok], env: &Env) -> Option<String> {
    let templ = toks.iter().find_map(|t| match t {
        Tok::Str(s) | Tok::Var(s) => parse_template(s, env).err(),
        _ => None,
    });
    templ.or_else(|| call_error(toks, env))
}

/// A call `name(...)` in the line that is wrong in itself: an unknown function,
/// or the wrong number or type of arguments. Says so instead of the line's
/// general "can't understand".
fn call_error(toks: &[Tok], env: &Env) -> Option<String> {
    for (i, w) in toks.iter().enumerate() {
        let (Tok::Word(_), Some(Tok::Sym("("))) = (w, toks.get(i + 1)) else {
            continue;
        };
        let mut depth = 0i32;
        let mut end = None;
        for (j, t) in toks.iter().enumerate().skip(i + 1) {
            match t {
                Tok::Sym("(") => depth += 1,
                Tok::Sym(")") => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(j);
                        break;
                    }
                }
                _ => {}
            }
        }
        let slice = toks.get(i..=end?)?;
        if let Err(e) = parse_expr(slice, env)
            && (e.starts_with("unknown function")
                || e.starts_with("the function")
                || e.starts_with("argument ")
                || e.contains("() takes "))
        {
            return Some(e);
        }
    }
    None
}

fn take_expr(caps: &mut [Option<Capture>], i: usize) -> Option<Expr> {
    match caps.get_mut(i).and_then(Option::take) {
        Some(Capture::Expr(e)) => Some(e),
        _ => None,
    }
}

fn take_var(caps: &mut [Option<Capture>], i: usize) -> Option<VarRef> {
    match caps.get_mut(i).and_then(Option::take) {
        Some(Capture::Var(v)) => Some(v),
        _ => None,
    }
}

fn build_cond(kind: CondKind, mut c: Vec<Option<Capture>>) -> Cond {
    if let CondKind::Rtw(k, negate) = kind {
        let a = take_expr(&mut c, 0).unwrap_or(Expr::Num(0.0));
        let b = take_expr(&mut c, 1);
        return Cond::Rtw(Box::new(crate::skbee_raytrace_world::build_cond(k, negate, a, b)));
    }
    if let CondKind::MobsItems(k, negate) = kind {
        return Cond::MobsItems(Box::new(crate::conditions_mobs_items::build_cond(k, negate, c)));
    }
    if let CondKind::EntityBlock(k) = kind {
        return match crate::conditions_entity_block::build(k, c) {
            Some(w) => Cond::EntityBlock(Box::new(w)),
            None => Cond::Cmp(Expr::Num(0.0), CmpOp::Eq, Expr::Num(1.0)),
        };
    }
    let a = take_expr(&mut c, 0).unwrap_or(Expr::Num(0.0));
    let b = take_expr(&mut c, 1).unwrap_or(Expr::Num(0.0));
    let op = match kind {
        CondKind::IsPlayer | CondKind::IsNotPlayer | CondKind::IsConsole | CondKind::IsNotConsole => {
            return Cond::SenderIs {
                value: a,
                console: matches!(kind, CondKind::IsConsole | CondKind::IsNotConsole),
                negate: matches!(kind, CondKind::IsNotPlayer | CondKind::IsNotConsole),
            };
        }
        CondKind::Flag(flag, negate) => {
            return Cond::PlayerFlag {
                player: a,
                flag,
                negate,
            };
        }
        CondKind::Admin(k, negate) => return Cond::Admin(k, a, negate),
        CondKind::Values(kind, negate) => {
            let b = (kind_has_b(kind)).then_some(b);
            return Cond::Rare(Box::new(crate::conditions_values::build(kind, negate, a, b)));
        }
        CondKind::EntityChecks(kind, negate) => {
            let a = if crate::conditions_entity_checks::has_a(kind) {
                a
            } else {
                Expr::Num(0.0)
            };
            let b = crate::conditions_entity_checks::has_b(kind).then_some(b);
            return Cond::EntityChecks(Box::new(crate::conditions_entity_checks::build(
                kind, negate, a, b,
            )));
        }
        CondKind::EntityBlock(_) | CondKind::Rtw(..) | CondKind::MobsItems(..) => CmpOp::Eq,
        CondKind::IsSet => return Cond::IsSet(a, true),
        CondKind::NotSet => return Cond::IsSet(a, false),
        CondKind::Ne => CmpOp::Ne,
        CondKind::Eq => CmpOp::Eq,
        CondKind::Ge => CmpOp::Ge,
        CondKind::Le => CmpOp::Le,
        CondKind::Gt => CmpOp::Gt,
        CondKind::Lt => CmpOp::Lt,
        CondKind::InGamemode | CondKind::NotInGamemode => {
            let op = if kind == CondKind::InGamemode {
                CmpOp::Eq
            } else {
                CmpOp::Ne
            };
            let mode = Expr::Prop(crate::expr::Prop::Gamemode, Box::new(a));
            return Cond::Cmp(mode, op, b);
        }
        CondKind::HasPerm => {
            return Cond::HasPerm {
                player: a,
                node: b,
                negate: false,
            };
        }
        CondKind::NotHasPerm => {
            return Cond::HasPerm {
                player: a,
                node: b,
                negate: true,
            };
        }
        CondKind::HasItem | CondKind::InvContains => {
            return Cond::HasItem {
                player: a,
                item: b,
                negate: false,
            };
        }
        CondKind::NotHasItem => {
            return Cond::HasItem {
                player: a,
                item: b,
                negate: true,
            };
        }
        CondKind::ItemEnchanted { any, negate } => {
            return Cond::ItemEnch {
                item: a,
                ench: (!any).then_some(b),
                negate,
            };
        }
        CondKind::Between | CondKind::NotBetween => {
            let high = take_expr(&mut c, 2).unwrap_or(Expr::Num(0.0));
            return Cond::Between {
                value: a,
                low: b,
                high,
                negate: kind == CondKind::NotBetween,
            };
        }
        CondKind::Contains
        | CondKind::NotContains
        | CondKind::StartsWith
        | CondKind::NotStartsWith
        | CondKind::EndsWith
        | CondKind::NotEndsWith => {
            let op = match kind {
                CondKind::Contains | CondKind::NotContains => TextOp::Contains,
                CondKind::StartsWith | CondKind::NotStartsWith => TextOp::StartsWith,
                _ => TextOp::EndsWith,
            };
            let negate = matches!(
                kind,
                CondKind::NotContains | CondKind::NotStartsWith | CondKind::NotEndsWith
            );
            return Cond::Text {
                left: a,
                op,
                right: b,
                negate,
            };
        }
    };
    Cond::Cmp(a, op, b)
}

fn build_effect(kind: EffKind, mut c: Vec<Option<Capture>>) -> Option<Effect> {
    let c = &mut c;
    Some(match kind {
        EffKind::Title => Effect::Title {
            title: take_expr(c, 0)?,
            subtitle: take_expr(c, 1),
            to: take_expr(c, 2)?,
        },
        EffKind::ActionBar => Effect::ActionBar {
            text: take_expr(c, 0)?,
            to: take_expr(c, 1)?,
        },
        EffKind::Send => Effect::Send {
            text: take_expr(c, 0)?,
            to: take_expr(c, 1),
        },
        EffKind::Broadcast => Effect::Broadcast(take_expr(c, 0)?),
        EffKind::Hf(op) => return crate::health_food::build(op, c),
        EffKind::Economy(op) => return crate::economy::build(op, c),
        EffKind::PlayerVisibility(op) => return crate::effects_player_visibility::build(op, c),
        EffKind::PlayerActions(op) => return crate::effects_player_actions::build(op, c),
        EffKind::TextDirections(k) => return crate::expr_text_directions::build(k, c),
        EffKind::PlayerStat(stat, mode) => {
            return crate::expr_player_state::build(stat, mode, c).map(|e| Effect::PlayerStat(Box::new(e)));
        }
        EffKind::ItemDamageFacts(op) => return crate::expr_item_damage_facts::build(op, c),
        EffKind::PlayerState(op) => return crate::effects_player_state::build(op, c),
        EffKind::NumbersMetadata(op) => return crate::expr_numbers_metadata::build(op, c),
        EffKind::RandomTernary(op) => return crate::expr_random_ternary::build(op, c),
        EffKind::Rtw(op) => return crate::skbee_raytrace_world::build(op, c),
        EffKind::PotionsParticles(op) => return crate::potions_particles_queues::build(op, c),
        EffKind::MobsItems(op) => return crate::conditions_mobs_items::build_effect(op, c),
        EffKind::Compat(op) => return crate::skript_compat::build_effect(op, c),
        EffKind::Heal => Effect::Heal(take_expr(c, 0)?),
        EffKind::SetHealth => Effect::SetHealth(take_expr(c, 0)?, take_expr(c, 1)?),
        EffKind::SetGamemode => Effect::SetGamemode(take_expr(c, 0)?, take_expr(c, 1)?),
        EffKind::Xp(op) => Effect::Xp(op, take_expr(c, 0)?, take_expr(c, 1)?),
        EffKind::Kill => Effect::Kill(take_expr(c, 0)?),
        EffKind::Teleport => Effect::Teleport(
            take_expr(c, 0)?,
            take_expr(c, 1)?,
            take_expr(c, 2)?,
            take_expr(c, 3)?,
        ),
        EffKind::TeleportTo => Effect::TeleportTo(take_expr(c, 0)?, take_expr(c, 1)?),
        EffKind::GiveCount => {
            let n = take_expr(c, 0)?;
            let item = take_expr(c, 1)?;
            Effect::Give(take_expr(c, 2)?, Some(n), item)
        }
        EffKind::GiveTo => {
            let item = take_expr(c, 0)?;
            Effect::Give(take_expr(c, 1)?, None, item)
        }
        EffKind::Give => {
            let p = take_expr(c, 0)?;
            Effect::Give(p, None, take_expr(c, 1)?)
        }
        EffKind::ConsoleCommand => Effect::ConsoleCommand(take_expr(c, 0)?),
        EffKind::PlaySound => Effect::PlaySound(Box::new(PlaySound {
            sound: vec![take_expr(c, 0)?],
            volume: take_expr(c, 1),
            pitch: take_expr(c, 2),
            to: take_expr(c, 3),
            at: take_expr(c, 4),
            category: "master",
            seed: None,
        })),
        EffKind::PlaySoundAtTo => Effect::PlaySound(Box::new(PlaySound {
            sound: vec![take_expr(c, 0)?],
            volume: take_expr(c, 1),
            pitch: take_expr(c, 2),
            at: take_expr(c, 3),
            to: take_expr(c, 4),
            category: "master",
            seed: None,
        })),
        EffKind::StopSound => Effect::StopSound(Some(take_expr(c, 0)?), take_expr(c, 1)),
        EffKind::StopAllSounds => Effect::StopSound(None, take_expr(c, 0)),
        EffKind::ExecAs => {
            let who = take_expr(c, 0)?;
            Effect::ExecAs(who, take_expr(c, 1)?)
        }
        EffKind::ExecAsPlayer => Effect::ExecAs(Expr::Player, take_expr(c, 0)?),
        EffKind::SendAllPlayers => Effect::Broadcast(take_expr(c, 0)?),
        EffKind::ExecAsBy => {
            let cmd = take_expr(c, 0)?;
            Effect::ExecAs(take_expr(c, 1)?, cmd)
        }
        EffKind::Cancel => Effect::Cancel,
        EffKind::WaitTicks => Effect::Wait(take_expr(c, 0)?, 1),
        EffKind::WaitSeconds => Effect::Wait(take_expr(c, 0)?, 20),
        EffKind::Set => {
            let v = take_var(c, 0)?;
            match kept_block(take_expr(c, 1)?) {
                Expr::Split(a, b) if v.is_list() => Effect::SetSplit(v, *a, *b),
                e => Effect::Set(v, e),
            }
        }
        EffKind::ReplaceAllIn => Effect::Replace(take_var(c, 1)?, take_expr(c, 0)?, take_expr(c, 2)?, true),
        EffKind::ReplaceFirstIn => {
            Effect::Replace(take_var(c, 1)?, take_expr(c, 0)?, take_expr(c, 2)?, false)
        }
        EffKind::ReplaceAllWith => Effect::Replace(take_var(c, 2)?, take_expr(c, 0)?, take_expr(c, 1)?, true),
        EffKind::ReplaceFirstWith => {
            Effect::Replace(take_var(c, 2)?, take_expr(c, 0)?, take_expr(c, 1)?, false)
        }
        EffKind::Add => {
            let v = take_var(c, 1)?;
            let e = take_expr(c, 0)?;
            let e = if v.is_list() { kept_block(e) } else { e };
            if v.is_list() {
                Effect::ListAdd(v, e)
            } else {
                Effect::Add(v, e)
            }
        }
        EffKind::Remove => {
            let v = take_var(c, 1)?;
            let e = take_expr(c, 0)?;
            if v.is_list() {
                Effect::ListRemove(v, e)
            } else {
                Effect::Remove(v, e)
            }
        }
        EffKind::Delete => Effect::Delete(take_var(c, 0)?),
        EffKind::Admin(k) => Effect::Admin(k, take_expr(c, 0)?, take_expr(c, 1)),
        EffKind::CustomRefresh => Effect::CustomRefresh(Box::new(take_expr(c, 0)?)),
    })
}

fn parse_command_header(file: &str, num: usize, head: &str) -> Result<CommandDef, ScriptError> {
    let rest = head.get("command".len()..).unwrap_or("").trim();
    let (name, arg_text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    // `command //replace` is a WorldEdit-style name; Pumpkin names have no slash.
    let name = name.trim_start_matches('/').to_ascii_lowercase();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ScriptError::new(
            file,
            num,
            "expected 'command /name:' with a simple name",
        ));
    }
    let mut args = Vec::new();
    for (inner, in_brackets) in
        crate::popular_syntax::split_arg_specs(arg_text).map_err(|e| ScriptError::new(file, num, e))?
    {
        let (ty_text, default_text) = match inner.split_once('=') {
            Some((t, d)) => (t.trim(), Some(d.trim())),
            None => (inner.trim(), None),
        };
        // `name: type`; a `:` after `=` belongs to the default.
        let (arg_name, ty_text) = match ty_text.split_once(':') {
            Some((n, t)) if !n.trim().is_empty() => (Some(n.trim().to_ascii_lowercase()), t.trim()),
            _ => (None, ty_text),
        };
        if let Some(n) = &arg_name
            && (n.contains("::") || n.contains(['{', '}', '%']))
        {
            return Err(ScriptError::new(
                file,
                num,
                format!("'{n}' is not a name for an argument's variable"),
            ));
        }
        let (parsed, plural) = match ArgTy::from_name(ty_text) {
            Some(t) => (Some(t), false),
            None => (
                ty_text
                    .to_ascii_lowercase()
                    .strip_suffix('s')
                    .and_then(ArgTy::from_name),
                true,
            ),
        };
        let Some(ty) = parsed else {
            return Err(ScriptError::new(
                file,
                num,
                format!(
                    "unknown argument '<{ty_text}>', use <text>, <number>, <integer>, <player>, <offline player>, <boolean>, <world>, <item> or <timespan> (optional ones in [ ], defaults like <number=5>)"
                ),
            ));
        };
        let default = match default_text {
            Some(d) => Some(
                crate::popular_syntax::compile_default(ty, d)
                    .map_err(|e| ScriptError::new(file, num, format!("bad default value '{d}': {e}")))?,
            ),
            None => None,
        };
        let optional = in_brackets || default.is_some();
        args.push(ArgDef {
            ty,
            plural,
            name: arg_name,
            optional,
            default,
        });
    }
    Ok(CommandDef {
        name,
        permission: None,
        permission_message: None,
        description: None,
        args,
        aliases: Vec::new(),
        usage_msg: None,
        players_only: None,
        cooldown: None,
    })
}

/// Compile one file on its own (no functions from other files).
pub fn compile_file(file: &str, src: &str) -> Result<Vec<Trigger>, Vec<ScriptError>> {
    let mut c = compile_all(&[(file.to_string(), src.to_string())]);
    if c.errors.iter().all(|e| e.warning) {
        Ok(c.files.pop().map(|(_, t)| t).unwrap_or_default())
    } else {
        Err(c.errors)
    }
}

/// Parsed file: its lines after options were filled in.
struct Parsed {
    name: String,
    tree: Vec<Line>,
    structs: crate::structures::FileStructs,
}

/// Compile a set of files together, so functions can be called across files.
pub fn compile_all(files: &[(String, String)]) -> Compiled {
    let mut out = Compiled::default();
    // Pass 1: block structure, options and every function signature.
    let mut parsed: Vec<Parsed> = Vec::new();
    let mut sigs: Vec<Sig> = Vec::new();
    let mut func_src: Vec<(usize, usize)> = Vec::new(); // (parsed index, top line index)
    let mut defaults_src: Vec<Vec<Option<String>>> = Vec::new();
    // Per function: declared `local function`, and the index of its file.
    let mut sig_scope: Vec<(bool, usize)> = Vec::new();
    for (name, src) in files {
        // Like Skript, errors never stop a file: what is broken is reported
        // and left out, the rest loads.
        let (tree, errs) = parse_blocks(name, src);
        out.errors.extend(errs);
        // Most files have no options; skip the extra pass for them.
        let has_options = src.contains("{@") || tree.iter().any(|t| t.text.eq_ignore_ascii_case("options:"));
        let tree = if has_options {
            let (t, errs) = apply_options(name, tree);
            out.errors.extend(errs);
            t
        } else {
            tree
        };
        let (tree, structs, errs) = crate::structures::extract(name, tree);
        out.errors.extend(errs);
        for (ti, top) in tree.iter().enumerate() {
            if let Some((head, local)) = crate::structures::function_head(top.head()) {
                match parse_function_header(name, top.num, head) {
                    Ok((sig, defs)) => {
                        if crate::structures::function_clash(
                            &sigs,
                            &sig_scope,
                            &sig.name,
                            local,
                            parsed.len(),
                        ) {
                            out.errors.push(ScriptError::new(
                                name,
                                top.num,
                                format!("function {}() is defined twice", sig.name),
                            ));
                            continue;
                        }
                        sigs.push(sig);
                        sig_scope.push((local, parsed.len()));
                        defaults_src.push(defs);
                        func_src.push((parsed.len(), ti));
                    }
                    Err(e) => out.errors.push(e),
                }
            }
        }
        parsed.push(Parsed {
            name: name.clone(),
            tree,
            structs,
        });
    }
    // Pass 1b: default values. They are part of the header: a function with a
    // bad default doesn't load, and calls to it are errors where they are.
    let mut all_defaults: Vec<Vec<Option<Expr>>> = Vec::with_capacity(func_src.len());
    {
        let env = Env {
            functions: Arc::new(sigs.clone()),
            in_function: true,
            ..Env::default()
        };
        for (id, &(pi, ti)) in func_src.iter().enumerate() {
            let mut defaults = Vec::new();
            let (Some(p), Some(top)) = (parsed.get(pi), parsed.get(pi).and_then(|p| p.tree.get(ti))) else {
                all_defaults.push(defaults);
                continue;
            };
            let mut bad = false;
            // Defaults are plain values: compile them without parameters in scope.
            for d in defaults_src.get(id).map(Vec::as_slice).unwrap_or_default() {
                defaults.push(match d {
                    Some(text) => match lex(text).and_then(|t| parse_expr(&t, &env)) {
                        Ok(e) => Some(e),
                        Err(e) => {
                            out.errors.push(ScriptError::new(
                                &p.name,
                                top.num,
                                format!("bad default value '{text}': {e}"),
                            ));
                            bad = true;
                            None
                        }
                    },
                    None => None,
                });
            }
            if bad && let Some(s) = sigs.get_mut(id) {
                s.failed = true;
            }
            all_defaults.push(defaults);
        }
    }
    // Each file sees the global functions plus its own local ones.
    let views = crate::structures::function_views(&sigs, &sig_scope, parsed.len());

    // Pass 2: function bodies.
    for (id, &(pi, ti)) in func_src.iter().enumerate() {
        let (Some(p), Some(sig)) = (parsed.get(pi), sigs.get(id)) else {
            out.functions.push(None);
            continue;
        };
        let Some(top) = p.tree.get(ti).filter(|_| !sig.failed) else {
            out.functions.push(None);
            continue;
        };
        let env = Env {
            trigger_name: format!("function {}()", sig.name),
            functions: views.get(pi).cloned().unwrap_or_default(),
            in_function: true,
            ..Env::default()
        };
        let defaults = all_defaults.get_mut(id).map(std::mem::take).unwrap_or_default();
        let mut cx = Cx {
            file: &p.name,
            env,
            is_command: false,
            func_ret: Some(sig.ret),
            no_cancel: None,
            code: Vec::new(),
            lines: Vec::new(),
            errors: Vec::new(),
            loops: Vec::new(),
            secs: Vec::new(),
            catch_depth: 0,
            in_dialog: false,
        };
        cx.block(&top.children);
        out.errors.append(&mut cx.errors);
        out.functions.push(Some(Arc::new(Function {
            sig: sig.clone(),
            defaults,
            code: Arc::new(Code {
                file: Arc::from(p.name.as_str()),
                line: top.num,
                instrs: cx.code,
                lines: cx.lines,
            }),
        })));
    }

    // Pass 3: triggers.
    for (pi, p) in parsed.iter().enumerate() {
        let Some(view) = views.get(pi) else { continue };
        crate::addons::set_file(&p.name);
        let (trigs, mut errs) = compile_triggers(&p.name, &p.tree, view, &mut out.items);
        let defaults = crate::structures::compile_defaults(&p.name, &p.structs, view, &mut errs);
        out.errors.extend(errs);
        out.var_defaults.extend(defaults);
        out.files.push((p.name.clone(), trigs));
    }
    crate::error::fill_code(&mut out.errors, files);
    out
}

/// Replace `{@name}` with the values from the file's `options:` blocks.
/// A line with a broken option is reported and left out (with its block).
fn apply_options(file: &str, tree: Vec<Line>) -> (Vec<Line>, Vec<ScriptError>) {
    let mut opts: Vec<(String, String)> = Vec::new();
    let mut rest = Vec::new();
    let mut errors = Vec::new();
    for top in tree {
        if top.text.eq_ignore_ascii_case("options:") {
            for o in &top.children {
                match o.text.split_once(':') {
                    Some((k, v)) if !k.trim().is_empty() => {
                        opts.push((k.trim().to_ascii_lowercase(), v.trim().to_string()))
                    }
                    _ => errors.push(ScriptError::new(file, o.num, "options look like 'name: value'")),
                }
            }
        } else {
            rest.push(top);
        }
    }
    /// False when the line itself has a broken option.
    fn fill(line: &mut Line, opts: &[(String, String)], file: &str, errors: &mut Vec<ScriptError>) -> bool {
        while let Some(start) = line.text.find("{@") {
            let Some(len) = line.text.get(start..).and_then(|t| t.find('}')) else {
                errors.push(ScriptError::new(
                    file,
                    line.num,
                    "unclosed option: missing '}' after '{@'",
                ));
                return false;
            };
            let name = line
                .text
                .get(start + 2..start + len)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            match opts.iter().find(|(k, _)| *k == name) {
                Some((_, v)) => line.text.replace_range(start..start + len + 1, v),
                None => {
                    errors.push(ScriptError::new(
                        file,
                        line.num,
                        format!("unknown option {{@{name}}}"),
                    ));
                    return false;
                }
            }
        }
        line.children.retain_mut(|c| fill(c, opts, file, errors));
        true
    }
    rest.retain_mut(|l| fill(l, &opts, file, &mut errors));
    (rest, errors)
}

/// `event-block` that is stored or passed on keeps its place.
pub(crate) fn kept_block(e: Expr) -> Expr {
    match e {
        Expr::ClickedBlock => Expr::Blk(Box::new(crate::block_ops::BlockExpr::Event)),
        e => e,
    }
}

/// A function's parameter or return type. A `block` is a place or an item type.
fn value_type(name: &str) -> Option<Ty> {
    if name.trim().eq_ignore_ascii_case("block") {
        Some(Ty::Object)
    } else {
        type_from_name(name)
    }
}

pub fn type_from_name(name: &str) -> Option<Ty> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "text" | "string" => Ty::Text,
        "number" | "integer" | "int" => Ty::Number,
        "player" | "offline player" | "offlineplayer" => Ty::Player,
        "boolean" | "bool" => Ty::Boolean,
        "item" | "itemtype" | "item type" | "block" => Ty::Item,
        "location" => Ty::Location,
        "world" => Ty::World,
        "timespan" | "time span" => Ty::Timespan,
        "vector" => Ty::Vector,
        "date" => Ty::Date,
        "object" => Ty::Object,
        "numbers" | "integers" | "texts" | "strings" | "players" | "booleans" | "items" | "itemtypes"
        | "item types" | "locations" | "worlds" | "objects" | "blocks" | "entities" | "living entities"
        | "offlineplayers" | "offline players" | "vectors" | "dates" | "timespans" => Ty::List,
        _ => return crate::named_types::ty_from_name(name),
    })
}

/// Split at commas that are outside quotes and brackets.
fn split_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut in_str, mut last) = (0i32, false, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_str = !in_str,
            '(' | '{' if !in_str => depth += 1,
            ')' | '}' if !in_str => depth -= 1,
            ',' if !in_str && depth == 0 => {
                out.push(s.get(last..i).unwrap_or(""));
                last = i + 1;
            }
            _ => {}
        }
    }
    out.push(s.get(last..).unwrap_or(""));
    out
}

/// `function name(a: text, b: number = 5) :: text` (the trailing `:` already removed).
fn parse_function_header(
    file: &str,
    num: usize,
    head: &str,
) -> Result<(Sig, Vec<Option<String>>), ScriptError> {
    let err = |m: String| ScriptError::new(file, num, m);
    let rest = head.get("function".len()..).unwrap_or("").trim();
    let (name, after) = rest
        .split_once('(')
        .ok_or_else(|| err("expected 'function name(...)'".into()))?;
    let name = name.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return Err(err(format!(
            "bad function name '{name}': use letters, digits and _"
        )));
    }
    let close = after
        .rfind(')')
        .ok_or_else(|| err("missing ')' in the function header".into()))?;
    let params_src = after.get(..close).unwrap_or("");
    let tail = after.get(close + 1..).unwrap_or("").trim();
    let ret = if tail.is_empty() {
        None
    } else {
        let t = ["::", "->", "returns "].iter().find_map(|p| tail.strip_prefix(p));
        let t = t.ok_or_else(|| {
            err(format!(
                "unexpected '{tail}' after the parameters (use ':: type' for the return type)"
            ))
        })?;
        Some(value_type(t).ok_or_else(|| err(format!("unknown return type '{}'", t.trim())))?)
    };
    let mut params = Vec::new();
    let mut defaults = Vec::new();
    if !params_src.trim().is_empty() {
        for p in split_commas(params_src) {
            let (decl, default) = match p.split_once('=') {
                Some((d, v)) => (d, Some(v.trim().to_string())),
                None => (p, None),
            };
            let (pname, pty) = decl.split_once(':').ok_or_else(|| {
                err(format!(
                    "parameter '{}' needs a type, like 'name: text'",
                    decl.trim()
                ))
            })?;
            let pname = pname.trim().to_ascii_lowercase();
            let ty = value_type(pty).ok_or_else(|| {
                err(format!("unknown type '{}' for parameter {pname} (use text, number, player, boolean, item, location, world or object; for lists use numbers, texts, players, objects and so on)", pty.trim()))
            })?;
            params.push((format!("_{pname}"), ty, default.is_some()));
            defaults.push(default);
        }
    }
    Ok((
        Sig {
            name: name.to_string(),
            params,
            ret,
            failed: false,
        },
        defaults,
    ))
}

/// `right click with tnt on barrel` -> ("right click", [("with", "tnt"), ("on", "barrel")]).
fn split_click_filters(ev: &str) -> (&str, Vec<(&'static str, String)>) {
    let mut base = ev;
    let mut filters = Vec::new();
    // Find the first ` with ` / ` on ` and split from there.
    // `holding` and `using` are `with`, but only for clicks: `stop using item`.
    let click = ev.contains("click");
    let first = [" with ", " on ", " holding ", " using "]
        .iter()
        .take(if click { 4 } else { 2 })
        .filter_map(|k| ev.find(k))
        .min();
    if let Some(i) = first {
        base = ev.get(..i).unwrap_or(ev).trim();
        let mut rest = ev.get(i..).unwrap_or("").trim();
        while !rest.is_empty() {
            let (key, after) = if let Some(r) = ["with ", "holding ", "using "]
                .iter()
                .find_map(|k| rest.strip_prefix(k))
            {
                ("with", r)
            } else if let Some(r) = rest.strip_prefix("on ") {
                ("on", r)
            } else {
                break;
            };
            let next = [" with ", " on ", " holding ", " using "]
                .iter()
                .filter_map(|k| after.find(k))
                .min()
                .unwrap_or(after.len());
            filters.push((key, after.get(..next).unwrap_or(after).trim().to_string()));
            rest = after.get(next..).unwrap_or("").trim();
        }
    }
    (base, filters)
}

/// `a, b or c` of an event header.
fn name_list(text: &str) -> Vec<&str> {
    text.split(',')
        .flat_map(|p| p.split(" or "))
        .flat_map(|p| p.split(" and "))
        .map(|p| p.trim())
        .map(|p| {
            p.strip_prefix("or ")
                .or_else(|| p.strip_prefix("and "))
                .unwrap_or(p)
        })
        .filter(|p| !p.is_empty())
        .collect()
}

/// Priority of a trigger with no `with priority`.
pub const DEFAULT_PRIORITY: u8 = 2;

/// `damage of player with priority highest` -> (`damage of player`, 4).
/// Priorities: lowest 0, low 1, normal 2, high 3, highest 4, monitor 5.
pub fn split_priority(ev: &str) -> Result<(&str, u8), String> {
    let Some(i) = ev.rfind(" with priority ") else {
        return Ok((ev, DEFAULT_PRIORITY));
    };
    let word = ev.get(i + " with priority ".len()..).unwrap_or("").trim();
    let p = match word {
        "lowest" => 0,
        "low" => 1,
        "normal" => 2,
        "high" => 3,
        "highest" => 4,
        "monitor" => 5,
        other => {
            return Err(format!(
                "unknown priority '{other}': use lowest, low, normal, high, highest or monitor"
            ));
        }
    };
    Ok((ev.get(..i).unwrap_or(ev).trim(), p))
}

/// `5 seconds`, `1 minute`, `20 ticks`, `second` -> ticks.
fn parse_every(s: &str) -> Option<u64> {
    let mut parts = s.split_whitespace();
    let (n, unit) = match (parts.next(), parts.next(), parts.next()) {
        (Some(n), Some(u), None) => (n.parse::<f64>().ok()?, u),
        (Some(u), None, None) => (1.0, u),
        _ => return None,
    };
    let per = match unit {
        "tick" | "ticks" => 1.0,
        "second" | "seconds" => 20.0,
        "minute" | "minutes" => 1200.0,
        "hour" | "hours" => 72000.0,
        _ => return None,
    };
    let ticks = (n * per).round();
    (ticks >= 1.0 && ticks.is_finite()).then_some(ticks as u64)
}

pub(crate) fn compile_triggers(
    file: &str,
    tree: &[Line],
    sigs: &Arc<Vec<Sig>>,
    items: &mut Vec<(Arc<str>, usize, Arc<crate::custom_items::CustomItem>)>,
) -> (Vec<Trigger>, Vec<ScriptError>) {
    let file_arc: Arc<str> = Arc::from(file);
    let mut triggers = Vec::new();
    let mut errors = Vec::new();
    let mut click_filters: Vec<(&'static str, String)> = Vec::new();
    for top in crate::sk_more::triggers(tree).iter() {
        click_filters.clear();
        let lower = top.head().to_ascii_lowercase();
        if crate::structures::function_head(top.head()).is_some() {
            continue;
        }
        if lower.starts_with("custom item ") && top.opens_block() {
            crate::custom_items::block(file, top, sigs, &mut triggers, &mut errors, items);
            continue;
        }
        if !top.opens_block() {
            errors.push(ScriptError::new(
                file,
                top.num,
                format!(
                    "expected a trigger like 'on join:' or 'command /name:', got '{}'",
                    top.text
                ),
            ));
            continue;
        }
        let mut prio: u8 = DEFAULT_PRIORITY;
        let mut suggest: Option<Arc<Code>> = None;
        let (kind, body, env, is_command): (TriggerKind, &[Line], Env, bool) = if let Some(ev) =
            lower.strip_prefix("on ")
        {
            let (ev, p) = match split_priority(ev.trim()) {
                Ok(r) => r,
                Err(m) => {
                    errors.push(ScriptError::new(file, top.num, m));
                    continue;
                }
            };
            prio = p;
            let (form, form_guard) = match crate::event_forms::normalize(ev) {
                Some((name, guard)) => (name, guard),
                None => (ev.to_string(), None),
            };
            let ev = form.as_str();
            // `on tab complete of "/home"`: the command is a filter.
            let tab_of = ["tab complete of ", "tab completion of ", "tab complete for "]
                .iter()
                .find_map(|p| ev.strip_prefix(p))
                .map(|c| c.trim().trim_matches('"').trim_start_matches('/').to_string());
            let ev = if tab_of.is_some() { "tab complete" } else { ev };
            let (ev, ev_filter) = crate::events_items::split_filter(ev.trim());
            let (ev, ph_prefix) = crate::placeholders::split_header(ev);
            let (ev, cmd_filter) = crate::events_movement::split_command_filter(ev);
            let (ev, step_filter) = crate::events_step_jump::split_step_on(ev);
            let (ev, mut filters) = split_click_filters(ev);
            filters.extend(step_filter);
            filters.extend(form_guard.map(|g| ("guard", g)));
            filters.extend(ev_filter);
            filters.extend(ph_prefix.map(|p| ("prefix", p)));
            filters.extend(tab_of.map(|c| ("tabcmd", c)));
            filters.extend(cmd_filter.map(|t| ("command", t)));
            let parsed_kind = EventKind::parse(ev).or_else(|| crate::addons::event(ev).map(EventKind::Addon));
            let Some(k) = parsed_kind else {
                errors.push(ScriptError::new(
                        file,
                        top.num,
                        note_gone(format!(
                            "unknown event '{ev}', known: join, quit, chat, break, place, death, damage, respawn, click, right click, left click, inventory click, inventory close, sneak toggle, sprint toggle, flight toggle, bound enter, bound exit, load, {}, {}, and the extra events in docs/syntax/events-player-server.md (and 'every N seconds:')",
                            crate::events_items::NAMES,
                            crate::events_game::known_names()
                        )),
                    ));
                continue;
            };
            // `on rightclick on a creature` / `on rightclick on a zombie or a cow`: a click on an
            // entity, not on a block.
            let mut k = k;
            if matches!(k, EventKind::Click | EventKind::RightClick | EventKind::LeftClick)
                && let Some(pos) = filters
                    .iter()
                    .position(|(w, t)| *w == "on" && crate::events_items::is_entity_click_filter(t))
            {
                k = match k {
                    EventKind::LeftClick => EventKind::EntityAttack,
                    EventKind::Click => EventKind::EntityAnyClick,
                    _ => EventKind::EntityClick,
                };
                if crate::events_items::entity_filter_is_generic(&filters[pos].1) {
                    filters.remove(pos);
                } else {
                    filters[pos].0 = "entity";
                }
            }
            if filters.iter().any(|(w, _)| !crate::events_items::filter_ok(k, w)) {
                errors.push(ScriptError::new(
                    file,
                    top.num,
                    "'on ... with/on <item>' only works for click events, 'of <mob>' for spawns and 'to <mode>' for gamemode changes",
                ));
                continue;
            }
            let mut env = Env {
                has_message: k == EventKind::Chat || matches!(k, EventKind::PlayerServer(e) if e.has_text()),
                arg_types: vec![],
                trigger_name: format!("'on {}'", k.name()),
                no_player: matches!(
                    k,
                    EventKind::Load | EventKind::MobSpawn | EventKind::ProjectileHit
                ) || matches!(k, EventKind::Ext(e) if !e.has_player() && !e.maybe_player())
                    || matches!(k, EventKind::PlayerServer(e) if !e.has_player()),
                event_vals: crate::events_items::mask(k),
                world_event: if let EventKind::WorldVehicles(e) = k {
                    Some(e)
                } else {
                    None
                },
                ev_fields: match k {
                    EventKind::Ext(e) => e.fields(),
                    EventKind::Mv(e) => e.fields(),
                    EventKind::PlayerServer(e) => e.fields(),
                    _ => &[],
                },
                has_damage: k == EventKind::Damage
                    || matches!(k, EventKind::PlayerServer(e) if e.has_number()),
                has_attacker: matches!(k, EventKind::Damage | EventKind::Death),
                has_block: matches!(
                    k,
                    EventKind::Click
                        | EventKind::RightClick
                        | EventKind::LeftClick
                        | EventKind::Break
                        | EventKind::Place
                ),
                has_inv: matches!(
                    k,
                    EventKind::InventoryClick
                        | EventKind::InventoryClose
                        | EventKind::Game(crate::events_game::Ev::InvOpen)
                ),
                has_bound: matches!(k, EventKind::BoundEnter | EventKind::BoundExit),
                dialog: k == EventKind::DialogClick,
                addon_event: matches!(k, EventKind::Addon(_)),
                modern: if let EventKind::Modern(e) = k {
                    Some(e)
                } else {
                    None
                },
                ..Env::default()
            };
            if let EventKind::Game(e) = k {
                crate::events_game::apply_env(&mut env, e);
            }
            if k == EventKind::Mv(crate::events_movement::MvEvent::TabComplete) {
                env.arg_types = vec![Ty::Text; 8];
                env.tab = true;
            }
            click_filters.extend(filters);
            (TriggerKind::Event(k), &top.children, env, false)
        } else if let Some(minute) = crate::events_world_vehicles::parse_at_real_time(&lower) {
            let k = EventKind::WorldVehicles(crate::events_world_vehicles::ExtEvent::SystemTime(minute));
            let env = Env {
                trigger_name: format!("'at {:02}:{:02} in real time'", minute / 60, minute % 60),
                no_player: true,
                world_event: Some(crate::events_world_vehicles::ExtEvent::SystemTime(minute)),
                ..Env::default()
            };
            (TriggerKind::Event(k), &top.children, env, false)
        } else if let Some(rest) = lower.strip_prefix("at ") {
            let head = top.head().trim_end_matches(':');
            let worlds = head.get(3..).and_then(crate::event_forms::at_worlds);
            let time = worlds.as_ref().map_or(rest, |(t, _)| *t).to_ascii_lowercase();
            let Some(t) = crate::events_blocks_players::parse_at_time(time.trim().trim_end_matches(':'))
            else {
                errors.push(ScriptError::new(
                    file,
                    top.num,
                    format!("can't understand 'at {rest}', use 'at 18:00:', 'at 6:30 pm:', 'at noon:' or 'at midnight:'"),
                ));
                continue;
            };
            let env = Env {
                trigger_name: format!("'at {}'", rest.trim().trim_end_matches(':')),
                no_player: true,
                ev_fields: crate::events_blocks_players::ExtEvent::At(t).fields(),
                ..Env::default()
            };
            let any = worlds.is_some();
            click_filters.extend(worlds.map(|(_, g)| ("guard", g)));
            (
                TriggerKind::Event(EventKind::Ext(if any {
                    crate::events_blocks_players::ExtEvent::AtIn(t)
                } else {
                    crate::events_blocks_players::ExtEvent::At(t)
                })),
                &top.children,
                env,
                false,
            )
        } else if let Some(rest) = lower.strip_prefix("every ") {
            let Some(ticks) = parse_every(rest) else {
                errors.push(ScriptError::new(
                        file,
                        top.num,
                        format!("can't understand 'every {rest}', use 'every 5 seconds:', 'every 20 ticks:' or 'every 2 minutes:'"),
                    ));
                continue;
            };
            let env = Env {
                trigger_name: format!("'every {rest}'"),
                no_player: true,
                ..Env::default()
            };
            (TriggerKind::Every(ticks), &top.children, env, false)
        } else if lower.starts_with("command") {
            let mut def = match parse_command_header(file, top.num, top.head()) {
                Ok(d) => d,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            let mut body: Option<&[Line]> = None;
            let mut suggestions: Option<&Line> = None;
            for entry in &top.children {
                let el = entry.text.to_ascii_lowercase();
                if el == "trigger:" {
                    body = Some(&entry.children);
                } else if el == "suggestions:" {
                    suggestions = Some(entry);
                } else if el.starts_with("permission message:") {
                    let v = entry.text.get("permission message:".len()..).unwrap_or("").trim();
                    def.permission_message = Some(v.to_string()).filter(|s| !s.is_empty());
                } else if el.starts_with("permission:") {
                    let v = entry.text.get("permission:".len()..).unwrap_or("").trim();
                    def.permission = Some(v.to_string()).filter(|s| !s.is_empty());
                } else if el.starts_with("aliases:") {
                    let v = entry.text.get("aliases:".len()..).unwrap_or("");
                    def.aliases = v
                        .split(',')
                        .map(|a| a.trim().trim_start_matches('/').to_ascii_lowercase())
                        .filter(|a| !a.is_empty())
                        .collect();
                } else if el.starts_with("usage:") {
                    def.usage_msg = Some(entry.text.get("usage:".len()..).unwrap_or("").trim().to_string());
                } else if el.starts_with("executable by:") {
                    let v = el.get("executable by:".len()..).unwrap_or("").trim().to_string();
                    def.players_only = match v.as_str() {
                        "players" | "player" => Some(true),
                        "console" => Some(false),
                        "players and console"
                        | "console and players"
                        | "player and console"
                        | "console and player" => None,
                        _ => {
                            errors.push(ScriptError::new(
                                file,
                                entry.num,
                                "use 'executable by: players' or 'console'",
                            ));
                            None
                        }
                    };
                } else if el.starts_with("cooldown") {
                    match crate::drops_border_leashes::command_entry(&mut def.cooldown, &el, &entry.text) {
                        Ok(true) => {}
                        Ok(false) => errors.push(ScriptError::new(
                            file,
                            entry.num,
                            "use cooldown:, cooldown message: or cooldown bypass:",
                        )),
                        Err(e) => errors.push(ScriptError::new(file, entry.num, e)),
                    }
                } else if el.starts_with("description:") {
                    def.description = Some(
                        entry
                            .text
                            .get("description:".len()..)
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                    );
                } else {
                    errors.push(ScriptError::new(
                        file,
                        entry.num,
                        format!(
                            "unknown command entry '{}', use permission:, description:, aliases:, usage:, executable by: or trigger:",
                            entry.text
                        ),
                    ));
                }
            }
            let Some(body) = body else {
                errors.push(ScriptError::new(
                    file,
                    top.num,
                    "command has no 'trigger:' section",
                ));
                continue;
            };
            let arg_types = def
                .args
                .iter()
                .map(|a| if a.plural { Ty::List } else { a.ty.ty() })
                .collect();
            let env = Env {
                has_message: false,
                arg_types,
                trigger_name: format!("command /{}", def.name),
                ..Env::default()
            };
            if let Some(sec) = suggestions {
                let mut scx = Cx {
                    file,
                    env: Env {
                        functions: sigs.clone(),
                        trigger_name: format!("suggestions of /{}", def.name),
                        tab: true,
                        ..env.clone()
                    },
                    is_command: true,
                    func_ret: None,
                    no_cancel: None,
                    code: Vec::new(),
                    lines: Vec::new(),
                    errors: Vec::new(),
                    loops: Vec::new(),
                    secs: Vec::new(),
                    catch_depth: 0,
                    in_dialog: false,
                };
                scx.block(&sec.children);
                errors.append(&mut scx.errors);
                if def.args.is_empty() {
                    errors.push(ScriptError::warning(
                        file,
                        sec.num,
                        "'suggestions:' needs a command with an argument",
                    ));
                }
                suggest = Some(Arc::new(Code {
                    file: file_arc.clone(),
                    line: sec.num,
                    instrs: scx.code,
                    lines: scx.lines,
                }));
            }
            (TriggerKind::Command(def), body, env, true)
        } else {
            errors.push(ScriptError::new(
                file,
                top.num,
                format!(
                    "unknown trigger '{}', expected 'on <event>:' or 'command /name:'",
                    top.head()
                ),
            ));
            continue;
        };
        let no_cancel = match &kind {
            TriggerKind::Event(k) if !k.cancellable() => {
                Some(format!("'on {}' can't be cancelled", k.name()))
            }
            TriggerKind::Every(_) => Some("'every' has no event to cancel".to_string()),
            _ => None,
        };
        let mut cx = Cx {
            file,
            env,
            is_command,
            func_ret: None,
            no_cancel,
            code: Vec::new(),
            lines: Vec::new(),
            errors: Vec::new(),
            loops: Vec::new(),
            secs: Vec::new(),
            catch_depth: 0,
            in_dialog: false,
        };
        cx.env.functions = sigs.clone();
        // `on right click with diamond on stone:` checks first.
        let mut guards = Vec::new();
        let mut header_ok = true;
        for (what, text) in std::mem::take(&mut click_filters) {
            if what == "stepon" {
                // `on walking on (red terracotta, lime terracotta or blue terracotta)`: any of them.
                let list = text
                    .trim()
                    .trim_start_matches('(')
                    .trim_end_matches(')')
                    .replace(" or ", ",");
                let mut alts = Vec::new();
                for part in list.split(',') {
                    match crate::events_step_jump::step_rhs(part) {
                        Some(right) => alts.push(Cond::Cmp(Expr::WorldEventVal(0), CmpOp::Eq, right)),
                        None => {
                            cx.err(top.num, format!("'{}' is not a block name", part.trim()));
                            header_ok = false;
                        }
                    }
                }
                let cond = if alts.len() == 1 {
                    alts.pop()
                } else {
                    Some(Cond::Any(alts))
                };
                if let Some(cond) = cond.filter(|_| header_ok) {
                    let at = cx.emit(Instr::JumpIfNot(cond, usize::MAX), top.num);
                    guards.push(at);
                }
                continue;
            }
            if what == "guard" {
                match lex(&text).ok().and_then(|t| cx.parse_cond(&t)) {
                    Some(cond) => {
                        let at = cx.emit(Instr::JumpIfNot(cond, usize::MAX), top.num);
                        guards.push(at);
                    }
                    None => {
                        cx.err(top.num, format!("can't understand this event header: '{text}'"));
                        header_ok = false;
                    }
                }
                continue;
            }
            if what == "tabcmd" {
                let name = Expr::Text(vec![crate::expr::Part::Lit(text)]);
                let at = cx.emit(
                    Instr::JumpIfNot(Cond::Cmp(Expr::Message, CmpOp::Eq, name), usize::MAX),
                    top.num,
                );
                guards.push(at);
                continue;
            }
            if what == "command" {
                let (left, right) = crate::events_movement::command_guard(&text);
                let at = cx.emit(
                    Instr::JumpIfNot(Cond::Cmp(left, CmpOp::Eq, right), usize::MAX),
                    top.num,
                );
                guards.push(at);
                continue;
            }
            if what == "on" && matches!(kind, TriggerKind::Event(EventKind::Break | EventKind::Place)) {
                // `on break of stone or oak log:` matches any of the blocks.
                let mut alts = Vec::new();
                for part in name_list(&text) {
                    match lex(part.trim()).and_then(|t| parse_expr(&t, &cx.env)) {
                        Ok(e) if e.ty(&cx.env) == Ty::Item => {
                            alts.push(Cond::Cmp(Expr::ClickedBlock, CmpOp::Eq, e));
                        }
                        _ => {
                            cx.err(top.num, format!("'{}' is not a block name", part.trim()));
                            header_ok = false;
                        }
                    }
                }
                if !alts.is_empty() {
                    let at = cx.emit(Instr::JumpIfNot(Cond::Any(alts), usize::MAX), top.num);
                    guards.push(at);
                }
                continue;
            }
            // `on damage of horse or donkey:`, `on rightclick on chest or barrel:`: any of them.
            let parts: Vec<&str> = if matches!(what, "prefix" | "mode") {
                vec![text.as_str()]
            } else {
                name_list(&text)
            };
            let mut items = Vec::new();
            let mut bad = false;
            for part in parts {
                if let Some(e) = crate::events_items::filter_rhs(what, part) {
                    items.push(e);
                } else if matches!(what, "entity" | "mode" | "victim") {
                    cx.err(top.num, format!("'{part}' is not a valid name here"));
                    bad = true;
                } else {
                    // `on rightclick on a bed`: the article is left out.
                    let bare = ["a ", "an ", "any "]
                        .iter()
                        .find_map(|p| part.strip_prefix(p))
                        .unwrap_or(part);
                    match lex(bare).and_then(|t| parse_expr(&t, &cx.env)) {
                        Ok(e) if e.ty(&cx.env) == Ty::Item => items.push(e),
                        _ => {
                            cx.err(top.num, format!("'{part}' is not an item or block name"));
                            bad = true;
                        }
                    }
                }
            }
            if bad || items.is_empty() {
                header_ok = false;
                continue;
            }
            let left = if what == "with" {
                Expr::Prop(crate::expr::Prop::Tool, Box::new(Expr::Player))
            } else if let Some(l) = crate::events_items::filter_lhs(what) {
                l
            } else {
                Expr::ClickedBlock
            };
            let cond = if items.len() == 1 {
                match items.pop() {
                    Some(item) => Cond::Cmp(left, CmpOp::Eq, item),
                    None => continue,
                }
            } else {
                Cond::Any(
                    items
                        .into_iter()
                        .map(|item| Cond::Cmp(left.clone(), CmpOp::Eq, item))
                        .collect(),
                )
            };
            let at = cx.emit(Instr::JumpIfNot(cond, usize::MAX), top.num);
            guards.push(at);
        }
        // A broken header skips the whole trigger, like Skript.
        if !header_ok {
            errors.append(&mut cx.errors);
            continue;
        }
        cx.block(body);
        let end = cx.code.len();
        for g in guards {
            if let Some(Instr::JumpIfNot(_, t)) = cx.code.get_mut(g) {
                *t = end;
            }
        }
        errors.append(&mut cx.errors);
        triggers.push(Trigger {
            file: file_arc.clone(),
            line: top.num,
            kind,
            prio,
            item: None,
            code: Arc::new(Code {
                file: file_arc.clone(),
                line: top.num,
                instrs: cx.code,
                lines: cx.lines,
            }),
            suggest: suggest.take(),
        });
    }
    (triggers, errors)
}

fn kind_has_b(k: crate::conditions_values::ValueKind) -> bool {
    use crate::conditions_values::ValueKind::*;
    matches!(k, Divisible | InWorld | OfType)
}
