//! Places in the world and on screen, the way Skript writes them:
//! `location 3 in front of player`, `block 1 below player`, `location at
//! (0, 64, 0) "world"`, `y-coord of {_loc}` (and changing it), `player's yaw`
//! and the name of an inventory.

use crate::block_ops::BlockExpr;
use crate::compile::Effect;
use crate::engine::{Engine, Exec, online};
use crate::expr::{Env, Expr, P, Ty, parse_expr, parse_varref};
use crate::expr_player_state::{ExtFn, PStat};
use crate::expr_text_directions::TextOp;
use crate::host::Host;
use crate::lexer::Tok;
use crate::value::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum WorldExpr {
    /// A location with one coordinate or angle changed.
    Coord(Expr, Axis, Change, Expr),
    /// The title of an inventory or GUI value.
    Title(Expr),
    /// `name of player's inventory` (false) / `current inventory` (true).
    PlayerInvName(Expr, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
    Yaw,
    Pitch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Set,
    Add,
    Remove,
}

impl WorldExpr {
    pub fn ty(&self) -> Ty {
        match self {
            WorldExpr::Coord(..) => Ty::Location,
            WorldExpr::Title(_) | WorldExpr::PlayerInvName(..) => Ty::Text,
        }
    }
}

fn node(e: WorldExpr) -> Expr {
    Expr::Sw(Box::new(e))
}

fn lit_at(toks: &[Tok], i: usize, w: &str) -> bool {
    toks.get(i).is_some_and(|t| t.is_lit(w))
}

/// The direction words at `toks[i..]`: the offset to take and how many words.
pub(crate) fn direction_at(toks: &[Tok], i: usize) -> Option<(TextOp, usize)> {
    let is = |k: usize, w: &str| lit_at(toks, i + k, w);
    let skip = usize::from(is(0, "to") && is(1, "the")) * 2;
    let mut found = if is(skip, "left") {
        Some((TextOp::Facing(0, -1), skip + 1))
    } else if is(skip, "right") {
        Some((TextOp::Facing(0, 1), skip + 1))
    } else if is(0, "in") && is(1, "front") || is(0, "infront") {
        Some((TextOp::Facing(1, 0), if is(0, "in") { 2 } else { 1 }))
    } else if is(0, "behind") {
        Some((TextOp::Facing(-1, 0), 1))
    } else {
        match toks.get(i) {
            Some(Tok::Word(w)) => crate::expr_text_directions::direction(&w.to_ascii_lowercase())
                .map(|(x, y, z)| (TextOp::Offset(x, y, z), 1)),
            _ => None,
        }
    }?;
    if is(found.1, "of") {
        found.1 += 1;
    }
    Some(found)
}

fn axis_word(t: &Tok) -> Option<Axis> {
    let Tok::Word(w) = t else {
        return None;
    };
    Some(match w.to_ascii_lowercase().as_str() {
        "x-coord" | "x-coords" | "x-coordinate" | "x-coordinates" | "x" => Axis::X,
        "y-coord" | "y-coords" | "y-coordinate" | "y-coordinates" | "y" => Axis::Y,
        "z-coord" | "z-coords" | "z-coordinate" | "z-coordinates" | "z" => Axis::Z,
        "yaw" => Axis::Yaw,
        "pitch" => Axis::Pitch,
        _ => return None,
    })
}

impl P<'_> {
    fn sw_lit(&self, at: usize, w: &str) -> bool {
        lit_at(self.toks, self.pos + at, w)
    }

    /// `[<distance> [blocks]] <direction> [of] <place>` at the position. The
    /// position does not move when it is not one.
    fn toward(&mut self) -> Result<Option<Expr>, String> {
        let save = self.pos;
        let mut dist = Expr::Num(1.0);
        if matches!(
            self.toks.get(self.pos),
            Some(Tok::Num(_) | Tok::Var(_) | Tok::Sym("("))
        ) {
            // A number is read alone, so the direction after it stays.
            let read = match self.toks.get(self.pos) {
                Some(Tok::Num(n)) => {
                    let n = *n;
                    self.pos += 1;
                    Ok(Expr::Num(n))
                }
                _ => self.unary(),
            };
            match read {
                Ok(e) if Ty::Number.accepts(e.ty(self.env)) || e.ty(self.env) == Ty::Object => dist = e,
                _ => {
                    self.pos = save;
                    return Ok(None);
                }
            }
            if ["block", "blocks", "meter", "meters"]
                .iter()
                .any(|w| self.sw_lit(0, w))
            {
                self.pos += 1;
            }
        }
        let Some((op, used)) = direction_at(self.toks, self.pos) else {
            self.pos = save;
            return Ok(None);
        };
        self.pos += used;
        if self.pos >= self.toks.len() {
            self.hit_end.set(true);
        }
        match self.primary() {
            Ok(from) if matches!(from.ty(self.env), Ty::Location | Ty::Player | Ty::Object) => {
                Ok(Some(Self::textdir_op(op, vec![dist, from])))
            }
            _ => {
                self.pos = save;
                Ok(None)
            }
        }
    }

    /// `location at (x, y, z) ["world" | in world "w"]`
    fn location_at_coords(&mut self) -> Result<Option<Expr>, String> {
        if !(self.sw_lit(0, "at") && self.sw_lit(1, "(")) {
            return Ok(None);
        }
        self.pos += 2;
        let mut parts = Vec::new();
        for i in 0..3 {
            parts.push(self.sum()?);
            if !self.eat_sym(if i == 2 { ")" } else { "," }) {
                return Err("expected 'location at (x, y, z)'".into());
            }
        }
        let save = self.pos;
        for w in ["in", "of"] {
            if self.sw_lit(0, w) {
                self.pos += 1;
            }
        }
        if self.sw_lit(0, "world") {
            self.pos += 1;
        }
        let world = match self.toks.get(self.pos) {
            Some(Tok::Str(_) | Tok::Var(_)) => Some(Box::new(self.primary()?)),
            _ => {
                if self.pos >= self.toks.len() {
                    self.hit_end.set(true);
                }
                self.pos = save;
                None
            }
        };
        let mut parts = parts.into_iter().map(Box::new);
        match (parts.next(), parts.next(), parts.next()) {
            (Some(x), Some(y), Some(z)) => Ok(Some(Expr::Loc(x, y, z, world))),
            _ => Ok(None),
        }
    }

    /// `name of <inventory>`, after `name` / `inventory name`.
    fn inventory_name(&mut self) -> Option<Expr> {
        if !self.sw_lit(0, "of") {
            return None;
        }
        let save = self.pos;
        self.pos += 1;
        let rest = self.toks.get(self.pos..).unwrap_or_default();
        if let Some(n) = crate::inventories::inv_target_len(rest)
            && let Some(t) = crate::inventories::inv_target(rest.get(..n).unwrap_or_default(), self.env)
        {
            self.pos += n;
            return Some(node(WorldExpr::PlayerInvName(t.who, t.current)));
        }
        if let Ok(e) = self.primary()
            && (e.ty(self.env) == crate::gaps::INV_TY || e.ty(self.env) == crate::gui::GUI_TY)
        {
            return Some(node(WorldExpr::Title(e)));
        }
        self.pos = save;
        None
    }

    /// Forms that start with `lw` (already read).
    pub(crate) fn sw_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        if !matches!(lw, "location" | "block" | "name" | "inventory") {
            return Ok(None);
        }
        // A span that stops inside one of these may still grow into it.
        if self.toks.len() < self.pos + 8 {
            self.hit_end.set(true);
        }
        match lw {
            "location" => {
                if let Some(e) = self.location_at_coords()? {
                    return Ok(Some(e));
                }
                self.toward()
            }
            "block" => {
                // `block below player` is the older block expression.
                if !matches!(
                    self.toks.get(self.pos),
                    Some(Tok::Num(_) | Tok::Var(_) | Tok::Sym("("))
                ) && !matches!(direction_at(self.toks, self.pos), Some((TextOp::Facing(..), _)))
                {
                    return Ok(None);
                }
                Ok(self.toward()?.map(|at| Expr::Blk(Box::new(BlockExpr::At(at)))))
            }
            "name" => Ok(self.inventory_name()),
            "inventory" => {
                if !self.sw_lit(0, "name") {
                    return Ok(None);
                }
                self.pos += 1;
                let found = self.inventory_name();
                if found.is_none() {
                    self.pos -= 1;
                }
                Ok(found)
            }
            _ => Ok(None),
        }
    }

    /// `{_gui}'s inventory name`, `player's current inventory's name`,
    /// `player's yaw`, with the position on `'s`.
    pub(crate) fn sw_possessive(&mut self, e: &Expr) -> Option<Expr> {
        let ty = e.ty(self.env);
        if ty == Ty::Player {
            let stat = |s| Expr::Ext(ExtFn::Stat(s), vec![e.clone()]);
            if self.sw_lit(1, "yaw") {
                self.pos += 2;
                return Some(stat(PStat::Yaw));
            }
            if self.sw_lit(1, "pitch") {
                self.pos += 2;
                return Some(stat(PStat::Pitch));
            }
            let current = self.sw_lit(1, "current");
            let n = 1 + usize::from(current);
            if self.sw_lit(n, "inventory") && self.sw_lit(n + 1, "'s") && self.sw_lit(n + 2, "name") {
                self.pos += n + 3;
                return Some(node(WorldExpr::PlayerInvName(e.clone(), current)));
            }
            // `player's max health`
            let n = 1 + usize::from(self.sw_lit(1, "the"));
            if (self.sw_lit(n, "max") || self.sw_lit(n, "maximum")) && self.sw_lit(n + 1, "health") {
                self.pos += n + 2;
                return Some(Expr::Prop(crate::expr::Prop::MaxHealth, Box::new(e.clone())));
            }
        }
        // `{_p}'s metadata "key"`, `player's metadata tag "key"`
        if matches!(ty, Ty::Player | Ty::Object | Ty::Location) && self.sw_lit(1, "metadata") {
            let n = 2 + usize::from(["value", "tag"].iter().any(|w| self.sw_lit(2, w)));
            if matches!(self.toks.get(self.pos + n), Some(Tok::Str(_) | Tok::Var(_))) {
                let save = self.pos;
                self.pos += n;
                if let Ok(key) = self.primary_base() {
                    let data = crate::expr_numbers_metadata::NumberFact::Data(
                        crate::expr_numbers_metadata::DataKind::Metadata,
                        Box::new(key),
                        Box::new(e.clone()),
                    );
                    return Some(Expr::NumbersMetadata(Box::new(data)));
                }
                self.pos = save;
            }
        }
        if ty == Ty::Player {
            return None;
        }
        if ty == crate::gaps::INV_TY || ty == crate::gui::GUI_TY {
            let n = if self.sw_lit(1, "inventory") { 2 } else { 1 };
            if self.sw_lit(n, "name") {
                self.pos += n + 1;
                return Some(node(WorldExpr::Title(e.clone())));
            }
        }
        None
    }
}

