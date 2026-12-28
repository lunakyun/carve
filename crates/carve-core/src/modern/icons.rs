//! `<head:Notch>` and `<sprite:block/stone>` tags inside text.
//!
//! A head works in every text Carve sends as a component. A sprite has no
//! form in the server's text components, so it only works in chat and the
//! action bar, where Carve writes the packet itself (see `wire::chat_nbt`).

/// Longest sprite path.
const MAX_SPRITE: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    /// A player's head, by name.
    Head(String),
    /// A block or item texture, like `block/stone`.
    Sprite(String),
}

/// A name the client can look a skin up by.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 16
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// `block/...` or `item/...`, the two atlases Carve names.
pub fn valid_sprite(p: &str) -> bool {
    p.len() <= MAX_SPRITE
        && ["block/", "item/"]
            .iter()
            .any(|a| p.strip_prefix(a).is_some_and(|r| !r.is_empty()))
        && p.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_./-".contains(c))
}

/// The tag for a player's head, or nothing for a name that can't be one.
pub fn head_tag(name: &str) -> String {
    if valid_name(name) {
        format!("<head:{name}>")
    } else {
        String::new()
    }
}

/// The icon tag body (without `<` and `>`).
pub fn from_body(body: &str) -> Option<Icon> {
    let (kind, value) = body.split_once(':')?;
    if kind.eq_ignore_ascii_case("head") {
        valid_name(value).then(|| Icon::Head(value.to_string()))
    } else if kind.eq_ignore_ascii_case("sprite") {
        let value = value.strip_prefix("minecraft:").unwrap_or(value);
        valid_sprite(value).then(|| Icon::Sprite(value.to_string()))
    } else {
        None
    }
}

/// An icon tag that starts at `c[i]`, and the index after it. A tag after a
/// `\` is text.
pub(crate) fn at(c: &[char], i: usize) -> Option<(Icon, usize)> {
    if c.get(i) != Some(&'<') || (i > 0 && c.get(i - 1) == Some(&'\\')) {
        return None;
    }
    let rest = c.get(i + 1..)?;
    let len = rest.iter().take(MAX_SPRITE + 24).position(|&ch| ch == '>')?;
    let body: String = rest.get(..len)?.iter().collect();
    Some((from_body(&body)?, i + len + 2))
}

/// Might the text hold a head or a sprite?
pub fn may_have_icons(s: &str) -> bool {
    s.contains('<') && {
        let l = s.to_ascii_lowercase();
        l.contains("<head:") || l.contains("<sprite:")
    }
}
