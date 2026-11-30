//! The shared figures: sums over the contributors, minus those whose rates cannot be real.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use super::check::Kind;

/// A contributor needs this many kills (or skins) of an NPC for a line to be tested…
const MIN_OWN: i64 = 30;
/// …and the others this many for the reference rate to mean something.
const MIN_OTHERS: i64 = 100;
/// The reference rate stays within these bounds, so a rare item is not "impossible".
const P_MIN: f64 = 0.001;
const P_MAX: f64 = 0.999;
/// A line is an outlier above this many standard deviations.
const MAX_Z: f64 = 6.0;
/// A contributor is dropped with at least this many outlier lines…
const MIN_OUTLIERS: usize = 3;
/// …making up at least this share of the lines tested (1 / `OUTLIER_SHARE_DEN` of them).
const OUTLIER_SHARE_DEN: usize = 5;
/// An NPC is published from this many kills (skins for `skin` lines).
pub const MIN_KILLS: i64 = 20;

type Key = (i64, Kind, i64);

/// What one installation sent.
#[derive(Debug, Default)]
pub struct Contribution {
    /// `npc_id` → (kills, skins).
    pub npcs: HashMap<i64, (i64, i64)>,
    /// (npc, kind, item) → (drops, quantity).
    pub items: HashMap<Key, (i64, i64)>,
}

impl Contribution {
    /// Kills for `Loot` lines, skins for `Skin` lines.
    fn tries(&self, npc: i64, kind: Kind) -> i64 {
        self.npcs.get(&npc).map_or(0, |&(kills, skins)| match kind {
            Kind::Loot => kills,
            Kind::Skin => skins,
        })
    }
}

/// One published line.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub drops: i64,
    pub quantity: i64,
    pub kills: i64,
    pub skins: i64,
    pub contributors: i64,
}

/// Sums by (npc, kind, item), over the contributors kept.
pub fn aggregate(all: &[Contribution]) -> BTreeMap<Key, Row> {
    let kept: Vec<&Contribution> = outliers(all)
        .iter()
        .zip(all)
        .filter_map(|(out, c)| (!out).then_some(c))
        .collect();
    // Per NPC: kills, skins, contributors.
    let mut npcs: HashMap<i64, (i64, i64, i64)> = HashMap::new();
    for c in &kept {
        for (&npc, &(kills, skins)) in &c.npcs {
            let sum = npcs.entry(npc).or_default();
            *sum = (sum.0 + kills, sum.1 + skins, sum.2 + 1);
        }
    }
    let mut rows = BTreeMap::new();
    for c in &kept {
        for (&key @ (npc, kind, _), &(drops, quantity)) in &c.items {
            let Some(&(kills, skins, contributors)) = npcs.get(&npc) else {
                continue;
            };
            let tries = if kind == Kind::Loot { kills } else { skins };
            if tries < MIN_KILLS {
                continue;
            }
            let row = rows.entry(key).or_insert(Row {
                drops: 0,
                quantity: 0,
                kills,
                skins,
                contributors,
            });
            row.drops += drops;
            row.quantity += quantity;
        }
    }
    rows
}

/// Rounds of "set the worst one aside, look again": a big cheater skews the others' reference rate,
/// so only one is removed per round.
const MAX_ROUNDS: usize = 20;

/// For each contributor, whether the whole contribution is set aside.
fn outliers(all: &[Contribution]) -> Vec<bool> {
    let mut out = vec![false; all.len()];
    for _ in 0..MAX_ROUNDS {
        let worst = scores(all, &out)
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| s.map(|s| (i, s)))
            .max_by(|a, b| a.1.partial_cmp(&b.1).expect("finite scores"));
        match worst {
            Some((i, _)) => out[i] = true,
            None => break,
        }
    }
    out
}

/// For the contributors not yet set aside that would be: (share of outlier lines, sum of their z).
fn scores(all: &[Contribution], skip: &[bool]) -> Vec<Option<(f64, f64)>> {
    // Totals over everybody left: the others' figures are the totals minus the contributor's own.
    let mut tries: HashMap<(i64, Kind), i64> = HashMap::new();
    let mut drops: HashMap<Key, i64> = HashMap::new();
    let mut keys: HashMap<(i64, Kind), Vec<Key>> = HashMap::new();
    for c in all.iter().zip(skip).filter_map(|(c, &s)| (!s).then_some(c)) {
        for (&npc, &(kills, skins)) in &c.npcs {
            *tries.entry((npc, Kind::Loot)).or_default() += kills;
            *tries.entry((npc, Kind::Skin)).or_default() += skins;
        }
        for (&key, &(d, _)) in &c.items {
            let sum = drops.entry(key).or_default();
            if *sum == 0 {
                keys.entry((key.0, key.1)).or_default().push(key);
            }
            *sum += d;
        }
    }
    all.iter()
        .zip(skip)
        .map(|(c, &skipped)| {
            if skipped {
                return None;
            }
            let (mut tested, mut odd, mut zsum) = (0usize, 0usize, 0.0);
            for &npc in c.npcs.keys() {
                for kind in [Kind::Loot, Kind::Skin] {
                    let own = c.tries(npc, kind);
                    let others = tries.get(&(npc, kind)).copied().unwrap_or(0) - own;
                    if own < MIN_OWN || others < MIN_OTHERS {
                        continue;
                    }
                    for key in keys.get(&(npc, kind)).into_iter().flatten() {
                        let mine = c.items.get(key).map_or(0, |v| v.0);
                        let p = (((drops[key] - mine) as f64) / others as f64).clamp(P_MIN, P_MAX);
                        let own = own as f64;
                        let z = (mine as f64 - p * own).abs() / (own * p * (1.0 - p)).sqrt();
                        tested += 1;
                        if z > MAX_Z {
                            odd += 1;
                            zsum += z;
                        }
                    }
                }
            }
            (odd >= MIN_OUTLIERS && odd * OUTLIER_SHARE_DEN >= tested)
                .then(|| (odd as f64 / tested as f64, zsum))
        })
        .collect()
}

