//! Incident response and vulnerability management (Issue #1127).
//!
//! The operational counterpart to `INCIDENT_RESPONSE.md`: the severity
//! levels, acknowledgement targets and workflow in that document are
//! enforced here as a state machine instead of living only in prose, and
//! vulnerabilities get the same treatment (formal intake, severity-based
//! remediation deadlines, overdue reporting) so neither process depends
//! on somebody remembering a table.

use serde::Serialize;
use std::collections::HashMap;

const MINUTE: u64 = 60;
const HOUR: u64 = 3_600;
const DAY: u64 = 86_400;

/// Severity levels from `INCIDENT_RESPONSE.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Severity {
    Sev1,
    Sev2,
    Sev3,
    Sev4,
}

impl Severity {
    /// Time from detection to acknowledgement (incident lead assigned).
    pub fn ack_target_secs(&self) -> u64 {
        match self {
            Severity::Sev1 => 5 * MINUTE,
            Severity::Sev2 => 15 * MINUTE,
            Severity::Sev3 => HOUR,
            Severity::Sev4 => DAY,
        }
    }

    /// Remediation deadline for a vulnerability of this severity.
    pub fn vuln_remediation_secs(&self) -> u64 {
        match self {
            Severity::Sev1 => 7 * DAY,
            Severity::Sev2 => 30 * DAY,
            Severity::Sev3 => 90 * DAY,
            Severity::Sev4 => 180 * DAY,
        }
    }
}

/// Incident lifecycle, mirroring the documented workflow:
/// detect → triage → mitigate → monitor → resolve → post-mortem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum IncidentStatus {
    Detected,
    Triaged,
    Mitigating,
    Monitoring,
    Resolved,
    PostMortemComplete,
}

