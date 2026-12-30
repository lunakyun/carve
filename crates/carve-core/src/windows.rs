//! Windows Carve did not open (chests, furnaces, the player's own inventory,
//! ...), as inventory values.

/// A window that is not a Carve menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// `chest`, `ender chest`, `furnace`, `player`, ...
    pub kind: String,
    /// The default title. A block's custom name is not known to the plugin API.
    pub title: String,
    /// Slots of the window's own inventory (not the player's below it).
    pub size: u16,
    /// The block that holds the items, for windows of a block.
    pub holder: Option<(i32, i32, i32, Option<String>)>,
}

pub const PLAYER: &str = "player";

/// Kinds with their default title and size. A large chest has 54 slots.
const KINDS: &[(&str, &str, u16)] = &[
    (PLAYER, "Inventory", 41),
    ("chest", "Chest", 27),
    ("ender chest", "Ender Chest", 27),
    ("barrel", "Barrel", 27),
    ("shulker box", "Shulker Box", 27),
    ("hopper", "Item Hopper", 5),
    ("dispenser", "Dispenser", 9),
    ("dropper", "Dropper", 9),
    ("furnace", "Furnace", 3),
    ("blast furnace", "Blast Furnace", 3),
    ("smoker", "Smoker", 3),
    ("brewing stand", "Brewing Stand", 5),
    ("crafting", "Crafting", 10),
    ("crafter", "Crafter", 9),
    ("anvil", "Repair & Name", 3),
    ("beacon", "Beacon", 1),
    ("enchanting", "Enchant", 2),
    ("grindstone", "Repair & Disenchant", 3),
    ("loom", "Loom", 4),
    ("merchant", "Merchant", 3),
    ("smithing", "Upgrade Gear", 4),
    ("cartography", "Cartography Table", 3),
    ("stonecutter", "Stonecutter", 2),
    ("lectern", "Lectern", 1),
    ("jukebox", "Jukebox", 1),
];

impl Window {
    pub fn of(kind: &str, holder: Option<(i32, i32, i32, Option<String>)>) -> Window {
        let (title, size) = KINDS
            .iter()
            .find(|k| k.0 == kind)
            .map_or((kind, 0), |k| (k.1, k.2));
        Window {
            kind: kind.to_string(),
            title: title.to_string(),
            size,
            holder,
        }
    }

    pub fn is_player(&self) -> bool {
        self.kind == PLAYER
    }

    /// The kind's `inventory type` value: `chest`, `ender_chest`, ...
    pub fn type_id(kind: &str) -> String {
        match kind {
            "brewing stand" => "brewing".to_string(),
            k => k.replace(' ', "_"),
        }
    }

    /// The kind named by words such as `hopper` or `ender chest`.
    pub fn kind_named(words: &str) -> Option<&'static str> {
        KINDS.iter().map(|k| k.0).find(|k| *k == words)
    }
}
