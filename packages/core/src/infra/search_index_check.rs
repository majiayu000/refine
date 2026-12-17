//! Full-text index maintenance, run from the daily refresh instead of on open.
//!
//! Opening the database used to run the FTS5 `integrity-check` inside the
//! startup write transaction, in every process: about a second on a 2 GB
//! database and minutes under I/O pressure, with every other writer locked
//! out (a concurrent ingest failed with `database is locked`). That check also
//! never compared the external-content index with `items`, so it missed rows
//! the index had lost or kept. This check adds the comparison (`rank = 1`);
//! a failing index is rebuilt in one transaction and checked again.

use super::{configure_sqlite_connection, InfraError, InfraResult};
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use std::path::Path;

/// Outcome of [`check_search_index`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchIndexCheck {
    /// The index matched its structure and the `items` content.
    Healthy,
    /// The check failed; the index was rebuilt from `items` and now passes.
    Rebuilt,
}

/// Check the items full-text index of an existing database and repair it.
pub fn check_search_index(path: &Path) -> InfraResult<SearchIndexCheck> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(database_error)?;
    configure_sqlite_connection(&conn)?;
    check_and_repair(&conn)
}

pub(crate) fn check_and_repair(conn: &Connection) -> InfraResult<SearchIndexCheck> {
    if content_integrity(conn).is_ok() {
        return Ok(SearchIndexCheck::Healthy);
    }
    let tx =
        Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(database_error)?;
    tx.execute("INSERT INTO items_fts(items_fts) VALUES('rebuild')", [])
        .map_err(database_error)?;
    content_integrity(&tx).map_err(|error| {
        InfraError::Database(format!("items_fts still fails after rebuild: {error}"))
    })?;
    tx.commit().map_err(database_error)?;
    Ok(SearchIndexCheck::Rebuilt)
}

/// FTS5 integrity check that also compares the index with the content table.
fn content_integrity(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO items_fts(items_fts, rank) VALUES('integrity-check', 1)",
        [],
    )
}

fn database_error(error: rusqlite::Error) -> InfraError {
    InfraError::Database(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{check_and_repair, check_search_index, SearchIndexCheck};
    use crate::infra::prepare_sqlite_db;
    use rusqlite::Connection;

    fn prepared_with_items(conn: &Connection) {
        prepare_sqlite_db(conn).unwrap();
        for id in ["a", "b", "c"] {
            conn.execute(
                "INSERT INTO items (id, item_type, title, summary, content, tags, source, created_at, updated_at)
                 VALUES (?1, 'knowledge', 'rust tips ' || ?1, 'summary', 'content', '[]', NULL,
                         '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [id],
            )
            .unwrap();
        }
    }

    /// Remove one row from the index only, as a bypassed trigger would.
    fn drop_from_index(conn: &Connection, id: &str) {
        conn.execute(
            "INSERT INTO items_fts(items_fts, rowid, title, summary, content, tags)
             SELECT 'delete', rowid, title, summary, content, tags FROM items WHERE id = ?1",
            [id],
        )
        .unwrap();
    }

    fn matches(conn: &Connection) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM items_fts WHERE items_fts MATCH 'rust'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn healthy_index_is_left_alone() {
        let conn = Connection::open_in_memory().unwrap();
        prepared_with_items(&conn);
        assert_eq!(check_and_repair(&conn).unwrap(), SearchIndexCheck::Healthy);
        assert_eq!(matches(&conn), 3);
    }

    #[test]
    fn index_missing_a_content_row_is_rebuilt() {
        let conn = Connection::open_in_memory().unwrap();
        prepared_with_items(&conn);
        drop_from_index(&conn, "b");
        assert_eq!(matches(&conn), 2);

        assert_eq!(check_and_repair(&conn).unwrap(), SearchIndexCheck::Rebuilt);
        assert_eq!(matches(&conn), 3);
        assert_eq!(check_and_repair(&conn).unwrap(), SearchIndexCheck::Healthy);
    }

    #[test]
    fn opening_no_longer_checks_or_repairs_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("refine.db");
        let conn = Connection::open(&path).unwrap();
        prepared_with_items(&conn);
        drop_from_index(&conn, "a");
        prepare_sqlite_db(&conn).unwrap();
        assert_eq!(matches(&conn), 2, "open repaired the index");
        drop(conn);

        assert_eq!(
            check_search_index(&path).unwrap(),
            SearchIndexCheck::Rebuilt
        );
        let conn = Connection::open(&path).unwrap();
        assert_eq!(matches(&conn), 3);
    }

    #[test]
    fn missing_database_is_an_error_not_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("absent.db");
        assert!(check_search_index(&path).is_err());
        assert!(!path.exists());
    }
}
