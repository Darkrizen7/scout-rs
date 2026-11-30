//! Characteristics of weapons and armor. The client stores no values, only ratios: stats come from the item
//! level's budget (`RandPropPoints`), damage from the `ItemDamage*` tables, armor from `ItemArmorTotal` and co.
//! Items with a random suffix ("of the Bear") and the "caster" damage tables are not handled.

use std::collections::HashMap;

use anyhow::Result;
use csv::StringRecord;

use super::{Table, int};
use scout_core::item_stats::ItemStats;

/// Item classes: weapons, armor.
const WEAPON: i64 = 2;
const ARMOR: i64 = 4;
/// Armor subclasses: shield; wand (weapon subclass).
const SHIELD: i64 = 6;
const WAND: i64 = 19;
/// Number of stat slots of an item.
const SLOTS: usize = 10;

fn float(row: &StringRecord, column: usize) -> f64 {
    row.get(column).and_then(|t| t.parse().ok()).unwrap_or(0.0)
}

/// Rows of a table by a key column, values read from the named columns.
fn by_key(table: &Table, key: &str, columns: &[String]) -> Result<HashMap<i64, Vec<f64>>> {
    let key = table.column(key)?;
    let columns: Vec<usize> = columns
        .iter()
        .map(|c| table.column(c))
        .collect::<Result<_>>()?;
    Ok(table
        .rows
        .iter()
        .map(|r| (int(r, key), columns.iter().map(|&c| float(r, c)).collect()))
        .collect())
}

fn names(prefix: &str, suffix: &str, range: std::ops::Range<usize>) -> Vec<String> {
    range.map(|i| format!("{prefix}{i}{suffix}")).collect()
}

/// Budget column group of an `InventoryType` (`RandPropPoints` `_0` … `_4`).
fn budget_slot(inventory_type: i64) -> Option<usize> {
    Some(match inventory_type {
        1 | 4 | 5 | 7 | 17 | 20 => 0,
        3 | 6 | 8 | 10 | 12 => 1,
        2 | 9 | 11 | 14 | 16 | 23 => 2,
        13 | 21 | 22 => 3,
        15 | 25 | 26 | 28 => 4,
        _ => return None,
    })
}

