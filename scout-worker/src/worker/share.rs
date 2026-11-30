//! Loot shared between players: the user's totals go to the server after an import, the other players'
//! totals come back at start. All of it is silent when the server cannot be reached.

use std::sync::PoisonError;
use std::thread;

use anyhow::Result;
use scout_sources::price_server;

use super::Shared;
use crate::message::Event;

/// Sends the user's loot totals when sharing is on and they changed since the last accepted upload. A failure
/// only shows in the status bar: the next import tries again.
pub(super) fn upload(shared: &Shared) {
    if try_upload(shared).is_err() {
        (shared.send)(Event::Status(
            "Butin non partagé : serveur injoignable, nouvel essai au prochain import.".into(),
        ));
    }
}

fn try_upload(shared: &Shared) -> Result<()> {
    // Config and records are read once the lock is ours: a removal that ran first is seen (new install id).
    let _guard = shared
        .share_lock
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if !shared.config().share_loot {
        return Ok(());
    }
    let mut upload = shared.runtime.block_on(shared.db.loot_upload())?;
    if upload.npcs.is_empty() {
        return Ok(());
    }
    let fingerprint = upload.fingerprint();
    let (url, install) = {
        let mut config = shared.config();
        if config.loot_shared.as_deref() == Some(fingerprint.as_str()) {
            return Ok(());
        }
        // Kept before the upload, so that a retry replaces the same contribution.
        let install = match config.loot_install.clone() {
            Some(install) => install,
            None => {
                let install = uuid::Uuid::new_v4().to_string();
                config.loot_install = Some(install.clone());
                config.save()?;
                install
            }
        };
        (config.price_server.url.clone(), install)
    };
    upload.install = install;
    price_server::upload_loot(&url, &upload)?;
    let mut config = shared.config();
    config.loot_shared = Some(fingerprint);
    (shared.send)(Event::Config(config.clone()));
    config.save()?;
    (shared.send)(Event::Status(
        "Butin partagé avec les autres joueurs.".into(),
    ));
    Ok(())
}

/// Starts the download of the other players' totals on its own thread (silent when it fails).
pub(super) fn start_download(shared: &Shared) {
    let shared = shared.clone();
    let _ = thread::Builder::new()
        .name("community-loot".into())
        .spawn(move || {
            let url = shared.config().price_server.url.clone();
            let Ok(rows) = price_server::community_loot(&url) else {
                return;
            };
            if shared
                .runtime
                .block_on(shared.db.save_community_loot(&rows))
                .is_ok()
            {
                (shared.send)(Event::CommunityLoot);
            }
        });
}

/// Runs `upload` on its own thread: the import is over without waiting for the network.
pub(super) fn start_upload(shared: &Shared) {
    let shared = shared.clone();
    let _ = thread::Builder::new()
        .name("loot-upload".into())
        .spawn(move || upload(&shared));
}

pub(super) fn set_share(shared: &Shared, share: bool) -> Result<()> {
    let mut config = shared.config();
    config.share_loot = share;
    (shared.send)(Event::Config(config.clone()));
    config.save()
}

/// Runs `remove` on its own thread; a failure is an error shown to the user (they asked for it).
pub(super) fn start_remove(shared: &Shared) {
    let shared = shared.clone();
    let _ = thread::Builder::new()
        .name("loot-remove".into())
        .spawn(move || {
            if let Err(e) = remove(&shared) {
                (shared.send)(Event::Error(format!("contribution non retirée : {e:#}")));
            }
        });
}

/// Deletes the contribution on the server (when there is one), then forgets it: the next upload draws a new
/// id, and nothing is recorded as sent.
fn remove(shared: &Shared) -> Result<()> {
    // Waits for an upload in progress.
    let _guard = shared
        .share_lock
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let (url, install) = {
        let config = shared.config();
        (config.price_server.url.clone(), config.loot_install.clone())
    };
    if let Some(install) = install {
        price_server::delete_loot(&url, &install)?;
    }
    let mut config = shared.config();
    config.loot_install = None;
    config.loot_shared = None;
    (shared.send)(Event::Config(config.clone()));
    config.save()?;
    (shared.send)(Event::Status("Contribution retirée.".into()));
    Ok(())
}
