//! Newer vanilla features: server links, transfer, cookies, locator bar
//! waypoints, mannequins and the tick rate.
//!
//! Syntax is read by `parse`; packet bytes are written by `wire`; this file
//! keeps the state and runs the effects. Everything a script loop could grow
//! is capped.

pub mod icons;
mod parse;
mod run;
pub mod wire;

pub(crate) use parse::{Head, effect, is_expr_start, parse_cond, parse_expr_at, unsupported_cond};
pub use run::{State, valid_host};

use crate::expr::{Expr, Ty};

/// Waypoints one player can have.
pub const MAX_WAYPOINTS: usize = 64;
/// Server links in one list (everyone's, or one player's own).
pub const MAX_LINKS: usize = 32;
/// Mannequins whose look Carve remembers. The oldest is forgotten first.
pub const MAX_LOOKS: usize = 200;
pub const MAX_NAME: usize = 64;
pub const MAX_LABEL: usize = 200;
pub const MAX_DESCRIPTION: usize = 256;
/// Vanilla's cookie size limit.
pub const MAX_COOKIE: usize = 5120;
/// Cookie answers one player can owe.
pub const MAX_COOKIE_REQUESTS: usize = 16;

/// The raw packets Carve sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayPacket {
    Waypoint,
    EntityData,
    StoreCookie,
    CookieRequest,
}

/// Events of this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModernEv {
    Transfer,
    Cookie,
}

impl ModernEv {
    pub fn name(self) -> &'static str {
        match self {
            ModernEv::Transfer => "player transfer",
            ModernEv::Cookie => "cookie receive",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "player transfer" | "transfer" => Some(ModernEv::Transfer),
            "cookie receive" | "cookie response" => Some(ModernEv::Cookie),
            _ => None,
        }
    }
}

/// What a transfer or cookie event carries.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EvData {
    /// The transfer host or the cookie key.
    pub text: String,
    /// The transfer port.
    pub port: u16,
    /// The cookie value; `None` when the client has no such cookie.
    pub value: Option<String>,
}

/// Vanilla's link labels, in the order of the plugin API.
pub const KNOWN_LINKS: [&str; 10] = [
    "bug report",
    "community guidelines",
    "support",
    "status",
    "feedback",
    "community",
    "website",
    "forums",
    "news",
    "announcements",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkLabel {
    /// Index into [`KNOWN_LINKS`].
    Known(usize),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub label: LinkLabel,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waypoint {
    pub name: String,
    pub world: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub color: Option<(u8, u8, u8)>,
    /// A namespaced waypoint style, like `minecraft:bowtie`.
    pub style: String,
    /// Whether the client has it now.
    pub sent: bool,
}

/// What a mannequin's skin is made of.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Skin {
    pub name: Option<String>,
    pub id: Option<[u8; 16]>,
    /// The `textures` property and its signature.
    pub textures: Option<(String, Option<String>)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickInfo {
    pub rate: f64,
    pub frozen: bool,
    pub sprinting: bool,
    pub stepping: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Label {
    Known(usize),
    Text(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SkinSrc {
    /// A player's own skin, or a name as text.
    From(Expr),
    Reset,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spawn {
    pub name: Option<Expr>,
    pub skin: Option<Expr>,
    pub description: Option<Expr>,
    pub pose: Option<Expr>,
    pub at: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fx {
    LinkAdd {
        label: Label,
        url: Expr,
        to: Option<Expr>,
    },
    LinkRemove {
        label: Label,
        to: Option<Expr>,
    },
    LinkClear(Option<Expr>),
    WaypointShow {
        name: Expr,
        at: Expr,
        to: Expr,
        color: Option<Expr>,
        style: Option<Expr>,
    },
    WaypointRemove {
        name: Expr,
        from: Expr,
    },
    WaypointClear(Expr),
    Spawn(Spawn),
    Skin {
        of: Expr,
        skin: SkinSrc,
    },
    Description {
        of: Expr,
        /// `None`: back to "NPC".
        text: Option<Expr>,
    },
    Pose {
        of: Expr,
        pose: Expr,
    },
    TickRate(Option<Expr>),
    Freeze(bool),
    CookieSet {
        key: Expr,
        who: Expr,
        value: Expr,
    },
    CookieRequest {
        key: Expr,
        who: Expr,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickFlag {
    Frozen,
    Sprinting,
    Stepping,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub flag: TickFlag,
    pub negate: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Query {
    Head(Expr),
    /// The mannequin of an entity click.
    Clicked,
    TickRate,
    Skin(Expr),
    Description(Expr),
    TransferHost,
    TransferPort,
    CookieKey,
    CookieValue,
}

impl Query {
    pub fn ty(&self) -> Ty {
        match self {
            Query::Clicked => Ty::Object,
            Query::TickRate | Query::TransferPort => Ty::Number,
            _ => Ty::Text,
        }
    }
}
