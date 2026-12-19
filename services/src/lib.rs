/// SAFE-HAVEN Backend Library
///
/// Provides core modules for:
/// - Rate limiting and DDoS protection
/// - Key management (HSM-backed key lifecycle, issue #1121)
/// - Synthetic monitoring and testing
/// - Performance tracking and regression detection
///
/// This library contains all core service implementations and can be used
/// for integration testing and documentation. Duplicate module declarations
/// that prevented compilation were removed in the #1119 security review.
pub mod config;
pub mod ddos_protection;
pub mod handlers;
pub mod key_management;
pub mod middleware;
pub mod models;
pub mod rate_limit;
pub mod synthetic_monitoring;
pub mod synthetic_monitoring_api;
pub mod synthetic_tests;

#[cfg(test)]
pub mod tests;

use ddos_protection::DdosProtectionState;
use rate_limit::RateLimiter;
use std::sync::Arc;
use synthetic_monitoring::SyntheticMonitoringSystem;

/// Main application state shared across all handlers
pub struct AppState {
    pub rate_limiter: Arc<RateLimiter>,
    pub ddos_state: Arc<DdosProtectionState>,
    pub monitoring_system: Arc<SyntheticMonitoringSystem>,
}
