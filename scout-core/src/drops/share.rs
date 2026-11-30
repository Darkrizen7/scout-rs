//! Loot shared with the other players: what the tool sends (anonymous totals, ids only) and the community
//! totals the server publishes back (`/v1/loot`, `/v1/loot/observed`).

use serde::Serialize;

use super::Observed;

/// Corpses below which the community rate is not shown at all.
pub const COMMUNITY_MIN_KILLS: i64 = 20;
/// Corpses from which the community rate beats the reference and (when larger) the user's own.
pub const COMMUNITY_TRUSTED_KILLS: i64 = 100;

/// A monster the user killed (server contract: `npcs` of the upload).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct UploadNpc {
    pub npc_id: i64,
    pub kills: i64,
    pub skins: i64,
}

/// An item a monster gave (`kind`: loot or skin; `items` of the upload).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct UploadItem {
    pub npc_id: i64,
    pub kind: String,
    pub item_id: i64,
    pub drops: i64,
    pub quantity: i64,
}

/// The whole contribution of this installation: it replaces the previous one on the server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LootUpload {
    pub install: String,
    pub npcs: Vec<UploadNpc>,
    pub items: Vec<UploadItem>,
}

impl LootUpload {
    /// Stable hash of what is sent (the `install` id aside), whatever the order of the lines: tells whether
    /// the server already has this content. FNV-1a over the sorted lines.
    pub fn fingerprint(&self) -> String {
        let mut npcs: Vec<&UploadNpc> = self.npcs.iter().collect();
        npcs.sort();
        let mut items: Vec<&UploadItem> = self.items.iter().collect();
        items.sort();
        let mut text = String::new();
        for n in npcs {
            text += &format!("n,{},{},{}\n", n.npc_id, n.kills, n.skins);
        }
        for i in items {
            text += &format!(
                "i,{},{},{},{},{}\n",
                i.npc_id, i.kind, i.item_id, i.drops, i.quantity
            );
        }
        let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        format!("{hash:016x}")
    }
}

/// One line of the community totals: an item a monster gave to the players, and how often.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct CommunityRow {
    pub npc_id: i64,
    /// `loot` or `skin`.
    pub kind: String,
    pub item_id: i64,
    pub drops: i64,
    pub quantity: i64,
    /// Corpses of the monster looted by the contributors.
    pub kills: i64,
    /// Corpses skinned, mined or gathered.
    pub skins: i64,
    /// Players who killed the monster.
    pub contributors: i64,
}

const COMMUNITY_HEADER: &str = "npc_id,kind,item_id,drops,quantity,kills,skins,contributors";

/// Reads `/v1/loot/observed`. The header must be the expected one (an error otherwise: the contract changed);
/// a malformed line is skipped, so one bad line never costs the whole file.
pub fn parse_community_csv(csv: &str) -> Result<Vec<CommunityRow>, String> {
    let mut lines = csv.lines();
    let header = lines.next().unwrap_or_default().trim();
    if header != COMMUNITY_HEADER {
        return Err(format!(
            "butin des joueurs : en-tête inattendu « {header} »"
        ));
    }
    Ok(lines.filter_map(parse_community_line).collect())
}

fn parse_community_line(line: &str) -> Option<CommunityRow> {
    let mut fields = line.trim().split(',');
    let number = |field: Option<&str>| field?.parse::<i64>().ok();
    let npc_id = number(fields.next())?;
    let kind = fields.next().filter(|k| matches!(*k, "loot" | "skin"))?;
    let row = CommunityRow {
        npc_id,
        kind: kind.to_owned(),
        item_id: number(fields.next())?,
        drops: number(fields.next())?,
        quantity: number(fields.next())?,
        kills: number(fields.next())?,
        skins: number(fields.next())?,
        contributors: number(fields.next())?,
    };
    fields.next().is_none().then_some(row)
}

/// The players' results for one source: `drops` corpses out of `total` gave the item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Community {
    pub drops: i64,
    /// Corpses looted (kind loot) or skinned (kind skin) by the contributors.
    pub total: i64,
    pub quantity: i64,
    pub contributors: i64,
}

impl Community {
    /// The same figures as the user's own, to share the rate and the interval.
    pub fn observed(&self) -> Observed {
        Observed {
            drops: self.drops,
            total: self.total,
            quantity: self.quantity,
        }
    }

    pub fn rate(&self) -> f64 {
        self.observed().rate()
    }
}

impl From<&CommunityRow> for Community {
    fn from(r: &CommunityRow) -> Self {
        Self {
            drops: r.drops,
            total: if r.kind == "skin" { r.skins } else { r.kills },
            quantity: r.quantity,
            contributors: r.contributors,
        }
    }
}
