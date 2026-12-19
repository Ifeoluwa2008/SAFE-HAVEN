//! Integration tests for the multi-service backend (issue #1113).
//!
//! These exercise the services together the way `main.rs` wires them:
//! configuration defaults feed `init_ddos_protection`, the resulting rate
//! limiter is shared through `AppState`, and the HTTP handlers report the
//! protection state. They replace the previous placeholder tests, which
//! asserted nothing.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use safe_haven_backend::config::{
    BehavioralLimitConfig, Config, DdosMitigationConfig, GracefulDegradationConfig,
    IpRateLimitConfig, RateLimitConfig,
};
use safe_haven_backend::ddos_protection::{
    init_ddos_protection, DdosProtectionConfig, DdosProtectionState, ProtectionContext,
};
use safe_haven_backend::handlers;
use safe_haven_backend::models::{HealthResponse, UserTier};
use safe_haven_backend::rate_limit::RateLimiter;
use safe_haven_backend::synthetic_monitoring::SyntheticMonitoringSystem;
use safe_haven_backend::AppState;

fn ip(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(a, b, c, d))
}

fn limiter_with(ddos: DdosMitigationConfig, window: Duration) -> RateLimiter {
    RateLimiter::new(
        IpRateLimitConfig { window_duration: window, ..IpRateLimitConfig::default() },
        BehavioralLimitConfig::default(),
        ddos,
        GracefulDegradationConfig::default(),
    )
}

fn default_limiter() -> RateLimiter {
    limiter_with(DdosMitigationConfig::default(), Duration::from_secs(60))
}

#[test]
fn config_defaults_match_documented_tier_limits() {
    let config = RateLimitConfig::default();
    assert_eq!(config.ip_config.default_requests_per_minute, 1_000);
    assert_eq!(config.ip_config.authenticated_requests_per_minute, 2_000);
    assert_eq!(config.ip_config.premium_requests_per_minute, 10_000);
    assert_eq!(config.ip_config.window_duration, Duration::from_secs(60));
    // Loopback is whitelisted by default so local health checks never throttle.
    assert!(config.ddos_config.whitelisted_ips.iter().any(|w| w == "127.0.0.1"));
}

#[test]
fn rate_limiter_allows_up_to_limit_then_rejects() {
    let limiter = default_limiter();
    let client = ip(203, 0, 113, 7);
    for remaining in (0..5).rev() {
        assert_eq!(limiter.check_limit(client, 5), Ok(remaining));
    }
    let err = limiter.check_limit(client, 5).expect_err("sixth request must be rejected");
    assert!(err.contains("Rate limit exceeded"), "unexpected error: {err}");
    // A different client has its own budget.
    assert_eq!(limiter.check_limit(ip(203, 0, 113, 8), 5), Ok(4));
}

#[test]
fn whitelisted_ip_bypasses_limit_and_blacklisted_range_is_rejected() {
    let limiter = limiter_with(
        DdosMitigationConfig {
            blacklisted_ranges: vec!["198.51.100.0/24".to_string()],
            ..DdosMitigationConfig::default()
        },
        Duration::from_secs(60),
    );
    // Whitelisted loopback is never counted against the limit.
    for _ in 0..100 {
        assert_eq!(limiter.check_limit(ip(127, 0, 0, 1), 1), Ok(1));
    }
    assert!(limiter.is_whitelisted(ip(127, 0, 0, 1)));
    // Blacklisted range is rejected on the first request.
    assert!(limiter.is_blacklisted(ip(198, 51, 100, 9)));
    let err = limiter.check_limit(ip(198, 51, 100, 9), 1_000).expect_err("blacklisted");
    assert!(err.contains("blacklisted"), "unexpected error: {err}");
}

#[test]
fn rate_limit_window_resets_after_expiry() {
    let limiter = limiter_with(DdosMitigationConfig::default(), Duration::from_millis(30));
    let client = ip(203, 0, 113, 20);
    assert_eq!(limiter.check_limit(client, 1), Ok(0));
    assert!(limiter.check_limit(client, 1).is_err());
    std::thread::sleep(Duration::from_millis(45));
    assert_eq!(limiter.check_limit(client, 1), Ok(0), "budget must reset with the window");
}

