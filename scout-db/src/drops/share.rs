//! Loot shared between players: what this installation contributes (read from its own records) and the
//! community totals downloaded from the server.

use anyhow::Result;

use crate::Db;
use scout_core::drops::{CommunityRow, LootUpload, UploadItem, UploadNpc};

/// Bounds of the server's check (`scout-server/src/loot/check.rs`, `MAX_KILLS_PER_NPC`): a monster over it
/// would be dropped with its items; `skins` above `kills` too, so it is capped.
const MAX_KILLS_PER_NPC: i64 = 100_000;

impl Db {
    /// The user's loot totals as the server wants them: ids and counts only (no name, no zone), monsters
    /// never killed left out. `install` is left empty for the caller to fill.
    pub async fn loot_upload(&self) -> Result<LootUpload> {
        let npcs: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT npc_id, kills, MIN(skins, kills) FROM loot_npcs
             WHERE kills > 0 AND kills <= ?1 ORDER BY npc_id",
        )
        .bind(MAX_KILLS_PER_NPC)
        .fetch_all(&self.pool)
        .await?;
        let items: Vec<(i64, String, i64, i64, i64)> = sqlx::query_as(
            "SELECT o.npc_id, o.kind, o.item_id, o.drops, o.quantity
             FROM loot_observed o JOIN loot_npcs n ON n.npc_id = o.npc_id
             WHERE n.kills > 0 AND n.kills <= ?1 ORDER BY o.npc_id, o.kind, o.item_id",
        )
        .bind(MAX_KILLS_PER_NPC)
        .fetch_all(&self.pool)
        .await?;
        Ok(LootUpload {
            install: String::new(),
            npcs: npcs
                .into_iter()
                .map(|(npc_id, kills, skins)| UploadNpc {
                    npc_id,
                    kills,
                    skins,
                })
                .collect(),
            items: items
                .into_iter()
                .map(|(npc_id, kind, item_id, drops, quantity)| UploadItem {
                    npc_id,
                    kind,
                    item_id,
                    drops,
                    quantity,
                })
                .collect(),
        })
    }

    /// Replaces the community totals (one transaction).
    pub async fn save_community_loot(&self, rows: &[CommunityRow]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM loot_community")
            .execute(&mut *tx)
            .await?;
        for r in rows {
            sqlx::query(
                "INSERT OR REPLACE INTO loot_community
                 (npc_id, kind, item_id, drops, quantity, kills, skins, contributors)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(r.npc_id)
            .bind(&r.kind)
            .bind(r.item_id)
            .bind(r.drops)
            .bind(r.quantity)
            .bind(r.kills)
            .bind(r.skins)
            .bind(r.contributors)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn open(name: &str) -> Db {
        let dir =
            std::env::temp_dir().join(format!("scout-rs-share-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        let _ = std::fs::remove_file(&path);
        Db::open(&path).await.unwrap()
    }

    #[tokio::test]
    async fn upload_has_ids_only_and_skips_unkilled_monsters() {
        let db = open("upload").await;
        sqlx::raw_sql(
            "INSERT INTO loot_npcs (npc_id, name, zone, kills, skins) VALUES
               (1, 'Hyène', 'Durotar', 12, 2), (2, 'Fantôme', 'Durotar', 0, 3),
               (3, 'Excès', 'Durotar', 100001, 0), (4, 'Écorcheur', 'Durotar', 5, 9);
             INSERT INTO loot_observed (npc_id, kind, item_id, drops, quantity) VALUES
               (1, 'loot', 10, 5, 7), (2, 'skin', 11, 1, 1), (3, 'loot', 12, 1, 1);",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let upload = db.loot_upload().await.unwrap();
        // Never killed and over the server's bound: left out; more skins than kills: capped.
        assert_eq!(
            upload.npcs,
            [
                UploadNpc {
                    npc_id: 1,
                    kills: 12,
                    skins: 2
                },
                UploadNpc {
                    npc_id: 4,
                    kills: 5,
                    skins: 5
                }
            ]
        );
        assert_eq!(upload.items.len(), 1);
        assert_eq!(upload.items[0].quantity, 7);
        let json = serde_json::to_string(&upload).unwrap();
        assert!(!json.contains("Hyène") && !json.contains("Durotar"));
    }

    #[tokio::test]
    async fn community_totals_come_back_by_zone() {
        let db = open("community").await;
        sqlx::raw_sql(
            "INSERT INTO drop_npcs (npc_id, name, zone) VALUES (1, 'Hyène', 'Durotar'), (2, 'Loup', 'Orgrimmar');",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let row = |npc_id| CommunityRow {
            npc_id,
            kind: "loot".into(),
            item_id: 10,
            drops: 30,
            quantity: 40,
            kills: 120,
            skins: 0,
            contributors: 5,
        };
        db.save_community_loot(&[row(1), row(2)]).await.unwrap();
        // A second save replaces the first.
        db.save_community_loot(&[row(1)]).await.unwrap();
        let zone = db.zone_loot("Durotar").await.unwrap();
        let drops = &zone.npcs[0].drops;
        assert_eq!(drops.len(), 1);
        let shared = drops[0].community.unwrap();
        assert_eq!(
            (shared.drops, shared.total, shared.contributors),
            (30, 120, 5)
        );
        assert!(
            db.zone_loot("Orgrimmar").await.unwrap().npcs[0]
                .drops
                .is_empty()
        );
    }
}
