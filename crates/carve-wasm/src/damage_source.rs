//! The plugin side of damage sources: the one of a hit, and damage by type.

use carve_core::Value;
use carve_core::damage_source::DamageSrc;
use pumpkin_plugin_api::DamageType;
use pumpkin_plugin_api::deferred::defer;

use super::{State, WasmHost};

fn damage_type(kind: &str) -> DamageType {
    use DamageType as T;
    match kind {
        "arrow" => T::Arrow,
        "bad_respawn_point" => T::BadRespawnPoint,
        "cactus" => T::Cactus,
        "campfire" => T::Campfire,
        "cramming" => T::Cramming,
        "dragon_breath" => T::DragonBreath,
        "drown" => T::Drown,
        "dry_out" => T::DryOut,
        "ender_pearl" => T::EnderPearl,
        "explosion" => T::Explosion,
        "fall" => T::Fall,
        "falling_anvil" => T::FallingAnvil,
        "falling_block" => T::FallingBlock,
        "falling_stalactite" => T::FallingStalactite,
        "fireball" => T::Fireball,
        "fireworks" => T::Fireworks,
        "fly_into_wall" => T::FlyIntoWall,
        "freeze" => T::Freeze,
        "generic" => T::Generic,
        "generic_kill" => T::GenericKill,
        "hot_floor" => T::HotFloor,
        "in_fire" => T::InFire,
        "in_wall" => T::InWall,
        "indirect_magic" => T::IndirectMagic,
        "lava" => T::Lava,
        "lightning_bolt" => T::LightningBolt,
        "mace_smash" => T::MaceSmash,
        "magic" => T::Magic,
        "mob_attack" => T::MobAttack,
        "mob_attack_no_aggro" => T::MobAttackNoAggro,
        "mob_projectile" => T::MobProjectile,
        "on_fire" => T::OnFire,
        "out_of_world" => T::OutOfWorld,
        "outside_border" => T::OutsideBorder,
        "player_attack" => T::PlayerAttack,
        "player_explosion" => T::PlayerExplosion,
        "sonic_boom" => T::SonicBoom,
        "spear" => T::Spear,
        "spit" => T::Spit,
        "stalagmite" => T::Stalagmite,
        "starve" => T::Starve,
        "sting" => T::Sting,
        "sulfur_cube_hot" => T::SulfurCubeHot,
        "sweet_berry_bush" => T::SweetBerryBush,
        "thorns" => T::Thorns,
        "thrown" => T::Thrown,
        "trident" => T::Trident,
        "unattributed_fireball" => T::UnattributedFireball,
        "wind_charge" => T::WindCharge,
        "wither" => T::Wither,
        "wither_skull" => T::WitherSkull,
        _ => T::Generic,
    }
}

/// Hurt a player or a living entity with a damage type.
pub fn damage_with(host: &mut WasmHost, target: &Value, amount: f64, kind: &str) {
    let t = damage_type(kind);
    match target {
        Value::Player(p) => {
            if let Some(pl) = host.own_player(p) {
                defer(move || async move {
                    pl.damage(amount as f32, t).await;
                });
            }
        }
        Value::Entity(e) => {
            if let Some(living) = host.find_entity(&e.uuid).and_then(|e| e.as_living()) {
                defer(move || async move {
                    living.damage(amount as f32, t).await;
                });
            }
        }
        _ => {}
    }
}

impl State {
    fn hit_entity(&mut self, host: &mut WasmHost, id: i32) -> Value {
        match self.player_by_entity(host, id) {
            Some(p) => Value::Player(p),
            None => host.entity_by_id(id).map_or(Value::None, Value::Entity),
        }
    }

    /// The damage source of a hit: `causing` is the shooter or the attacker,
    /// `direct` what touched the victim.
    pub fn damage_source(
        &mut self,
        host: &mut WasmHost,
        kind: &str,
        causing: Option<i32>,
        direct: Option<i32>,
    ) -> Box<DamageSrc> {
        let mut s = DamageSrc::new(kind);
        if let Some(id) = causing {
            s.causing = self.hit_entity(host, id);
            if let Some(at) = host.location_of_id(id) {
                s.causing_at = Value::Location {
                    x: at.x,
                    y: at.y,
                    z: at.z,
                    world: at.world,
                    rot: None,
                    block: false,
                };
            }
        }
        if let Some(id) = direct {
            s.direct = self.hit_entity(host, id);
        }
        Box::new(s)
    }
}
