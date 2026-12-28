//! The bytes of the packets Carve writes itself. Formats are vanilla's
//! (checked against minecraft-data 26.1 and Pumpkin's profile codec). The
//! packet ids are in the plugin, by client version.

use super::{Skin, Waypoint};
use crate::colors::Style;
use crate::dialogs::{Nbt, component, compound, put, str_tag};
use crate::skbee_text::{Kind, Part};

pub(crate) fn varint(mut n: u32, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7F) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn string(s: &str, out: &mut Vec<u8>) {
    varint(u32::try_from(s.len()).unwrap_or(0), out);
    out.extend_from_slice(s.as_bytes());
}

fn option<T>(v: Option<T>, out: &mut Vec<u8>, f: impl FnOnce(T, &mut Vec<u8>)) {
    out.push(u8::from(v.is_some()));
    if let Some(v) = v {
        f(v, out);
    }
}

/// `tracked waypoint` operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaypointOp {
    Track = 0,
    Untrack = 1,
    Update = 2,
}

/// The id of a waypoint: a text, so no uuid is needed.
pub fn waypoint_id(name: &str) -> String {
    format!("carve:{name}")
}

/// Operation, id (`false` = a text), icon (style, optional RGB), then the
/// type (0 none, 1 block position) and its three numbers.
pub fn waypoint(op: WaypointOp, w: &Waypoint) -> Vec<u8> {
    let mut out = Vec::new();
    varint(op as u32, &mut out);
    out.push(0);
    string(&waypoint_id(&w.name), &mut out);
    if op == WaypointOp::Untrack {
        string("minecraft:default", &mut out);
        out.push(0);
        varint(0, &mut out);
        return out;
    }
    string(&w.style, &mut out);
    option(w.color, &mut out, |(r, g, b), out| out.extend([r, g, b]));
    varint(1, &mut out);
    for n in [w.x, w.y, w.z] {
        varint(n as u32, &mut out);
    }
    out
}

/// A resolvable profile. With a uuid and a name it is a whole profile, else
/// the client looks the missing parts up.
fn profile(skin: Option<&Skin>, out: &mut Vec<u8>) {
    let name = skin.and_then(|s| s.name.as_deref());
    let textures = skin.and_then(|s| s.textures.as_ref());
    // Without textures a whole profile would show the default skin.
    let id = skin.filter(|_| textures.is_some()).and_then(|s| s.id);
    if let (Some(id), Some(name)) = (id, name) {
        out.push(1);
        out.extend_from_slice(&id);
        string(name, out);
    } else {
        out.push(0);
        option(name, out, string);
        option(id, out, |id, out| out.extend_from_slice(&id));
    }
    match textures {
        Some((value, signature)) => {
            varint(1, out);
            string("textures", out);
            string(value, out);
            option(signature.as_deref(), out, string);
        }
        None => varint(0, out),
    }
    // No texture, cape, elytra or model overrides.
    out.extend([0, 0, 0, 0]);
}

/// Entity data of a mannequin: profile (index 17) and description (19).
/// `description`: `None` is vanilla's "NPC", `Some("")` shows none.
pub fn mannequin(entity: i32, skin: Option<&Skin>, description: Option<&str>) -> Vec<u8> {
    let mut out = Vec::new();
    varint(entity as u32, &mut out);
    out.push(17);
    varint(41, &mut out);
    profile(skin, &mut out);
    out.push(19);
    varint(6, &mut out);
    let text = match description {
        None => Some(Nbt::Compound(compound([(
            "translate",
            str_tag("entity.minecraft.mannequin.label"),
        )]))),
        Some("") => None,
        Some(d) => Some(component(d)),
    };
    option(text, &mut out, |t, out| out.extend(t.encode()));
    out.push(0xFF);
    out
}

fn style_tags(o: &mut Vec<(String, Nbt)>, st: Style) {
    if let Some((r, g, b)) = st.color {
        put(o, "color", Nbt::Str(format!("#{r:02x}{g:02x}{b:02x}")));
    }
    for (on, name) in [
        (st.bold, "bold"),
        (st.italic, "italic"),
        (st.underlined, "underlined"),
        (st.strikethrough, "strikethrough"),
        (st.obfuscated, "obfuscated"),
    ] {
        if on {
            put(o, name, Nbt::Bool(true));
        }
    }
}

/// One component for parsed markup: text, styles, heads, sprites, key names
/// and translations. Hover and click tags are left out.
pub(crate) fn parts_nbt(parts: &[Part]) -> Nbt {
    let list = parts
        .iter()
        .map(|p| {
            let mut o = Vec::new();
            match &p.kind {
                Kind::Text(t) => put(&mut o, "text", str_tag(t)),
                Kind::Key(k) => put(&mut o, "keybind", str_tag(k)),
                Kind::Lang(k, _) => put(&mut o, "translate", str_tag(k)),
                Kind::Head(n) => {
                    let name = compound([("name", str_tag(n))]);
                    put(&mut o, "player", Nbt::Compound(name));
                }
                Kind::Sprite(s) => {
                    let atlas = if s.starts_with("item/") {
                        "minecraft:items"
                    } else {
                        "minecraft:blocks"
                    };
                    put(&mut o, "atlas", str_tag(atlas));
                    put(&mut o, "sprite", str_tag(s));
                }
            }
            style_tags(&mut o, p.style);
            Nbt::Compound(o)
        })
        .collect::<Vec<_>>();
    let mut root = compound([("text", str_tag(""))]);
    if !list.is_empty() {
        put(&mut root, "extra", Nbt::List(list));
    }
    Nbt::Compound(root)
}

/// Body of `system_chat`: the component, then whether it is the action bar.
pub fn system_chat(text: &str, action_bar: bool) -> Vec<u8> {
    let mut out = parts_nbt(&crate::skbee_text::parse(text)).encode();
    out.push(u8::from(action_bar));
    out
}

/// Body of `store_cookie`.
pub fn store_cookie(key: &str, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    string(key, &mut out);
    varint(u32::try_from(value.len()).unwrap_or(0), &mut out);
    out.extend_from_slice(value);
    out
}

/// Body of `cookie_request`.
pub fn cookie_request(key: &str) -> Vec<u8> {
    let mut out = Vec::new();
    string(key, &mut out);
    out
}

/// Body of the serverbound `cookie_response`: the key and the value, if the
/// client has one. The plugin API does not decode this packet.
pub fn cookie_response(data: &[u8]) -> Option<(&str, Option<&[u8]>)> {
    fn take<'a>(d: &mut &'a [u8]) -> Option<&'a [u8]> {
        let mut len = 0usize;
        for shift in [0, 7, 14] {
            let (&b, rest) = d.split_first()?;
            *d = rest;
            len |= usize::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                let (value, rest) = d.split_at_checked(len)?;
                *d = rest;
                return Some(value);
            }
        }
        None
    }
    let mut d = data;
    let key = std::str::from_utf8(take(&mut d)?).ok()?;
    let value = match d.split_first()? {
        (0, _) => None,
        (_, rest) => {
            d = rest;
            Some(take(&mut d)?)
        }
    };
    Some((key, value))
}
