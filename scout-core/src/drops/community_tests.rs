use super::*;

fn drop_of(
    chance: Option<f64>,
    own: Option<(i64, i64, i64)>,
    community: Option<(i64, i64, i64)>,
) -> NpcDrop {
    NpcDrop {
        kind: DropKind::Npc,
        item_id: 10,
        chance,
        quest_only: false,
        observed: own.map(|(drops, total, quantity)| Observed {
            drops,
            total,
            quantity,
        }),
        community: community.map(|(drops, total, quantity)| Community {
            drops,
            total,
            quantity,
            contributors: 3,
        }),
    }
}

#[test]
fn community_rate_under_the_minimum_is_ignored() {
    let d = drop_of(Some(10.0), None, Some((10, 19, 10)));
    assert_eq!(d.best_chance(), Some(10.0));
    assert!(d.community_shown().is_none());
    let d = drop_of(None, None, Some((10, 19, 10)));
    assert_eq!(d.best_chance(), None);
}

#[test]
fn solid_community_beats_a_smaller_own_sample() {
    // Own 50 % over 30 corpses, players 20 % over 200: the players win.
    let d = drop_of(Some(5.0), Some((15, 30, 15)), Some((40, 200, 40)));
    assert_eq!(d.best_chance(), Some(20.0));
    // Own sample bigger than the players': own wins.
    let d = drop_of(Some(5.0), Some((150, 300, 150)), Some((40, 200, 40)));
    assert_eq!(d.best_chance(), Some(50.0));
}

#[test]
fn falls_back_to_own_then_reference_then_biggest_sample() {
    // Players under 100 corpses: own trusted rate.
    let d = drop_of(Some(5.0), Some((15, 30, 15)), Some((40, 80, 40)));
    assert_eq!(d.best_chance(), Some(50.0));
    // Nothing trusted: the reference.
    let d = drop_of(Some(5.0), Some((1, 4, 1)), Some((40, 80, 40)));
    assert_eq!(d.best_chance(), Some(5.0));
    // No reference: the biggest sample.
    let d = drop_of(None, Some((1, 4, 1)), Some((40, 80, 40)));
    assert_eq!(d.best_chance(), Some(50.0));
    let d = drop_of(None, Some((9, 10, 9)), Some((8, 80, 8)));
    assert_eq!(d.best_chance(), Some(10.0));
}

#[test]
fn per_kill_takes_the_players_quantity() {
    // 25 % × 2 per drop (players), own average is 1 per drop.
    let d = drop_of(Some(5.0), Some((5, 10, 5)), Some((50, 200, 100)));
    assert_eq!(d.per_kill(), Some(0.5));
    // Players saw 0 drops out of 200 corpses: nothing expected.
    let d = drop_of(None, Some((2, 10, 6)), Some((0, 200, 0)));
    assert_eq!(d.per_kill(), Some(0.0));
    let d = drop_of(Some(50.0), None, None);
    assert_eq!(d.per_kill(), Some(0.5));
}

fn community_row(npc_id: i64, item_id: i64) -> CommunityRow {
    CommunityRow {
        npc_id,
        kind: "loot".into(),
        item_id,
        drops: 30,
        quantity: 60,
        kills: 120,
        skins: 7,
        contributors: 4,
    }
}

#[test]
fn zone_loot_merges_community_rows() {
    let npc = ZoneNpcRow {
        npc_id: 2,
        name: Some("Zhévra".into()),
        min_level: Some(10),
        max_level: Some(12),
        rank: Some(0),
        zone: Some("Les Tarides".into()),
        x: None,
        y: None,
        dungeon: None,
        ui_map: None,
        kills: None,
        skins: None,
    };
    let reference = ZoneDropRow {
        npc_id: 2,
        kind: "npc".into(),
        item_id: 10,
        chance: Some(5.0),
        quest_only: false,
    };
    let zone = ZoneLoot::new(
        "Les Tarides".into(),
        vec![npc],
        vec![reference],
        vec![],
        vec![
            community_row(2, 10),
            community_row(2, 99),
            community_row(8, 10),
        ],
    );
    let drops = &zone.npcs[0].drops;
    assert_eq!(drops.len(), 2);
    let known = drops.iter().find(|d| d.item_id == 10).unwrap();
    assert_eq!(known.chance, Some(5.0));
    let shared = known.community.unwrap();
    assert_eq!(
        (shared.drops, shared.total, shared.contributors),
        (30, 120, 4)
    );
    // Rate 25 % over 120 corpses: it replaces the reference 5 %.
    assert_eq!(known.best_chance(), Some(25.0));
    let unknown = drops.iter().find(|d| d.item_id == 99).unwrap();
    assert_eq!(unknown.chance, None);
    assert!(unknown.community.is_some());
}

#[test]
fn community_total_follows_the_kind() {
    let mut row = community_row(1, 5);
    row.kind = "skin".into();
    assert_eq!(Community::from(&row).total, 7);
}

#[test]
fn reads_the_community_csv() {
    let csv = "npc_id,kind,item_id,drops,quantity,kills,skins,contributors\n\
               5,loot,10,3,6,100,20,4\n\
               6,loot,oops,3,6,100,20,4\n\
               7,wat,10,3,6,100,20,4\n\
               8,skin,11,2,2,50,40,2,9\n\
               9,skin,11,2,2,50,40,2\n";
    let rows = parse_community_csv(csv).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].npc_id, 5);
    assert_eq!(rows[1].kind, "skin");
    assert_eq!(rows[1].contributors, 2);
    assert!(parse_community_csv("<html>").is_err());
    assert!(
        parse_community_csv("npc_id,kind,item_id,drops,quantity,kills,skins,contributors\n")
            .unwrap()
            .is_empty()
    );
}

fn upload(drops: i64) -> LootUpload {
    LootUpload {
        install: "x".into(),
        npcs: vec![
            UploadNpc {
                npc_id: 1,
                kills: 5,
                skins: 0,
            },
            UploadNpc {
                npc_id: 2,
                kills: 7,
                skins: 1,
            },
        ],
        items: vec![UploadItem {
            npc_id: 1,
            kind: "loot".into(),
            item_id: 9,
            drops,
            quantity: 6,
        }],
    }
}

#[test]
fn fingerprint_depends_on_content_only() {
    let a = upload(3);
    let mut b = upload(3);
    b.npcs.reverse();
    b.install = "other".into();
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_ne!(a.fingerprint(), upload(4).fingerprint());
}

#[test]
fn upload_json_uses_the_contract_names() {
    let json: serde_json::Value = serde_json::to_value(upload(3)).unwrap();
    assert_eq!(json["install"], "x");
    assert_eq!(json["npcs"][1]["skins"], 1);
    let item = &json["items"][0];
    for key in ["npc_id", "kind", "item_id", "drops", "quantity"] {
        assert!(item.get(key).is_some(), "{key}");
    }
}
