//! A small writer for network NBT, shared by dialogs and the other raw
//! packets (see `modern`).

/// The NBT tags Carve writes into packets.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Nbt {
    Bool(bool),
    Int(i32),
    Float(f32),
    Str(String),
    /// Every element has the same kind of tag.
    List(Vec<Nbt>),
    Compound(Vec<(String, Nbt)>),
}

impl Nbt {
    fn kind(&self) -> u8 {
        match self {
            Nbt::Bool(_) => 1,
            Nbt::Int(_) => 3,
            Nbt::Float(_) => 5,
            Nbt::Str(_) => 8,
            Nbt::List(_) => 9,
            Nbt::Compound(_) => 10,
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Nbt::Bool(b) => out.push(u8::from(*b)),
            Nbt::Int(n) => out.extend_from_slice(&n.to_be_bytes()),
            Nbt::Float(f) => out.extend_from_slice(&f.to_be_bytes()),
            Nbt::Str(s) => write_string(s, out),
            Nbt::List(items) => {
                out.push(items.first().map_or(0, Nbt::kind));
                let n = i32::try_from(items.len()).unwrap_or(i32::MAX);
                out.extend_from_slice(&n.to_be_bytes());
                for i in items {
                    i.write(out);
                }
            }
            Nbt::Compound(entries) => {
                for (name, value) in entries {
                    out.push(value.kind());
                    write_string(name, out);
                    value.write(out);
                }
                out.push(0);
            }
        }
    }

    /// Network NBT: the type byte, then the value with no name.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = vec![self.kind()];
        self.write(&mut out);
        out
    }
}

/// A string as Java's modified UTF-8, like Pumpkin's `to_java_cesu8`: NUL takes
/// two bytes and a character outside the basic plane is two surrogates. The
/// length is 16 bits, so a longer text is cut between characters.
pub(crate) fn write_string(s: &str, out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&[0, 0]);
    let mut units = [0u16; 2];
    let mut len = 0usize;
    for c in s.chars() {
        let units = c.encode_utf16(&mut units);
        let size: usize = units
            .iter()
            .map(|&u| match u {
                1..=0x7F => 1,
                0 | 0x80..=0x7FF => 2,
                _ => 3,
            })
            .sum();
        if len + size > usize::from(u16::MAX) {
            break;
        }
        len += size;
        for &u in units.iter() {
            match u {
                1..=0x7F => out.push(u as u8),
                0 | 0x80..=0x7FF => out.extend([0xC0 | (u >> 6) as u8, 0x80 | (u & 0x3F) as u8]),
                _ => out.extend([
                    0xE0 | (u >> 12) as u8,
                    0x80 | (u >> 6 & 0x3F) as u8,
                    0x80 | (u & 0x3F) as u8,
                ]),
            }
        }
    }
    let n = u16::try_from(len).unwrap_or(u16::MAX).to_be_bytes();
    if let Some(head) = out.get_mut(start..start + 2) {
        head.copy_from_slice(&n);
    }
}
