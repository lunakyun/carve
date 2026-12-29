//! Running `Expr::Ext` (see `expr_player_state.rs`). Kept out of the hot
//! `eval` match.

use super::{Engine, Exec, online};
use crate::expr::Expr;
use crate::expr_player_state::{ExtFn, IndexSel, PStat, apply, key_value, takes_player};
use crate::host::Host;
use crate::value::Value;

impl Engine {
    #[inline(never)]
    pub(super) fn eval_ext(
        &mut self,
        f: ExtFn,
        args: &[Expr],
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        if let ExtFn::IndexOf(sel) = f {
            return self.eval_index_of(sel, args, ex, host);
        }
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval(a, ex, host)?);
        }
        // `fall distance` also reads on mobs (mace scripts need it).
        if let (ExtFn::Stat(PStat::FallDistance), Some(Value::Entity(e))) = (f, vals.first()) {
            return Ok(host.entity_fall_distance(e, None).map_or(Value::None, Value::Num));
        }
        // Eyes and feet: entities as they are, players by name too.
        if matches!(f, ExtFn::HeadLocation | ExtFn::Head | ExtFn::FeetLocation)
            && !matches!(vals.first(), Some(Value::Entity(_)))
        {
            match vals.first().and_then(|v| online(v, &mut ex.seen, host)) {
                Some(p) => vals[0] = Value::Player(p),
                None => return Ok(Value::None),
            }
        }
        // Facing: of a player or mob, or the `facing` of a block.
        if matches!(f, ExtFn::Facing | ExtFn::HorizontalFacing) {
            let Some(of) = vals.first() else {
                return Ok(Value::None);
            };
            let rotation = match of {
                Value::Entity(e) => host.entity_rotation(e),
                v => match online(v, &mut ex.seen, host) {
                    Some(p) => Some((
                        host.pstat(&p, PStat::Yaw).unwrap_or(0.0),
                        host.pstat(&p, PStat::Pitch).unwrap_or(0.0),
                    )),
                    None => None,
                },
            };
            return Ok(match rotation {
                Some((yaw, pitch)) => {
                    let pitch = if f == ExtFn::Facing { pitch } else { 0.0 };
                    Value::Text(crate::expr_player_state::facing_word(yaw, pitch).to_string())
                }
                None => match self.as_location(of, ex, host) {
                    Some((x, y, z, world)) => {
                        host.recheck(crate::recheck::Call::BlockFacing((x, y, z, world.as_deref())))
                    }
                    None => Value::None,
                },
            });
        }
        if f == ExtFn::SafeLocation {
            self.charge(20)?;
        }
        if takes_player(f) {
            match vals.first().and_then(|v| online(v, &mut ex.seen, host)) {
                Some(p) => vals[0] = Value::Player(p),
                None => return Ok(Value::None),
            }
        }
        Ok(apply(f, &vals, host))
    }

    fn eval_index_of(
        &mut self,
        sel: IndexSel,
        args: &[Expr],
        ex: &mut Exec,
        host: &mut dyn Host,
    ) -> Result<Value, String> {
        let (Some(want), Some(Expr::Var(list))) = (args.first(), args.get(1)) else {
            return Ok(Value::None);
        };
        let want = self.eval(want, ex, host)?;
        let items = self.list_items(list, ex, host)?;
        let mut hits = items
            .iter()
            .filter(|(_, v)| v.loose_eq(&want))
            .map(|(k, _)| key_value(k));
        Ok(match sel {
            IndexSel::First => hits.next().unwrap_or(Value::None),
            IndexSel::Last => hits.next_back().unwrap_or(Value::None),
            IndexSel::All => Value::List(hits.collect()),
        })
    }
}
