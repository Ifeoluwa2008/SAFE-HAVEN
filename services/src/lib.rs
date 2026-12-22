/// SAFE-HAVEN backend service library.
///
/// Provides rate limiting, DDoS protection, audit logging, synthetic
/// monitoring, access control, and supporting service functionality.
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
pub mod security;
pub mod sharding;
pub mod synthetic_monitoring;
pub mod synthetic_monitoring_api;
pub mod synthetic_tests;
#[cfg(test)]
pub mod tests;

use audit_log::AuditLog;
use ddos_protection::DdosProtectionState;
use rate_limit::RateLimiter;
use std::sync::Arc;
use synthetic_monitoring::SyntheticMonitoringSystem;

/// Shared state provided to API handlers.
pub struct AppState {
    pub rate_limiter: Arc<RateLimiter>,
    pub ddos_state: Arc<DdosProtectionState>,
    pub monitoring_system: Arc<SyntheticMonitoringSystem>,
    pub audit_log: Arc<AuditLog>,
}
