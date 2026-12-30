//! The plugin side of `carve_core::acts`.

use carve_core::Value;
use carve_core::acts::SoundCall;
use carve_core::sounds::{self, SoundKind};

use super::WasmHost;
use super::effects_entity_commands::category;
use super::parity::varint;
use super::raw::Raw;

impl WasmHost<'_> {
    pub(super) fn act_sound(&mut self, c: &SoundCall<'_>) -> Option<Value> {
        if sounds::classify(c.sound) == SoundKind::Unknown {
            return None;
        }
        let source = category(c.category)?;
        let from = c.from.and_then(|v| self.thing_entity(v)).map(|e| e.get_id());
        let (volume, pitch) = sounds::clamp_levels(c.volume, c.pitch);
        let name = sounds::namespaced(c.sound);
        let player = self.own_player(c.to)?;
        if from.is_none() && c.seed.is_none() {
            match c.at {
                Some(at) => player.play_custom_sound_at(at, &name, source, volume, pitch),
                None => player.play_custom_sound(&name, source, volume, pitch),
            }
            return Some(Value::Bool(true));
        }
        // The API takes no sound by name here, the packets do: 0, the name and
        // no fixed range.
        let mut data = vec![0];
        varint(u32::try_from(name.len()).ok()?, &mut data);
        data.extend_from_slice(name.as_bytes());
        data.push(0);
        varint(source as u32, &mut data);
        let packet = match from {
            Some(id) => {
                varint(id, &mut data);
                Raw::SoundEntity
            }
            None => {
                let at = c.at.unwrap_or_else(|| player.get_position());
                for n in [at.0, at.1, at.2] {
                    data.extend_from_slice(&((n * 8.0) as i32).to_be_bytes());
                }
                Raw::Sound
            }
        };
        data.extend_from_slice(&volume.to_be_bytes());
        data.extend_from_slice(&pitch.to_be_bytes());
        // Any number will do: it only picks one of the sound's variants.
        let seed = c.seed.unwrap_or_else(|| {
            let (x, _, z) = c.at.unwrap_or_default();
            (x.to_bits() ^ z.to_bits().rotate_left(17) ^ self.server.get_tick_info().tick_count as u64) as i64
        });
        data.extend_from_slice(&seed.to_be_bytes());
        self.send_raw(player, packet, data).ok()?;
        Some(Value::Bool(true))
    }
}
