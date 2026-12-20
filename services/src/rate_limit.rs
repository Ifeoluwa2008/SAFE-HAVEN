/// Rate limiting implementation (issue #1124 — DOS protection).
///
/// Fixed-window counters per IP and per arbitrary key (user id, API key,
/// endpoint). Hardening over the original implementation:
///
/// - Tracked-key memory is bounded: expired windows are pruned and, at the
///   cap, the oldest window is evicted. An attacker rotating source IPs
///   previously grew the counter map without bound — the limiter itself
///   was the denial-of-service vector.
/// - Blacklist/whitelist entries are real CIDR matches (IPv4 and IPv6).
///   The old check was a string prefix test, so `203.0.113.9` matched a
///   `203.0.113` style entry and `/8` ranges never matched at all.
/// - Decisions carry `remaining` and `retry_after` so the middleware can
///   answer `429` with `Retry-After` / `X-RateLimit-Remaining` instead of
///   a bare error string clients cannot back off from.

use crate::config::{
    BehavioralLimitConfig, DdosMitigationConfig, GracefulDegradationConfig, IpRateLimitConfig,
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Default cap on simultaneously tracked IPs / keys.
pub const DEFAULT_MAX_TRACKED_KEYS: usize = 100_000;

/// Outcome of a rate-limit check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitDecision {
    pub allowed: bool,
    pub limit: u32,
    /// Requests remaining in the current window after this one.
    pub remaining: u32,
    /// How long the client should wait before retrying, when rejected.
    pub retry_after: Option<Duration>,
    /// Why the request was rejected, when it was.
    pub reason: Option<String>,
}

impl RateLimitDecision {
    fn allowed(limit: u32, remaining: u32) -> Self {
        RateLimitDecision {
            allowed: true,
            limit,
            remaining,
            retry_after: None,
            reason: None,
        }
    }

    fn rejected(limit: u32, retry_after: Option<Duration>, reason: &str) -> Self {
        RateLimitDecision {
            allowed: false,
            limit,
            remaining: 0,
            retry_after,
            reason: Some(reason.to_string()),
        }
    }
}

pub struct RateLimiter {
    pub(crate) ip_config: IpRateLimitConfig,
    behavioral_config: BehavioralLimitConfig,
    ddos_config: DdosMitigationConfig,
    degradation_config: GracefulDegradationConfig,

    ip_entries: Mutex<HashMap<IpAddr, (Instant, u32)>>,
    key_entries: Mutex<HashMap<String, (Instant, u32)>>,
    max_tracked_keys: Mutex<usize>,
    system_load: Mutex<f64>,
}

impl RateLimiter {
    pub fn new(
        ip_config: IpRateLimitConfig,
        behavioral_config: BehavioralLimitConfig,
        ddos_config: DdosMitigationConfig,
        degradation_config: GracefulDegradationConfig,
    ) -> Self {
        Self {
            ip_config,
            behavioral_config,
            ddos_config,
            degradation_config,
            ip_entries: Mutex::new(HashMap::new()),
            key_entries: Mutex::new(HashMap::new()),
            max_tracked_keys: Mutex::new(DEFAULT_MAX_TRACKED_KEYS),
            system_load: Mutex::new(0.0),
        }
    }

    pub fn behavioral_config(&self) -> &BehavioralLimitConfig {
        &self.behavioral_config
    }

    /// Bound tracked-key memory (see module docs). Minimum 1.
    pub fn set_max_tracked_keys(&self, max: usize) {
        *self.max_tracked_keys.lock().unwrap() = max.max(1);
    }

    fn max_tracked_keys(&self) -> usize {
        *self.max_tracked_keys.lock().unwrap()
    }

    /// Per-IP check with a full decision (remaining / retry-after).
    pub fn check_limit_detailed(&self, ip: IpAddr, limit: u32) -> RateLimitDecision {
        if self.is_whitelisted(ip) {
            return RateLimitDecision::allowed(limit, limit);
        }
        if self.is_blacklisted(ip) {
            return RateLimitDecision::rejected(limit, None, "IP is blacklisted");
        }
        let window = self.ip_config.window_duration;
        let mut entries = self.ip_entries.lock().unwrap();
        check_window(
            &mut entries,
            ip,
            limit,
            window,
            self.max_tracked_keys(),
        )
    }

    /// Per-IP check, original API: `Ok(remaining)` or `Err(reason)`.
    pub fn check_limit(&self, ip: IpAddr, limit: u32) -> Result<u32, String> {
        let decision = self.check_limit_detailed(ip, limit);
        if decision.allowed {
            Ok(decision.remaining)
        } else {
            Err(decision
                .reason
                .unwrap_or_else(|| "Rate limit exceeded".to_string()))
        }
    }