impl IncidentStatus {
    fn can_transition_to(&self, next: IncidentStatus) -> bool {
        use IncidentStatus::*;
        matches!(
            (self, next),
            (Detected, Triaged)
                | (Triaged, Mitigating)
                | (Mitigating, Monitoring)
                | (Monitoring, Mitigating) // regression while monitoring
                | (Monitoring, Resolved)
                | (Resolved, PostMortemComplete)
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineEntry {
    pub at: u64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Incident {
    pub id: u64,
    pub title: String,
    pub severity: Severity,
    pub status: IncidentStatus,
    pub detected_at: u64,
    pub acknowledged_at: Option<u64>,
    pub resolved_at: Option<u64>,
    pub lead: Option<String>,
    pub timeline: Vec<TimelineEntry>,
}

impl Incident {
    /// True when the acknowledgement target has been missed (or was missed
    /// before acknowledgement finally happened).
    pub fn ack_breached(&self, now: u64) -> bool {
        let deadline = self.detected_at + self.severity.ack_target_secs();
        match self.acknowledged_at {
            Some(at) => at > deadline,
            None => now > deadline,
        }
    }

    pub fn time_to_resolve_secs(&self) -> Option<u64> {
        self.resolved_at.map(|at| at - self.detected_at)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncidentError {
    NotFound(u64),
    InvalidTransition {
        from: IncidentStatus,
        to: IncidentStatus,
    },
    /// SEV1/SEV2 incidents must name a lead at acknowledgement time.
    LeadRequired,
    InvalidVulnTransition {
        from: VulnStatus,
        to: VulnStatus,
    },
}

impl std::fmt::Display for IncidentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IncidentError::NotFound(id) => write!(f, "incident {id} not found"),
            IncidentError::InvalidTransition { from, to } => {
                write!(f, "invalid incident transition {from:?} -> {to:?}")
            }
            IncidentError::LeadRequired => {
                write!(f, "SEV1/SEV2 incidents require an incident lead")
            }
            IncidentError::InvalidVulnTransition { from, to } => {
                write!(f, "invalid vulnerability transition {from:?} -> {to:?}")
            }
        }
    }
}

impl std::error::Error for IncidentError {}

#[derive(Default)]
pub struct IncidentRegistry {
    next_id: u64,
    incidents: HashMap<u64, Incident>,
}

impl IncidentRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(&mut self, title: &str, severity: Severity, detected_at: u64) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.incidents.insert(
            id,
            Incident {
                id,
                title: title.to_string(),
                severity,
                status: IncidentStatus::Detected,
                detected_at,
                acknowledged_at: None,
                resolved_at: None,
                lead: None,
                timeline: vec![TimelineEntry {
                    at: detected_at,
                    note: "detected".to_string(),
                }],
            },
        );
        id
    }

    pub fn get(&self, id: u64) -> Option<&Incident> {
        self.incidents.get(&id)
    }

    /// Acknowledge and assign the lead.  SEV1/SEV2 require a named lead,
    /// per the escalation procedure.
    pub fn acknowledge(
        &mut self,
        id: u64,
        lead: Option<&str>,
        at: u64,
    ) -> Result<(), IncidentError> {
        let incident = self
            .incidents
            .get_mut(&id)
            .ok_or(IncidentError::NotFound(id))?;
        if matches!(incident.severity, Severity::Sev1 | Severity::Sev2) && lead.is_none() {
            return Err(IncidentError::LeadRequired);
        }
        incident.acknowledged_at = Some(at);
        incident.lead = lead.map(str::to_string);
        incident.timeline.push(TimelineEntry {
            at,
            note: format!("acknowledged, lead={}", lead.unwrap_or("unassigned")),
        });
        Ok(())
    }

    pub fn transition(
        &mut self,
        id: u64,
        next: IncidentStatus,
        at: u64,
        note: &str,
    ) -> Result<(), IncidentError> {
        let incident = self
            .incidents
            .get_mut(&id)
            .ok_or(IncidentError::NotFound(id))?;
        if !incident.status.can_transition_to(next) {
            return Err(IncidentError::InvalidTransition {
                from: incident.status,
                to: next,
            });
        }
        incident.status = next;
        if next == IncidentStatus::Resolved {
            incident.resolved_at = Some(at);
        }
        incident.timeline.push(TimelineEntry {
            at,
            note: note.to_string(),
        });
        Ok(())
    }

    /// Raise severity (escalation).  Lowering is a triage decision and is
    /// recorded on the timeline, but never below the current status rules.
    pub fn set_severity(
        &mut self,
        id: u64,
        severity: Severity,
        at: u64,
    ) -> Result<(), IncidentError> {
        let incident = self
            .incidents
            .get_mut(&id)
            .ok_or(IncidentError::NotFound(id))?;
        incident.timeline.push(TimelineEntry {
            at,
            note: format!("severity {:?} -> {:?}", incident.severity, severity),
        });
        incident.severity = severity;
        Ok(())
    }

    /// Incidents whose acknowledgement target is breached and which are
    /// not yet resolved — the escalation list.
    pub fn ack_breaches(&self, now: u64) -> Vec<&Incident> {
        let mut out: Vec<&Incident> = self
            .incidents
            .values()
            .filter(|i| i.status != IncidentStatus::Resolved && i.ack_breached(now))
            .collect();
        out.sort_by_key(|i| i.id);
        out
    }

    /// Mean time to resolve across resolved incidents, if any.
    pub fn mean_time_to_resolve_secs(&self) -> Option<f64> {
        let durations: Vec<u64> = self
            .incidents
            .values()
            .filter_map(|i| i.time_to_resolve_secs())
            .collect();
        if durations.is_empty() {
            None
        } else {
            Some(durations.iter().sum::<u64>() as f64 / durations.len() as f64)
        }
    }
}

// ── Vulnerability management ─────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VulnStatus {
    Reported,
    Triaged,
    FixInProgress,
    Fixed,
    Verified,
    Disclosed,
    /// Accepted as a known risk; still tracked and still reported overdue
    /// once its remediation deadline passes without re-review.
    RiskAccepted,
}

impl VulnStatus {
    fn can_transition_to(&self, next: VulnStatus) -> bool {
        use VulnStatus::*;
        matches!(
            (self, next),
            (Reported, Triaged)
                | (Triaged, FixInProgress)
                | (Triaged, RiskAccepted)
                | (FixInProgress, Fixed)
                | (Fixed, Verified)
                | (Verified, Disclosed)
                | (RiskAccepted, FixInProgress) // re-review decides to fix
        )
    }

    fn is_open(&self) -> bool {
        !matches!(self, VulnStatus::Verified | VulnStatus::Disclosed)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Vulnerability {
    pub id: u64,
    pub title: String,
    pub severity: Severity,
    pub status: VulnStatus,
    pub discovered_at: u64,
    /// Severity-derived remediation deadline.
    pub due_at: u64,
    pub fixed_at: Option<u64>,
}

impl Vulnerability {
    pub fn is_overdue(&self, now: u64) -> bool {
        self.status.is_open() && now > self.due_at
    }
}

#[derive(Default)]
pub struct VulnRegistry {
    next_id: u64,
    vulns: HashMap<u64, Vulnerability>,
}

impl VulnRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn report(&mut self, title: &str, severity: Severity, discovered_at: u64) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.vulns.insert(
            id,
            Vulnerability {
                id,
                title: title.to_string(),
                severity,
                status: VulnStatus::Reported,
                discovered_at,
                due_at: discovered_at + severity.vuln_remediation_secs(),
                fixed_at: None,
            },
        );
        id
    }

