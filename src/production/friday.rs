//! Nobody deploys to production on a Friday.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Pretends that today is another day, such as `monday`. For the tests, which
/// would otherwise fail every Friday, and for emergencies.
pub const DAY_VARIABLE: &str = "REGRET_DAY";

/// Whether it is Friday, going by `DAY_VARIABLE` if it is set, or else the clock.
pub fn is_today() -> bool {
    match std::env::var(DAY_VARIABLE) {
        Ok(day) => day.eq_ignore_ascii_case("friday"),
        Err(_) => is_friday(SystemTime::now()),
    }
}

/// In UTC, because the standard library does not know about time zones.
fn is_friday(time: SystemTime) -> bool {
    const DAY: u64 = 24 * 60 * 60;
    let since_epoch = time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    // Day 0 was a Thursday.
    since_epoch.as_secs() / DAY % 7 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_when_it_is_friday() {
        // Midnight at the start of Friday 25 December 2026.
        let friday = UNIX_EPOCH + Duration::from_secs(1_798_156_800);
        let second = Duration::from_secs(1);
        let day = Duration::from_secs(24 * 60 * 60);
        assert!(!is_friday(friday - second));
        assert!(is_friday(friday));
        assert!(is_friday(friday + day - second));
        assert!(!is_friday(friday + day));
    }
}