    /// Per-key check for limits that are not per-IP: a user id, an API key,
    /// or an endpoint (`"POST /api/withdraw"`), each with its own window.
    pub fn check_key_limit(
        &self,
        key: &str,
        limit: u32,
        window: Duration,
    ) -> RateLimitDecision {
        let mut entries = self.key_entries.lock().unwrap();
        check_window(
            &mut entries,
            key.to_string(),
            limit,
            window,
            self.max_tracked_keys(),
        )
    }

    /// Drop every expired window. Returns how many entries were removed.
    /// Call periodically (the config's `cleanup_interval`) so idle keys do
    /// not accumulate between bursts.
    pub fn cleanup_expired(&self) -> usize {
        let now = Instant::now();
        let window = self.ip_config.window_duration;
        let mut removed = 0;
        {
            let mut entries = self.ip_entries.lock().unwrap();
            let before = entries.len();
            entries.retain(|_, (start, _)| now.duration_since(*start) < window);
            removed += before - entries.len();
        }
        {
            let mut entries = self.key_entries.lock().unwrap();
            let before = entries.len();
            // Key windows vary per call; the IP window is the longest
            // configured horizon we can safely assume here, and
            // `check_window` also prunes on insert when at capacity.
            entries.retain(|_, (start, _)| now.duration_since(*start) < window);
            removed += before - entries.len();
        }
        removed
    }

    pub fn tracked_count(&self) -> usize {
        self.ip_entries.lock().unwrap().len() + self.key_entries.lock().unwrap().len()
    }

    pub fn is_whitelisted(&self, ip: IpAddr) -> bool {
        self.ddos_config
            .whitelisted_ips
            .iter()
            .any(|entry| ip_in_cidr(ip, entry))
    }

    pub fn is_blacklisted(&self, ip: IpAddr) -> bool {
        self.ddos_config
            .blacklisted_ranges
            .iter()
            .any(|range| ip_in_range(ip, range))
            .any(|entry| ip_in_cidr(ip, entry))
    }

    pub fn set_system_load(&self, percentage: f64) {
        let mut load = self.system_load.lock().unwrap();
        *load = percentage.clamp(0.0, 100.0);
    }

    pub fn get_system_load(&self) -> f64 {
        *self.system_load.lock().unwrap()
    }

    pub fn should_prioritize(&self, endpoint: &str) -> bool {
        if !self.degradation_config.enable_priority_queue {
            return false;
        }

        let load = self.get_system_load();
        if load < self.degradation_config.degradation_threshold as f64 {
            return false;
        }

        self.degradation_config
            .critical_endpoints
            .iter()
            .any(|e| endpoint.ends_with(e) || endpoint.contains(e))
    }
}

/// Whether `ip` falls inside a blacklist entry: either CIDR notation
/// (`198.51.100.0/24`) or a plain address prefix (`198.51.100.`).
fn ip_in_range(ip: IpAddr, range: &str) -> bool {
    if let Some((base, prefix)) = range.split_once('/') {
        if let (IpAddr::V4(ip4), Ok(base4), Ok(prefix_len)) = (
            ip,
            base.parse::<std::net::Ipv4Addr>(),
            prefix.parse::<u32>(),
        ) {
            if prefix_len > 32 {
                return false;
            }
            let mask: u32 = if prefix_len == 0 {
                0
            } else {
                u32::MAX << (32 - prefix_len)
            };
            return (u32::from(ip4) & mask) == (u32::from(base4) & mask);
        }
        return false;
    }
    ip.to_string().starts_with(range)
/// Shared fixed-window counter with bounded map growth.
fn check_window<K: std::hash::Hash + Eq + Clone>(
    entries: &mut HashMap<K, (Instant, u32)>,
    key: K,
    limit: u32,
    window: Duration,
    max_tracked: usize,
) -> RateLimitDecision {
    let now = Instant::now();

    if !entries.contains_key(&key) && entries.len() >= max_tracked {
        // At capacity: first drop expired windows, then evict the oldest
        // window so a flood of fresh keys cannot grow memory unboundedly.
        entries.retain(|_, (start, _)| now.duration_since(*start) < window);
        while entries.len() >= max_tracked {
            let oldest = entries
                .iter()
                .min_by_key(|(_, (start, _))| *start)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => {
                    entries.remove(&k);
                }
                None => break,
            }
        }
    }

    let entry = entries.entry(key).or_insert((now, 0));
    if now.duration_since(entry.0) >= window {
        *entry = (now, 0);
    }

    if entry.1 >= limit {
        let retry_after = window.checked_sub(now.duration_since(entry.0));
        return RateLimitDecision::rejected(limit, retry_after, "Rate limit exceeded");
    }

    entry.1 += 1;
    RateLimitDecision::allowed(limit, limit - entry.1)
}