    pub fn get(&self, id: u64) -> Option<&Vulnerability> {
        self.vulns.get(&id)
    }

    pub fn transition(
        &mut self,
        id: u64,
        next: VulnStatus,
        at: u64,
    ) -> Result<(), IncidentError> {
        let vuln = self.vulns.get_mut(&id).ok_or(IncidentError::NotFound(id))?;
        if !vuln.status.can_transition_to(next) {
            return Err(IncidentError::InvalidVulnTransition {
                from: vuln.status,
                to: next,
            });
        }
        vuln.status = next;
        if next == VulnStatus::Fixed {
            vuln.fixed_at = Some(at);
        }
        Ok(())
    }

    pub fn overdue(&self, now: u64) -> Vec<&Vulnerability> {
        let mut out: Vec<&Vulnerability> =
            self.vulns.values().filter(|v| v.is_overdue(now)).collect();
        out.sort_by_key(|v| (v.severity, v.id));
        out
    }

    pub fn open_count_by_severity(&self, severity: Severity) -> usize {
        self.vulns
            .values()
            .filter(|v| v.severity == severity && v.status.is_open())
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incident_lifecycle_and_ack_sla() {
        let mut reg = IncidentRegistry::new();
        let id = reg.open("withdrawals failing", Severity::Sev1, 1_000);
        // SEV1 without a lead is rejected.
        assert_eq!(reg.acknowledge(id, None, 1_100), Err(IncidentError::LeadRequired));
        reg.acknowledge(id, Some("alice"), 1_100).unwrap();
        assert!(!reg.get(id).unwrap().ack_breached(2_000));

        // Skipping states is rejected.
        assert!(reg
            .transition(id, IncidentStatus::Resolved, 1_200, "done")
            .is_err());
        for (status, at) in [
            (IncidentStatus::Triaged, 1_200),
            (IncidentStatus::Mitigating, 1_300),
            (IncidentStatus::Monitoring, 1_400),
            (IncidentStatus::Resolved, 2_000),
            (IncidentStatus::PostMortemComplete, 3_000),
        ] {
            reg.transition(id, status, at, "step").unwrap();
        }
        assert_eq!(reg.get(id).unwrap().time_to_resolve_secs(), Some(1_000));
        assert_eq!(reg.mean_time_to_resolve_secs(), Some(1_000.0));
    }

    #[test]
    fn unacknowledged_sev2_breaches_after_15_minutes() {
        let mut reg = IncidentRegistry::new();
        let id = reg.open("confirmed vuln", Severity::Sev2, 0);
        assert!(reg.ack_breaches(15 * 60).is_empty());
        let breaches = reg.ack_breaches(15 * 60 + 1);
        assert_eq!(breaches.len(), 1);
        assert_eq!(breaches[0].id, id);
    }

    #[test]
    fn vulnerability_deadlines_and_overdue() {
        let mut reg = VulnRegistry::new();
        let critical = reg.report("auth bypass", Severity::Sev1, 0);
        let low = reg.report("verbose error", Severity::Sev4, 0);
        assert_eq!(reg.get(critical).unwrap().due_at, 7 * DAY);
        assert_eq!(reg.get(low).unwrap().due_at, 180 * DAY);

        // Cannot jump straight to Fixed.
        assert!(reg.transition(critical, VulnStatus::Fixed, 10).is_err());
        reg.transition(critical, VulnStatus::Triaged, 10).unwrap();
        reg.transition(critical, VulnStatus::FixInProgress, 20).unwrap();

        let overdue = reg.overdue(8 * DAY);
        assert_eq!(overdue.len(), 1);
        assert_eq!(overdue[0].id, critical);
        assert_eq!(reg.open_count_by_severity(Severity::Sev1), 1);

        reg.transition(critical, VulnStatus::Fixed, 8 * DAY).unwrap();
        reg.transition(critical, VulnStatus::Verified, 8 * DAY + 1).unwrap();
        assert!(reg.overdue(9 * DAY).is_empty());
    }
}
