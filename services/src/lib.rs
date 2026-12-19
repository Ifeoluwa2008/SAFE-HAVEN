/// SAFE-HAVEN Backend Library
///
/// Provides core modules for:
/// - Rate limiting and DDoS protection
/// - Synthetic monitoring and testing
/// - Performance tracking and regression detection
/// - Security framework: privacy analytics, incident response,
///   formal verification and threat modeling (`security`, #1126–#1129)

pub mod config;
pub mod ddos_protection;
pub mod handlers;
pub mod middleware;
pub mod models;
pub mod rate_limit;
pub mod security;
pub mod synthetic_monitoring;
pub mod synthetic_monitoring_api;
pub mod synthetic_tests;

#[cfg(test)]
pub mod tests;

use ddos_protection::DdosProtectionState;
use rate_limit::RateLimiter;
use synthetic_monitoring::SyntheticMonitoringSystem;
use std::sync::Arc;

/// Main application state shared across all handlers
pub struct AppState {
    pub rate_limiter: Arc<RateLimiter>,
    pub ddos_state: Arc<DdosProtectionState>,
    pub monitoring_system: Arc<SyntheticMonitoringSystem>,
}
