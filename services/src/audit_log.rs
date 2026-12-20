//! Comprehensive, tamper-evident audit logging (issue #1123).
//!
//! Every security-relevant event is appended to a hash chain: each entry
//! carries the SHA-256 of the previous entry, so deleting, reordering, or
//! editing a recorded event breaks `verify_chain`. Entries are immutable
//! through the public API — there is no update or delete — and retention
//! trimming only drops the oldest entries, keeping the chain verifiable
//! from the oldest retained entry onward (its `prev_hash` is the anchor).
//!
//! This lives in the services crate (the workspace backend). The older
//! audit sketch under the repository-root `src/audit/` is not part of any
//! workspace crate and is not compiled.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Taxonomy of security-relevant events captured for compliance and
/// incident investigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SecurityEvent {
    Login {
        user: String,
        success: bool,
        reason: Option<String>,
    },
    Logout {
        user: String,
    },
    DataAccess {
        user: String,
        resource: String,
        purpose: String,
    },
    DataModification {
        user: String,
        resource: String,
        purpose: String,
    },
    PermissionChange {
        actor: String,
        subject: String,
        old_value: String,
        new_value: String,
    },
    AccessDenied {
        user: String,
        permission: String,
        resource: String,
    },
    RateLimitExceeded {
        key: String,
        limit: u32,
    },
    SecretDetected {
        location: String,
        rule: String,
    },
}

impl SecurityEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            SecurityEvent::Login { .. } => "login",
            SecurityEvent::Logout { .. } => "logout",
            SecurityEvent::DataAccess { .. } => "data_access",
            SecurityEvent::DataModification { .. } => "data_modification",
            SecurityEvent::PermissionChange { .. } => "permission_change",
            SecurityEvent::AccessDenied { .. } => "access_denied",
            SecurityEvent::RateLimitExceeded { .. } => "rate_limit_exceeded",
            SecurityEvent::SecretDetected { .. } => "secret_detected",
        }
    }

    /// The acting principal, when the event has one.
    pub fn actor(&self) -> Option<&str> {
        match self {
            SecurityEvent::Login { user, .. }
            | SecurityEvent::Logout { user }
            | SecurityEvent::DataAccess { user, .. }
            | SecurityEvent::DataModification { user, .. }
            | SecurityEvent::AccessDenied { user, .. } => Some(user),
            SecurityEvent::PermissionChange { actor, .. } => Some(actor),
            SecurityEvent::RateLimitExceeded { .. }
            | SecurityEvent::SecretDetected { .. } => None,
        }
    }
}

/// One immutable, hash-chained audit entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditEntry {
    /// Monotonically increasing sequence number, assigned on append.
    pub sequence: u64,
    /// Unix timestamp (seconds) when the event was recorded.
    pub timestamp: u64,
    pub event: SecurityEvent,
    /// Hex SHA-256 of the previous entry (`GENESIS_HASH` for the first).
    pub prev_hash: String,
    /// Hex SHA-256 over `prev_hash || sequence || timestamp || event-json`.
    pub hash: String,
}

pub const GENESIS_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

/// Default number of entries retained.
pub const DEFAULT_RETENTION: usize = 10_000;

struct Inner {
    entries: VecDeque<AuditEntry>,
    next_sequence: u64,
    last_hash: String,
}

/// Append-only audit log with bounded retention.
pub struct AuditLog {
    inner: Mutex<Inner>,
    retention: usize,
}

impl AuditLog {
    pub fn new(retention: usize) -> Self {
        AuditLog {
            inner: Mutex::new(Inner {
                entries: VecDeque::new(),
                next_sequence: 0,
                last_hash: GENESIS_HASH.to_string(),
            }),
            retention: retention.max(1),
        }
    }

    /// Record an event and return the stored entry. Sequence assignment,
    /// hashing, and append happen under one lock, so concurrent writers
    /// cannot fork the chain.
    pub fn record(&self, event: SecurityEvent) -> AuditEntry {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.record_at(event, timestamp)
    }

