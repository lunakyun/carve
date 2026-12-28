//! Host side of `carve_core::live_props`: speeds, flight mode and no damage
//! ticks. A change that can't be made is reported with the script line.

use carve_core::live_props::Lp;
use carve_core::{EntityRef, Value};
use pumpkin_plugin_api::display::{BillboardMode, DisplayEntity, ItemDisplayEntity};
use pumpkin_plugin_api::uuid;
use pumpkin_plugin_api::world::{CatData, CreeperData, MobData, SlimeData, WolfData};
use pumpkin_plugin_api::{Attribute, EntityDisplayExt, Player};

use super::{WasmHost, defer};

impl WasmHost<'_> {
    fn live_player(&mut self, r: &EntityRef) -> Option<&Player> {
        self.get_by_uuid(&r.uuid)
    }

    #[cold]
    pub(super) fn live_get(&mut self, r: &EntityRef, lp: Lp) -> Option<Value> {
        match lp {
            // The server counts speeds at half of Skript's scale.
            Lp::WalkSpeed => Some(Value::Num(speed(self.live_player(r)?.get_abilities().walk_speed))),
            Lp::FlySpeed => Some(Value::Num(speed(self.live_player(r)?.get_abilities().fly_speed))),
            Lp::FlightMode => Some(Value::Bool(self.live_player(r)?.get_abilities().allow_flying)),
            Lp::NoDamageTicks => {
                let l = self.find_entity(&r.uuid)?.as_living()?;
                Some(Value::Num(f64::from(l.get_no_damage_ticks())))
            }
            Lp::NoDamageTime => {
                let l = self.find_entity(&r.uuid)?.as_living()?;
                Some(ticks(l.get_no_damage_ticks()))
            }
            _ => self.entity_get(r, lp),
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
            (Lp::WalkSpeed | Lp::FlySpeed | Lp::FlightMode, _)
            | (Lp::NoDamageTicks | Lp::NoDamageTime, _) => return None,
            _ => return self.entity_apply(r, lp, v),
        }
        Some(())
    }

    fn entity_get(&mut self, r: &EntityRef, lp: Lp) -> Option<Value> {
        let e = self.find_entity(&r.uuid)?;
        Some(match lp {
            Lp::Age => Value::Num(f64::from(e.as_living()?.get_age())),
            Lp::SlimeSize => match e.as_mob()?.get_mob_data() {
                MobData::Slime(d) => Value::Num(f64::from(d.size)),
                _ => return None,
            },
            Lp::Charged => match e.as_mob()?.get_mob_data() {
                MobData::Creeper(d) => Value::Bool(d.is_powered),
                _ => return None,
            },
            Lp::Owner => {
                let owner = match e.as_mob()?.get_mob_data() {
                    MobData::Wolf(d) => d.owner,
                    MobData::Cat(d) => d.owner,
                    _ => None,
                }?;
                let id = uuid::to_string(owner);
                match self.get_by_uuid(&id) {
                    Some(p) => Value::Player(super::player_ref(p)),
                    None => Value::Text(id),
                }
            }
            Lp::PickupDelay => ticks(e.get_pickup_delay()? as i32),
            Lp::ItemInside => {
                let stack = match ItemDisplayEntity::from_entity(&e) {
                    Some(d) => d.get_item()?,
                    None => e.get_item_stack()?,
                };
                crate::gaps::value_of(&stack)
            }
            _ => return display_get(&e.as_display()?, lp),
        })
    }

    fn entity_apply(&mut self, r: &EntityRef, lp: Lp, v: &Value) -> Option<()> {
        // Looked up first: resolving a name borrows the host.
        let owner = match (lp, v) {
            (Lp::Owner, Value::Player(p)) => Some(uuid::parse(&p.uuid)?),
            (Lp::Owner, Value::Entity(o)) => Some(uuid::parse(&o.uuid)?),
            (Lp::Owner, Value::Text(t)) => Some(match uuid::parse(t) {
                Some(id) => id,
                None => {
                    let id = self.server.get_player_by_name(t)?.get_id();
                    id
                }
            }),
            _ => None,
        };
        let e = self.find_entity(&r.uuid)?;
        match (lp, v) {
            (Lp::Age, Value::Num(n)) => e.as_living()?.set_age(*n as i32),
            (Lp::SlimeSize, Value::Num(n)) => {
                let mob = e.as_mob()?;
                let MobData::Slime(_) = mob.get_mob_data() else {
                    return None;
                };
                let size = *n as i32;
                mob.set_mob_data(MobData::Slime(SlimeData { size }))
                    .then_some(())?;
            }
            (Lp::Charged, Value::Bool(on)) => {
                let mob = e.as_mob()?;
                let MobData::Creeper(d) = mob.get_mob_data() else {
                    return None;
                };
                let data = CreeperData { is_powered: *on, ..d };
                mob.set_mob_data(MobData::Creeper(data)).then_some(())?;
            }
            (Lp::Owner, _) => {
                let mob = e.as_mob()?;
                let data = match mob.get_mob_data() {
                    MobData::Wolf(d) => MobData::Wolf(WolfData {
                        is_tamed: owner.is_some(),
                        owner,
                        ..d
                    }),
                    MobData::Cat(d) => MobData::Cat(CatData {
                        is_tamed: owner.is_some(),
                        owner,
                        ..d
                    }),
                    _ => return None,
                };
                mob.set_mob_data(data).then_some(())?;
            }
            (Lp::PickupDelay, Value::Timespan { millis }) => {
                let t = u8::try_from(millis / 50).unwrap_or(u8::MAX);
                e.set_pickup_delay(t).then_some(())?;
            }
            (Lp::ItemInside, _) => {
                let stack = crate::gaps::stack_of(v)?;
                if let Some(d) = ItemDisplayEntity::from_entity(&e) {
                    d.set_item(Some(stack));
                } else {
                    e.get_item_stack()?;
                    defer(move || async move {
                        e.set_item_stack(stack).await;
                    });
                }
            }
            _ => return display_apply(&e.as_display()?, lp, v),
        }
        Some(())
    }
}

