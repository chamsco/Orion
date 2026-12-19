//! Which apps get a slot on the apps island, and which go behind the "…".
//!
//! Open apps come first (the most recently in front first), then pinned apps
//! (the most used first), then the rest. The ones that make the cut keep
//! their usual order, so icons do not shuffle when something opens.

use std::cmp::Reverse;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cand {
    pub running: bool,
    pub pinned: bool,
    /// Times it has come to the front.
    pub count: u32,
    /// When it was last in front (a counter: bigger is later).
    pub last: u64,
}

/// `(shown, overflow)`: indices into `cands`. `shown` is in the original
/// order; `overflow` is best first. `max == 0` shows everything.
pub fn split(cands: &[Cand], max: usize) -> (Vec<usize>, Vec<usize>) {
    if max == 0 || cands.len() <= max {
        return ((0..cands.len()).collect(), Vec::new());
    }
    let mut order: Vec<usize> = (0..cands.len()).collect();
    order.sort_by_key(|&i| {
        let c = &cands[i];
        let tier = if c.running { 2 } else if c.pinned { 1 } else { 0 };
        // open apps by recency; the others by how much they are used
        let (a, b) = if c.running { (c.last, u64::from(c.count)) } else { (u64::from(c.count), c.last) };
        (Reverse(tier), Reverse(a), Reverse(b), i)
    });
    let mut shown: Vec<usize> = order[..max].to_vec();
    shown.sort_unstable();
    (shown, order[max..].to_vec())
}

/// What is remembered between runs: how often and how lately each app was
/// in front.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub tick: u64,
    /// lowercase exe path -> (times in front, last tick)
    pub apps: HashMap<String, (u32, u64)>,
}

impl Usage {
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) {
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string(self) {
            let _ = std::fs::write(path, s);
        }
    }

    /// The app came to the front. Returns true if that is news.
    pub fn bump(&mut self, exe: &str) -> bool {
        let k = exe.to_lowercase();
        if self.apps.get(&k).is_some_and(|&(_, last)| last == self.tick) {
            return false;
        }
        self.tick += 1;
        let e = self.apps.entry(k).or_insert((0, 0));
        e.0 += 1;
        e.1 = self.tick;
        true
    }

    pub fn cand(&self, exe: &str, running: bool, pinned: bool) -> Cand {
        let (count, last) = self.apps.get(&exe.to_lowercase()).copied().unwrap_or((0, 0));
        Cand { running, pinned, count, last }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(running: bool, pinned: bool, count: u32, last: u64) -> Cand {
        Cand { running, pinned, count, last }
    }

    #[test]
    fn everything_fits() {
        let v = vec![c(false, true, 0, 0); 3];
        assert_eq!(split(&v, 5), (vec![0, 1, 2], vec![]));
        assert_eq!(split(&v, 0), (vec![0, 1, 2], vec![]));
    }

    #[test]
    fn open_apps_win_then_pinned_by_use() {
        // 0,1,2: pinned (2 is used most); 3: open, not pinned
        let v = vec![c(false, true, 1, 1), c(false, true, 0, 0), c(false, true, 9, 5), c(true, false, 1, 7)];
        let (shown, over) = split(&v, 3);
        assert_eq!(shown, vec![0, 2, 3]); // original order kept
        assert_eq!(over, vec![1]);
    }

    #[test]
    fn open_apps_by_recency_when_too_many() {
        let v = vec![c(true, true, 5, 1), c(true, false, 1, 9), c(true, false, 1, 4)];
        let (shown, over) = split(&v, 2);
        assert_eq!(shown, vec![1, 2]);
        assert_eq!(over, vec![0]);
    }

    #[test]
    fn usage_bump_counts_once_per_visit() {
        let mut u = Usage::default();
        assert!(u.bump("C:\\A.exe"));
        assert!(!u.bump("c:\\a.exe"));
        assert!(u.bump("c:\\b.exe"));
        assert!(u.bump("c:\\a.exe"));
        assert_eq!(u.apps["c:\\a.exe"].0, 2);
        assert_eq!(u.cand("C:\\A.exe", true, false).count, 2);
    }
}
