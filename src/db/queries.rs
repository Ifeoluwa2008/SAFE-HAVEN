//! Database query layer.
//!
//! Provides paginated access to list queries. Pagination uses an
//! offset/limit standard: callers pass a `Pagination` describing the
//! requested page, and receive a `Paginated<T>` containing the page of
//! results plus the total number of matching rows.

use serde::{Deserialize, Serialize};

/// Default number of items returned when the client does not specify a limit.
pub const DEFAULT_PAGE_SIZE: u32 = 100;

/// Hard upper bound on the number of items a single page may return.
pub const MAX_PAGE_SIZE: u32 = 100;

/// Pagination parameters accepted by list endpoints.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Pagination {
    /// Zero-based page index. Defaults to the first page.
    #[serde(default)]
    pub page: u32,
    /// Requested page size. Clamped to `MAX_PAGE_SIZE`.
    #[serde(default = "default_limit")]
    pub limit: u32,
}

fn default_limit() -> u32 {
    DEFAULT_PAGE_SIZE
}

impl Default for Pagination {
    fn default() -> Self {
        Self {
            page: 0,
            limit: DEFAULT_PAGE_SIZE,
        }
    }
}

impl Pagination {
    /// Build a validated pagination request, enforcing the maximum page size.
    pub fn new(page: u32, limit: u32) -> Self {
        Self {
            page,
            limit: limit.clamp(1, MAX_PAGE_SIZE),
        }
    }

    /// Number of rows to skip before returning results.
    pub fn offset(&self) -> u64 {
        u64::from(self.page) * u64::from(self.limit)
    }

    /// Number of rows to return for this page.
    pub fn limit(&self) -> u32 {
        self.limit.clamp(1, MAX_PAGE_SIZE)
    }
}

/// A page of results together with pagination metadata.
#[derive(Debug, Clone, Serialize)]
pub struct Paginated<T> {
    /// Items contained in the current page.
    pub items: Vec<T>,
    /// Total number of rows matching the query, ignoring pagination.
    pub total: u64,
    /// Zero-based page index of this response.
    pub page: u32,
    /// Page size used for this response.
    pub limit: u32,
}

impl<T> Paginated<T> {
    /// Assemble a paginated response from a page of items and the total count.
    pub fn new(items: Vec<T>, total: u64, pagination: Pagination) -> Self {
        Self {
            items,
            total,
            page: pagination.page,
            limit: pagination.limit(),
        }
    }

    /// Whether another page of results exists after this one.
    pub fn has_next(&self) -> bool {
        self.offset_end() < self.total
    }

    fn offset_end(&self) -> u64 {
        u64::from(self.page) * u64::from(self.limit) + self.items.len() as u64
    }
}

/// Build the `LIMIT`/`OFFSET` clause for a paginated query.
///
/// Returns a fragment safe to append to a `SELECT` statement along with the
/// bound values, so callers never interpolate user input into SQL.
pub fn limit_offset_clause(pagination: Pagination) -> (&'static str, u32, u64) {
    (" LIMIT ? OFFSET ?", pagination.limit(), pagination.offset())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_page_size_is_capped() {
        let p = Pagination::default();
        assert_eq!(p.limit(), DEFAULT_PAGE_SIZE);
        assert!(p.limit() <= MAX_PAGE_SIZE);
    }

    #[test]
    fn limit_is_clamped_to_max() {
        let p = Pagination::new(0, 10_000);
        assert_eq!(p.limit(), MAX_PAGE_SIZE);
    }

    #[test]
    fn limit_is_at_least_one() {
        let p = Pagination::new(0, 0);
        assert_eq!(p.limit(), 1);
    }

    #[test]
    fn offset_is_page_times_limit() {
        let p = Pagination::new(3, 25);
        assert_eq!(p.offset(), 75);
    }

    #[test]
    fn paginated_reports_total_and_next() {
        let p = Pagination::new(0, 10);
        let page = Paginated::new(vec![1, 2, 3], 42, p);
        assert_eq!(page.total, 42);
        assert_eq!(page.limit, 10);
        assert!(page.has_next());
    }

    #[test]
    fn last_page_has_no_next() {
        let p = Pagination::new(4, 10);
        let page = Paginated::new(vec![1, 2], 42, p);
        assert!(!page.has_next());
    }

    #[test]
    fn clause_binds_limit_and_offset() {
        let (sql, limit, offset) = limit_offset_clause(Pagination::new(2, 20));
        assert_eq!(sql, " LIMIT ? OFFSET ?");
        assert_eq!(limit, 20);
        assert_eq!(offset, 40);
    }
}

// ---------------------------------------------------------------------------
// Query and indexing optimization (issue #1136)
//
// Offset pagination forces the database to scan and discard `offset` rows
// on every page, so deep pages get linearly slower. Keyset (cursor)
// pagination seeks directly through the `(depositor, unlock_time, id)`
// index instead: each page costs O(page size) regardless of depth.
// ---------------------------------------------------------------------------

