use super::{Duration, Instant};

pub(super) const DEFAULT_INTERVAL: Duration = Duration::from_secs(2);

/// A configured interval alone must not wake apps without a hook.
pub(super) fn wake_at(now: Instant, interval: Option<Duration>) -> Option<Instant> {
    let interval = interval?.max(Duration::from_millis(1));
    now.checked_add(interval)
        .or_else(|| now.checked_add(DEFAULT_INTERVAL))
}

/// An outstanding image fetch sets another deadline, not a minimum delay.
pub(super) fn image_poll_wake_at(
    now: Instant,
    hook: Option<Instant>,
    long_press: Option<Instant>,
    timer: Option<Instant>,
) -> Instant {
    super::earliest_wake_at(now + Duration::from_millis(50), [hook, long_press, timer])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_hooks_do_not_spin_or_overflow_the_clock() {
        let now = Instant::now();
        assert_eq!(wake_at(now, None), None);
        assert_eq!(
            wake_at(now, Some(Duration::ZERO)),
            Some(now + Duration::from_millis(1))
        );
        assert_eq!(
            wake_at(now, Some(DEFAULT_INTERVAL)),
            Some(now + Duration::from_secs(2))
        );
        assert_eq!(
            wake_at(now, Some(Duration::MAX)),
            now.checked_add(Duration::MAX)
                .or(Some(now + DEFAULT_INTERVAL))
        );
    }

    #[test]
    fn short_hook_and_earlier_runtime_deadlines_both_win_over_idle_polling() {
        let now = Instant::now();
        let hook = wake_at(now, Some(Duration::from_millis(12)));
        let timer = now + Duration::from_millis(5);
        assert_eq!(
            image_poll_wake_at(now, hook, None, None),
            now + Duration::from_millis(12)
        );
        assert_eq!(image_poll_wake_at(now, hook, None, Some(timer)), timer);
        assert_eq!(image_poll_wake_at(now, hook, Some(timer), None), timer);
        assert_eq!(
            image_poll_wake_at(now, None, None, None),
            now + Duration::from_millis(50)
        );
    }
}
