//! Characteristics of weapons and armor (replaced with the game data).

use anyhow::Result;
use sqlx::SqliteConnection;

use crate::Db;
use scout_core::item_stats::ItemStats;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS game_item_stats (
    item_id        INTEGER PRIMARY KEY,
    inventory_type INTEGER NOT NULL,
    armor          INTEGER NOT NULL,
    dmg_min        INTEGER NOT NULL,
    dmg_max        INTEGER NOT NULL,
    delay_ms       INTEGER NOT NULL,
    stats          TEXT    NOT NULL  -- 'stat:value' pairs, comma separated (`3:5,7:8`)
);
";

fn encode(stats: &[(i64, i64)]) -> String {
    stats
        .iter()
        .map(|(stat, value)| format!("{stat}:{value}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn decode(text: &str) -> Vec<(i64, i64)> {
    text.split(',')
        .filter_map(|pair| {
            let (stat, value) = pair.split_once(':')?;
            Some((stat.parse().ok()?, value.parse().ok()?))
        })
        .collect()
}

/// Replaces the item stats, inside the game data transaction.
pub(super) async fn save<'a>(
    tx: &mut SqliteConnection,
    stats: impl IntoIterator<Item = &'a ItemStats>,
) -> Result<()> {
    sqlx::query("DELETE FROM game_item_stats")
        .execute(&mut *tx)
        .await?;
    for s in stats {
        sqlx::query(
            "INSERT INTO game_item_stats (item_id, inventory_type, armor, dmg_min, dmg_max, delay_ms, stats)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(s.item_id)
        .bind(s.inventory_type)
        .bind(s.armor)
        .bind(s.dmg_min)
        .bind(s.dmg_max)
        .bind(s.delay_ms)
        .bind(encode(&s.stats))
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

impl Db {
    pub(super) async fn load_item_stats(&self) -> Result<Vec<ItemStats>> {
        type Row = (i64, i64, i64, i64, i64, i64, String);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT item_id, inventory_type, armor, dmg_min, dmg_max, delay_ms, stats FROM game_item_stats",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(item_id, inventory_type, armor, dmg_min, dmg_max, delay_ms, stats)| ItemStats {
                    item_id,
                    inventory_type,
                    armor,
                    dmg_min,
                    dmg_max,
                    delay_ms,
                    stats: decode(&stats),
                },
            )
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_round_trip() {
        let stats = vec![(3, 5), (38, 62)];
        assert_eq!(decode(&encode(&stats)), stats);
        assert!(decode("").is_empty());
    }
}
