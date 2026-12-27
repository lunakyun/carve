//! Host side of `carve_core::live_props`: speeds, flight mode and no damage
//! ticks. A change that can't be made is reported with the script line.

use carve_core::live_props::Lp;
use carve_core::{EntityRef, Value};
use pumpkin_plugin_api::{Attribute, Player};

use super::WasmHost;

impl WasmHost<'_> {
    fn live_player(&mut self, r: &EntityRef) -> Option<&Player> {
        self.get_by_uuid(&r.uuid)
    }

    #[cold]
    pub(super) fn live_get(&mut self, r: &EntityRef, lp: Lp) -> Option<Value> {
        match lp {
            // The server counts speeds at half of Skript's scale.
            Lp::WalkSpeed => Some(Value::Num(speed(
                self.live_player(r)?.get_abilities().walk_speed,
            ))),
            Lp::FlySpeed => Some(Value::Num(speed(
                self.live_player(r)?.get_abilities().fly_speed,
            ))),
            Lp::FlightMode => Some(Value::Bool(
                self.live_player(r)?.get_abilities().allow_flying,
            )),
            Lp::NoDamageTicks => {
                let l = self.find_entity(&r.uuid)?.as_living()?;
                Some(Value::Num(f64::from(l.get_no_damage_ticks())))
            }
            Lp::NoDamageTime => {
                let l = self.find_entity(&r.uuid)?.as_living()?;
                Some(Value::Timespan {
                    millis: i64::from(l.get_no_damage_ticks()) * 50,
                })
            }
        }
    }

    #[cold]
    pub(super) fn live_set(&mut self, r: &EntityRef, lp: Lp, v: &Value) -> bool {
        let done = self.live_apply(r, lp, v).is_some();
        if !done {
            self.fail(&format!(
                "can't change the {} of that {} (gone, or it has none)",
                lp.name(),
                r.kind.replace('_', " ")
            ));
        }
        done
    }

    fn live_apply(&mut self, r: &EntityRef, lp: Lp, v: &Value) -> Option<()> {
        match (lp, v) {
            (Lp::WalkSpeed, Value::Num(n)) => {
                let p = self.live_player(r)?;
                let speed = *n / 2.0;
                // The abilities value only changes the view; the attribute moves the player.
                p.set_walk_speed(speed as f32);
                p.as_entity()
                    .as_living()?
                    .set_attribute_base(Attribute::MovementSpeed, speed);
            }
            (Lp::FlySpeed, Value::Num(n)) => {
                self.live_player(r)?.set_fly_speed((*n / 2.0) as f32);
            }
            (Lp::FlightMode, Value::Bool(on)) => {
                let p = self.live_player(r)?;
                p.set_allow_flight(*on);
                if !on {
                    p.set_flying(false);
                }
            }
            (Lp::NoDamageTicks, Value::Num(n)) => {
                self.find_entity(&r.uuid)?
                    .as_living()?
                    .set_no_damage_ticks(*n as i32);
            }
            (Lp::NoDamageTime, Value::Timespan { millis }) => {
                self.find_entity(&r.uuid)?
                    .as_living()?
                    .set_no_damage_ticks((*millis / 50) as i32);
            }
            _ => return None,
        }
        Some(())
    }
}

/// Server speed to Skript's scale, without `f32` noise (0.1 -> 0.2).
fn speed(server: f32) -> f64 {
    (f64::from(server) * 2.0 * 1.0e5).round() / 1.0e5
}
