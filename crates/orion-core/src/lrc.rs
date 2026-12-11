//! Synced lyrics in LRC form: "[01:23.45] a line".

/// (time in ms, line), sorted by time. Empty lines are kept (they are pauses).
pub fn parse(text: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = stripped[end + 1..].trim_start();
            if let Some(ms) = tag_ms(tag) {
                times.push(ms);
            }
        }
        for t in times {
            out.push((t, rest.to_string()));
        }
    }
    out.sort_by_key(|x| x.0);
    out
}

/// "01:23.45" or "01:23" -> ms
fn tag_ms(tag: &str) -> Option<u64> {
    let (m, s) = tag.split_once(':')?;
    let m: u64 = m.trim().parse().ok()?;
    let s: f64 = s.trim().parse().ok()?;
    Some(m * 60_000 + (s * 1000.0).round() as u64)
}

/// Index of the line being sung at `pos` ms, if any has started.
pub fn current(lines: &[(u64, String)], pos: u64) -> Option<usize> {
    match lines.binary_search_by_key(&pos, |l| l.0) {
        Ok(i) => Some(i),
        Err(0) => None,
        Err(i) => Some(i - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let l = parse("[ar: x]\n[00:01.50] One\n[00:03.00]\n[00:05.25][00:09.00] Two");
        assert_eq!(l, vec![(1500, "One".into()), (3000, "".into()), (5250, "Two".into()), (9000, "Two".into())]);
        assert_eq!(current(&l, 0), None);
        assert_eq!(current(&l, 1500), Some(0));
        assert_eq!(current(&l, 6000), Some(2));
    }
}