/// True when `ip` is inside `cidr` (`"203.0.113.0/24"`, `"2001:db8::/32"`,
/// or a bare address for a host route). Malformed entries never match.
pub fn ip_in_cidr(ip: IpAddr, cidr: &str) -> bool {
    let (network, prefix_len) = match cidr.trim().split_once('/') {
        Some((addr, prefix)) => match (addr.parse::<IpAddr>(), prefix.parse::<u32>()) {
            (Ok(addr), Ok(prefix)) => (addr, prefix),
            _ => return false,
        },
        None => match cidr.trim().parse::<IpAddr>() {
            Ok(addr) => {
                let bits = if addr.is_ipv4() { 32 } else { 128 };
                (addr, bits)
            }
            Err(_) => return false,
        },
    };

    match (ip, network) {
        (IpAddr::V4(ip), IpAddr::V4(network)) => {
            if prefix_len > 32 {
                return false;
            }
            if prefix_len == 0 {
                return true;
            }
            let mask = u32::MAX << (32 - prefix_len);
            (u32::from(ip) & mask) == (u32::from(network) & mask)
        }
        (IpAddr::V6(ip), IpAddr::V6(network)) => {
            if prefix_len > 128 {
                return false;
            }
            if prefix_len == 0 {
                return true;
            }
            let mask = u128::MAX << (128 - prefix_len);
            (u128::from(ip) & mask) == (u128::from(network) & mask)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RateLimitConfig;

    fn limiter() -> RateLimiter {
        let config = RateLimitConfig::default();
        RateLimiter::new(
            config.ip_config,
            config.behavioral_config,
            config.ddos_config,
            config.degradation_config,
        )
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn limit_is_enforced_with_retry_after() {
        let limiter = limiter();
        let addr = ip("203.0.113.7");
        assert!(limiter.check_limit_detailed(addr, 2).allowed);
        let second = limiter.check_limit_detailed(addr, 2);
        assert!(second.allowed);
        assert_eq!(second.remaining, 0);
        let third = limiter.check_limit_detailed(addr, 2);
        assert!(!third.allowed);
        assert!(third.retry_after.is_some());
        assert!(limiter.check_limit(addr, 2).is_err());
    }

    #[test]
    fn key_limits_are_isolated_per_key() {
        let limiter = limiter();
        let window = Duration::from_secs(60);
        assert!(limiter.check_key_limit("user:a", 1, window).allowed);
        assert!(!limiter.check_key_limit("user:a", 1, window).allowed);
        assert!(limiter.check_key_limit("user:b", 1, window).allowed);
        assert!(limiter
            .check_key_limit("POST /api/withdraw", 1, window)
            .allowed);
    }

    #[test]
    fn cidr_matching_is_real_not_string_prefix() {
        assert!(ip_in_cidr(ip("203.0.113.9"), "203.0.113.0/24"));
        assert!(!ip_in_cidr(ip("203.0.114.9"), "203.0.113.0/24"));
        assert!(ip_in_cidr(ip("203.0.113.9"), "203.0.0.0/16"));
        assert!(ip_in_cidr(ip("10.1.2.3"), "10.0.0.0/8"));
        assert!(!ip_in_cidr(ip("110.1.2.3"), "10.0.0.0/8"));
        assert!(ip_in_cidr(ip("203.0.113.9"), "203.0.113.9"));
        assert!(!ip_in_cidr(ip("203.0.113.9"), "203.0.113.90"));
        assert!(ip_in_cidr(ip("2001:db8::1"), "2001:db8::/32"));
        assert!(!ip_in_cidr(ip("2001:db9::1"), "2001:db8::/32"));
        assert!(!ip_in_cidr(ip("203.0.113.9"), "not-a-cidr"));
        assert!(!ip_in_cidr(ip("203.0.113.9"), "203.0.113.0/33"));
        assert!(!ip_in_cidr(ip("203.0.113.9"), "2001:db8::/32"));
    }

    #[test]
    fn tracked_keys_are_bounded_under_ip_rotation() {
        let limiter = limiter();
        limiter.set_max_tracked_keys(16);
        for i in 0..1_000u32 {
            let addr = IpAddr::from([198, 51, (i / 256) as u8, (i % 256) as u8]);
            limiter.check_limit_detailed(addr, 100);
        }
        assert!(limiter.tracked_count() <= 16);
    }

    #[test]
    fn blacklist_blocks_and_whitelist_bypasses() {
        let mut config = RateLimitConfig::default();
        config.ddos_config.blacklisted_ranges = vec!["203.0.113.0/24".to_string()];
        config.ddos_config.whitelisted_ips = vec!["198.51.100.0/24".to_string()];
        let limiter = RateLimiter::new(
            config.ip_config,
            config.behavioral_config,
            config.ddos_config,
            config.degradation_config,
        );
        let blocked = limiter.check_limit_detailed(ip("203.0.113.7"), 100);
        assert!(!blocked.allowed);
        assert_eq!(blocked.reason.as_deref(), Some("IP is blacklisted"));
        // Whitelisted range is never counted against the limit.
        for _ in 0..5 {
            assert!(limiter.check_limit_detailed(ip("198.51.100.7"), 1).allowed);
        }
    }
}
