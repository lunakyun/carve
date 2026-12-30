//! Turns a script file into a tree of indented lines.

use crate::error::ScriptError;
use crate::lexer::strip_comment;

#[derive(Debug, Clone)]
pub struct Line {
    pub num: usize,
    pub text: String,
    pub children: Vec<Line>,
}

impl Line {
    pub fn opens_block(&self) -> bool {
        self.text.ends_with(':')
    }
    /// Text without the trailing `:`.
    pub fn head(&self) -> &str {
        self.text.strip_suffix(':').unwrap_or(&self.text).trim()
    }
}

/// Longest script line. Reading a line takes more than linear time.
pub const MAX_LINE_BYTES: usize = 8000;
/// How deep sections may nest. The compiler and the runner recurse per level.
pub const MAX_BLOCK_DEPTH: usize = 32;

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Tab,
    Spaces,
}

/// The line tree and the errors of the lines that were left out.
pub fn parse_blocks(file: &str, src: &str) -> (Vec<Line>, Vec<ScriptError>) {
    let mut errors = Vec::new();
    let mut unit: Option<Unit> = None;
    // Indent widths of the open levels of the current top-level item.
    let mut widths: Vec<usize> = vec![0];
    let mut prev_opens = false;
    let mut flat: Vec<(usize, usize, String)> = Vec::new(); // level, line, text
    for (i, raw) in src.lines().enumerate() {
        let num = i + 1;
        let raw = raw.trim_start_matches('\u{feff}');
        let line = strip_comment(raw).trim_end();
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_LINE_BYTES {
            errors.push(ScriptError::new(
                file,
                num,
                format!("this line is longer than {MAX_LINE_BYTES} characters, it is left out"),
            ));
            continue;
        }
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let text = line[indent.len()..].to_string();
        let width = indent.len();
        let level = if indent.is_empty() {
            // A new top-level item: its block may use its own indentation.
            unit = None;
            widths.clear();
            widths.push(0);
            0
        } else {
            let tabs = indent.chars().all(|c| c == '\t');
            let spaces = indent.chars().all(|c| c == ' ');
            if !tabs && !spaces {
                errors.push(ScriptError::new(
                    file,
                    num,
                    "mixed tabs and spaces in indentation",
                ));
                continue;
            }
            let u = *unit.get_or_insert(if tabs { Unit::Tab } else { Unit::Spaces });
            match u {
                Unit::Tab if !tabs => {
                    errors.push(ScriptError::new(
                        file,
                        num,
                        "this block is indented with tabs, but this line uses spaces",
                    ));
                    continue;
                }
                Unit::Spaces if !spaces => {
                    errors.push(ScriptError::new(
                        file,
                        num,
                        "this block is indented with spaces, but this line uses tabs",
                    ));
                    continue;
                }
                _ => {}
            }
            // Like Skript, each section sets its own step: the first line
            // under a `:` line opens a level at its width, and a later line
            // must line up with one of the open levels.
            let top = widths.last().copied().unwrap_or(0);
            if width > top {
                if prev_opens {
                    widths.push(width);
                    widths.len() - 1
                } else {
                    // Reported below as unexpected indentation.
                    widths.len()
                }
            } else if let Some(pos) = widths.iter().position(|w| *w == width) {
                widths.truncate(pos + 1);
                pos
            } else {
                errors.push(ScriptError::new(
                    file,
                    num,
                    "this line's indentation doesn't line up with any block above it",
                ));
                continue;
            }
        };
        prev_opens = text.ends_with(':');
        flat.push((level, num, text));
    }

    // Like Skript: a badly indented line or an empty section is reported and
    // left out; everything else still loads.
    let mut kept: Vec<(usize, usize, String)> = Vec::with_capacity(flat.len());
    for item in flat {
        let (level, num, _) = &item;
        if *level > MAX_BLOCK_DEPTH {
            errors.push(ScriptError::new(
                file,
                *num,
                format!("sections are nested more than {MAX_BLOCK_DEPTH} levels deep, this line is left out"),
            ));
            continue;
        }
        let allowed = match kept.last() {
            None => 0,
            Some((pl, _, pt)) => {
                if pt.ends_with(':') {
                    pl + 1
                } else {
                    *pl
                }
            }
        };
        if *level > allowed {
            errors.push(ScriptError::new(
                file,
                *num,
                "unexpected indentation (the line above does not end with ':')",
            ));
            continue;
        }
        if let Some((pl, pn, pt)) = kept.last()
            && opens(pt)
            && *level <= *pl
        {
            // An empty `if` before its `else` stays: the `else` belongs to it.
            if *level == *pl && continues_if(pt, &item.2) {
                errors.push(ScriptError::warning(
                    file,
                    *pn,
                    "empty section: nothing is indented under this line",
                ));
            } else {
                errors.push(empty_block(file, *pl, *pn));
                kept.pop();
            }
        }
        kept.push(item);
    }
    if let Some((pl, pn, pt)) = kept.last()
        && opens(pt)
    {
        errors.push(empty_block(file, *pl, *pn));
        kept.pop();
    }
    let mut i = 0;
    (build(&kept, &mut i, 0), errors)
}

/// Whether `next` is the `else` of the section `head`.
fn continues_if(head: &str, next: &str) -> bool {
    let starts = |s: &str, w: &str| s.get(..w.len()).is_some_and(|p| p.eq_ignore_ascii_case(w));
    starts(next, "else") && (starts(head, "if ") || starts(head, "else if "))
}

/// An empty trigger is an error; an empty `if`/`loop` inside one is only a
/// warning (like Skript, a section with just a comment is skipped).
fn empty_block(file: &str, level: usize, line: usize) -> ScriptError {
    if level == 0 {
        ScriptError::new(file, line, "empty block: nothing is indented under this line")
    } else {
        ScriptError::warning(
            file,
            line,
            "empty section: nothing is indented under this line, it is left out",
        )
    }
}

/// A line that must have an indented block. `key: value:` (an option whose
/// value ends with `:`) is a plain line: only the last `:` is outside quotes,
/// but another `: ` comes before it.
fn opens(line: &str) -> bool {
    let Some(body) = line.strip_suffix(':') else {
        return false;
    };
    let mut in_str = false;
    let mut prev = ' ';
    for c in body.chars() {
        if c == '"' {
            in_str = !in_str;
        }
        // `name: value` inside the line, not `::` of a list or a return type.
        if !in_str && prev == ':' && c == ' ' && !body.contains("::") {
            return false;
        }
        prev = c;
    }
    true
}

fn build(flat: &[(usize, usize, String)], i: &mut usize, level: usize) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    while let Some((l, num, text)) = flat.get(*i) {
        if *l < level {
            break;
        }
        if *l > level {
            // child of the last line
            let children = build(flat, i, level + 1);
            if let Some(last) = out.last_mut() {
                last.children = children;
            }
            continue;
        }
        out.push(Line {
            num: *num,
            text: text.clone(),
            children: Vec::new(),
        });
        *i += 1;
    }
    out
}
