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
/// Safe Haven Services Library
/// SAFE-HAVEN Backend Library
///
/// Provides core modules for:
/// - Fine-grained access control (issue #1122)
/// - Hash-chained audit logging (issue #1123)
/// - Rate limiting and DDoS protection (issue #1124)
/// - Synthetic monitoring and testing
/// - Performance tracking and regression detection
/// - Security framework: privacy analytics, incident response,
///   formal verification and threat modeling (`security`, #1126–#1129)
pub mod access_control;
pub mod audit_log;

pub mod budget_tracking;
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

#[cfg(test)]
pub mod tests;
pub mod security;
pub mod synthetic_monitoring;
pub mod synthetic_monitoring_api;
pub mod synthetic_tests;

#[cfg(test)]
pub mod tests;
pub mod synthetic_monitoring;
pub mod synthetic_monitoring_api;
pub mod synthetic_tests;

#[cfg(test)]
pub mod tests;
pub mod sharding;

#[cfg(test)]
pub mod tests;
pub mod synthetic_monitoring;
pub mod synthetic_tests;
pub mod synthetic_monitoring_api;

use audit_log::AuditLog;
use ddos_protection::DdosProtectionState;
use rate_limit::RateLimiter;
use std::sync::Arc;
use synthetic_monitoring::SyntheticMonitoringSystem;

/// Main application state shared across all handlers
pub struct AppState {
    pub rate_limiter: Arc<RateLimiter>,
    pub ddos_state: Arc<DdosProtectionState>,
    pub monitoring_system: Arc<SyntheticMonitoringSystem>,
    /// Hash-chained audit log for security-relevant events (issue #1123).
    pub audit_log: Arc<AuditLog>,
}
