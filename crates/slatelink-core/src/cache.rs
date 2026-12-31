use std::time::{Duration, Instant};

/// Reusable TTL-based single-value cache for avoiding repeated OS/IPC calls
/// (`AXIsProcessTrusted`, `CGDisplayBounds`, `getifaddrs`) on hot polling paths.
#[derive(Debug, Clone)]
pub struct TtlCache<T> {
    value: Option<T>,
    checked_at: Option<Instant>,
    ttl: Duration,
}

impl<T> TtlCache<T> {
    pub fn new(ttl: Duration) -> Self {
        Self {
            value: None,
            checked_at: None,
            ttl,
        }
    }

    pub fn with_initial(value: T, ttl: Duration) -> Self {
        Self {
            value: Some(value),
            checked_at: None,
            ttl,
        }
    }

    pub fn get_or_refresh(&mut self, now: Instant, refresh: impl FnOnce() -> T) -> &T {
        let stale = self.value.is_none()
            || self
                .checked_at
                .is_none_or(|t| now.duration_since(t) >= self.ttl);
        if stale {
            self.value = Some(refresh());
            self.checked_at = Some(now);
        }
        self.value.as_ref().expect("cache populated above")
    }

    pub fn set(&mut self, value: T, now: Instant) {
        self.value = Some(value);
        self.checked_at = Some(now);
    }

    pub fn invalidate(&mut self) {
        self.checked_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ttl_cache_refreshes_only_when_stale_or_invalidated() {
        let mut cache = TtlCache::new(Duration::from_secs(2));
        let mut calls = 0usize;
        let t0 = Instant::now();

        let v1 = *cache.get_or_refresh(t0, || {
            calls += 1;
            10
        });
        assert_eq!(v1, 10);
        assert_eq!(calls, 1);

        let v2 = *cache.get_or_refresh(t0 + Duration::from_secs(1), || {
            calls += 1;
            20
        });
        assert_eq!(v2, 10);
        assert_eq!(calls, 1);

        let v3 = *cache.get_or_refresh(t0 + Duration::from_secs(3), || {
            calls += 1;
            30
        });
        assert_eq!(v3, 30);
        assert_eq!(calls, 2);

        cache.invalidate();
        let v4 = *cache.get_or_refresh(t0 + Duration::from_secs(3), || {
            calls += 1;
            40
        });
        assert_eq!(v4, 40);
        assert_eq!(calls, 3);
    }
}
