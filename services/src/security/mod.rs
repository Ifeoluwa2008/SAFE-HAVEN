//! Security framework modules.
//!
//! * [`privacy_analytics`] — privacy-preserving monitoring (#1126)
//! * [`incident_response`] — incident + vulnerability management (#1127)
//! * [`formal_verification`] — invariants and bounded model checking (#1128)
//! * [`threat_modeling`] — STRIDE risk assessment (#1129)
//!
//! See `docs/SECURITY_FRAMEWORK.md` for how the pieces fit together.

pub mod formal_verification;
pub mod incident_response;
pub mod privacy_analytics;
pub mod threat_modeling;
