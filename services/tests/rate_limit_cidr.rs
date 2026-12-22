use safe_haven_backend::{
    config::{
        BehavioralLimitConfig, DdosMitigationConfig, GracefulDegradationConfig, IpRateLimitConfig,
    },
    rate_limit::RateLimiter,
};
use std::net::IpAddr;

fn limiter_with_blacklist(ranges: Vec<&str>) -> RateLimiter {
    let mut config = DdosMitigationConfig::default();
    config.blacklisted_ranges = ranges.into_iter().map(str::to_owned).collect();

    RateLimiter::new(
        IpRateLimitConfig::default(),
        BehavioralLimitConfig::default(),
        config,
        GracefulDegradationConfig::default(),
    )
}

#[test]
fn blacklist_matches_ipv4_and_ipv6_cidrs_without_blocking_neighbors() {
    let limiter = limiter_with_blacklist(vec!["198.51.100.0/24", "2001:db8::/32"]);

    assert!(
        !limiter
            .check_limit_detailed("198.51.100.42".parse::<IpAddr>().unwrap(), 10)
            .allowed
    );
    assert!(
        !limiter
            .check_limit_detailed("2001:db8::42".parse::<IpAddr>().unwrap(), 10)
            .allowed
    );
    assert!(
        limiter
            .check_limit_detailed("198.51.101.42".parse::<IpAddr>().unwrap(), 10)
            .allowed
    );
}
