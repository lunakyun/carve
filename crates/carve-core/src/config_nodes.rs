//! Skript's config nodes, over Carve's own `config.sk` only: `the skript
//! config`, `node "x" of`, `nodes of` and `<type> value of`. The file is flat,
//! so the root node holds one node per setting and there are no sections.

use crate::engine::{Engine, Exec};
use crate::expr::{Expr, P, Ty};
use crate::host::Host;
use crate::lexer::Tok;
use crate::potions_particles_queues::Obj;
use crate::vals::VExpr;
use crate::value::Value;

/// The settings of the file as `name`, `value` pairs, in file order.
pub fn settings(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once(':')?;
            let value = value.split(" #").next().unwrap_or_default().trim();
            let value = value.trim_matches(['"', '\'']);
            Some((key.trim().to_string(), value.to_string()))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Empty for the root.
    pub name: String,
    /// `None` for the root, which holds the others.
    pub value: Option<String>,
    pub children: Vec<Node>,
}

impl Node {
    fn root(settings: &[(String, String)]) -> Node {
        let children = settings
            .iter()
            .map(|(name, value)| Node {
                name: name.clone(),
                value: Some(value.clone()),
                children: Vec::new(),
            })
            .collect();
        Node {
            name: String::new(),
            value: None,
            children,
        }
    }

