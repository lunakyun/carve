//! `send errors to ops`: which script errors go to the admins' chat. Errors
//! are collected as they happen and handed out once per tick, so sending never
//! happens inside a running script.

use std::collections::{HashMap, HashSet};

use crate::error::ScriptError;

/// The same file and line reaches a player at most once in this many ticks.
const REPEAT_TICKS: u64 = 600;
/// The most error lines a player gets in one tick.
const LINES_PER_TICK: usize = 5;
/// The errors listed under the summary of a load.
const LOAD_SHOWN: usize = 3;

#[derive(Debug)]
pub struct ErrorFeed {
    pub enabled: bool,
    runtime: Vec<(String, usize, String)>,
    queued: HashSet<(String, usize)>,
    /// Load errors, and the player who already saw them.
    load: Option<(Vec<ScriptError>, Option<String>)>,
    /// (player uuid, file, line) -> the tick it was last sent.
    sent: HashMap<(String, String, usize), u64>,
}

impl Default for ErrorFeed {
    fn default() -> Self {
        ErrorFeed {
            enabled: true,
            runtime: Vec::new(),
            queued: HashSet::new(),
            load: None,
            sent: HashMap::new(),
        }
    }
}

impl ErrorFeed {
    /// A script hit a runtime error.
    pub fn runtime(&mut self, file: &str, line: usize, msg: &str) {
        // Effect commands already answer the player who typed them.
        if self.enabled && file != crate::engine::EFFECT_FILE && self.queued.insert((file.to_string(), line))
        {
            self.runtime.push((file.to_string(), line, msg.to_string()));
        }
    }

    /// A load found errors. `seen_by` has them in their chat already.
    pub fn load(&mut self, errors: &[ScriptError], seen_by: Option<String>) {
        if self.enabled && !errors.is_empty() {
            self.load = Some((errors.to_vec(), seen_by));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.runtime.is_empty() && self.load.is_none()
    }

    /// The chat lines for this tick as (player uuid, plain text), for the
    /// online admins. Everything collected is used up.
    pub fn flush(&mut self, tick: u64, admins: &[String]) -> Vec<(String, String)> {
        let runtime = std::mem::take(&mut self.runtime);
        self.queued.clear();
        let load = self.load.take();
        self.sent.retain(|_, at| tick.saturating_sub(*at) < REPEAT_TICKS);
        let mut out = Vec::new();
        for uuid in admins {
            let mut lines = Vec::new();
            let mut more = 0;
            if let Some((errors, seen_by)) = &load
                && seen_by.as_ref() != Some(uuid)
            {
                let n = errors.len();
                lines.push(format!(
                    "[Carve] {n} script error{} while loading",
                    if n == 1 { "" } else { "s" }
                ));
                for e in errors.iter().take(LOAD_SHOWN) {
                    lines.push(format!("[Carve] {}:{}: {}", e.file, e.line, e.msg));
                }
                more += n.saturating_sub(LOAD_SHOWN);
            }
            for (file, line, msg) in &runtime {
                let key = (uuid.clone(), file.clone(), *line);
                if self.sent.contains_key(&key) {
                    continue;
                }
                self.sent.insert(key, tick);
                if lines.len() < LINES_PER_TICK {
                    lines.push(format!("[Carve] {file}:{line}: {msg}"));
                } else {
                    more += 1;
                }
            }
            if more > 0 {
                let s = if more == 1 { "" } else { "s" };
                lines.push(format!("[Carve] and {more} more error{s}, see the console"));
            }
            out.extend(lines.into_iter().map(|l| (uuid.clone(), l)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(out: &[(String, String)]) -> Vec<&str> {
        out.iter().map(|(_, l)| l.as_str()).collect()
    }

    #[test]
    fn same_line_once_per_30_seconds_per_player() {
        let mut f = ErrorFeed::default();
        let a = vec!["a".to_string()];
        f.runtime("x.carve", 2, "boom");
        f.runtime("x.carve", 2, "boom");
        assert_eq!(texts(&f.flush(1, &a)), ["[Carve] x.carve:2: boom"]);
        f.runtime("x.carve", 2, "boom");
        assert!(f.flush(600, &a).is_empty());
        // Another player has not had it.
        f.runtime("x.carve", 2, "boom");
        let both = vec!["a".to_string(), "b".to_string()];
        assert_eq!(
            f.flush(600, &both),
            [("b".into(), "[Carve] x.carve:2: boom".into())]
        );
        f.runtime("x.carve", 2, "boom");
        assert_eq!(f.flush(601, &a).len(), 1);
    }

    #[test]
    fn five_lines_a_tick_then_a_count() {
        let mut f = ErrorFeed::default();
        for line in 1..=8 {
            f.runtime("x.carve", line, "boom");
        }
        let out = f.flush(1, &["a".to_string()]);
        assert_eq!(out.len(), 6);
        assert_eq!(out[5].1, "[Carve] and 3 more errors, see the console");
    }

    #[test]
    fn load_summary_skips_who_saw_it_and_off_sends_nothing() {
        let mut f = ErrorFeed::default();
        let errs: Vec<_> = (1..=5).map(|l| ScriptError::new("x.carve", l, "bad")).collect();
        f.load(&errs, Some("a".into()));
        let out = f.flush(1, &["a".to_string(), "b".to_string()]);
        assert!(out.iter().all(|(u, _)| u == "b"));
        assert_eq!(out.len(), 5);
        assert_eq!(out[0].1, "[Carve] 5 script errors while loading");
        assert_eq!(out[4].1, "[Carve] and 2 more errors, see the console");
        f.enabled = false;
        f.load(&errs, None);
        f.runtime("x.carve", 1, "boom");
        assert!(f.is_empty());
    }
}
