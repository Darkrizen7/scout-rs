//! Loot sharing: the checkbox (also in the assistant), what is sent, and the removal of the contribution.

use eframe::egui;
use scout_core::scout_api;
use scout_worker::{Command, WorkerHandle};

use crate::state::State;

/// Checkbox and link to what is sent; with `remove`, the button that deletes the contribution too.
pub fn ui(ui: &mut egui::Ui, state: &State, worker: &WorkerHandle, remove: bool) {
    let Some(config) = &state.config else {
        return;
    };
    let mut share = config.share_loot;
    if ui
        .checkbox(&mut share, "Partager mon butin (anonyme)")
        .on_hover_text(
            "Après chaque import, envoie au serveur le nombre de corps fouillés et d'objets obtenus par \
             monstre, sous un identifiant aléatoire (ni nom de personnage, ni compte). En échange, \
             la colonne « Joueurs » du butin montre ce que les autres ont obtenu.",
        )
        .changed()
    {
        worker.send(Command::SetShareLoot(share));
    }
    ui.horizontal(|ui| {
        ui.hyperlink_to(
            "Ce qui est envoyé",
            scout_api::privacy_url(&config.price_server.url),
        );
        if remove
            && ui
                .add_enabled(
                    config.loot_install.is_some(),
                    egui::Button::new("Retirer ma contribution"),
                )
                .on_hover_text(
                    "Supprime du serveur tout ce que cette installation a envoyé. Le butin enregistré \
                     chez toi n'est pas touché ; décoche le partage avant, sinon le prochain import \
                     le renverra.",
                )
                .clicked()
        {
            worker.send(Command::RemoveLootContribution);
        }
    });
}