#[test]
fn graceful_degradation_prioritizes_critical_endpoints_under_load() {
    let limiter = default_limiter();
    // Below the degradation threshold nothing is prioritized.
    limiter.set_system_load(10.0);
    assert!(!limiter.should_prioritize("/health"));
    // Above it, critical endpoints are prioritized and others are not.
    limiter.set_system_load(95.0);
    assert!(limiter.should_prioritize("/health"));
    assert!(limiter.should_prioritize("/api/auth/login"));
    assert!(!limiter.should_prioritize("/api/analytics"));
    // Load is clamped to a sane range.
    limiter.set_system_load(250.0);
    assert_eq!(limiter.get_system_load(), 100.0);
}

#[test]
fn concurrent_clients_do_not_share_or_lose_budget() {
    let limiter = Arc::new(default_limiter());
    let mut handles = Vec::new();
    for host in 1..=8u8 {
        let limiter = Arc::clone(&limiter);
        handles.push(std::thread::spawn(move || {
            let client = ip(203, 0, 113, host);
            (0..50).filter(|_| limiter.check_limit(client, 50).is_ok()).count()
        }));
    }
    for handle in handles {
        assert_eq!(handle.join().expect("worker panicked"), 50);
    }
}

fn app_state() -> Arc<AppState> {
    let config = Config::from_env();
    let rate_limiter = Arc::new(RateLimiter::new(
        config.rate_limit.ip_config.clone(),
        config.rate_limit.behavioral_config.clone(),
        config.rate_limit.ddos_config.clone(),
        config.rate_limit.degradation_config.clone(),
    ));
    let ddos_state: Arc<DdosProtectionState> = init_ddos_protection(
        config.rate_limit.ip_config,
        config.rate_limit.behavioral_config,
        config.rate_limit.ddos_config,
        config.rate_limit.degradation_config,
        DdosProtectionConfig::default(),
    );
    Arc::new(AppState {
        rate_limiter,
        ddos_state,
        monitoring_system: Arc::new(SyntheticMonitoringSystem::default()),
    })
}

#[test]
fn app_state_wires_config_into_ddos_protection() {
    let state = app_state();
    assert!(state.ddos_state.config.enable_ip_rate_limiting);
    assert!(state.ddos_state.config.enable_ddos_detection);
    // The limiter inside the DDoS state enforces limits end to end.
    let client = ip(203, 0, 113, 99);
    assert!(state.ddos_state.rate_limiter.check_limit(client, 1).is_ok());
    assert!(state.ddos_state.rate_limiter.check_limit(client, 1).is_err());
    // Protection context carries the request identity through the stack.
    let ctx = ProtectionContext::from_request_header(client, "/api/status".to_string());
    assert_eq!(ctx.ip, client);
    assert_eq!(ctx.endpoint, "/api/status");
}

#[test]
fn handlers_report_health_and_protection_status() {
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let health = runtime.block_on(handlers::health_check());
    assert_eq!(health.0.status, "healthy");
    assert!(!health.0.version.is_empty());

    let state = app_state();
    state.ddos_state.rate_limiter.set_system_load(42.0);
    let status = runtime.block_on(handlers::status(axum::extract::State(state)));
    assert!(status.0.protected);
    assert!(status.0.rate_limiting_active);
    assert!(status.0.ddos_detection_active);
    assert_eq!(status.0.current_load_percentage, 42.0);

    let direct = HealthResponse::ok();
    assert_eq!(direct.status, "healthy");
    assert!(direct.timestamp > 0);
}

#[test]
fn user_tiers_are_distinct() {
    assert_ne!(UserTier::Free, UserTier::Authenticated);
    assert_ne!(UserTier::Authenticated, UserTier::Premium);
    let config = RateLimitConfig::default();
    assert!(config.ip_config.premium_requests_per_minute
        > config.ip_config.authenticated_requests_per_minute);
    assert!(config.ip_config.authenticated_requests_per_minute
        > config.ip_config.default_requests_per_minute);
}
