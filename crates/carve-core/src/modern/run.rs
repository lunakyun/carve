//! State and running of this module.

use std::collections::HashMap;

use super::wire::{self, WaypointOp};
use super::{
    Check, Fx, KNOWN_LINKS, Label, Link, LinkLabel, MAX_COOKIE, MAX_COOKIE_REQUESTS, MAX_DESCRIPTION,
    MAX_LABEL, MAX_LINKS, MAX_LOOKS, MAX_NAME, MAX_WAYPOINTS, ModernEv, PlayPacket, Query, Skin, SkinSrc,
    Spawn, TickFlag, Waypoint, icons,
};
use crate::compile::EventKind;
use crate::dialogs::{cut, valid_url};
use crate::engine::{Engine, EventCtx, Exec, SPAWN_COST};
use crate::expr::Expr;
use crate::host::Host;
use crate::value::{EntityRef, PlayerRef, Value};

/// How often waypoints are checked against the player's world.
const WORLD_CHECK_TICKS: u64 = 5;
/// How often mannequin looks are sent again: the server's own entity data
/// (no skin) reaches a player who starts to see the mannequin.
const LOOK_TICKS: u64 = 20;
const MAX_COORD: f64 = 30_000_000.0;
const MAX_PLAYERS_KEPT: usize = 10_000;

#[derive(Debug, Default)]
struct Marks {
    player: Option<PlayerRef>,
    /// The world the client was last brought up to date for.
    world: Option<String>,
    list: Vec<Waypoint>,
}

#[derive(Debug, Clone, Default)]
struct Look {
    uuid: String,
    skin: Option<Skin>,
    /// `None` is vanilla's "NPC", `Some("")` none at all.
    description: Option<String>,
    /// Not yet sent since the last change.
    fresh: bool,
}

#[derive(Debug, Default)]
pub struct State {
    links: Vec<Link>,
    player_links: HashMap<String, Vec<Link>>,
    /// A script changed the list, so a player who joins gets it.
    links_used: bool,
    marks: HashMap<String, Marks>,
    looks: Vec<Look>,
    looks_changed: bool,
    cookies: HashMap<String, Vec<String>>,
}

/// A host name or IP address, without a port.
pub fn valid_host(h: &str) -> bool {
    if h.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    let h = h.strip_suffix('.').unwrap_or(h);
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    // All digits and dots is a wrong IP address, not a name.
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(label)
        && h.chars().any(|c| !c.is_ascii_digit() && c != '.')
}

fn valid_path(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NAME
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_./-:".contains(c))
        && s.matches(':').count() <= 1
        && !s.starts_with(':')
        && !s.ends_with(':')
}

fn namespaced(s: &str, ns: &str) -> String {
    if s.contains(':') {
        s.to_string()
    } else {
        format!("{ns}:{s}")
    }
}

/// The list a player sees: everyone's, with their own on top.
fn merged(all: &[Link], own: Option<&Vec<Link>>) -> Vec<Link> {
    let own = own.map(Vec::as_slice).unwrap_or_default();
    let mut out: Vec<Link> = all
        .iter()
        .filter(|l| !own.iter().any(|o| o.label == l.label))
        .cloned()
        .collect();
    out.extend_from_slice(own);
    out
}

