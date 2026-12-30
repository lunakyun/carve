//! Windows Carve did not open: which one each player has, and the items in
//! it. Contents are read from the block that holds them (both halves of a
//! large chest), the player's ender chest or the player's inventory, never
//! from "whatever is open now", so a stored `event-inventory` can't write
//! into another chest.

use std::cell::RefCell;
use std::collections::HashMap;

use carve_core::windows::Window;
use pumpkin_plugin_api::block_entity::BlockEntityType as Be;
use pumpkin_plugin_api::common::BlockPos;
use pumpkin_plugin_api::events::{EventData, EventHandler, InventoryOpenEvent};
use pumpkin_plugin_api::inventory::Inventory;
use pumpkin_plugin_api::item_stack::ItemStack;
use pumpkin_plugin_api::{Player, Screen, Server, World, uuid, world as wapi};

global! {
    static OPEN: RefCell<HashMap<String, Window>> = RefCell::new(HashMap::new());
}

/// The kind of window: by the block where there is one, else by its screen.
fn kind_of(screen: Option<Screen>, block: Option<&str>) -> &'static str {
    match block {
        Some("ender_chest") => return "ender chest",
        Some("barrel") => return "barrel",
        Some("hopper") => return "hopper",
        Some("dispenser") => return "dispenser",
        Some("dropper") => return "dropper",
        Some(b) if b.ends_with("chest") => return "chest",
        Some(b) if b.ends_with("shulker_box") => return "shulker box",
        _ => {}
    }
    match screen {
        Some(Screen::Generic3x3) => "dispenser",
        Some(Screen::Crafter3x3) => "crafter",
        Some(Screen::Anvil) => "anvil",
        Some(Screen::Beacon) => "beacon",
        Some(Screen::BlastFurnace) => "blast furnace",
        Some(Screen::BrewingStand) => "brewing stand",
        Some(Screen::Crafting) => "crafting",
        Some(Screen::Enchantment) => "enchanting",
        Some(Screen::Furnace) => "furnace",
        Some(Screen::Grindstone) => "grindstone",
        Some(Screen::Hopper) => "hopper",
        Some(Screen::Jukebox) => "jukebox",
        Some(Screen::Lectern) => "lectern",
        Some(Screen::Loom) => "loom",
        Some(Screen::Merchant) => "merchant",
        Some(Screen::ShulkerBox) => "shulker box",
        Some(Screen::Smithing) => "smithing",
        Some(Screen::Smoker) => "smoker",
        Some(Screen::CartographyTable) => "cartography",
        Some(Screen::Stonecutter) => "stonecutter",
        _ => "chest",
    }
}

