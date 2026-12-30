//! Item components Carve has no syntax for (a shulker box's contents, custom
//! data, a book's pages, ...). An item value keeps them as they are, so an item
//! that goes through a script comes out whole. In `ItemMeta::comps` their name
//! starts with `#` and their value is hex.

/// The kept components, by their Minecraft name.
pub const KEPT: [&str; 32] = [
    "custom_data",
    "container",
    "bundle_contents",
    "written_book_content",
    "writable_book_content",
    "stored_enchantments",
    "charged_projectiles",
    "attribute_modifiers",
    "fireworks",
    "firework_explosion",
    "trim",
    "block_entity_data",
    "entity_data",
    "bucket_entity_data",
    "block_state",
    "bees",
    "container_loot",
    "lock",
    "map_id",
    "map_decorations",
    "lodestone_tracker",
    "suspicious_stew_effects",
    "instrument",
    "pot_decorations",
    "base_color",
    "note_block_sound",
    "ominous_bottle_amplifier",
    "repair_cost",
    "item_name",
    "max_stack_size",
    "food",
    "consumable",
];

/// The entry of a component's bytes in `ItemMeta::comps`.
pub fn entry(name: &str, bytes: &[u8]) -> (String, String) {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        for d in [b >> 4, b & 15] {
            hex.push(char::from_digit(u32::from(d), 16).unwrap_or('0'));
        }
    }
    (format!("#{name}"), hex)
}

/// The component name of a kept entry's key.
pub fn name(key: &str) -> Option<&str> {
    key.strip_prefix('#')
}

/// The bytes of a kept entry's value.
pub fn bytes(hex: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16).and_then(|d| u8::try_from(d).ok());
    let raw = hex.as_bytes();
    if !raw.len().is_multiple_of(2) {
        return None;
    }
    raw.chunks_exact(2)
        .map(|p| match p {
            [a, b] => Some(digit(*a)? << 4 | digit(*b)?),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_components_round_trip() {
        let (k, v) = entry("container", &[0, 1, 0xab, 255]);
        assert_eq!((k.as_str(), v.as_str()), ("#container", "0001abff"));
        assert_eq!(name(&k), Some("container"));
        assert_eq!(name("container"), None);
        assert_eq!(bytes(&v), Some(vec![0, 1, 0xab, 255]));
        assert_eq!(bytes("0"), None);
        assert_eq!(bytes("zz"), None);
        assert_eq!(bytes("é"), None);
    }
}