    /// The last line wins, as it does for the settings themselves.
    fn child(&self, name: &str) -> Option<&Node> {
        let name = name.trim();
        self.children
            .iter()
            .rev()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn push_to(&self, out: &mut String) {
        out.push_str(if self.name.is_empty() {
            "config"
        } else {
            &self.name
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Number,
    Integer,
    Boolean,
}

impl Kind {
    fn of(word: &str) -> Option<Kind> {
        Some(match word {
            "text" | "string" => Kind::Text,
            "number" => Kind::Number,
            "integer" => Kind::Integer,
            "boolean" => Kind::Boolean,
            _ => return None,
        })
    }

    /// The setting as this type, when it is one.
    fn read(self, text: &str) -> Value {
        match self {
            Kind::Text => Some(Value::Text(text.to_string())),
            Kind::Number => text.parse().ok().filter(|n: &f64| n.is_finite()).map(Value::Num),
            Kind::Integer => text.parse::<i64>().ok().map(|n| Value::Num(n as f64)),
            Kind::Boolean => match text.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Some(Value::Bool(true)),
                "false" | "no" | "off" => Some(Value::Bool(false)),
                _ => None,
            },
        }
        .unwrap_or(Value::None)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeExpr {
    Config,
    /// `node "name" of x`
    Child(Expr, Expr),
    Nodes(Expr),
    /// `<type> value[s] [at "path"] of x`
    Value {
        kind: Kind,
        plural: bool,
        path: Option<Expr>,
        of: Expr,
    },
}

impl NodeExpr {
    pub fn ty(&self) -> Ty {
        match self {
            NodeExpr::Nodes(_) | NodeExpr::Value { plural: true, .. } => Ty::List,
            NodeExpr::Value { kind, .. } => match kind {
                Kind::Text => Ty::Text,
                Kind::Number | Kind::Integer => Ty::Number,
                Kind::Boolean => Ty::Boolean,
            },
            _ => Ty::Object,
        }
    }
}

fn expr(n: NodeExpr) -> Expr {
    Expr::Vals(Box::new(VExpr::Node(Box::new(n))))
}

impl P<'_> {
    fn nword(&self, at: usize, w: &str) -> bool {
        self.toks.get(at).is_some_and(|t| t.is_lit(w))
    }

    /// Called with the head word read. `Ok(None)`: not one of ours.
    pub(crate) fn node_head(&mut self, lw: &str) -> Result<Option<Expr>, String> {
        match lw {
            "config" if !matches!(self.peek(), Some(Tok::Sym("("))) => {
                return Ok(Some(expr(NodeExpr::Config)));
            }
            "skript" if self.nword(self.pos, "config") => {
                self.pos += 1;
                return Ok(Some(expr(NodeExpr::Config)));
            }
            "nodes" if self.nword(self.pos, "of") || self.nword(self.pos, "in") => {
                self.pos += 1;
                let of = self.primary()?;
                return Ok(Some(expr(NodeExpr::Nodes(of))));
            }
            "node" if matches!(self.peek(), Some(Tok::Str(_))) => {
                let name = self.primary()?;
                if self.nword(self.pos, "of") || self.nword(self.pos, "in") {
                    self.pos += 1;
                    let of = self.primary()?;
                    return Ok(Some(expr(NodeExpr::Child(name, of))));
                }
                return Err("expected 'of' or 'in' after the node's name".into());
            }
            _ => {}
        }
        let Some(kind) = Kind::of(lw) else {
            return Ok(None);
        };
        let plural = self.nword(self.pos, "values");
        if !plural && !self.nword(self.pos, "value") {
            return Ok(None);
        }
        let start = self.pos;
        self.pos += 1;
        if self.nword(self.pos, "of") {
            self.pos += 1;
            let of = self.primary()?;
            return Ok(Some(expr(NodeExpr::Value {
                kind,
                plural,
                path: None,
                of,
            })));
        }
        self.pos += usize::from(self.nword(self.pos, "at"));
        if matches!(self.peek(), Some(Tok::Str(_))) {
            let path = self.primary()?;
            if self.nword(self.pos, "from") || self.nword(self.pos, "in") {
                self.pos += 1;
                let of = self.primary()?;
                return Ok(Some(expr(NodeExpr::Value {
                    kind,
                    plural,
                    path: Some(path),
                    of,
                })));
            }
        }
        self.pos = start;
        Ok(None)
    }

    /// `x's node "name"`, `x's nodes`, `x's <type> value`. `true`: consumed.
    pub(crate) fn node_post(&mut self, e: &mut Expr) -> Result<bool, String> {
        let at = self.pos + 1;
        if self.nword(at, "nodes") {
            self.pos = at + 1;
            *e = expr(NodeExpr::Nodes(e.clone()));
            return Ok(true);
        }
        if self.nword(at, "node")
            && let Some(Tok::Str(name)) = self.toks.get(at + 1)
        {
            // The string alone: a `'s` after it belongs to the node.
            let name = Expr::Text(crate::expr::parse_template(name, self.env)?);
            self.pos = at + 2;
            *e = expr(NodeExpr::Child(name, e.clone()));
            return Ok(true);
        }
        let kind = self.toks.get(at).and_then(|t| {
            ["text", "string", "number", "integer", "boolean"]
                .into_iter()
                .find(|w| t.is_lit(w))
                .and_then(Kind::of)
        });
        if let Some(kind) = kind {
            let plural = self.nword(at + 1, "values");
            if plural || self.nword(at + 1, "value") {
                self.pos = at + 2;
                *e = expr(NodeExpr::Value {
                    kind,
                    plural,
                    path: None,
                    of: e.clone(),
                });
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn nodes_in(v: &Value) -> Vec<&Node> {
    match v {
        Value::Obj(o) => match &**o {
            Obj::Node(n) => vec![n],
            _ => Vec::new(),
        },
        Value::List(l) => l.iter().flat_map(nodes_in).collect(),
        _ => Vec::new(),
    }
}

fn value(n: Node) -> Value {
    Value::Obj(Box::new(Obj::Node(Box::new(n))))
}

impl Engine {
    pub(crate) fn node_eval(
        &mut self,
        n: &NodeExpr,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        Ok(match n {
            NodeExpr::Config => value(Node::root(&self.config_nodes)),
            NodeExpr::Child(name, of) => {
                let name = self.eval(name, ex, host)?.to_string();
                let of = self.eval(of, ex, host)?;
                nodes_in(&of)
                    .first()
                    .and_then(|o| o.child(&name))
                    .map_or(Value::None, |c| value(c.clone()))
            }
            NodeExpr::Nodes(of) => {
                let of = self.eval(of, ex, host)?;
                Value::List(
                    nodes_in(&of)
                        .iter()
                        .flat_map(|o| o.children.iter().cloned().map(value))
                        .collect(),
                )
            }
            NodeExpr::Value {
                kind,
                plural,
                path,
                of,
            } => {
                let path = match path {
                    Some(p) => Some(self.eval(p, ex, host)?.to_string()),
                    None => None,
                };
                let of = self.eval(of, ex, host)?;
                let mut found = nodes_in(&of).into_iter().filter_map(|o| {
                    let node = match &path {
                        Some(p) => o.child(p)?,
                        None => o,
                    };
                    let v = kind.read(node.value.as_deref()?);
                    (v != Value::None).then_some(v)
                });
                if *plural {
                    Value::List(found.collect())
                } else {
                    found.next().unwrap_or(Value::None)
                }
            }
        })
    }
}