fn ticks(n: i32) -> Value {
    Value::Timespan {
        millis: i64::from(n) * 50,
    }
}

fn display_get(d: &DisplayEntity, lp: Lp) -> Option<Value> {
    // Packed light: block in bits 4..8, sky in bits 20..24, -1 for none.
    let light = |shift: u32| {
        let p = d.get_brightness();
        Value::Num(if p < 0 { -1.0 } else { f64::from((p >> shift) & 15) })
    };
    let num = |n: f32| Value::Num((f64::from(n) * 1.0e5).round() / 1.0e5);
    Some(match lp {
        Lp::Billboard => Value::Text(
            match d.get_billboard() {
                BillboardMode::Fixed => "fixed",
                BillboardMode::Vertical => "vertical",
                BillboardMode::Horizontal => "horizontal",
                BillboardMode::Center => "center",
            }
            .into(),
        ),
        Lp::GlowColor => match d.get_glow_color_override() {
            -1 => return None,
            c => Value::Text(format!("#{:06x}", c & 0x00ff_ffff)),
        },
        Lp::ViewRange => num(d.get_view_range()),
        Lp::ShadowRadius => num(d.get_shadow_radius()),
        Lp::ShadowStrength => num(d.get_shadow_strength()),
        Lp::InterpolationDelay => ticks(d.get_interpolation_start()),
        Lp::InterpolationDuration => ticks(d.get_interpolation_duration()),
        Lp::TeleportDuration => ticks(d.get_teleport_duration()),
        Lp::Brightness | Lp::BlockLight => light(4),
        Lp::SkyLight => light(20),
        Lp::Translation => {
            let t = d.get_transformation().translation;
            Value::Vector {
                x: f64::from(t.x),
                y: f64::from(t.y),
                z: f64::from(t.z),
            }
        }
        _ => return None,
    })
}

fn display_apply(d: &DisplayEntity, lp: Lp, v: &Value) -> Option<()> {
    match (lp, v) {
        (Lp::Billboard, Value::Text(mode)) => d.set_billboard(match mode.as_str() {
            "vertical" => BillboardMode::Vertical,
            "horizontal" => BillboardMode::Horizontal,
            "center" => BillboardMode::Center,
            _ => BillboardMode::Fixed,
        }),
        (Lp::GlowColor, Value::Num(n)) => d.set_glow_color_override(*n as i32),
        (Lp::ViewRange, Value::Num(n)) => d.set_view_range(*n as f32),
        (Lp::ShadowRadius, Value::Num(n)) => d.set_shadow_radius(*n as f32),
        (Lp::ShadowStrength, Value::Num(n)) => d.set_shadow_strength(*n as f32),
        (Lp::InterpolationDelay, Value::Timespan { millis }) => {
            d.set_interpolation_start((millis / 50) as i32);
        }
        (Lp::InterpolationDuration, Value::Timespan { millis }) => {
            d.set_interpolation_duration((millis / 50) as i32);
        }
        (Lp::TeleportDuration, Value::Timespan { millis }) => {
            d.set_teleport_duration((millis / 50) as i32);
        }
        (Lp::Brightness | Lp::BlockLight | Lp::SkyLight, Value::Num(n)) => {
            let n = *n as i32;
            let packed = if n < 0 {
                -1
            } else {
                // One half can't stay unset, so a new override gives both the value.
                let old = d.get_brightness();
                let (mut block, mut sky) = if old < 0 {
                    (n, n)
                } else {
                    ((old >> 4) & 15, (old >> 20) & 15)
                };
                if lp != Lp::SkyLight {
                    block = n;
                }
                if lp != Lp::BlockLight {
                    sky = n;
                }
                (block << 4) | (sky << 20)
            };
            d.set_brightness(packed);
        }
        (Lp::Translation, Value::Vector { x, y, z }) => {
            let mut t = d.get_transformation();
            t.translation.x = *x as f32;
            t.translation.y = *y as f32;
            t.translation.z = *z as f32;
            d.set_transformation(t);
        }
        _ => return None,
    }
    Some(())
}

/// Server speed to Skript's scale, without `f32` noise (0.1 -> 0.2).
fn speed(server: f32) -> f64 {
    (f64::from(server) * 2.0 * 1.0e5).round() / 1.0e5
}