// ----------------------------------------------------------------- effects

/// `<axis> of <target>` or `<target>'s <axis>`.
fn coord_target<'t>(toks: &'t [Tok]) -> Option<(Axis, &'t [Tok])> {
    let toks = match toks {
        [t, rest @ ..] if t.is_lit("the") => rest,
        t => t,
    };
    match toks {
        [a, of, rest @ ..] if of.is_lit("of") => Some((axis_word(a)?, rest)),
        [rest @ .., s, a] if s.is_lit("'s") => Some((axis_word(a)?, rest)),
        _ => None,
    }
}

/// `set y-coord of {_loc} to 5`, `add 1 to player's yaw`.
pub(crate) fn parse_effect(toks: &[Tok], env: &Env) -> Result<Option<Effect>, String> {
    let Some(first) = toks.first() else {
        return Ok(None);
    };
    let body = toks.get(1..).unwrap_or_default();
    let split = |w: &str| body.iter().rposition(|t| t.is_lit(w));
    let (change, target, value) = if first.is_lit("set") {
        let Some(at) = body.iter().position(|t| t.is_lit("to")) else {
            return Ok(None);
        };
        (Change::Set, body.get(..at), body.get(at + 1..))
    } else if first.is_lit("add") {
        let Some(at) = split("to") else {
            return Ok(None);
        };
        (Change::Add, body.get(at + 1..), body.get(..at))
    } else if first.is_lit("remove") || first.is_lit("subtract") {
        let Some(at) = split("from") else {
            return Ok(None);
        };
        (Change::Remove, body.get(at + 1..), body.get(..at))
    } else {
        return Ok(None);
    };
    let (Some(target), Some(value)) = (target, value) else {
        return Ok(None);
    };
    let Some((axis, target)) = coord_target(target) else {
        return Ok(None);
    };
    let Ok(value) = parse_expr(value, env) else {
        return Ok(None);
    };
    if let [Tok::Var(raw)] = target {
        let var = parse_varref(raw, env)?;
        if var.list {
            return Ok(None);
        }
        let new = node(WorldExpr::Coord(Expr::Var(var.clone()), axis, change, value));
        return Ok(Some(Effect::Set(var, new)));
    }
    let Ok(who) = parse_expr(target, env) else {
        return Ok(None);
    };
    if who.ty(env) != Ty::Player {
        return Ok(None);
    }
    // A player moves to the changed place.
    let at = Expr::Prop(crate::expr::Prop::Location, Box::new(who.clone()));
    let new = node(WorldExpr::Coord(at, axis, change, value));
    Ok(Some(Effect::TeleportTo(who, new)))
}

