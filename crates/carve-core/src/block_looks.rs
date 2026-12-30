//! What blocks and mobs look like in their data: lines of signs, dye colours
//! and the kind a spawner makes. `finish` has the syntax.

use crate::block_ops::BlockPos;
use crate::data::item_facts::DYES;
use crate::host::Host;
use crate::item_comps::dye_value;
use crate::lexer::Tok;
use crate::named_types::parse_color;
use crate::skbee_nbt::{Compound, Tag};
use crate::value::Value;

/// `1st line`, `line 2`, `[all [of] the] lines` with `[of the] front|back [side]`,
/// up to the `of` before the sign.
#[derive(Debug, Clone, PartialEq)]
pub struct Lines {
    pub line: Option<crate::expr::Expr>,
    pub back: bool,
    /// Did the script name a side?
    pub side: bool,
}

/// The words at `toks[at]` and the index after `of`.
pub fn lines_at(toks: &[Tok], at: usize, env: &crate::expr::Env) -> Option<(Lines, usize)> {
    let w = |i: usize, s: &str| toks.get(i).is_some_and(|t| t.is_lit(s));
    let mut i = at;
    for skip in ["all", "of", "the"] {
        i += usize::from(w(i, skip));
    }
    let line = if w(i, "lines") {
        i += 1;
        None
    } else {
        let (line, n) = crate::sk_items::line_words(toks.get(i..)?, env)?;
        i += n;
        Some(line)
    };
    if !w(i, "of") {
        return None;
    }
    let j = i + 1 + usize::from(w(i + 1, "the"));
    let back = w(j, "back");
    if !back && !w(j, "front") {
        let side = false;
        return Some((Lines { line, back, side }, i + 1));
    }
    let j = j + 1 + usize::from(w(j + 1, "side"));
    let side = true;
    w(j, "of").then_some((Lines { line, back, side }, j + 1))
}

fn side_key(back: bool) -> &'static str {
    if back { "back_text" } else { "front_text" }
}

/// All the text of a component.
fn flat(t: &Tag, out: &mut String, depth: usize) {
    match t {
        Tag::Str(s) => out.push_str(s),
        Tag::List(l) if depth < 16 => l.iter().for_each(|t| flat(t, out, depth + 1)),
        Tag::Compound(c) if depth < 16 => {
            for key in ["", "text", "extra"] {
                if let Some(t) = c.get(key) {
                    flat(t, out, depth + 1);
                }
            }
        }
        _ => {}
    }
}

/// The four lines of one side of a sign.
pub fn sign_lines(nbt: &Compound, back: bool) -> Option<Vec<String>> {
    let Some(Tag::Compound(side)) = nbt.get(side_key(back)) else {
        return None;
    };
    let mut lines: Vec<String> = match side.get("messages") {
        Some(Tag::List(l)) => l
            .iter()
            .map(|t| {
                let mut s = String::new();
                flat(t, &mut s, 0);
                s
            })
            .collect(),
        _ => Vec::new(),
    };
    lines.resize(4, String::new());
    Some(lines)
}

/// A text with colour codes as a component.
fn component(text: &str) -> Tag {
    let mut spans: Vec<Tag> = crate::colors::parse(text)
        .into_iter()
        .map(|s| {
            let mut c = Compound::default();
            c.insert("text".into(), Tag::Str(s.text));
            if let Some((r, g, b)) = s.style.color {
                c.insert("color".into(), Tag::Str(format!("#{r:02x}{g:02x}{b:02x}")));
            }
            for (name, on) in [
                ("bold", s.style.bold),
                ("italic", s.style.italic),
                ("underlined", s.style.underlined),
                ("strikethrough", s.style.strikethrough),
                ("obfuscated", s.style.obfuscated),
            ] {
                if on {
                    c.insert(name.into(), Tag::Byte(1));
                }
            }
            Tag::Compound(c)
        })
        .collect();
    if spans.len() == 1
        && let Some(one) = spans.pop()
    {
        return one;
    }
    let mut c = Compound::default();
    c.insert("text".into(), Tag::Str(String::new()));
    if !spans.is_empty() {
        c.insert("extra".into(), Tag::List(spans));
    }
    Tag::Compound(c)
}

