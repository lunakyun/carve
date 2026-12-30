//! Skript's `<type>s within {list::*}` and `{list::*} transformed using [..]`.

use crate::engine::{Engine, Exec};
use crate::expr::{Expr, P, Ty, parse_expr, parse_varref};
use crate::host::Host;
use crate::lexer::Tok;
use crate::list_ops::INPUT_KEY;
use crate::vals::VExpr;
use crate::value::Value;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wanted {
    Any,
    Text,
    Number,
    Integer,
    Boolean,
    Player,
    Entity,
    Item,
    Block,
    Location,
    World,
    Date,
    Timespan,
    Vector,
    /// A type of `named_types`: colours, chunks, inventories, game modes, ...
    Named(u8),
}

impl Wanted {
    fn of(word: &str) -> Option<(Wanted, bool)> {
        Some(match word {
            "value" => (Wanted::Any, false),
            "values" => (Wanted::Any, true),
            "text" | "string" => (Wanted::Text, false),
            "texts" | "strings" => (Wanted::Text, true),
            "number" => (Wanted::Number, false),
            "numbers" => (Wanted::Number, true),
            "integer" => (Wanted::Integer, false),
            "integers" => (Wanted::Integer, true),
            "boolean" => (Wanted::Boolean, false),
            "booleans" => (Wanted::Boolean, true),
            "player" => (Wanted::Player, false),
            "players" => (Wanted::Player, true),
            "entity" => (Wanted::Entity, false),
            "entities" => (Wanted::Entity, true),
            "item" | "itemtype" | "itemstack" => (Wanted::Item, false),
            "items" | "itemtypes" | "itemstacks" => (Wanted::Item, true),
            "block" => (Wanted::Block, false),
            "blocks" => (Wanted::Block, true),
            "location" => (Wanted::Location, false),
            "locations" => (Wanted::Location, true),
            "world" => (Wanted::World, false),
            "worlds" => (Wanted::World, true),
            "date" => (Wanted::Date, false),
            "dates" => (Wanted::Date, true),
            "timespan" => (Wanted::Timespan, false),
            "timespans" => (Wanted::Timespan, true),
            "vector" => (Wanted::Vector, false),
            "vectors" => (Wanted::Vector, true),
            _ => return None,
        })
    }

    /// A type of one or two words at `toks[at]`, and how many words it has.
    fn at(toks: &[Tok], at: usize) -> Option<(Wanted, bool, usize)> {
        let Some(Tok::Word(w)) = toks.get(at) else {
            return None;
        };
        if let Some((wanted, plural)) = Wanted::of(&w.to_ascii_lowercase()) {
            return Some((wanted, plural, 1));
        }
        let (ty, n) = crate::named_types::type_at(toks, at)?;
        match ty {
            Ty::T1(id) => Some((Wanted::Named(id), false, n)),
            // The plural of a named type.
            Ty::List => {
                let words: Vec<&str> = toks
                    .get(at..at + n)?
                    .iter()
                    .filter_map(|t| match t {
                        Tok::Word(w) => Some(w.as_str()),
                        _ => None,
                    })
                    .collect();
                let name = words.join(" ");
                let one = name.strip_suffix("ies").map(|s| format!("{s}y"));
                [Some(name.strip_suffix('s')?.to_string()), one]
                    .into_iter()
                    .flatten()
                    .find_map(|n| match crate::named_types::ty_from_name(&n)? {
                        Ty::T1(id) => Some(id),
                        _ => None,
                    })
                    .map(|id| (Wanted::Named(id), true, n))
            }
            _ => None,
        }
    }

