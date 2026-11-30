//! Loot observed by the players (docs/serveur.md, "Butin partagé"): each installation sends its totals,
//! the server keeps them in `loot.db` and publishes only the sums (`/v1/loot/observed`).

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::body::Bytes;
use scout_core::gamedata::GAME_FORMAT;

use crate::collector::unix_now;
use crate::gamedata::GameStore;

pub mod aggregate;
pub mod check;
mod db;

pub use db::LootDb;

/// Uncompressed size of an upload.
pub const MAX_BODY: usize = 8 * 1024 * 1024;
/// How often the sums are recomputed, if something was sent or deleted since.
const EVERY: Duration = Duration::from_secs(600);

/// The published sums, as served.
#[derive(Clone)]
pub struct Observed {
    pub csv: Bytes,
    /// Unix seconds of the computation.
    pub updated: i64,
}

/// Items the game data (or the built-in package) names, valid until the game data changes.
struct Known {
    /// `updated` of the game data package it was read from.
    package: Option<i64>,
    ids: Arc<HashSet<i64>>,
}

pub struct Loot {
    pub db: LootDb,
    /// Something was sent or deleted since the last computation.
    dirty: AtomicBool,
    observed: RwLock<Observed>,
    known: Mutex<Option<Known>>,
    /// Items of the built-in reference package, read once.
    named: Mutex<Option<Arc<HashSet<i64>>>>,
}

impl Loot {
    pub async fn open(data_dir: &Path) -> Result<Self> {
        let db = LootDb::open(&data_dir.join("loot.db"))
            .await
            .context("loot.db")?;
        Ok(Self::new(db))
    }

    pub fn new(db: LootDb) -> Self {
        Self {
            db,
            dirty: AtomicBool::new(true),
            observed: RwLock::new(Observed {
                csv: Bytes::from_static(aggregate::CSV_HEADER.as_bytes()),
                updated: 0,
            }),
            known: Mutex::new(None),
            named: Mutex::new(None),
        }
    }

    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn observed(&self) -> Observed {
        self.observed.read().expect("observed lock").clone()
    }

    /// Recomputes the sums now and publishes them.
    pub async fn refresh(&self) -> Result<()> {
        self.dirty.store(false, Ordering::Relaxed);
        let all = self.db.load_all().await?;
        let csv =
            tokio::task::spawn_blocking(move || aggregate::to_csv(&aggregate::aggregate(&all)))
                .await?;
        *self.observed.write().expect("observed lock") = Observed {
            csv: Bytes::from(csv),
            updated: unix_now(),
        };
        Ok(())
    }

    /// At start-up, then every `EVERY` when something changed.
    pub async fn run(self: Arc<Self>) {
        loop {
            if self.dirty.load(Ordering::Relaxed)
                && let Err(e) = self.refresh().await
            {
                eprintln!("butin : {e:#}");
                self.mark_dirty();
            }
            tokio::time::sleep(EVERY).await;
        }
    }

    /// Ids an upload may name: the newest game data package plus the built-in reference package.
    /// Kept in memory, read again when the package changes.
    pub async fn known_items(&self, gamedata: &Arc<GameStore>) -> Result<Arc<HashSet<i64>>> {
        let store = gamedata.clone();
        let package = tokio::task::spawn_blocking(move || store.latest(GAME_FORMAT))
            .await?
            .map(|m| m.updated);
        if let Some(k) = &*self.known.lock().expect("known lock")
            && k.package == package
        {
            return Ok(k.ids.clone());
        }
        let named = self.named.lock().expect("named lock").clone();
        let named = match named {
            Some(named) => named,
            None => {
                let ids = Arc::new(crate::api::reference::named_items().await?);
                *self.named.lock().expect("named lock") = Some(ids.clone());
                ids
            }
        };
        let store = gamedata.clone();
        let mut ids = tokio::task::spawn_blocking(move || store.item_ids()).await??;
        ids.extend(named.iter().copied());
        let ids = Arc::new(ids);
        *self.known.lock().expect("known lock") = Some(Known {
            package,
            ids: ids.clone(),
        });
        Ok(ids)
    }
}
