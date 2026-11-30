//! "Caractéristiques" block of an equipment sheet: slot, armor, weapon damage, stats and resistances.

use eframe::egui;

use scout_core::item_stats::{ItemStats, slot_name, stat_name};

/// Order the stats are shown in: primary stats, attack power, then resistances.
const ORDER: [i64; 11] = [4, 3, 7, 5, 6, 38, 51, 52, 55, 54, 56];

/// Lines of the block (label, value); empty when there is nothing to show.
fn lines(stats: &ItemStats) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(slot) = slot_name(stats.inventory_type) {
        lines.push(slot.to_owned());
    }
    if stats.dmg_max > 0 {
        let mut text = format!("{} - {} dégâts", stats.dmg_min, stats.dmg_max);
        if stats.delay_ms > 0 {
            let speed = format!("{:.2}", stats.delay_ms as f64 / 1000.0).replace('.', ",");
            text += &format!(" · vitesse {speed}");
        }
        lines.push(text);
        if let Some(dps) = stats.dps() {
            lines.push(format!("{:.1} dégâts par seconde", dps).replace('.', ","));
        }
    }
    if stats.armor > 0 {
        lines.push(format!("{} armure", stats.armor));
    }
    for stat in ORDER {
        let total: i64 = stats
            .stats
            .iter()
            .filter(|(s, _)| *s == stat)
            .map(|(_, v)| v)
            .sum();
        if let (Some(name), true) = (stat_name(stat), total != 0) {
            lines.push(format!("{total:+} {name}"));
        }
    }
    lines
}

/// The block, or nothing for an item without characteristics.
pub(super) fn show(ui: &mut egui::Ui, stats: Option<&ItemStats>) {
    let Some(stats) = stats else { return };
    let lines = lines(stats);
    if lines.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Caractéristiques").strong());
    for line in lines {
        ui.label(line);
    }
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_lines() {
        let stats = ItemStats {
            inventory_type: 17,
            dmg_min: 153,
            dmg_max: 256,
            delay_ms: 3800,
            stats: vec![(7, 13), (38, 62)],
            ..ItemStats::default()
        };
        assert_eq!(
            lines(&stats),
            [
                "Deux mains",
                "153 - 256 dégâts · vitesse 3,80",
                "53,8 dégâts par seconde",
                "+13 Endurance",
                "+62 Puissance d'attaque"
            ]
        );
    }
}