// -------------------------------------------------------------------- run

fn apply(at: f64, change: Change, v: f64) -> f64 {
    match change {
        Change::Set => v,
        Change::Add => at + v,
        Change::Remove => at - v,
    }
}

impl Engine {
    #[inline(never)]
    pub(crate) fn sw_expr(
        &mut self,
        e: &WorldExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match e {
            WorldExpr::Coord(loc, axis, change, value) => {
                // The player whose place this is: their view is the default angle.
                let player = match loc {
                    Expr::Prop(crate::expr::Prop::Location, p) => {
                        let v = self.eval(p, ex, host)?;
                        online(&v, &mut ex.seen, host)
                    }
                    _ => None,
                };
                let v = self.eval(loc, ex, host)?;
                let n = self.num(value, ex, host)?;
                let Value::Location {
                    mut x,
                    mut y,
                    mut z,
                    world,
                    mut rot,
                } = v
                else {
                    return Ok(v);
                };
                if !n.is_finite() {
                    return Err(format!("{n} is not a coordinate"));
                }
                if let Some(p) = &player {
                    let yaw = host.pstat(p, PStat::Yaw).unwrap_or(0.0);
                    let pitch = host.pstat(p, PStat::Pitch).unwrap_or(0.0);
                    rot = Some((yaw as f32, pitch as f32));
                }
                match axis {
                    Axis::X => x = apply(x, *change, n),
                    Axis::Y => y = apply(y, *change, n),
                    Axis::Z => z = apply(z, *change, n),
                    Axis::Yaw | Axis::Pitch => {
                        let (mut yaw, mut pitch) = rot.unwrap_or((0.0, 0.0));
                        if *axis == Axis::Yaw {
                            yaw = apply(f64::from(yaw), *change, n) as f32;
                        } else {
                            pitch = apply(f64::from(pitch), *change, n).clamp(-90.0, 90.0) as f32;
                        }
                        rot = Some((yaw, pitch));
                    }
                }
                Value::Location { x, y, z, world, rot }
            }
            WorldExpr::Title(inv) => match self.eval(inv, ex, host)? {
                Value::Inventory(v) => Value::Text(v.title),
                Value::Gui(id) => self.gui_title(id).map_or(Value::None, Value::Text),
                _ => Value::None,
            },
            WorldExpr::PlayerInvName(who, current) => {
                let v = self.eval(who, ex, host)?;
                let Some(p) = online(&v, &mut ex.seen, host) else {
                    return Ok(Value::None);
                };
                // Skript's titles for the player's own screens.
                let title = if *current {
                    host.menu_title(&p).unwrap_or_else(|| "Crafting".into())
                } else {
                    "Inventory".into()
                };
                Value::Text(title)
            }
        })
    }
}
