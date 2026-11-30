//! `loot.db`: what each installation sent, nothing else (no address, no account, no character).

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

use super::aggregate::Contribution;
use super::check::{Checked, Kind};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS loot_contributors (
    install    TEXT    PRIMARY KEY,
    updated_at INTEGER NOT NULL  -- Unix seconds
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS loot_contrib_npcs (
    install TEXT    NOT NULL,
    npc_id  INTEGER NOT NULL,
    kills   INTEGER NOT NULL,
    skins   INTEGER NOT NULL,
    PRIMARY KEY (install, npc_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS loot_contrib (
    install  TEXT    NOT NULL,
    npc_id   INTEGER NOT NULL,
    kind     TEXT    NOT NULL,  -- loot, skin
    item_id  INTEGER NOT NULL,
    drops    INTEGER NOT NULL,
    quantity INTEGER NOT NULL,
    PRIMARY KEY (install, npc_id, kind, item_id)
) WITHOUT ROWID;
";

/// Cheap to clone (a connection pool).
#[derive(Clone)]
pub struct LootDb {
    pool: SqlitePool,
}

impl LootDb {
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
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        sqlx::raw_sql(SCHEMA).execute(&pool).await?;
        Ok(Self { pool })
    }

    /// Replaces the whole contribution of `install`, in one transaction.
    pub async fn replace(&self, install: &str, now: i64, checked: &Checked) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        delete_in(&mut tx, install).await?;
        sqlx::query("INSERT INTO loot_contributors (install, updated_at) VALUES (?, ?)")
            .bind(install)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        for n in &checked.npcs {
            sqlx::query(
                "INSERT INTO loot_contrib_npcs (install, npc_id, kills, skins) VALUES (?, ?, ?, ?)",
            )
            .bind(install)
            .bind(n.npc_id)
            .bind(n.kills)
            .bind(n.skins)
            .execute(&mut *tx)
            .await?;
        }
        for (kind, i) in &checked.items {
            sqlx::query(
                "INSERT INTO loot_contrib (install, npc_id, kind, item_id, drops, quantity) \
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(install)
            .bind(i.npc_id)
            .bind(kind.as_str())
            .bind(i.item_id)
            .bind(i.drops)
            .bind(i.quantity)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Removes the contribution of `install` (nothing to remove is not an error).
    pub async fn delete(&self, install: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        delete_in(&mut tx, install).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Every contribution, for the aggregate.
    pub async fn load_all(&self) -> Result<Vec<Contribution>> {
        let mut by_install: HashMap<String, Contribution> =
            sqlx::query_scalar::<_, String>("SELECT install FROM loot_contributors")
                .fetch_all(&self.pool)
                .await?
                .into_iter()
                .map(|install| (install, Contribution::default()))
                .collect();
        let npcs: Vec<(String, i64, i64, i64)> =
            sqlx::query_as("SELECT install, npc_id, kills, skins FROM loot_contrib_npcs")
                .fetch_all(&self.pool)
                .await?;
        for (install, npc, kills, skins) in npcs {
            if let Some(c) = by_install.get_mut(&install) {
                c.npcs.insert(npc, (kills, skins));
            }
        }
        let items: Vec<(String, i64, String, i64, i64, i64)> = sqlx::query_as(
            "SELECT install, npc_id, kind, item_id, drops, quantity FROM loot_contrib",
        )
        .fetch_all(&self.pool)
        .await?;
        for (install, npc, kind, item, drops, quantity) in items {
            if let (Some(c), Some(kind)) = (by_install.get_mut(&install), Kind::parse(&kind)) {
                c.items.insert((npc, kind, item), (drops, quantity));
            }
        }
        Ok(by_install.into_values().collect())
    }
}

async fn delete_in(tx: &mut sqlx::SqliteConnection, install: &str) -> Result<()> {
    for sql in [
        "DELETE FROM loot_contrib WHERE install = ?",
        "DELETE FROM loot_contrib_npcs WHERE install = ?",
        "DELETE FROM loot_contributors WHERE install = ?",
    ] {
        sqlx::query(sql).bind(install).execute(&mut *tx).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::check::{ItemLine, NpcLine};
    use super::*;

    fn sent(kills: i64, drops: i64) -> Checked {
        Checked {
            npcs: vec![NpcLine {
                npc_id: 1,
                kills,
                skins: 0,
            }],
            items: vec![(
                Kind::Loot,
                ItemLine {
                    npc_id: 1,
                    kind: "loot".into(),
                    item_id: 2,
                    drops,
                    quantity: drops,
                },
            )],
            dropped: 0,
        }
    }

    #[tokio::test]
    async fn a_second_upload_replaces_the_first_and_delete_empties() {
        let db = LootDb::memory().await.unwrap();
        db.replace("a", 1, &sent(10, 3)).await.unwrap();
        db.replace("b", 1, &sent(5, 1)).await.unwrap();
        db.replace("a", 2, &sent(20, 4)).await.unwrap();
        let all = db.load_all().await.unwrap();
        assert_eq!(all.len(), 2);
        let mut kills: Vec<i64> = all.iter().map(|c| c.npcs[&1].0).collect();
        kills.sort_unstable();
        assert_eq!(kills, [5, 20]);
        assert!(all.iter().any(|c| c.items[&(1, Kind::Loot, 2)] == (4, 4)));
        db.delete("a").await.unwrap();
        db.delete("never-there").await.unwrap();
        let all = db.load_all().await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].npcs[&1].0, 5);
    }
}