/// Walking through `ItemSparse`, the stats of every weapon and armor piece that has any.
/// `categories`: item → (class, subclass). `table`: reads one more client table.
pub(super) fn item_stats(
    sparse: &Table,
    categories: &HashMap<i64, (i64, i64)>,
    table: &impl Fn(&'static str) -> Result<Table>,
) -> Result<Vec<ItemStats>> {
    let budget = by_key(
        &table("RandPropPoints")?,
        "ID",
        &[
            names("Epic_", "", 0..5),
            names("Superior_", "", 0..5),
            names("Good_", "", 0..5),
        ]
        .concat(),
    )?;
    let damage = |name| -> Result<HashMap<i64, Vec<f64>>> {
        by_key(&table(name)?, "ItemLevel", &names("Quality_", "", 0..7))
    };
    let [one_hand, two_hand, ranged, wand, thrown] = [
        "ItemDamageOneHand",
        "ItemDamageTwoHand",
        "ItemDamageRanged",
        "ItemDamageWand",
        "ItemDamageThrown",
    ]
    .map(damage);
    let [one_hand, two_hand, ranged, wand, thrown] =
        [one_hand?, two_hand?, ranged?, wand?, thrown?];
    let armor_total = by_key(
        &table("ItemArmorTotal")?,
        "ItemLevel",
        &["Cloth", "Leather", "Mail", "Plate"].map(String::from),
    )?;
    let location = by_key(
        &table("ArmorLocation")?,
        "ID",
        &[
            "Clothmodifier",
            "Leathermodifier",
            "Chainmodifier",
            "Platemodifier",
        ]
        .map(String::from),
    )?;
    let armor_quality = by_key(
        &table("ItemArmorQuality")?,
        "ID",
        &names("Qualitymod_", "", 0..7),
    )?;
    let shield = by_key(
        &table("ItemArmorShield")?,
        "ItemLevel",
        &names("Quality_", "", 0..7),
    )?;

    let [id, quality, level, delay, variance, inventory] = [
        "ID",
        "OverallQualityID",
        "ItemLevel",
        "ItemDelay",
        "DmgVariance",
        "InventoryType",
    ]
    .map(|c| sparse.column(c));
    let [id, quality, level, delay, variance, inventory] =
        [id?, quality?, level?, delay?, variance?, inventory?];
    let stat_ids = (0..SLOTS)
        .map(|i| sparse.column(&format!("StatModifier_bonusStat_{i}")))
        .collect::<Result<Vec<_>>>()?;
    let percents = (0..SLOTS)
        .map(|i| sparse.column(&format!("StatPercentEditor_{i}")))
        .collect::<Result<Vec<_>>>()?;

    let mut out = Vec::new();
    for r in &sparse.rows {
        let item_id = int(r, id);
        let Some(&(class, subclass)) = categories.get(&item_id) else {
            continue;
        };
        if class != WEAPON && class != ARMOR {
            continue;
        }
        let (inventory_type, ilvl, quality) = (int(r, inventory), int(r, level), int(r, quality));
        let q = quality.clamp(0, 6) as usize;
        let mut item = ItemStats {
            item_id,
            inventory_type,
            ..ItemStats::default()
        };

        // Stats: percent of the level's budget (epic from quality 4, superior 3, good below).
        if let (Some(slot), Some(points)) = (budget_slot(inventory_type), budget.get(&ilvl)) {
            let group = match quality {
                4.. => 0,
                3 => 1,
                _ => 2,
            };
            let points = points[group * 5 + slot];
            for (&stat, &percent) in stat_ids.iter().zip(&percents) {
                let (stat, percent) = (int(r, stat), float(r, percent));
                if stat >= 0 && percent != 0.0 {
                    item.stats
                        .push((stat, (percent * points / 10000.0).round() as i64));
                }
            }
        }

        if class == WEAPON {
            let table = match (inventory_type, subclass) {
                (_, WAND) => &wand,
                (13 | 21 | 22, _) => &one_hand,
                (17, _) => &two_hand,
                (15 | 26, _) => &ranged,
                (25, _) => &thrown,
                _ => continue,
            };
            if let Some(dps) = table.get(&ilvl).map(|row| row[q]) {
                let delay_ms = int(r, delay);
                let average = dps * delay_ms as f64 / 1000.0;
                let spread = float(r, variance) / 2.0;
                item.delay_ms = delay_ms;
                item.dmg_min = (average * (1.0 - spread)).floor() as i64;
                item.dmg_max = (average * (1.0 + spread) + 0.5).floor() as i64;
            }
        } else if subclass == SHIELD {
            item.armor = shield.get(&ilvl).map_or(0, |row| row[q] as i64);
        } else if let (1..=4, Some(total), Some(place), Some(modifier)) = (
            subclass,
            armor_total.get(&ilvl),
            location.get(&inventory_type),
            armor_quality.get(&ilvl),
        ) {
            // Cloth, leather, mail, plate; cloaks are cloth whatever the subclass.
            let material = if inventory_type == 16 {
                0
            } else {
                subclass as usize - 1
            };
            item.armor = (total[material] * place[material] * modifier[q]).round() as i64;
        }

        if !item.is_empty() {
            out.push(item);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables() -> HashMap<&'static str, String> {
        let quality = |extra: &str| {
            format!(
                "ID,ItemLevel,Quality_0,Quality_1,Quality_2,Quality_3,Quality_4,Quality_5,Quality_6\n{extra}"
            )
        };
        let mut t = HashMap::new();
        t.insert(
            "RandPropPoints",
            format!(
                "ID,{}\n80,{}\n63,{}\n60,{}\n",
                [
                    names("Epic_", "", 0..5),
                    names("Superior_", "", 0..5),
                    names("Good_", "", 0..5)
                ]
                .concat()
                .join(","),
                "0,0,0,23,0,0,0,0,0,0,0,0,0,0,0",
                "0,0,0,0,0,36,0,0,0,0,0,0,0,0,0",
                "0,0,0,0,0,0,0,20,0,0,0,0,0,0,0",
            ),
        );
        t.insert(
            "ItemDamageOneHand",
            quality("80,80,0,0,0,0,0,61.84795379639,0\n"),
        );
        t.insert(
            "ItemDamageTwoHand",
            quality("63,63,0,0,0,53.9451675415,0,0,0\n"),
        );
        for name in ["ItemDamageRanged", "ItemDamageWand", "ItemDamageThrown"] {
            t.insert(name, quality(""));
        }
        t.insert(
            "ItemArmorTotal",
            "ID,ItemLevel,Cloth,Leather,Mail,Plate\n60,60,483.78,961.45,2013.19,3560.97\n".into(),
        );
        t.insert(
            "ArmorLocation",
            "ID,Clothmodifier,Leathermodifier,Chainmodifier,Platemodifier,Modifier\n5,0.16,0.16,0.16,0.16,0.16\n11,0,0,0,0,0\n".into(),
        );
        t.insert(
            "ItemArmorQuality",
            "ID,Qualitymod_0,Qualitymod_1,Qualitymod_2,Qualitymod_3,Qualitymod_4,Qualitymod_5,Qualitymod_6\n60,0.9,0.95,1,1.1,1.2,1.2,1.2\n".into(),
        );
        t.insert(
            "ItemArmorShield",
            "ID,Quality_0,Quality_1,Quality_2,Quality_3,Quality_4,Quality_5,Quality_6,ItemLevel\n"
                .into(),
        );
        t
    }

    /// Weapons (Thunderfury, Arcanite Reaper), a mail chest piece and a ring.
    fn sparse() -> String {
        let mut head =
            String::from("ID,OverallQualityID,ItemLevel,ItemDelay,DmgVariance,InventoryType");
        for i in 0..SLOTS {
            head += &format!(",StatModifier_bonusStat_{i},StatPercentEditor_{i}");
        }
        let row = |id, quality, level, delay, var, inv, stats: &[(i64, i64)]| {
            let mut s = format!("\n{id},{quality},{level},{delay},{var},{inv}");
            for i in 0..SLOTS {
                let (stat, percent) = stats.get(i).copied().unwrap_or((-1, 0));
                s += &format!(",{stat},{percent}");
            }
            s
        };
        head + &row(
            19019,
            5,
            80,
            1900,
            0.6,
            13,
            &[(3, 2174), (7, 3478), (51, 3478), (55, 3913)],
        ) + &row(12784, 3, 63, 3800, 0.5, 17, &[(7, 3611), (38, 17222)])
            + &row(9100, 3, 60, 0, 0.0, 5, &[])
            + &row(9101, 3, 60, 0, 0.0, 11, &[(7, 5000)])
            + "\n"
    }

    fn run() -> HashMap<i64, ItemStats> {
        let csv = tables();
        let table = |name: &'static str| Table::parse(name, csv[name].as_bytes());
        let sparse = Table::parse("ItemSparse", sparse().as_bytes()).unwrap();
        let categories = HashMap::from([
            (19019, (2, 7)),
            (12784, (2, 5)),
            (9100, (4, 3)),
            (9101, (4, 0)),
        ]);
        item_stats(&sparse, &categories, &table)
            .unwrap()
            .into_iter()
            .map(|s| (s.item_id, s))
            .collect()
    }

    #[test]
    fn one_hand_weapon_with_resistances() {
        let stats = &run()[&19019];
        // Agility, stamina, fire and nature resistance from the epic budget (23).
        assert_eq!(stats.stats, [(3, 5), (7, 8), (51, 8), (55, 9)]);
        assert_eq!(
            (stats.dmg_min, stats.dmg_max, stats.delay_ms),
            (82, 153, 1900)
        );
    }

    #[test]
    fn two_hand_weapon() {
        let stats = &run()[&12784];
        assert_eq!((stats.dmg_min, stats.dmg_max), (153, 256));
        assert!((stats.dps().unwrap() - 53.9).abs() < 0.1);
        assert_eq!(stats.stats, [(7, 13), (38, 62)]);
    }

    #[test]
    fn armor_piece_and_ring() {
        let all = run();
        // 2013.19 mail × 0.16 chest × 1.1 superior.
        assert_eq!(all[&9100].armor, 354);
        // Ring: no armor, half of the superior budget (20) for stamina.
        assert_eq!(
            (all[&9101].armor, &all[&9101].stats[..]),
            (0, &[(7, 10)][..])
        );
    }
}
