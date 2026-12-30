//! Skript's `<type>s within {list::*}` and `{list::*} transformed using [..]`.

use crate::engine::{Engine, Exec};
use crate::expr::{Expr, P, Ty, parse_expr};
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
            _ => return None,
        })
    }

    fn takes(self, v: &Value) -> bool {
        match (self, v) {
            (_, Value::None) => false,
            (Wanted::Any, _) => true,
            (Wanted::Text, Value::Text(_)) => true,
            (Wanted::Number, Value::Num(_)) => true,
            (Wanted::Integer, Value::Num(n)) => n.fract() == 0.0,
            (Wanted::Boolean, Value::Bool(_)) => true,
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
        let Some((wanted, plural)) = Wanted::of(lw) else {
            return Ok(None);
        };
        if !(self.toks.get(self.pos).is_some_and(|t| t.is_lit("within"))
            && matches!(self.toks.get(self.pos + 1), Some(Tok::Var(_))))
        {
            return Ok(None);
        }
        self.pos += 1;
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
        let inner: Vec<Tok> = self
            .toks
            .get(open + 1..close)
            .unwrap_or_default()
            .iter()
            .map(|t| match t {
                Tok::Word(w) if w.eq_ignore_ascii_case("input") => Tok::Var(INPUT_KEY.into()),
                t => t.clone(),
            })
            .collect();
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
                let all = self.elements(of, ex, host)?;
                let saved = ex.locals.get(INPUT_KEY).cloned();
                let mut out = Vec::with_capacity(all.len());
                let mut failed = None;
                for v in all {
                    ex.locals.set(INPUT_KEY, v);
                    match self.eval(with, ex, host) {
                        Ok(v) => out.extend(items(v)),
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
                ex.locals.set(INPUT_KEY, saved.unwrap_or(Value::None));
                if let Some(e) = failed {
                    return Err(e);
                }
                Value::List(out)
            }
        })
    }
}
