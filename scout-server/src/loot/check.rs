//! Validation of an upload, a pure function: a bad line is dropped (and counted), not the whole upload.
//!
//! Duplicates (same key twice): the last line wins; the replaced one counts as dropped.
//! NPCs are not in the game data, so they only get the `npc_id` bound; the bound on `kills` and the
//! "known item" check do the rest.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

pub const MAX_NPC_ID: i64 = 10_000_000;
pub const MAX_KILLS_PER_NPC: i64 = 100_000;
pub const MAX_NPCS: usize = 20_000;
pub const MAX_ITEMS: usize = 200_000;
pub const MAX_TOTAL_KILLS: i64 = 5_000_000;
/// A stack of one drop never exceeds this many items.
const MAX_STACK: i64 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Loot,
    Skin,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Loot => "loot",
            Self::Skin => "skin",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "loot" => Some(Self::Loot),
            "skin" => Some(Self::Skin),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Upload {
    pub install: String,
    #[serde(default)]
    pub npcs: Vec<NpcLine>,
    #[serde(default)]
    pub items: Vec<ItemLine>,
}

#[derive(Debug, Deserialize)]
pub struct NpcLine {
    pub npc_id: i64,
    pub kills: i64,
    pub skins: i64,
}

#[derive(Debug, Deserialize)]
pub struct ItemLine {
    pub npc_id: i64,
    pub kind: String,
    pub item_id: i64,
    pub drops: i64,
    pub quantity: i64,
}

