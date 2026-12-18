use std::sync::LazyLock;

use rusqlite::Connection;
use rusqlite_migration::{Migrations, M};

use crate::persistence::store::{PersistenceError, StoreResult};

const PRAGMAS: &str = "PRAGMA journal_mode=WAL;PRAGMA foreign_keys=ON;PRAGMA synchronous=NORMAL;PRAGMA busy_timeout=5000;";

// Append-only migration list: never edit or reorder shipped SQL files.
static MIGRATIONS: LazyLock<Migrations<'static>> = LazyLock::new(|| {
    Migrations::new(vec![
        M::up(include_str!("migrations/0001_initial_schema.sql")),
        M::up(include_str!("migrations/0002_checkpoints.sql")),
    ])
});

/// Embedded schema migration registry tracked via SQLite `PRAGMA user_version`.
pub fn migrations() -> &'static Migrations<'static> {
    &MIGRATIONS
}

/// Configure WAL pragmas and apply pending embedded SQLite migrations.
pub fn initialize(conn: &mut Connection) -> StoreResult<()> {
    conn.execute_batch(PRAGMAS)?;
    migrations()
        .to_latest(conn)
        .map_err(|e| PersistenceError::Db(e.to_string()))
}
