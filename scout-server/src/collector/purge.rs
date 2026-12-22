//! Deletes the raw files that no longer serve: the app only reads `prices` and `sales`.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::db::Db;
use crate::storage::Storage;

/// Raw files are kept this long, to recompute recent prices or sales another way.
const RAW_DAYS: i64 = 14;
/// Files per round: the database's only connection is free for the API between two.
const BATCH: u32 = 500;

/// Deletes the raw files older than `RAW_DAYS` (their index rows stay); returns how many.
/// See `Db::old_raws` for those that are kept anyway.
pub(super) async fn purge_raws(db: &Db, storage: &Arc<Storage>, now: i64) -> Result<usize> {
    let mut deleted = 0;
    loop {
        let old = db.old_raws(now - RAW_DAYS * 86_400, BATCH).await?;
        if old.is_empty() {
            return Ok(deleted);
        }
        let paths: Vec<_> = old.iter().map(|r| storage.path(&r.path)).collect();
        // Files first: interrupted here, the next round finds the same rows again.
        tokio::task::spawn_blocking(move || paths.iter().try_for_each(|p| remove(p))).await??;
        db.forget_raws(&old).await?;
        deleted += old.len();
    }
}

/// Removes the file, and its day's folder once empty.
fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("suppression de {}", path.display()));
        }
        _ => {}
    }
    if let Some(day) = path.parent() {
        // Refused while other files are left in it.
        let _ = std::fs::remove_dir(day);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blizzard::Kind;
    use crate::collector::store;
    use crate::storage::relative_path;

    #[tokio::test]
    async fn old_raws_go_but_not_the_newest_of_a_listing() {
        let dir = std::env::temp_dir().join(format!("scout-server-purge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::memory().await.unwrap();
        let storage = Arc::new(Storage::new(&dir, 3));
        let day = 86_400;
        let t = 1_795_600_000;
        let put = async |kind: Kind, at, id: u32| {
            let last = db.last_snapshot(114, kind.as_str()).await.unwrap();
            let body = format!(
                r#"{{"auctions":[{{"id":{id},"item":{{"id":768}},"buyout":100,"unit_price":100,"quantity":1,"time_left":"LONG"}}]}}"#
            );
            store(
                &db,
                &storage,
                (114, kind, at),
                last.as_ref(),
                body.into_bytes(),
                None,
            )
            .await
            .unwrap();
        };
        put(Kind::Auctions, t, 1).await;
        put(Kind::Auctions, t + 600, 2).await;
        // Unchanged since: the next version is compared with it, however old.
        put(Kind::Commodities, t + 1200, 4).await;
        put(Kind::Auctions, t + 10 * day, 3).await;
        let exists = |kind, at| dir.join(relative_path(114, kind, at)).exists();
        let prices = db.count("SELECT COUNT(*) FROM prices").await;
        let sales = db.count("SELECT COUNT(*) FROM sales").await;

        // Exactly 14 days after the first: nothing is older yet.
        assert_eq!(purge_raws(&db, &storage, t + 14 * day).await.unwrap(), 0);

        // The comparison of the third with the second is still to do: both old ones wait.
        db.set_sales_done(t + 10 * day, false).await;
        assert_eq!(purge_raws(&db, &storage, t + 15 * day).await.unwrap(), 0);
        db.set_sales_done(t + 10 * day, true).await;

        // A file already gone does not stop the rest.
        std::fs::remove_file(dir.join(relative_path(114, Kind::Auctions, t))).unwrap();
        assert_eq!(purge_raws(&db, &storage, t + 15 * day).await.unwrap(), 2);
        assert!(!exists(Kind::Auctions, t) && !exists(Kind::Auctions, t + 600));
        assert!(exists(Kind::Auctions, t + 10 * day));
        assert!(exists(Kind::Commodities, t + 1200));
        // Nothing the app reads has changed, and the index still knows the four versions.
        assert_eq!(db.count("SELECT COUNT(*) FROM prices").await, prices);
        assert_eq!(db.count("SELECT COUNT(*) FROM sales").await, sales);
        assert_eq!(db.count("SELECT COUNT(*) FROM raw_snapshots").await, 4);
        assert!(db.pending_prices().await.unwrap().is_empty());
        assert!(db.pending_sales().await.unwrap().is_empty());
        assert_eq!(purge_raws(&db, &storage, t + 15 * day).await.unwrap(), 0);

        // Long after, each listing still has its newest file.
        purge_raws(&db, &storage, t + 400 * day).await.unwrap();
        assert!(exists(Kind::Auctions, t + 10 * day) && exists(Kind::Commodities, t + 1200));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_day_folder_goes_with_its_last_file() {
        let dir = std::env::temp_dir().join(format!("scout-server-day-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a", "b"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        remove(&dir.join("a")).unwrap();
        assert!(dir.exists());
        remove(&dir.join("b")).unwrap();
        assert!(!dir.exists());
    }
}
