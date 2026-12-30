//! Blocks as values. A block value is a location flagged as a block: it keeps
//! the place and reads as the block that is there now, like Skript.
//! `block data of` is the snapshot.

use crate::engine::{Engine, Exec};
use crate::expr::Expr;
use crate::host::Host;
use crate::value::Value;

fn is_block(v: &Value) -> bool {
    matches!(v, Value::Location { block: true, .. })
}

/// Where the event's block is, as a block value.
pub(crate) fn event_block(ex: &Exec) -> Option<Value> {
    let (x, y, z, world) = ex.ctx.block_at.as_ref()?;
    Some(Value::Location {
        x: *x,
        y: *y,
        z: *z,
        world: world.clone(),
        rot: None,
        block: true,
    })
}

impl Engine {
    /// The block type of a block value, as an item. `None` for other values.
    pub(crate) fn block_item(&mut self, v: &Value, ex: &mut Exec, host: &mut dyn Host) -> Option<Value> {
        let Value::Location {
            x,
            y,
            z,
            world,
            block: true,
            ..
        } = v
        else {
            return None;
        };
        let at = self.block_pos(v, ex, host);
        let mut id = at.and_then(|p| host.block_type(&p));
        // In the block's own event, before the first wait, the world may not
        // have the block yet (`on place`).
        if !ex.waited
            && matches!(id.as_deref(), None | Some("air"))
            && let Some(b) = &ex.ctx.block
            && let Some((bx, by, bz, bw)) = &ex.ctx.block_at
            && (bx.floor(), by.floor(), bz.floor()) == (x.floor(), y.floor(), z.floor())
            && (bw == world || bw.is_none() || world.is_none())
        {
            id = Some(b.clone());
        }
        Some(id.map_or(Value::None, |id| Value::Item {
            id,
            count: 1,
            meta: None,
        }))
    }

    /// For what takes an item: a block gives the type it is now.
    pub(crate) fn as_item(&mut self, v: Value, ex: &mut Exec, host: &mut dyn Host) -> Value {
        self.block_item(&v, ex, host).unwrap_or(v)
    }

    /// In a comparison of a block with an item or a text, the block counts as
    /// its type. `event-block` beside another block counts as a block.
    pub(crate) fn block_pair(
        &mut self,
        ea: &Expr,
        a: &mut Value,
        eb: &Expr,
        b: &mut Value,
        ex: &mut Exec,
        host: &mut dyn Host,
    ) {
        if !is_block(a) && !is_block(b) {
            return;
        }
        for (e, v) in [(ea, &mut *a), (eb, &mut *b)] {
            if matches!(e, Expr::ClickedBlock)
                && let Some(at) = event_block(ex)
            {
                *v = at;
            }
        }
        if matches!(a, Value::Item { .. } | Value::Text(_))
            && let Some(item) = self.block_item(b, ex, host)
        {
            *b = item;
        } else if matches!(b, Value::Item { .. } | Value::Text(_))
            && let Some(item) = self.block_item(a, ex, host)
        {
            *a = item;
        }
    }

    /// The value as a message shows it: blocks as their type, also in lists.
    pub(crate) fn shown(&mut self, v: Value, ex: &mut Exec, host: &mut dyn Host) -> Value {
        match v {
            Value::List(mut items) => {
                for item in &mut items {
                    let old = std::mem::replace(item, Value::None);
                    *item = self.shown(old, ex, host);
                }
                Value::List(items)
            }
            v => self.as_item(v, ex, host),
        }
    }
}
