//! Version numbers for the updater: "v0.0.21", "0.12.0", "0.0.21-nightly.3".
//! Kept here (no Windows code) so the rules are unit-tested on any OS.

/// Major, minor, patch. Anything after `-` or `+` is ignored; a missing or
/// unreadable part counts as 0.
pub fn parse(v: &str) -> [u64; 3] {
    let core = v.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next().unwrap_or("");
    let mut out = [0u64; 3];
    for (slot, part) in out.iter_mut().zip(core.split('.')) {
        *slot = part.trim().parse().unwrap_or(0);
    }
    out
}

/// Is `a` newer than `b`? Compared number by number, never as text.
pub fn newer(a: &str, b: &str) -> bool {
    parse(a) > parse(b)
}

/// Orion builds are numbered 0.0.N. The first builds were tagged 0.N.0
/// (v12 was 0.12.0), which sorts above every 0.0.N. A build that still has
/// such a number is older than any 0.0.N, so the updater offers it the
/// current release.
pub fn is_legacy(v: &str) -> bool {
    let p = parse(v);
    p[0] == 0 && p[1] >= 1
}

/// Should a build running `me` take the release `rel`?
pub fn offer(rel: &str, me: &str) -> bool {
    match (is_legacy(rel), is_legacy(me)) {
        (false, true) => true,
        (true, false) => false,
        _ => newer(rel, me),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_not_text() {
        assert!(newer("v0.7.1", "0.7.0"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("0.0.21", "0.0.9"));
        assert!(!newer("0.7.0", "0.7.0"));
        assert!(!newer("v0.6.9", "0.7.0"));
    }

    #[test]
    fn suffixes_and_junk() {
        assert_eq!(parse("v0.0.21-nightly.3+abc"), [0, 0, 21]);
        assert_eq!(parse(" 1.2 "), [1, 2, 0]);
        assert_eq!(parse("junk"), [0, 0, 0]);
    }

    #[test]
    fn legacy_builds_take_the_new_scheme() {
        assert!(offer("0.0.21", "0.12.0"));
        assert!(!offer("0.12.0", "0.0.21"));
        assert!(offer("0.0.22", "0.0.21"));
        assert!(!offer("0.0.21", "0.0.21"));
    }
}