fn put_link(list: &mut Vec<Link>, link: Link) -> Result<(), String> {
    if let Some(l) = list.iter_mut().find(|l| l.label == link.label) {
        l.url = link.url;
    } else if list.len() >= MAX_LINKS {
        return Err(format!("there can be at most {MAX_LINKS} server links"));
    } else {
        list.push(link);
    }
    Ok(())
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

fn hex(id: [u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(id))
}

fn uuid_bytes(s: &str) -> Option<[u8; 16]> {
    let h: String = s.chars().filter(|c| *c != '-').collect();
    if h.len() != 32 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(&h, 16).ok().map(u128::to_be_bytes)
}

impl State {
    /// The mannequin looks, to keep over a restart.
    pub fn save_looks(&self) -> String {
        let mut out = String::new();
        for l in &self.looks {
            let skin = l.skin.clone().unwrap_or_default();
            let (value, sig) = skin.textures.unwrap_or_default();
            let fields = [
                l.uuid.clone(),
                skin.name.unwrap_or_default(),
                skin.id.map(hex).unwrap_or_default(),
                value,
                sig.unwrap_or_default(),
                l.description
                    .as_ref()
                    .map_or_else(|| "-".to_string(), |d| format!("={d}")),
            ];
            out.push_str(&fields.map(|f| escape(&f)).join("\t"));
            out.push('\n');
        }
        out
    }

    /// Read what [`State::save_looks`] wrote. Lines that are wrong are skipped.
    pub fn load_looks(&mut self, text: &str) {
        for line in text.lines().take(MAX_LOOKS) {
            let f: Vec<String> = line.split('\t').map(unescape).collect();
            let [uuid, name, id, value, sig, description] = f.as_slice() else {
                continue;
            };
            let textures =
                (!value.is_empty()).then(|| (value.clone(), Some(sig.clone()).filter(|s| !s.is_empty())));
            let skin = Skin {
                name: Some(name.clone()).filter(|n| icons::valid_name(n)),
                id: uuid_bytes(id),
                textures,
            };
            self.looks.push(Look {
                uuid: uuid.clone(),
                skin: Some(skin).filter(|s| *s != Skin::default()),
                description: description.strip_prefix('=').map(str::to_string),
                fresh: true,
            });
        }
    }

    /// True once after a look changed.
    pub fn take_looks_changed(&mut self) -> bool {
        std::mem::take(&mut self.looks_changed)
    }

    pub fn waypoint_count(&self, uuid: &str) -> usize {
        self.marks.get(uuid).map_or(0, |m| m.list.len())
    }

    fn look(&mut self, uuid: &str) -> &mut Look {
        let i = match self.looks.iter().position(|l| l.uuid == uuid) {
            Some(i) => i,
            None => {
                if self.looks.len() >= MAX_LOOKS {
                    self.looks.remove(0);
                }
                self.looks.push(Look {
                    uuid: uuid.to_string(),
                    ..Look::default()
                });
                self.looks.len() - 1
            }
        };
        self.looks_changed = true;
        let l = &mut self.looks[i];
        l.fresh = true;
        l
    }
}

impl Engine {
    /// Call every tick.
    pub fn modern_tick(&mut self, tick: u64, host: &mut dyn Host) {
        if tick.is_multiple_of(WORLD_CHECK_TICKS) && !self.modern.marks.is_empty() {
            self.sync_waypoints(host);
        }
        if !self.modern.looks.is_empty() {
            self.send_looks(tick.is_multiple_of(LOOK_TICKS), host);
        }
    }

    /// A player joined: give them the server links.
    pub fn modern_join(&mut self, player: &PlayerRef, host: &mut dyn Host) {
        if self.modern.links_used {
            self.send_links(player, host);
        }
    }

    /// The client may have forgotten its waypoints: send them again.
    pub fn modern_respawn(&mut self, uuid: &str) {
        if let Some(m) = self.modern.marks.get_mut(uuid) {
            m.world = None;
        }
    }

    pub fn modern_quit(&mut self, uuid: &str) {
        self.modern.marks.remove(uuid);
        self.modern.player_links.remove(uuid);
        self.modern.cookies.remove(uuid);
    }

    fn sync_waypoints(&mut self, host: &mut dyn Host) {
        for m in self.modern.marks.values_mut() {
            let Some(p) = m.player.clone() else { continue };
            let Some((.., world)) = host.player_location(&p) else {
                continue;
            };
            if m.world.as_deref() == Some(world.as_str()) {
                continue;
            }
            for w in &mut m.list {
                let op = if w.world == world {
                    WaypointOp::Track
                } else if w.sent {
                    WaypointOp::Untrack
                } else {
                    continue;
                };
                w.sent = op == WaypointOp::Track;
                if let Err(why) = host.play_packet(&p, PlayPacket::Waypoint, wire::waypoint(op, w)) {
                    host.fail(&why);
                    break;
                }
            }
            m.world = Some(world);
        }
    }

    fn send_looks(&mut self, all: bool, host: &mut dyn Host) {
        let mut players = None;
        for l in &mut self.modern.looks {
            if !(all || l.fresh) {
                continue;
            }
            let entity = EntityRef {
                uuid: l.uuid.clone(),
                kind: "mannequin".into(),
            };
            // Not there: not spawned yet, in an unloaded chunk or gone.
            let Some((id, world)) = host.entity_network(&entity) else {
                continue;
            };
            l.fresh = false;
            let payload = wire::mannequin(id, l.skin.as_ref(), l.description.as_deref());
            let players = players.get_or_insert_with(|| {
                host.online_players()
                    .into_iter()
                    .filter_map(|p| host.player_location(&p).map(|(.., w)| (p, w)))
                    .collect::<Vec<_>>()
            });
            for (p, w) in players.iter() {
                if *w == world {
                    // Other editions and versions see the default skin.
                    let _ = host.play_packet(p, PlayPacket::EntityData, payload.clone());
                }
            }
        }
    }

    fn send_links(&mut self, p: &PlayerRef, host: &mut dyn Host) {
        let list = merged(&self.modern.links, self.modern.player_links.get(&p.uuid));
        if let Err(why) = host.set_server_links(p, &list) {
            host.fail(&why);
        }
    }

    fn links_changed(&mut self, who: Option<&PlayerRef>, host: &mut dyn Host) {
        self.modern.links_used = true;
        match who {
            Some(p) => self.send_links(p, host),
            None => {
                for p in host.online_players() {
                    self.send_links(&p, host);
                }
            }
        }
    }

    fn link_label(&mut self, l: &Label, ex: &mut Exec, host: &mut dyn Host) -> Result<LinkLabel, String> {
        Ok(match l {
            Label::Known(i) => LinkLabel::Known((*i).min(KNOWN_LINKS.len() - 1)),
            Label::Text(e) => {
                let s = cut(&self.text(e, ex, host)?, MAX_LABEL);
                if s.is_empty() {
                    return Err("a server link needs a name".into());
                }
                LinkLabel::Text(s)
            }
        })
    }

    /// The player a `for player` part names; `Ok(None)` when they are not there.
    fn link_target(
        &mut self,
        to: Option<&Expr>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<Option<PlayerRef>>, String> {
        match to {
            None => Ok(Some(None)),
            Some(e) => Ok(self.player(e, ex, host)?.map(Some)),
        }
    }

    fn mannequin_of(
        &mut self,
        e: &Expr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Option<EntityRef>, String> {
        match self.eval(e, ex, host)? {
            Value::Entity(r) if r.kind == "mannequin" => Ok(Some(r)),
            Value::None => Ok(None),
            other => Err(format!("expected a mannequin, got '{other}'")),
        }
    }

    fn skin_of(&mut self, e: &Expr, ex: &mut Exec, host: &mut dyn Host) -> Result<Option<Skin>, String> {
        let v = self.eval(e, ex, host)?;
        Ok(match v {
            Value::Player(p) => Some(Skin {
                name: Some(p.name.clone()).filter(|n| icons::valid_name(n)),
                id: uuid_bytes(&p.uuid),
                textures: host.player_skin(&p),
            }),
            Value::None => None,
            other => {
                let name = other.to_string();
                if !icons::valid_name(&name) {
                    return Err(format!("'{name}' is not a player name"));
                }
                Some(Skin {
                    name: Some(name),
                    ..Skin::default()
                })
            }
        })
    }

    fn pose_of(&mut self, e: &Expr, ex: &mut Exec, host: &mut dyn Host) -> Result<String, String> {
        let p = self.text(e, ex, host)?.to_ascii_lowercase().replace(' ', "_");
        if !["standing", "crouching", "swimming", "fall_flying", "sleeping"].contains(&p.as_str()) {
            return Err(format!("'{p}' is not a mannequin pose"));
        }
        Ok(p)
    }

    fn spawn_mannequin(&mut self, s: &Spawn, ex: &mut Exec, host: &mut dyn Host) -> Result<(), String> {
        let name = s.name.as_ref().map(|n| self.text(n, ex, host)).transpose()?;
        let skin = match &s.skin {
            Some(e) => self.skin_of(e, ex, host)?,
            None => None,
        };
        let description = s
            .description
            .as_ref()
            .map(|d| self.text(d, ex, host))
            .transpose()?
            .map(|d| cut(&d, MAX_DESCRIPTION));
        let pose = s.pose.as_ref().map(|p| self.pose_of(p, ex, host)).transpose()?;
        let Some(pos) = self.fx_pos(&s.at, ex, host)? else {
            return Ok(());
        };
        if ![pos.x, pos.y, pos.z]
            .iter()
            .all(|n| n.is_finite() && n.abs() <= MAX_COORD)
        {
            return Err("that location is outside the world".into());
        }
        self.charge(SPAWN_COST)?;
        let Some(e) = host.spawn_entity("mannequin", &pos) else {
            return Ok(());
        };
        if let Some(n) = &name {
            host.set_entity_name(&e, Some(n));
        }
        if let Some(p) = &pose {
            host.set_entity_pose(&e, p);
        }
        if skin.is_some() || description.is_some() {
            let l = self.modern.look(&e.uuid);
            l.skin = skin;
            l.description = description;
        }
        ex.last_entity = Some(Box::new(e));
        Ok(())
    }

    pub(crate) fn modern_effect(
        &mut self,
        fx: &Fx,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        match fx {
            Fx::LinkAdd { label, url, to } => {
                let label = self.link_label(label, ex, host)?;
                let url = self.text(url, ex, host)?;
                if !valid_url(&url) {
                    return Err("a link must start with http:// or https:// and have no spaces".into());
                }
                let Some(who) = self.link_target(to.as_ref(), ex, host)? else {
                    return Ok(());
                };
                let link = Link { label, url };
                match &who {
                    None => put_link(&mut self.modern.links, link)?,
                    Some(p) => {
                        if self.modern.player_links.len() < MAX_PLAYERS_KEPT {
                            put_link(self.modern.player_links.entry(p.uuid.clone()).or_default(), link)?;
                        }
                    }
                }
                self.links_changed(who.as_ref(), host);
            }
            Fx::LinkRemove { label, to } => {
                let label = self.link_label(label, ex, host)?;
                let Some(who) = self.link_target(to.as_ref(), ex, host)? else {
                    return Ok(());
                };
                match &who {
                    None => self.modern.links.retain(|l| l.label != label),
                    Some(p) => {
                        if let Some(l) = self.modern.player_links.get_mut(&p.uuid) {
                            l.retain(|l| l.label != label);
                        }
                    }
                }
                self.links_changed(who.as_ref(), host);
            }
            Fx::LinkClear(to) => {
                let Some(who) = self.link_target(to.as_ref(), ex, host)? else {
                    return Ok(());
                };
                match &who {
                    None => {
                        self.modern.links.clear();
                        self.modern.player_links.clear();
                    }
                    Some(p) => {
                        self.modern.player_links.remove(&p.uuid);
                    }
                }
                self.links_changed(who.as_ref(), host);
            }
            Fx::WaypointShow {
                name,
                at,
                to,
                color,
                style,
            } => self.show_waypoint(name, at, to, color.as_ref(), style.as_ref(), ex, host)?,
            Fx::WaypointRemove { name, from } => {
                let name = cut(&self.text(name, ex, host)?, MAX_NAME);
                if let Some(p) = self.player(from, ex, host)?
                    && let Some(m) = self.modern.marks.get_mut(&p.uuid)
                    && let Some(i) = m.list.iter().position(|w| w.name == name)
                {
                    let w = m.list.remove(i);
                    if m.list.is_empty() {
                        self.modern.marks.remove(&p.uuid);
                    }
                    if w.sent {
                        let data = wire::waypoint(WaypointOp::Untrack, &w);
                        host.play_packet(&p, PlayPacket::Waypoint, data)?;
                    }
                }
            }
            Fx::WaypointClear(who) => {
                if let Some(p) = self.player(who, ex, host)?
                    && let Some(m) = self.modern.marks.remove(&p.uuid)
                {
                    for w in m.list.iter().filter(|w| w.sent) {
                        let data = wire::waypoint(WaypointOp::Untrack, w);
                        host.play_packet(&p, PlayPacket::Waypoint, data)?;
                    }
                }
            }
            Fx::Spawn(s) => self.spawn_mannequin(s, ex, host)?,
            Fx::Skin { of, skin } => {
                let Some(e) = self.mannequin_of(of, ex, host)? else {
                    return Ok(());
                };
                let skin = match skin {
                    SkinSrc::From(s) => self.skin_of(s, ex, host)?,
                    SkinSrc::Reset => None,
                };
                self.modern.look(&e.uuid).skin = skin;
            }
            Fx::Description { of, text } => {
                let Some(e) = self.mannequin_of(of, ex, host)? else {
                    return Ok(());
                };
                let text = text
                    .as_ref()
                    .map(|t| self.text(t, ex, host))
                    .transpose()?
                    .map(|t| cut(&t, MAX_DESCRIPTION));
                self.modern.look(&e.uuid).description = text;
            }
            Fx::Pose { of, pose } => {
                let pose = self.pose_of(pose, ex, host)?;
                match self.eval(of, ex, host)? {
                    Value::Entity(e) => host.set_entity_pose(&e, &pose),
                    Value::None => {}
                    other => return Err(format!("expected an entity, got '{other}'")),
                }
            }
            Fx::TickRate(rate) => {
                let rate = match rate {
                    Some(r) => {
                        let n = self.num(r, ex, host)?;
                        if !n.is_finite() {
                            return Err("the tick rate must be a number".into());
                        }
                        n.clamp(1.0, 10_000.0)
                    }
                    None => 20.0,
                };
                host.set_tick_rate(rate as f32);
            }
            Fx::Freeze(on) => host.set_tick_frozen(*on),
            Fx::CookieSet { key, who, value } => {
                let key = self.cookie_key(key, ex, host)?;
                let value = self.text(value, ex, host)?;
                if value.len() > MAX_COOKIE {
                    return Err(format!("a cookie holds at most {MAX_COOKIE} bytes"));
                }
                if let Some(p) = self.player(who, ex, host)? {
                    let data = wire::store_cookie(&key, value.as_bytes());
                    host.play_packet(&p, PlayPacket::StoreCookie, data)?;
                }
            }
            Fx::CookieRequest { key, who } => {
                let key = self.cookie_key(key, ex, host)?;
                let Some(p) = self.player(who, ex, host)? else {
                    return Ok(());
                };
                if self.modern.cookies.len() >= MAX_PLAYERS_KEPT {
                    self.modern.cookies.clear();
                }
                let asked = self.modern.cookies.entry(p.uuid.clone()).or_default();
                if !asked.contains(&key) {
                    if asked.len() >= MAX_COOKIE_REQUESTS {
                        asked.remove(0);
                    }
                    asked.push(key.clone());
                }
                host.play_packet(&p, PlayPacket::CookieRequest, wire::cookie_request(&key))?;
            }
        }
        Ok(())
    }

    fn cookie_key(&mut self, e: &Expr, ex: &mut Exec, host: &mut dyn Host) -> Result<String, String> {
        let k = self.text(e, ex, host)?;
        if !valid_path(&k) {
            return Err("a cookie key uses a-z, 0-9 and _ . / - (at most 64)".into());
        }
        Ok(namespaced(&k, "carve"))
    }

    #[allow(clippy::too_many_arguments)]
    fn show_waypoint(
        &mut self,
        name: &Expr,
        at: &Expr,
        to: &Expr,
        color: Option<&Expr>,
        style: Option<&Expr>,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let name = cut(&self.text(name, ex, host)?, MAX_NAME);
        if name.is_empty() {
            return Err("a waypoint needs a name".into());
        }
        let color = match color {
            Some(c) => {
                let c = self.text(c, ex, host)?;
                Some(crate::colors::name_rgb(&c).ok_or_else(|| format!("'{}' is not a color", cut(&c, 40)))?)
            }
            None => None,
        };
        let style = match style {
            Some(s) => {
                let s = self.text(s, ex, host)?;
                if !valid_path(&s) {
                    return Err("a waypoint icon uses a-z, 0-9 and _ . / -".into());
                }
                namespaced(&s, "minecraft")
            }
            None => "minecraft:default".to_string(),
        };
        let Some(pos) = self.fx_pos(at, ex, host)? else {
            return Ok(());
        };
        if ![pos.x, pos.y, pos.z]
            .iter()
            .all(|n| n.is_finite() && n.abs() <= MAX_COORD)
        {
            return Err("that location is outside the world".into());
        }
        let Some(p) = self.player(to, ex, host)? else {
            return Ok(());
        };
        let Some((.., here)) = host.player_location(&p) else {
            return Ok(());
        };
        let mut w = Waypoint {
            name,
            world: pos.world.unwrap_or_else(|| here.clone()),
            x: pos.x.floor() as i32,
            y: pos.y.floor() as i32,
            z: pos.z.floor() as i32,
            color,
            style,
            sent: false,
        };
        if self.modern.marks.len() >= MAX_PLAYERS_KEPT && !self.modern.marks.contains_key(&p.uuid) {
            return Ok(());
        }
        let m = self.modern.marks.entry(p.uuid.clone()).or_default();
        m.player = Some(p.clone());
        if m.world.is_none() && m.list.is_empty() {
            m.world = Some(here.clone());
        }
        // While a resend is due (world change, respawn), it sends everything.
        let in_sync = m.world.as_deref() == Some(here.as_str());
        let old = m.list.iter().position(|o| o.name == w.name);
        if old.is_none() && m.list.len() >= MAX_WAYPOINTS {
            return Err(format!("a player can have at most {MAX_WAYPOINTS} waypoints"));
        }
        let mut op = None;
        if in_sync {
            let before = old.and_then(|i| m.list.get(i));
            if w.world == here {
                // `update` only moves a waypoint the client already has.
                let moved_only = before.is_some_and(|b| b.sent && b.color == w.color && b.style == w.style);
                op = Some(if moved_only {
                    WaypointOp::Update
                } else {
                    WaypointOp::Track
                });
                w.sent = true;
            } else if before.is_some_and(|b| b.sent) {
                op = Some(WaypointOp::Untrack);
            }
        } else {
            w.sent = old.and_then(|i| m.list.get(i)).is_some_and(|b| b.sent);
        }
        let data = op.map(|op| wire::waypoint(op, &w));
        match old {
            Some(i) => m.list[i] = w,
            None => m.list.push(w),
        }
        if let Some(data) = data {
            host.play_packet(&p, PlayPacket::Waypoint, data)?;
        }
        Ok(())
    }

    pub(crate) fn modern_value(
        &mut self,
        q: &Query,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let text = |s: Option<String>| s.map_or(Value::None, Value::Text);
        Ok(match q {
            Query::Head(of) => {
                let name = match self.eval(of, ex, host)? {
                    Value::Player(p) => p.name,
                    Value::None => String::new(),
                    other => other.to_string(),
                };
                Value::Text(icons::head_tag(&name))
            }
            Query::Clicked => ex
                .ctx
                .extra
                .as_ref()
                .and_then(|x| x.entity_id)
                .and_then(|id| host.entity_by_id(id))
                .filter(|e| e.kind == "mannequin")
                .map_or(Value::None, Value::Entity),
            Query::TickRate => host.tick_info().map_or(Value::None, |t| Value::Num(t.rate)),
            Query::Skin(of) => {
                let e = self.mannequin_of(of, ex, host)?;
                text(e.and_then(|e| {
                    self.modern
                        .looks
                        .iter()
                        .find(|l| l.uuid == e.uuid)
                        .and_then(|l| l.skin.as_ref()?.name.clone())
                }))
            }
            Query::Description(of) => {
                let e = self.mannequin_of(of, ex, host)?;
                text(e.and_then(|e| {
                    self.modern
                        .looks
                        .iter()
                        .find(|l| l.uuid == e.uuid)
                        .and_then(|l| l.description.clone())
                }))
            }
            Query::TransferHost => text(ex.ctx.modern.as_ref().map(|d| d.text.clone())),
            Query::TransferPort => ex
                .ctx
                .modern
                .as_ref()
                .map_or(Value::None, |d| Value::Num(f64::from(d.port))),
            Query::CookieKey => text(ex.ctx.modern.as_ref().map(|d| d.text.clone())),
            Query::CookieValue => text(ex.ctx.modern.as_ref().and_then(|d| d.value.clone())),
        })
    }

    pub(crate) fn modern_check(&mut self, c: &Check, host: &mut dyn Host) -> bool {
        let yes = host.tick_info().is_some_and(|t| match c.flag {
            TickFlag::Frozen => t.frozen,
            TickFlag::Sprinting => t.sprinting,
            TickFlag::Stepping => t.stepping,
        });
        yes != c.negate
    }

    /// `on player transfer`. Returns whether a script cancelled it.
    pub fn player_transfer(&mut self, p: PlayerRef, to: &str, port: u16, host: &mut dyn Host) -> bool {
        let mut ctx = EventCtx::player(p);
        ctx.modern = Some(Box::new(super::EvData {
            text: to.to_string(),
            port,
            value: None,
        }));
        self.fire(EventKind::Modern(ModernEv::Transfer), ctx, host)
            .cancelled
    }

    /// A cookie answer. The client writes it, so only keys a script asked this
    /// player for are passed on.
    pub fn cookie_response(&mut self, p: PlayerRef, key: &str, value: Option<&[u8]>, host: &mut dyn Host) {
        let Some(asked) = self.modern.cookies.get_mut(&p.uuid) else {
            return;
        };
        let Some(i) = asked.iter().position(|k| k == key) else {
            return;
        };
        asked.remove(i);
        let value = value
            .filter(|v| v.len() <= MAX_COOKIE)
            .map(|v| String::from_utf8_lossy(v).into_owned());
        let mut ctx = EventCtx::player(p);
        ctx.modern = Some(Box::new(super::EvData {
            text: key.strip_prefix("carve:").unwrap_or(key).to_string(),
            port: 0,
            value,
        }));
        self.fire(EventKind::Modern(ModernEv::Cookie), ctx, host);
    }
}