/// Index DDL backing the hot query paths. `IF NOT EXISTS` keeps the
/// migration idempotent; run once at startup/migration time, never per
/// request.
pub const INDEX_DDL: &[&str] = &[
    // Deposit list for a wallet, ordered by unlock time (keyset pages).
    "CREATE INDEX IF NOT EXISTS idx_deposits_depositor_unlock_id \
     ON deposits (depositor, unlock_time, id)",
    // Unlock sweep: everything maturing before a timestamp.
    "CREATE INDEX IF NOT EXISTS idx_deposits_unlock_time \
     ON deposits (unlock_time) WHERE withdrawn_at IS NULL",
    // Per-token totals without scanning other tokens' rows.
    "CREATE INDEX IF NOT EXISTS idx_deposits_token_depositor \
     ON deposits (token, depositor)",
];

/// A keyset cursor: the sort key of the last row of the previous page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeysetCursor {
    pub unlock_time: i64,
    pub id: u64,
}

/// One keyset page plus the cursor for the next page, if any.
#[derive(Debug, Clone, Serialize)]
pub struct KeysetPage<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<KeysetCursor>,
}

/// Build the keyset-paginated deposit query.
///
/// Returns SQL with bound placeholders only — cursor values are returned
/// separately for binding, never interpolated. Fetches `limit + 1` rows
/// so the caller can tell whether another page exists without a
/// separate `COUNT(*)` scan.
pub fn keyset_deposits_query(cursor: Option<KeysetCursor>, limit: u32) -> (String, Vec<i64>) {
    let limit = i64::from(limit.clamp(1, MAX_PAGE_SIZE)) + 1;
    match cursor {
        Some(cursor) => (
            "SELECT id, depositor, token, amount, unlock_time, penalty_bps \
             FROM deposits \
             WHERE depositor = ? AND (unlock_time, id) > (?, ?) \
             ORDER BY unlock_time, id LIMIT ?"
                .to_string(),
            vec![cursor.unlock_time, cursor.id as i64, limit],
        ),
        None => (
            "SELECT id, depositor, token, amount, unlock_time, penalty_bps \
             FROM deposits WHERE depositor = ? \
             ORDER BY unlock_time, id LIMIT ?"
                .to_string(),
            vec![limit],
        ),
    }
}

/// Trim the `limit + 1` probe row and derive the next cursor.
pub fn keyset_page<T>(
    mut rows: Vec<T>,
    limit: u32,
    cursor_of: impl Fn(&T) -> KeysetCursor,
) -> KeysetPage<T> {
    let limit = limit.clamp(1, MAX_PAGE_SIZE) as usize;
    let next_cursor = if rows.len() > limit {
        rows.truncate(limit);
        rows.last().map(&cursor_of)
    } else {
        None
    };
    KeysetPage { items: rows, next_cursor }
}

/// Build a bound `IN (?, ?, ...)` placeholder list for batch lookups
/// (issue #1134), replacing N single-row queries with one indexed scan.
/// Returns `None` for an empty id set so callers skip the query entirely
/// instead of emitting invalid `IN ()` SQL.
pub fn in_clause_placeholders(count: usize) -> Option<String> {
    if count == 0 {
        return None;
    }
    let mut clause = String::with_capacity(count * 2 + 1);
    clause.push('(');
    for i in 0..count {
        if i > 0 {
            clause.push_str(", ");
        }
        clause.push('?');
    }
    clause.push(')');
    Some(clause)
}

#[cfg(test)]
mod keyset_tests {
    use super::*;

    #[test]
    fn first_page_has_no_cursor_predicate() {
        let (sql, binds) = keyset_deposits_query(None, 25);
        assert!(!sql.contains("(unlock_time, id) >"));
        assert_eq!(binds, vec![26]); // limit + 1 probe row
    }

    #[test]
    fn cursor_page_seeks_through_index() {
        let cursor = KeysetCursor { unlock_time: 1_700_000_000, id: 42 };
        let (sql, binds) = keyset_deposits_query(Some(cursor), 25);
        assert!(sql.contains("(unlock_time, id) > (?, ?)"));
        assert_eq!(binds, vec![1_700_000_000, 42, 26]);
    }

    #[test]
    fn probe_row_yields_next_cursor() {
        let rows: Vec<(i64, u64)> = (0..11).map(|i| (100 + i, i as u64)).collect();
        let page = keyset_page(rows, 10, |&(unlock_time, id)| KeysetCursor { unlock_time, id });
        assert_eq!(page.items.len(), 10);
        assert_eq!(page.next_cursor, Some(KeysetCursor { unlock_time: 109, id: 9 }));
    }

    #[test]
    fn last_page_has_no_next_cursor() {
        let rows: Vec<(i64, u64)> = vec![(100, 0), (101, 1)];
        let page = keyset_page(rows, 10, |&(unlock_time, id)| KeysetCursor { unlock_time, id });
        assert_eq!(page.next_cursor, None);
    }

    #[test]
    fn in_clause_binds_every_id() {
        assert_eq!(in_clause_placeholders(0), None);
        assert_eq!(in_clause_placeholders(1).as_deref(), Some("(?)"));
        assert_eq!(in_clause_placeholders(3).as_deref(), Some("(?, ?, ?)"));
    }

    #[test]
    fn index_ddl_is_idempotent() {
        assert!(INDEX_DDL.iter().all(|ddl| ddl.contains("IF NOT EXISTS")));
    }
}
