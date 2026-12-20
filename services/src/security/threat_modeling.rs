//! Threat modeling (Issue #1129).
//!
//! A STRIDE-based risk assessment framework: assets are registered,
//! threats against them are scored (likelihood × impact), mitigations
//! reduce the residual risk multiplicatively, and the model can answer
//! the two questions a review actually asks — *what is our highest
//! residual risk?* and *which asset/STRIDE combinations have we not
//! considered at all?*  Accepting a risk requires a written rationale
//! and an expiry, and expired acceptances resurface automatically
//! instead of being forgotten.

use serde::Serialize;
use std::collections::HashSet;

/// STRIDE threat categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Stride {
    Spoofing,
    Tampering,
    Repudiation,
    InformationDisclosure,
    DenialOfService,
    ElevationOfPrivilege,
}

impl Stride {
    pub fn all() -> [Stride; 6] {
        [
            Stride::Spoofing,
            Stride::Tampering,
            Stride::Repudiation,
            Stride::InformationDisclosure,
            Stride::DenialOfService,
            Stride::ElevationOfPrivilege,
        ]
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Asset {
    pub name: String,
    pub description: String,
    /// Data-flow / trust-boundary notes for reviewers.
    pub trust_boundary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Mitigation {
    pub description: String,
    /// Fraction of risk removed, in `[0.0, 1.0]`.
    pub effectiveness: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ThreatStatus {
    Open,
    Mitigated,
    Transferred,
    Accepted { rationale: String, expires_at: u64 },
}

#[derive(Debug, Clone, Serialize)]
pub struct Threat {
    pub id: u64,
    pub asset: String,
    pub category: Stride,
    pub title: String,
    /// 1 (rare) ..= 5 (expected).
    pub likelihood: u8,
    /// 1 (negligible) ..= 5 (funds / safety critical).
    pub impact: u8,
    pub mitigations: Vec<Mitigation>,
    pub status: ThreatStatus,
}

impl Threat {
    /// Inherent risk before mitigations, 1..=25.
    pub fn risk_score(&self) -> u32 {
        self.likelihood as u32 * self.impact as u32
    }

    /// Residual risk after mitigations: each mitigation removes its
    /// effectiveness fraction of what remains, so stacking mitigations
    /// has diminishing returns and can never reach exactly zero.
    pub fn residual_risk(&self) -> f64 {
        let mut residual = self.risk_score() as f64;
        for mitigation in &self.mitigations {
            residual *= 1.0 - mitigation.effectiveness.clamp(0.0, 1.0);
        }
        residual
    }

    pub fn risk_band(&self) -> &'static str {
        match self.residual_risk() {
            r if r >= 15.0 => "critical",
            r if r >= 8.0 => "high",
            r if r >= 4.0 => "medium",
            _ => "low",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreatError {
    UnknownAsset(String),
    UnknownThreat(u64),
    /// Likelihood/impact must be in 1..=5.
    InvalidScore,
    /// Mitigation effectiveness must be in [0.0, 1.0].
    InvalidEffectiveness,
    /// Risk acceptance needs a rationale and a future expiry.
    InvalidAcceptance,
}

impl std::fmt::Display for ThreatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ThreatError::UnknownAsset(name) => write!(f, "unknown asset {name}"),
            ThreatError::UnknownThreat(id) => write!(f, "unknown threat {id}"),
            ThreatError::InvalidScore => write!(f, "likelihood/impact must be in 1..=5"),
            ThreatError::InvalidEffectiveness => {
                write!(f, "mitigation effectiveness must be in [0.0, 1.0]")
            }
            ThreatError::InvalidAcceptance => {
                write!(f, "risk acceptance requires a rationale and a future expiry")
            }
        }
    }
}

impl std::error::Error for ThreatError {}

#[derive(Default)]
pub struct ThreatModel {
    assets: Vec<Asset>,
    threats: Vec<Threat>,
    next_id: u64,
}

impl ThreatModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_asset(&mut self, name: &str, description: &str, trust_boundary: &str) {
        if self.assets.iter().any(|a| a.name == name) {
            return;
        }
        self.assets.push(Asset {
            name: name.to_string(),
            description: description.to_string(),
            trust_boundary: trust_boundary.to_string(),
        });
    }

    pub fn add_threat(
        &mut self,
        asset: &str,
        category: Stride,
        title: &str,
        likelihood: u8,
        impact: u8,
    ) -> Result<u64, ThreatError> {
        if !self.assets.iter().any(|a| a.name == asset) {
            return Err(ThreatError::UnknownAsset(asset.to_string()));
        }
        if !(1..=5).contains(&likelihood) || !(1..=5).contains(&impact) {
            return Err(ThreatError::InvalidScore);
        }
        self.next_id += 1;
        let id = self.next_id;
        self.threats.push(Threat {
            id,
            asset: asset.to_string(),
            category,
            title: title.to_string(),
            likelihood,
            impact,
            mitigations: Vec::new(),
            status: ThreatStatus::Open,
        });
        Ok(id)
    }

    fn threat_mut(&mut self, id: u64) -> Result<&mut Threat, ThreatError> {
        self.threats
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or(ThreatError::UnknownThreat(id))
    }

    pub fn add_mitigation(
        &mut self,
        id: u64,
        description: &str,
        effectiveness: f64,
    ) -> Result<(), ThreatError> {
        if !(0.0..=1.0).contains(&effectiveness) || !effectiveness.is_finite() {
            return Err(ThreatError::InvalidEffectiveness);
        }
        let threat = self.threat_mut(id)?;
        threat.mitigations.push(Mitigation {
            description: description.to_string(),
            effectiveness,
        });
        if threat.status == ThreatStatus::Open {
            threat.status = ThreatStatus::Mitigated;
        }
        Ok(())
    }

    /// Accept a residual risk.  Requires a rationale and an expiry in the
    /// future so acceptance is a reviewed decision, not a shrug.
    pub fn accept_risk(
        &mut self,
        id: u64,
        rationale: &str,
        expires_at: u64,
        now: u64,
    ) -> Result<(), ThreatError> {
        if rationale.trim().is_empty() || expires_at <= now {
            return Err(ThreatError::InvalidAcceptance);
        }
        let threat = self.threat_mut(id)?;
        threat.status = ThreatStatus::Accepted {
            rationale: rationale.to_string(),
            expires_at,
        };
        Ok(())
    }

    /// Accepted risks whose review date has passed.
    pub fn expired_acceptances(&self, now: u64) -> Vec<&Threat> {
        self.threats
            .iter()
            .filter(|t| match &t.status {
                ThreatStatus::Accepted { expires_at, .. } => now >= *expires_at,
                _ => false,
            })
            .collect()
    }

    /// `(asset, category)` pairs with no threat considered yet — the
    /// completeness check that stops a model from only covering the
    /// threats somebody happened to think of.
    pub fn coverage_gaps(&self) -> Vec<(String, Stride)> {
        let covered: HashSet<(&str, Stride)> = self
            .threats
            .iter()
            .map(|t| (t.asset.as_str(), t.category))
            .collect();
        let mut gaps = Vec::new();
        for asset in &self.assets {
            for category in Stride::all() {
                if !covered.contains(&(asset.name.as_str(), category)) {
                    gaps.push((asset.name.clone(), category));
                }
            }
        }
        gaps
    }

    /// Open/mitigated threats ordered by residual risk, highest first.
    pub fn prioritized(&self) -> Vec<&Threat> {
        let mut out: Vec<&Threat> = self
            .threats
            .iter()
            .filter(|t| matches!(t.status, ThreatStatus::Open | ThreatStatus::Mitigated))
            .collect();
        out.sort_by(|a, b| {
            b.residual_risk()
                .partial_cmp(&a.residual_risk())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.id.cmp(&b.id))
        });
        out
    }

    pub fn threats(&self) -> &[Threat] {
        &self.threats
    }

    /// Count of prioritized threats per risk band, for dashboards.
    pub fn band_counts(&self) -> Vec<(&'static str, usize)> {
        ["critical", "high", "medium", "low"]
            .iter()
            .map(|band| {
                (
                    *band,
                    self.prioritized()
                        .iter()
                        .filter(|t| t.risk_band() == *band)
                        .count(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> ThreatModel {
        let mut m = ThreatModel::new();
        m.add_asset("vault contract", "holds user deposits", "on-chain");
        m.add_asset("api", "backend service", "internet-facing");
        m
    }

    #[test]
    fn scoring_mitigation_and_priority() {
        let mut m = model();
        let drain = m
            .add_threat(
                "vault contract",
                Stride::ElevationOfPrivilege,
                "admin key compromise drains vault",
                2,
                5,
            )
            .unwrap();
        let spam = m
            .add_threat("api", Stride::DenialOfService, "request flooding", 5, 2)
            .unwrap();
        assert_eq!(m.threats()[0].risk_score(), 10);

        // Multisig + timelock removes most of the drain risk.
        m.add_mitigation(drain, "multisig admin", 0.8).unwrap();
        m.add_mitigation(drain, "withdrawal timelock", 0.5).unwrap();
        let residual = m.threats()[0].residual_risk();
        assert!((residual - 1.0).abs() < 1e-9, "{residual}");
        assert_eq!(m.threats()[0].risk_band(), "low");

        // Unmitigated flooding now outranks it.
        let prioritized = m.prioritized();
        assert_eq!(prioritized[0].id, spam);
        assert_eq!(m.band_counts()[1], ("high", 1));
    }

    #[test]
    fn coverage_gaps_list_unconsidered_stride_cells() {
        let mut m = model();
        m.add_threat("api", Stride::Spoofing, "session hijack", 3, 3)
            .unwrap();
        let gaps = m.coverage_gaps();
        // 2 assets x 6 categories - 1 covered = 11 gaps.
        assert_eq!(gaps.len(), 11);
        assert!(gaps.contains(&("vault contract".to_string(), Stride::Tampering)));
        assert!(!gaps.contains(&("api".to_string(), Stride::Spoofing)));
    }

    #[test]
    fn validation_and_risk_acceptance_expiry() {
        let mut m = model();
        assert_eq!(
            m.add_threat("nope", Stride::Spoofing, "x", 1, 1),
            Err(ThreatError::UnknownAsset("nope".to_string()))
        );
        assert_eq!(
            m.add_threat("api", Stride::Spoofing, "x", 0, 1),
            Err(ThreatError::InvalidScore)
        );
        let id = m
            .add_threat("api", Stride::Repudiation, "no audit trail", 2, 2)
            .unwrap();
        assert_eq!(
            m.add_mitigation(id, "logging", 1.5),
            Err(ThreatError::InvalidEffectiveness)
        );
        assert_eq!(
            m.accept_risk(id, "", 1_000, 0),
            Err(ThreatError::InvalidAcceptance)
        );
        assert_eq!(
            m.accept_risk(id, "low impact", 100, 100),
            Err(ThreatError::InvalidAcceptance)
        );
        m.accept_risk(id, "low impact, revisit quarterly", 1_000, 0)
            .unwrap();
        assert!(m.expired_acceptances(999).is_empty());
        assert_eq!(m.expired_acceptances(1_000).len(), 1);
        // Accepted threats leave the prioritized list until they expire
        // and are re-reviewed.
        assert!(m.prioritized().is_empty());
    }
}
