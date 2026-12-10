//! What the pill shows when several things compete. Order from the plan:
//! login code, call, timer under a minute, notification, song, clock.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PillSource {
    Clock,
    Song,
    Notification,
    TimerEnding,
    Call,
    LoginCode,
}

/// Highest-priority active source; the clock is always the fallback.
pub fn pick(active: &[PillSource]) -> PillSource {
    active.iter().copied().max().unwrap_or(PillSource::Clock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority() {
        assert_eq!(pick(&[]), PillSource::Clock);
        assert_eq!(pick(&[PillSource::Song, PillSource::Clock]), PillSource::Song);
        assert_eq!(
            pick(&[PillSource::Song, PillSource::LoginCode, PillSource::TimerEnding]),
            PillSource::LoginCode
        );
    }
}