    /// Record with an explicit timestamp (tests, imported events).
    pub fn record_at(&self, event: SecurityEvent, timestamp: u64) -> AuditEntry {
        let mut inner = self.inner.lock().expect("audit log poisoned");
        let sequence = inner.next_sequence;
        inner.next_sequence += 1;
        let prev_hash = inner.last_hash.clone();
        let hash = entry_hash(&prev_hash, sequence, timestamp, &event);
        let entry = AuditEntry {
            sequence,
            timestamp,
            event,
            prev_hash,
            hash: hash.clone(),
        };
        inner.last_hash = hash;
        inner.entries.push_back(entry.clone());
        while inner.entries.len() > self.retention {
            inner.entries.pop_front();
        }
        entry
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("audit log poisoned").entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Entries matching an optional actor and/or event kind, oldest first.
    pub fn query(&self, actor: Option<&str>, kind: Option<&str>) -> Vec<AuditEntry> {
        let inner = self.inner.lock().expect("audit log poisoned");
        inner
            .entries
            .iter()
            .filter(|e| actor.is_none_or(|a| e.event.actor() == Some(a)))
            .filter(|e| kind.is_none_or(|k| e.event.kind() == k))
            .cloned()
            .collect()
    }

    /// Entries recorded in `[from, to]` unix seconds, oldest first.
    pub fn query_range(&self, from: u64, to: u64) -> Vec<AuditEntry> {
        let inner = self.inner.lock().expect("audit log poisoned");
        inner
            .entries
            .iter()
            .filter(|e| e.timestamp >= from && e.timestamp <= to)
            .cloned()
            .collect()
    }

    /// Recompute every retained entry's hash and linkage. Returns the
    /// sequence number of the first broken entry, if any.
    pub fn verify_chain(&self) -> Result<(), u64> {
        let inner = self.inner.lock().expect("audit log poisoned");
        let mut expected_prev: Option<&str> = None;
        for entry in &inner.entries {
            if let Some(prev) = expected_prev {
                if entry.prev_hash != prev {
                    return Err(entry.sequence);
                }
            }
            let recomputed = entry_hash(
                &entry.prev_hash,
                entry.sequence,
                entry.timestamp,
                &entry.event,
            );
            if recomputed != entry.hash {
                return Err(entry.sequence);
            }
            expected_prev = Some(&entry.hash);
        }
        Ok(())
    }

    /// JSON-lines export for shipping to external log storage.
    pub fn export_json_lines(&self) -> String {
        let inner = self.inner.lock().expect("audit log poisoned");
        let mut out = String::new();
        for entry in &inner.entries {
            if let Ok(line) = serde_json::to_string(entry) {
                out.push_str(&line);
                out.push('\n');
            }
        }
        out
    }
}

impl Default for AuditLog {
    fn default() -> Self {
        Self::new(DEFAULT_RETENTION)
    }
}

fn entry_hash(prev_hash: &str, sequence: u64, timestamp: u64, event: &SecurityEvent) -> String {
    let event_json = serde_json::to_string(event).unwrap_or_default();
    let mut buf = Vec::with_capacity(prev_hash.len() + 16 + event_json.len());
    buf.extend_from_slice(prev_hash.as_bytes());
    buf.extend_from_slice(&sequence.to_be_bytes());
    buf.extend_from_slice(&timestamp.to_be_bytes());
    buf.extend_from_slice(event_json.as_bytes());
    hex(&sha256(&buf))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

/// Minimal SHA-256 (FIPS 180-4). The services crate has no hashing
/// dependency, and the audit chain needs a real collision-resistant hash —
/// `std`'s `DefaultHasher` is explicitly not one.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(user: &str, success: bool) -> SecurityEvent {
        SecurityEvent::Login {
            user: user.to_string(),
            success,
            reason: None,
        }
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn entries_are_sequenced_and_hash_chained() {
        let log = AuditLog::new(100);
        let first = log.record_at(login("alice", true), 100);
        let second = log.record_at(login("bob", false), 101);
        assert_eq!(first.sequence, 0);
        assert_eq!(second.sequence, 1);
        assert_eq!(first.prev_hash, GENESIS_HASH);
        assert_eq!(second.prev_hash, first.hash);
        assert_eq!(log.verify_chain(), Ok(()));
    }

    #[test]
    fn tampering_breaks_the_chain() {
        let log = AuditLog::new(100);
        log.record_at(login("alice", true), 100);
        log.record_at(login("bob", true), 101);
        // Simulate an attacker editing history in place.
        {
            let mut inner = log.inner.lock().unwrap();
            inner.entries[0].event = login("mallory", true);
        }
        assert_eq!(log.verify_chain(), Err(0));
    }

    #[test]
    fn retention_trims_oldest_and_chain_still_verifies() {
        let log = AuditLog::new(3);
        for i in 0..5 {
            log.record_at(login("alice", true), 100 + i);
        }
        assert_eq!(log.len(), 3);
        assert_eq!(log.query(None, None)[0].sequence, 2);
        assert_eq!(log.verify_chain(), Ok(()));
    }

    #[test]
    fn query_filters_by_actor_kind_and_range() {
        let log = AuditLog::new(100);
        log.record_at(login("alice", true), 100);
        log.record_at(login("bob", false), 200);
        log.record_at(
            SecurityEvent::PermissionChange {
                actor: "admin".to_string(),
                subject: "alice".to_string(),
                old_value: "viewer".to_string(),
                new_value: "operator".to_string(),
            },
            300,
        );
        assert_eq!(log.query(Some("alice"), None).len(), 1);
        assert_eq!(log.query(None, Some("login")).len(), 2);
        assert_eq!(log.query(Some("admin"), Some("permission_change")).len(), 1);
        assert_eq!(log.query_range(150, 300).len(), 2);
    }

    #[test]
    fn export_is_json_lines_with_hashes() {
        let log = AuditLog::new(100);
        log.record_at(login("alice", true), 100);
        let exported = log.export_json_lines();
        let line = exported.lines().next().expect("one line");
        let value: serde_json::Value = serde_json::from_str(line).expect("valid json");
        assert_eq!(value["event"]["kind"], "login");
        assert_eq!(value["prev_hash"], GENESIS_HASH);
        assert_eq!(value["hash"].as_str().map(str::len), Some(64));
    }
}