/// Kept lines of an upload.
#[derive(Debug, Default)]
pub struct Checked {
    pub npcs: Vec<NpcLine>,
    pub items: Vec<(Kind, ItemLine)>,
    pub dropped: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reject {
    TooMany,
}

/// 36 characters, lowercase hex, dashes at 8, 13, 18 and 23.
pub fn is_install(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

pub fn check(upload: Upload, known: &HashSet<i64>) -> Result<Checked, Reject> {
    let total: i64 = upload
        .npcs
        .iter()
        .fold(0, |s, n| s.saturating_add(n.kills.max(0)));
    if upload.npcs.len() > MAX_NPCS || upload.items.len() > MAX_ITEMS || total > MAX_TOTAL_KILLS {
        return Err(Reject::TooMany);
    }
    let mut dropped = 0;
    let mut npcs: HashMap<i64, NpcLine> = HashMap::new();
    for line in upload.npcs {
        let good = (1..=MAX_NPC_ID).contains(&line.npc_id)
            && (1..=MAX_KILLS_PER_NPC).contains(&line.kills)
            && (0..=line.kills).contains(&line.skins);
        if !good || npcs.insert(line.npc_id, line).is_some() {
            dropped += 1;
        }
    }
    let mut items: HashMap<(i64, Kind, i64), (Kind, ItemLine)> = HashMap::new();
    for line in upload.items {
        let Some(kind) = Kind::parse(&line.kind) else {
            dropped += 1;
            continue;
        };
        let Some(npc) = npcs.get(&line.npc_id) else {
            dropped += 1;
            continue;
        };
        let tries = match kind {
            Kind::Loot => npc.kills,
            Kind::Skin => npc.skins,
        };
        let good = line.drops >= 1
            && line.drops <= tries
            && line.quantity >= line.drops
            && line.quantity <= line.drops.saturating_mul(MAX_STACK)
            && known.contains(&line.item_id);
        let key = (line.npc_id, kind, line.item_id);
        if !good || items.insert(key, (kind, line)).is_some() {
            dropped += 1;
        }
    }
    Ok(Checked {
        npcs: npcs.into_values().collect(),
        items: items.into_values().collect(),
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn npc(npc_id: i64, kills: i64, skins: i64) -> NpcLine {
        NpcLine {
            npc_id,
            kills,
            skins,
        }
    }

    fn item(npc_id: i64, kind: &str, item_id: i64, drops: i64, quantity: i64) -> ItemLine {
        ItemLine {
            npc_id,
            kind: kind.into(),
            item_id,
            drops,
            quantity,
        }
    }

    fn run(npcs: Vec<NpcLine>, items: Vec<ItemLine>) -> Checked {
        let upload = Upload {
            install: String::new(),
            npcs,
            items,
        };
        check(upload, &HashSet::from([2])).unwrap()
    }

    /// One good NPC (10 kills, 4 skins) and one item line: kept iff `line` is.
    fn kept(line: ItemLine) -> bool {
        run(vec![npc(1, 10, 4)], vec![line]).items.len() == 1
    }

    #[test]
    fn a_correct_upload_passes() {
        let c = run(
            vec![npc(1, 10, 2)],
            vec![item(1, "loot", 2, 3, 4), item(1, "skin", 2, 2, 2)],
        );
        assert_eq!((c.npcs.len(), c.items.len(), c.dropped), (1, 2, 0));
    }

    #[test]
    fn install_ids_must_be_lowercase_uuids() {
        assert!(is_install("123e4567-e89b-42d3-a456-426614174000"));
        assert!(!is_install("123E4567-e89b-42d3-a456-426614174000"));
        assert!(!is_install("123e4567e89b42d3a456426614174000"));
        assert!(!is_install("123e4567-e89b-42d3-a456-42661417400g"));
        assert!(!is_install(""));
    }

    #[test]
    fn bad_item_lines_are_dropped() {
        assert!(kept(item(1, "loot", 2, 3, 4)));
        assert!(!kept(item(1, "pick", 2, 3, 4)), "kind");
        assert!(!kept(item(2, "loot", 2, 3, 4)), "npc without a line");
        assert!(!kept(item(1, "loot", 2, 0, 0)), "no drop");
        assert!(!kept(item(1, "loot", 2, 11, 11)), "drops > kills");
        assert!(!kept(item(1, "skin", 2, 5, 5)), "drops > skins");
        assert!(!kept(item(1, "loot", 2, 3, 2)), "quantity < drops");
        assert!(
            !kept(item(1, "loot", 2, 3, 3001)),
            "quantity > drops x 1000"
        );
        assert!(kept(item(1, "loot", 2, 3, 3000)));
        assert!(!kept(item(1, "loot", 99, 3, 4)), "unknown item");
    }

    #[test]
    fn bad_npc_lines_take_their_items_along() {
        for bad in [
            npc(0, 10, 0),
            npc(MAX_NPC_ID + 1, 10, 0),
            npc(1, MAX_KILLS_PER_NPC + 1, 0),
            npc(1, 10, 11),
            npc(1, 10, -1),
        ] {
            let c = run(vec![bad], vec![item(1, "loot", 2, 3, 4)]);
            assert_eq!((c.npcs.len(), c.items.len(), c.dropped), (0, 0, 2));
        }
    }

    #[test]
    fn the_last_duplicate_wins() {
        let c = run(
            vec![npc(1, 10, 0), npc(1, 20, 0)],
            vec![item(1, "loot", 2, 3, 4), item(1, "loot", 2, 5, 6)],
        );
        assert_eq!(c.npcs[0].kills, 20);
        assert_eq!(c.items[0].1.drops, 5);
        assert_eq!(c.dropped, 2);
    }

    #[test]
    fn oversized_uploads_are_refused() {
        let upload = |npcs| Upload {
            install: String::new(),
            npcs,
            items: vec![],
        };
        let many = (1..=MAX_NPCS as i64 + 1).map(|i| npc(i, 1, 0)).collect();
        assert_eq!(
            check(upload(many), &HashSet::new()).unwrap_err(),
            Reject::TooMany
        );
        let kills = (1..=51).map(|i| npc(i, MAX_KILLS_PER_NPC, 0)).collect();
        assert_eq!(
            check(upload(kills), &HashSet::new()).unwrap_err(),
            Reject::TooMany
        );
    }
}
