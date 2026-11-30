//! Characteristics of equipment (weapons and armor): what the item sheet shows, and French labels.

/// Computed from the client tables (`scout-gamedata`), stored with the game data.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ItemStats {
    pub item_id: i64,
    /// `InventoryType` of the client (1 head … 26 ranged right).
    pub inventory_type: i64,
    pub armor: i64,
    /// Weapon damage range (0 for anything else) and swing time in milliseconds.
    pub dmg_min: i64,
    pub dmg_max: i64,
    pub delay_ms: i64,
    /// (`ItemModType`, value), in the item's own order.
    pub stats: Vec<(i64, i64)>,
}

impl ItemStats {
    /// Damage per second of a weapon, None when it has no damage.
    pub fn dps(&self) -> Option<f64> {
        (self.delay_ms > 0 && self.dmg_max > 0)
            .then(|| (self.dmg_min + self.dmg_max) as f64 / 2.0 / (self.delay_ms as f64 / 1000.0))
    }

    /// Nothing worth showing (a shirt without stats, say).
    pub fn is_empty(&self) -> bool {
        self.armor == 0 && self.dmg_max == 0 && self.stats.is_empty()
    }
}

/// French name of the slot (`InventoryType`), None for non-equipment.
pub fn slot_name(inventory_type: i64) -> Option<&'static str> {
    Some(match inventory_type {
        1 => "Tête",
        2 => "Cou",
        3 => "Épaules",
        4 => "Chemise",
        5 | 20 => "Torse",
        6 => "Taille",
        7 => "Jambes",
        8 => "Pieds",
        9 => "Poignets",
        10 => "Mains",
        11 => "Doigt",
        12 => "Bijou",
        13 => "Une main",
        14 => "Main gauche",
        15 | 26 => "À distance",
        16 => "Dos",
        17 => "Deux mains",
        18 => "Sac",
        19 => "Tabard",
        21 => "Main droite",
        22 => "Main gauche",
        23 => "Tenu en main gauche",
        25 => "Armes de jet",
        28 => "Relique",
        _ => return None,
    })
}

/// Label of a stat (`ItemModType`) the sheet shows, None for the ones it leaves out.
/// Primary stats come first, then attack power, then resistances.
pub fn stat_name(stat: i64) -> Option<&'static str> {
    Some(match stat {
        4 => "Force",
        3 => "Agilité",
        7 => "Endurance",
        5 => "Intelligence",
        6 => "Esprit",
        38 => "Puissance d'attaque",
        51 => "Résistance au Feu",
        52 => "Résistance au Givre",
        55 => "Résistance à la Nature",
        54 => "Résistance à l'Ombre",
        56 => "Résistance aux Arcanes",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dps_from_range_and_speed() {
        let stats = ItemStats {
            dmg_min: 153,
            dmg_max: 256,
            delay_ms: 3800,
            ..ItemStats::default()
        };
        assert!((stats.dps().unwrap() - 53.9).abs() < 0.1);
        assert_eq!(ItemStats::default().dps(), None);
        assert!(ItemStats::default().is_empty());
    }

    #[test]
    fn labels() {
        assert_eq!(slot_name(17), Some("Deux mains"));
        assert_eq!(slot_name(0), None);
        assert_eq!(stat_name(7), Some("Endurance"));
        assert_eq!(stat_name(31), None);
    }
}
