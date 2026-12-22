//! The server's SQLite database: the index of the raw snapshots, the fetch log and the prices
//! served to the app (`db/prices`).

use std::path::Path;

use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

use crate::aggregate::ItemPrices;
use crate::sales::ItemSales;

mod cache;
mod prices;
mod sales;

pub use prices::PriceRow;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS houses (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL,
    first_seen INTEGER NOT NULL,  -- Unix seconds
    last_seen  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS raw_snapshots (
    house         INTEGER NOT NULL,
    kind          TEXT    NOT NULL,  -- auctions, commodities
    fetched_at    INTEGER NOT NULL,  -- first fetch with this content, Unix seconds
    last_seen     INTEGER NOT NULL,  -- last fetch that still returned it
    last_modified TEXT,              -- Last-Modified header, as sent by Battle.net
    sha256        BLOB    NOT NULL,  -- of the uncompressed body
    path          TEXT,              -- relative to the data folder; NULL when not written (disk full) or purged
    raw_bytes     INTEGER NOT NULL,
    bytes         INTEGER NOT NULL,  -- compressed size, 0 when not written; kept once purged
    auctions      INTEGER NOT NULL,
    aggregated    INTEGER NOT NULL DEFAULT 0,  -- 1 once its rows are in prices
    sales_done    INTEGER NOT NULL DEFAULT 0,  -- 1 once compared with the version before (sales)
    PRIMARY KEY (house, kind, fetched_at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS fetch_log (
    ts     INTEGER NOT NULL,
    house  INTEGER NOT NULL,
    kind   TEXT    NOT NULL,
    status TEXT    NOT NULL,  -- new, same, not_modified, skipped, error
    ms     INTEGER NOT NULL,
    error  TEXT
);
CREATE INDEX IF NOT EXISTS fetch_log_ts ON fetch_log (ts);
";

/// Cheap to clone (a connection pool).
#[derive(Clone)]
pub struct Db {
    pool: SqlitePool,
    /// `latest` per house; see `cache`.
    latest: cache::LatestCache,
}

/// The newest snapshot of one listing.
#[derive(Debug, sqlx::FromRow)]
pub struct Last {
    pub fetched_at: i64,
    pub last_modified: Option<String>,
    pub sha256: Vec<u8>,
}

/// A house as listed by `/v1/houses`.
#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct HouseSummary {
    pub id: i64,
    pub name: String,
    /// Newest content of either listing (Unix seconds): the `ts` of its prices.
    pub last_update: Option<i64>,
    /// Last time Battle.net answered for it.
    pub last_check: Option<i64>,
}

/// A raw file to delete.
#[derive(Debug, sqlx::FromRow)]
pub struct OldRaw {
    pub house: i64,
    pub kind: String,
    pub fetched_at: i64,
    pub path: String,
}

pub struct NewSnapshot<'a> {
    pub house: u32,
    pub kind: &'a str,
    pub fetched_at: i64,
    pub last_modified: Option<&'a str>,
    pub sha256: &'a [u8],
    pub path: Option<&'a str>,
    pub raw_bytes: u64,
    pub bytes: u64,
    pub auctions: u64,
}

/// Creates what is missing: tables, then columns that older databases lack.
async fn migrate(pool: &SqlitePool) -> Result<()> {
    sqlx::raw_sql(SCHEMA).execute(pool).await?;
    sqlx::raw_sql(prices::SCHEMA).execute(pool).await?;
    sqlx::raw_sql(sales::SCHEMA).execute(pool).await?;
    // Databases made before `prices` (2026-11-25): their snapshots get priced at start-up;
    // before `sales`: their sales are computed at start-up.
    if !has_column(pool, "aggregated").await? {
        sqlx::raw_sql("ALTER TABLE raw_snapshots ADD COLUMN aggregated INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }
    if !has_column(pool, "sales_done").await? {
        sqlx::raw_sql("ALTER TABLE raw_snapshots ADD COLUMN sales_done INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }
    Ok(())
}

async fn has_column(pool: &SqlitePool, column: &str) -> Result<bool> {
    let found: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('raw_snapshots') WHERE name = ?",
    )
    .bind(column)
    .fetch_one(pool)
    .await?;
    Ok(found > 0)
}

impl Db {
    pub async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
        Self::with(options).await
    }

    #[cfg(test)]
    pub async fn memory() -> Result<Self> {
        Self::with(SqliteConnectOptions::new().in_memory(true)).await
    }

    async fn with(options: SqliteConnectOptions) -> Result<Self> {
        // One writer (the collector) and a few reads: one connection is plenty.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        migrate(&pool).await?;
        Ok(Self {
            pool,
            latest: cache::LatestCache::default(),
        })
    }

    pub async fn upsert_house(&self, id: u32, name: &str, now: i64) -> Result<()> {
        sqlx::query(
            "INSERT INTO houses (id, name, first_seen, last_seen) VALUES (?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, last_seen = excluded.last_seen",
        )
        .bind(id)
        .bind(name)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn houses(&self) -> Result<Vec<HouseSummary>> {
        Ok(sqlx::query_as(
            "SELECT h.id, h.name, MAX(r.fetched_at) AS last_update, MAX(r.last_seen) AS last_check
             FROM houses h LEFT JOIN raw_snapshots r ON r.house = h.id
             GROUP BY h.id ORDER BY h.id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn last_snapshot(&self, house: u32, kind: &str) -> Result<Option<Last>> {
        Ok(sqlx::query_as(
            "SELECT fetched_at, last_modified, sha256 FROM raw_snapshots
             WHERE house = ? AND kind = ? ORDER BY fetched_at DESC LIMIT 1",
        )
        .bind(house)
        .bind(kind)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The content of `fetched_at` was returned again at `now`.
    pub async fn touch_snapshot(
        &self,
        house: u32,
        kind: &str,
        fetched_at: i64,
        now: i64,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE raw_snapshots SET last_seen = ? WHERE house = ? AND kind = ? AND fetched_at = ?",
        )
        .bind(now)
        .bind(house)
        .bind(kind)
        .bind(fetched_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// A new snapshot, its prices and its sales, together.
    pub async fn insert_snapshot(
        &self,
        s: &NewSnapshot<'_>,
        rows: &[ItemPrices],
        sales: &[ItemSales],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO raw_snapshots (house, kind, fetched_at, last_seen, last_modified, sha256,
                                        path, raw_bytes, bytes, auctions, aggregated, sales_done)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, 1)",
        )
        .bind(s.house)
        .bind(s.kind)
        .bind(s.fetched_at)
        .bind(s.fetched_at)
        .bind(s.last_modified)
        .bind(s.sha256)
        .bind(s.path)
        .bind(s.raw_bytes as i64)
        .bind(s.bytes as i64)
        .bind(s.auctions as i64)
        .execute(&mut *tx)
        .await?;
        prices::insert(&mut tx, s.house, s.fetched_at, rows).await?;
        sales::add(&mut tx, s.house, s.fetched_at, sales).await?;
        tx.commit().await?;
        self.latest.invalidate(s.house);
        Ok(())
    }

    pub async fn log_fetch(
        &self,
        (ts, house, kind): (i64, u32, &str),
        status: &str,
        ms: u64,
        error: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO fetch_log (ts, house, kind, status, ms, error) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(ts)
        .bind(house)
        .bind(kind)
        .bind(status)
        .bind(ms as i64)
        .bind(error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn purge_log(&self, before: i64) -> Result<()> {
        sqlx::query("DELETE FROM fetch_log WHERE ts < ?")
            .bind(before)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Up to `limit` raw files of snapshots fetched before `before` that nothing needs any more.
    /// Kept: those whose prices or sales are still to compute, the newest of each listing (the
    /// next version is compared with it), and every one of a listing that has a comparison left
    /// to do.
    pub async fn old_raws(&self, before: i64, limit: u32) -> Result<Vec<OldRaw>> {
        Ok(sqlx::query_as(
            "SELECT house, kind, fetched_at, path FROM raw_snapshots r
             WHERE fetched_at < ? AND path IS NOT NULL AND aggregated = 1
               AND fetched_at < (SELECT MAX(n.fetched_at) FROM raw_snapshots n
                                 WHERE n.house = r.house AND n.kind = r.kind)
               AND NOT EXISTS (SELECT 1 FROM raw_snapshots p
                               WHERE p.house = r.house AND p.kind = r.kind
                                 AND p.sales_done = 0 AND p.path IS NOT NULL)
             LIMIT ?",
        )
        .bind(before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Their files are deleted.
    pub async fn forget_raws(&self, raws: &[OldRaw]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for r in raws {
            sqlx::query(
                "UPDATE raw_snapshots SET path = NULL
                 WHERE house = ? AND kind = ? AND fetched_at = ?",
            )
            .bind(r.house)
            .bind(&r.kind)
            .bind(r.fetched_at)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// When a listing last answered (new or unchanged content), for `/health`.
    pub async fn last_success(&self) -> Result<Option<i64>> {
        Ok(
            sqlx::query_scalar("SELECT MAX(last_seen) FROM raw_snapshots")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    #[cfg(test)]
    pub async fn set_sales_done(&self, fetched_at: i64, done: bool) {
        sqlx::query("UPDATE raw_snapshots SET sales_done = ? WHERE fetched_at = ?")
            .bind(done)
            .bind(fetched_at)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    #[cfg(test)]
    pub async fn count(&self, table_query: &'static str) -> i64 {
        sqlx::query_scalar(table_query)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}