pub const CSV_HEADER: &str = "npc_id,kind,item_id,drops,quantity,kills,skins,contributors\n";

pub fn to_csv(rows: &BTreeMap<Key, Row>) -> String {
    let mut csv = String::from(CSV_HEADER);
    for ((npc, kind, item), r) in rows {
        let _ = writeln!(
            csv,
            "{npc},{},{item},{},{},{},{},{}",
            kind.as_str(),
            r.drops,
            r.quantity,
            r.kills,
            r.skins,
            r.contributors
        );
    }
    csv
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NPC 1: `kills` kills and `drops` of item 10 (loot) and of item 11 (5 % in real life).
    fn who(kills: i64, drops: &[(i64, i64)]) -> Contribution {
        Contribution {
            npcs: HashMap::from([(1, (kills, 0))]),
            items: drops
                .iter()
                .map(|&(item, d)| ((1, Kind::Loot, item), (d, d)))
                .collect(),
        }
    }

    #[test]
    fn sums_over_contributors() {
        let rows = aggregate(&[who(30, &[(10, 3)]), who(20, &[(10, 2)])]);
        let row = &rows[&(1, Kind::Loot, 10)];
        assert_eq!(
            (row.drops, row.quantity, row.kills, row.contributors),
            (5, 5, 50, 2)
        );
    }

    #[test]
    fn kills_count_for_contributors_without_the_item() {
        let rows = aggregate(&[who(30, &[(10, 3)]), who(40, &[])]);
        assert_eq!(rows[&(1, Kind::Loot, 10)].kills, 70);
        assert_eq!(rows[&(1, Kind::Loot, 10)].contributors, 2);
    }

    #[test]
    fn few_kills_are_not_published() {
        assert!(aggregate(&[who(MIN_KILLS - 1, &[(10, 1)])]).is_empty());
        assert_eq!(aggregate(&[who(MIN_KILLS, &[(10, 1)])]).len(), 1);
        // Skins: the kills do not count for a skin line.
        let mut skinner = who(100, &[]);
        skinner.items.insert((1, Kind::Skin, 12), (1, 1));
        skinner.npcs.insert(1, (100, MIN_KILLS - 1));
        assert!(aggregate(&[skinner]).is_empty());
    }

    #[test]
    fn a_cheater_is_set_aside_an_honest_small_sample_is_not() {
        // Honest: 5 % of 300 kills, four times; the cheater says 100 % of 30 kills on four items.
        let honest = || who(300, &[(10, 15), (11, 15), (12, 15), (13, 15)]);
        let cheat = who(30, &[(10, 30), (11, 30), (12, 30), (13, 30)]);
        let small = who(30, &[(10, 3), (11, 0), (12, 2), (13, 1)]);
        let all = [honest(), honest(), honest(), honest(), small, cheat];
        assert_eq!(outliers(&all), [false, false, false, false, false, true]);
        let rows = aggregate(&all);
        assert_eq!(rows[&(1, Kind::Loot, 10)].drops, 63);
        assert_eq!(rows[&(1, Kind::Loot, 10)].kills, 1230);
    }

    #[test]
    fn a_huge_cheater_does_not_take_the_honest_with_him() {
        let honest = || who(300, &[(10, 15), (11, 15), (12, 15), (13, 15)]);
        let cheat = who(
            100_000,
            &[(10, 100_000), (11, 100_000), (12, 100_000), (13, 100_000)],
        );
        let all = [honest(), honest(), honest(), cheat];
        assert_eq!(outliers(&all), [false, false, false, true]);
        assert_eq!(aggregate(&all)[&(1, Kind::Loot, 10)].kills, 900);
    }

    #[test]
    fn csv_is_sorted() {
        let mut all = who(30, &[(11, 1), (10, 2)]);
        all.npcs.insert(0, (30, 0));
        all.items.insert((0, Kind::Skin, 5), (1, 1));
        all.npcs.insert(0, (30, 30));
        let csv = to_csv(&aggregate(&[all]));
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], CSV_HEADER.trim());
        assert_eq!(lines[1], "0,skin,5,1,1,30,30,1");
        assert_eq!(lines[2], "1,loot,10,2,2,30,0,1");
        assert_eq!(lines[3], "1,loot,11,1,1,30,0,1");
    }
}