fn bare(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

fn describe(d: &EventData<InventoryOpenEvent>) -> Window {
    let block = d.block_pos.map(|p| d.target_world.get_block(p).name);
    let kind = kind_of(d.window_type, block.as_deref().map(bare));
    let holder = d
        .block_pos
        .map(|p| (p.x, p.y, p.z, Some(crate::world_name(&d.target_world))));
    let mut w = Window::of(kind, holder);
    if kind == "chest" {
        let rows = match d.window_type {
            Some(Screen::Generic9x1) => 1,
            Some(Screen::Generic9x2) => 2,
            Some(Screen::Generic9x4) => 4,
            Some(Screen::Generic9x5) => 5,
            Some(Screen::Generic9x6) => 6,
            _ => 3,
        };
        w.size = rows * 9;
        if rows == 6 && w.holder.is_some() {
            "Large Chest".clone_into(&mut w.title);
        }
    }
    w
}

/// Note the window that is being opened and give it. `None` for a Carve menu.
pub fn track(d: &EventData<InventoryOpenEvent>) -> Option<Window> {
    let who = uuid::to_string(d.player.get_id());
    if d.block_pos.is_none() && crate::inv::is_opening(&who) {
        forget(&who);
        return None;
    }
    let w = describe(d);
    OPEN.with(|m| m.borrow_mut().insert(who, w.clone()));
    Some(w)
}

pub fn get(uuid: &str) -> Option<Window> {
    OPEN.with(|m| m.borrow().get(uuid).cloned())
}

/// The window closed (or never opened).
pub fn forget(uuid: &str) -> Option<Window> {
    OPEN.with(|m| m.borrow_mut().remove(uuid))
}

/// Keeps track of open windows. Runs after the scripts, which may cancel.
pub struct Tracker;

impl EventHandler<InventoryOpenEvent> for Tracker {
    fn handle(&self, _server: Server, data: EventData<InventoryOpenEvent>) -> EventData<InventoryOpenEvent> {
        if data.cancelled {
            forget(&uuid::to_string(data.player.get_id()));
        } else {
            track(&data);
        }
        data
    }
}

fn container(world: &World, at: BlockPos) -> Option<Inventory> {
    let c = match world.get_block_entity(at)? {
        Be::ChestBlockEntity(b) => b.get_container(),
        Be::TrappedChestBlockEntity(b) => b.get_container(),
        Be::BarrelBlockEntity(b) => b.get_container(),
        Be::ShulkerBoxBlockEntity(b) => b.get_container(),
        Be::HopperBlockEntity(b) => b.get_container(),
        Be::DispenserBlockEntity(b) => b.get_container(),
        Be::DropperBlockEntity(b) => b.get_container(),
        Be::FurnaceBlockEntity(b) => b.get_container(),
        Be::BlastingFurnaceBlockEntity(b) => b.get_container(),
        Be::SmokerBlockEntity(b) => b.get_container(),
        Be::BrewingStandBlockEntity(b) => b.get_container(),
        Be::CrafterBlockEntity(b) => b.get_container(),
        Be::JukeboxBlockEntity(b) => b.get_container(),
        Be::ContainerBlockEntity(c) => c,
        _ => return None,
    };
    Some(c.get_inventory())
}

/// The other half of a large chest, and whether it comes first.
fn partner(world: &World, at: BlockPos) -> Option<(BlockPos, bool)> {
    let info = wapi::block_state_to_info(world.get_block_state_id(at))?;
    let prop = |name: &str| {
        info.properties
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let right = match prop("type")? {
        "left" => false,
        "right" => true,
        _ => return None,
    };
    // The left half has its partner clockwise of where it faces.
    let (dx, dz) = match (prop("facing")?, right) {
        ("north", false) | ("south", true) => (1, 0),
        ("north", true) | ("south", false) => (-1, 0),
        ("east", false) | ("west", true) => (0, 1),
        ("east", true) | ("west", false) => (0, -1),
        _ => return None,
    };
    let other = BlockPos {
        x: at.x + dx,
        y: at.y,
        z: at.z + dz,
    };
    // Vanilla puts the right half in the top rows.
    Some((other, !right))
}

/// The inventory and slot that hold slot `slot` of a window.
fn locate(player: &Player, w: &Window, slot: u32) -> Option<(Inventory, u32)> {
    if slot >= u32::from(w.size) {
        return None;
    }
    if w.kind == "ender chest" {
        return Some((player.get_ender_chest(), slot));
    }
    let (x, y, z, world) = w.holder.as_ref()?;
    let world = match world {
        Some(n) => crate::SERVER.get()?.0.get_world_by_name(n)?,
        None => player.get_world(),
    };
    let at = BlockPos { x: *x, y: *y, z: *z };
    let here = container(&world, at)?;
    if w.size == 54
        && let Some((other, other_first)) = partner(&world, at)
    {
        let there = container(&world, other)?;
        let (first, second) = if other_first { (there, here) } else { (here, there) };
        let n = first.get_size();
        return Some(if slot < n {
            (first, slot)
        } else {
            (second, slot - n)
        });
    }
    (slot < here.get_size()).then_some((here, slot))
}

pub fn get_stack(player: &Player, w: &Window, slot: u32) -> Option<ItemStack> {
    let (inv, slot) = locate(player, w, slot)?;
    inv.get_item(slot)
}

pub fn set_stack(player: &Player, w: &Window, slot: u32, stack: Option<ItemStack>) {
    if let Some((inv, slot)) = locate(player, w, slot) {
        inv.set_item(slot, stack);
    }
}

pub fn clear(player: &Player, w: &Window) {
    for slot in 0..u32::from(w.size) {
        set_stack(player, w, slot, None);
    }
}