/// Write one line (from 1) of a side of a sign.
pub fn set_line(nbt: &mut Compound, back: bool, line: f64, text: &str) -> Result<(), String> {
    if !(1.0..=4.0).contains(&line) || line.fract() != 0.0 {
        return Err(format!("signs have lines 1 to 4, not {line}"));
    }
    let key = side_key(back);
    let mut side = match nbt.get(key) {
        Some(Tag::Compound(c)) => c.clone(),
        _ => {
            let mut c = Compound::default();
            c.insert("color".into(), Tag::Str("black".into()));
            c.insert("has_glowing_text".into(), Tag::Byte(0));
            c
        }
    };
    let mut lines: Vec<Tag> = match side.get("messages") {
        // A list holds one kind of tag, so plain lines become components too.
        Some(Tag::List(l)) => l
            .iter()
            .map(|t| match t {
                Tag::Compound(c) if c.get("").is_none() => t.clone(),
                t => {
                    let mut s = String::new();
                    flat(t, &mut s, 0);
                    let mut c = Compound::default();
                    c.insert("text".into(), Tag::Str(s));
                    Tag::Compound(c)
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    lines.resize_with(4, || component(""));
    if let Some(slot) = lines.get_mut(line as usize - 1) {
        *slot = component(text);
    }
    side.remove("filtered_messages");
    side.insert("messages".into(), Tag::List(lines));
    nbt.insert(key.into(), Tag::Compound(side));
    Ok(())
}

/// Make a spawner spawn `kind`.
pub fn set_spawner(nbt: &mut Compound, kind: &str) {
    let mut entity = Compound::default();
    entity.insert("id".into(), Tag::Str(format!("minecraft:{kind}")));
    let mut data = Compound::default();
    data.insert("entity".into(), Tag::Compound(entity));
    nbt.insert("SpawnData".into(), Tag::Compound(data));
    nbt.remove("SpawnPotentials");
}

const DYED: &[&str] = &[
    "wool",
    "carpet",
    "concrete",
    "concrete_powder",
    "terracotta",
    "glazed_terracotta",
    "stained_glass",
    "stained_glass_pane",
    "bed",
    "banner",
    "wall_banner",
    "candle",
    "candle_cake",
    "shulker_box",
];

/// The dye and the kind of a dyed block: `red_wool` is `red`, `wool`.
fn dyed(id: &str) -> Option<(&'static str, &str)> {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    DYES.iter().find_map(|d| {
        let kind = id.strip_prefix(d)?.strip_prefix('_')?;
        DYED.contains(&kind).then_some((*d, kind))
    })
}

/// A dye's name as a colour value.
pub fn dye_color(name: &str) -> Value {
    parse_color(name).map_or(Value::None, |(r, g, b)| Value::Color { r, g, b })
}

pub fn block_color(at: &BlockPos, host: &mut dyn Host) -> Value {
    host.block_type(at)
        .and_then(|id| dyed(&id).map(|(d, _)| dye_color(d)))
        .unwrap_or(Value::None)
}

/// Give a dyed block another colour, keeping how it is placed.
pub fn paint_block(at: &BlockPos, color: &Value, host: &mut dyn Host) -> Result<(), String> {
    let Some(id) = host.block_type(at) else {
        return Ok(());
    };
    let Some((old, kind)) = dyed(&id) else {
        return Ok(());
    };
    if matches!(kind, "bed" | "shulker_box") {
        // Half a bed would be left over, or a box without its items.
        return Err(format!(
            "a {} can't change its colour; set the block instead",
            kind.replace('_', " ")
        ));
    }
    let new = dye_value(color)?;
    if new != old {
        // A banner keeps its patterns.
        let data = match at.world.as_deref() {
            Some(w) if kind.ends_with("banner") => host.block_entity_nbt(w, at.x, at.y, at.z),
            _ => None,
        };
        crate::entity_block_properties::swap_block(at, &format!("{new}_{kind}"), host)?;
        if let Some(data) = data {
            host.parity(crate::parity::HostOp::BlockNbt(at.clone(), data))?;
        }
    }
    Ok(())
}
