//! The SQLite database: one file in WAL mode, migrated every time it's opened.

pub mod events;
pub mod maintenance;
pub mod models;
pub mod network;
pub mod processes;
pub mod samples;
pub mod schema;
pub mod usage;
pub mod weekly;
pub mod writer;

use crate::config::Prices;
use diesel::connection::SimpleConnection;
use diesel::{Connection, SqliteConnection};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};

pub const MIGRATIONS: EmbeddedMigrations = embed_migrations!();

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Opens the database at `path`, creating and migrating it as needed. `":memory:"` works for tests.
pub fn open(path: &str) -> Result<SqliteConnection, Error> {
    let mut conn = SqliteConnection::establish(path)?;
    // auto_vacuum only takes effect when set before the first table is created.
    conn.batch_execute(
        "PRAGMA auto_vacuum = INCREMENTAL;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )?;
    conn.run_pending_migrations(MIGRATIONS)?;
    usage::set_prices(&mut conn, Prices::default())?;
    Ok(conn)
}