    fn takes(self, v: &Value) -> bool {
        match (self, v) {
            (_, Value::None) => false,
            (Wanted::Any, _) => true,
            (Wanted::Text, Value::Text(_)) => true,
            (Wanted::Number, Value::Num(_)) => true,
            (Wanted::Integer, Value::Num(n)) => n.fract() == 0.0,
            (Wanted::Boolean, Value::Bool(_)) => true,
            (Wanted::Player, Value::Player(_)) => true,
            (Wanted::Entity, Value::Player(_) | Value::Entity(_)) => true,
            (Wanted::Item, Value::Item { .. }) => true,
            (Wanted::Block, Value::Location { block, .. }) => *block,
            (Wanted::Location, Value::Location { block, .. }) => !*block,
            (Wanted::World, Value::World(_)) => true,
            (Wanted::Date, Value::Date(_)) => true,
            (Wanted::Timespan, Value::Timespan { .. }) => true,
            (Wanted::Vector, Value::Vector { .. }) => true,
            (Wanted::Named(id), Value::Enum(e)) => e.ty == id,
            (Wanted::Named(id), v) => crate::named_types::ty_name(id) == crate::named_types::type_name(v),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ListExpr {
    Within {
        wanted: Wanted,
        plural: bool,
        of: Expr,
    },
    /// The list, and the expression each `input` goes through.
    Transformed(Expr, Expr),
}

impl ListExpr {
    pub fn ty(&self) -> Ty {
        match self {
            ListExpr::Within { plural: false, .. } => Ty::Object,
            _ => Ty::List,
        }
    }
}

fn expr(l: ListExpr) -> Expr {
    Expr::Vals(Box::new(VExpr::List(Box::new(l))))
}

impl P<'_> {
    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn within_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        let start = self.pos - 1;
        if lw == "the"
            && !self
                .toks
                .iter()
                .skip(self.pos)
                .take(4)
                .any(|t| t.is_lit("within"))
        {
            return Ok(None);
        }
        let Some((wanted, plural, n)) = Wanted::at(self.toks, start + usize::from(lw == "the")) else {
            return Ok(None);
        };
        let at = start + usize::from(lw == "the") + n;
        let next = self.toks.get(at);
        // `string input`: the input when it is one.
        if !plural && matches!(next, Some(Tok::Var(v)) if v.as_str() == INPUT_KEY)
            || !plural && next.is_some_and(|t| t.is_lit("input"))
        {
            self.pos = at;
            let of = Expr::Var(parse_varref(INPUT_KEY, self.env)?);
            self.pos += 1;
            return Ok(Some(expr(ListExpr::Within { wanted, plural, of })));
        }
        let list = matches!(self.toks.get(at + 1), Some(Tok::Var(v)) if v.ends_with("::*"));
        let var = matches!(self.toks.get(at + 1), Some(Tok::Var(_) | Tok::Sym("(")));
        // `items in {_inv}` are the items of an inventory.
        let within = next.is_some_and(|t| t.is_lit("within")) && var
            || next.is_some_and(|t| t.is_lit("in")) && plural && list && wanted != Wanted::Item;
        if !within {
            return Ok(None);
        }
        self.pos = at + 1;
        let of = self.primary()?;
        Ok(Some(expr(ListExpr::Within { wanted, plural, of })))
    }

    /// `x transformed using [..]`, also `mapped with (..)`. `true`: consumed.
    pub(crate) fn transform_post(&mut self, e: &mut Expr) -> Result<bool, String> {
        let word =
            |at: usize, a: &str, b: &str| self.toks.get(at).is_some_and(|t| t.is_lit(a) || t.is_lit(b));
        if !(word(self.pos, "transformed", "mapped") && word(self.pos + 1, "using", "with")) {
            return Ok(false);
        }
        let open = self.pos + 2;
        let (open_sym, close_sym) = match self.toks.get(open) {
            Some(Tok::Sym("[")) => ("[", "]"),
            Some(Tok::Sym("(")) => ("(", ")"),
            _ => return Err("put the expression in [ ] after 'transformed using'".into()),
        };
        let mut depth = 0usize;
        let close = self.toks.iter().enumerate().skip(open).find_map(|(i, t)| {
            if t.is_lit(open_sym) {
                depth += 1;
            } else if t.is_lit(close_sym) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            None
        });
        let Some(close) = close else {
            self.hit_end.set(true);
            return Err(format!("missing '{close_sym}'"));
        };
        let inner = crate::list_ops::input_toks(self.toks.get(open + 1..close).unwrap_or_default());
        let with = parse_expr(&inner, self.env)?;
        self.pos = close + 1;
        *e = expr(ListExpr::Transformed(e.clone(), with));
        Ok(true)
    }
}

fn items(v: Value) -> Vec<Value> {
    match v {
        Value::List(l) => l,
        Value::None => Vec::new(),
        v => vec![v],
    }
}

impl Engine {
    /// The values of a list variable, a list expression or one value.
    fn elements(&mut self, e: &Expr, ex: &mut Exec, host: &mut dyn Host) -> Result<Vec<Value>, String> {
        Ok(match e {
            Expr::Var(v) if v.list => self
                .list_items(v, ex, host)?
                .into_iter()
                .map(|(_, x)| x)
                .collect(),
            e => items(self.eval(e, ex, host)?),
        })
    }

    pub(crate) fn list_value_eval(
        &mut self,
        l: &ListExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match l {
            ListExpr::Within { wanted, plural, of } => {
                let all = self.elements(of, ex, host)?;
                let mut found = all.into_iter().filter(|v| wanted.takes(v));
                if *plural {
                    Value::List(found.collect())
                } else {
                    found.next().unwrap_or(Value::None)
                }
            }
            ListExpr::Transformed(of, with) => {
                let all: Vec<(Option<String>, Value)> = match of {
                    Expr::Var(v) if v.list => self
                        .list_items(v, ex, host)?
                        .into_iter()
                        .map(|(k, x)| (Some(k), x))
                        .collect(),
                    e => items(self.eval(e, ex, host)?)
                        .into_iter()
                        .map(|x| (None, x))
                        .collect(),
                };
                let saved = self.input_save(ex);
                let mut out = Vec::with_capacity(all.len());
                let mut failed = None;
                for (index, v) in all {
                    self.input_set(index.as_deref(), v, ex);
                    match self.eval(with, ex, host) {
                        Ok(v) => out.extend(items(v)),
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
                self.input_restore(saved, ex);
                if let Some(e) = failed {
                    return Err(e);
                }
                Value::List(out)
            }
        })
    }
}
