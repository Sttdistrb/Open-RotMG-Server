use super::*;
use crate::dungeon::abyss::{self, BRIDGE, FLOOR, IDOL, LAVA, MALPHAS, WARNING};

#[test]
fn abyss_optional_rooms_restore_locally_without_main_completion() {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let mut counts = BTreeSet::new();
    for seed in [0, 5, 19, 26] {
        let original = Arc::new(abyss::generate(&content, seed).unwrap());
        let mut w = World::new(content.clone(), original.clone()).unwrap();
        w.name = "Abyss of Demons".into();
        w.encounter = true;
        let boss = w.entities.values().find(|e| e.kind == MALPHAS).unwrap().id;
        let idols: Vec<_> = w
            .entities
            .values()
            .filter(|e| e.kind == IDOL)
            .map(|e| (e.id, e.home, w.map.cell(e.home.x, e.home.y).unwrap().region))
            .collect();
        counts.insert(idols.len());
        for (_, home, region) in &idols {
            let before = w.map.clone();
            assert!(
                before
                    .cells
                    .iter()
                    .any(|c| c.region == *region && c.ground == FLOOR)
            );
            w.idol_entrance(*home, false).unwrap();
            for sealed in [WARNING, LAVA] {
                w.abyss_step();
                assert!(before.cells.iter().zip(&w.map.cells).all(|(a, b)| b.ground
                    == if a.region == *region && a.ground == FLOOR {
                        sealed
                    } else {
                        a.ground
                    }));
                w.now += 1000;
            }
        }
        for (id, _, region) in &idols {
            let before = w.map.clone();
            w.defeat_entity(*id).unwrap();
            w.now += 1400;
            w.abyss_step();
            assert!(
                original
                    .cells
                    .iter()
                    .zip(&before.cells)
                    .zip(&w.map.cells)
                    .all(|((original, before), after)| after.ground
                        == if after.region == *region {
                            original.ground
                        } else {
                            before.ground
                        })
            );
            assert!(!w.entities.contains_key(id));
            assert!(w.entities.contains_key(&boss));
            assert!(!w.cleared);
            assert!(!w.entities.values().any(|e| e.kind == 0x704));
        }
    }
    assert_eq!(counts, BTreeSet::from([0, 1, 2, 3]));
}

#[test]
fn abyss_boss_index_follows_malphas() {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let mut w = World::new(
        content.clone(),
        Arc::new(abyss::generate(&content, 0).unwrap()),
    )
    .unwrap();
    let boss = w.entities.values().find(|e| e.kind == MALPHAS).unwrap().id;
    assert_eq!(w.abyss_boss_ids, BTreeSet::from([boss]));
    let pos = w.entities[&boss].pos;
    let spawned = w.spawn_entity(MALPHAS, pos, vec![]).unwrap();
    assert_eq!(w.abyss_boss_ids, BTreeSet::from([boss, spawned]));
    w.remove_entity(boss);
    assert_eq!(w.abyss_boss_ids, BTreeSet::from([spawned]));
    assert_eq!(w.abyss_pending_count(), 0);
}

#[test]
fn abyss_idol_sleeps_until_hurt_then_seals_and_bombs() {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let map = (0..)
        .map(|seed| Arc::new(abyss::generate(&content, seed).unwrap()))
        .find(|map| map.cells.iter().any(|c| c.object == Some(IDOL)))
        .unwrap();
    let mut w = World::new(content.clone(), map).unwrap();
    w.name = "Abyss of Demons".into();
    w.encounter = true;
    let idol = w.entities.values().find(|e| e.kind == IDOL).unwrap().id;
    let home = w.entities[&idol].home;
    let region = w.map.cell(home.x, home.y).unwrap().region;
    let stem: Vec<_> = (0..w.map.cells.len())
        .filter(|&i| w.map.cells[i].region == region && w.map.cells[i].ground == FLOOR)
        .collect();
    let lava = |w: &World| {
        (0..w.map.cells.len())
            .filter(|i| w.map.cells[*i].region == region && w.map.cells[*i].ground == LAVA && !stem.contains(i))
            .count()
    };
    let max = content.objects[&IDOL].hp;
    for hp in [max, max * 49 / 50] {
        w.entities.get_mut(&idol).unwrap().hp = hp;
        w.abyss_mechanics(idol, None::<Pos>, 0).unwrap();
        w.abyss_step();
        assert_eq!(w.entities[&idol].stage, None);
        assert!(stem.iter().all(|&i| w.map.cells[i].ground == FLOOR));
        let volley = w.npc_attack_schedule(idol, 0).unwrap().unwrap();
        assert!(volley.attacks.iter().all(|a| !a.enabled));
    }
    w.entities.get_mut(&idol).unwrap().hp -= 1;
    w.abyss_mechanics(idol, None::<Pos>, 0).unwrap();
    assert_eq!(w.entities[&idol].stage, Some(0));
    for sealed in [WARNING, LAVA] {
        w.abyss_step();
        assert!(stem.iter().all(|&i| w.map.cells[i].ground == sealed));
        w.now += 1000;
    }
    w.now -= 1000;
    w.abyss_mechanics(idol, None::<Pos>, 0).unwrap();
    assert_eq!(w.lava_bombs.len(), 1);
    let bomb = w.lava_bombs[0].cell;
    let width = w.map.width as usize;
    let out = ((bomb % width) as f32 + 0.5 - home.x).hypot((bomb / width) as f32 + 0.5 - home.y);
    assert!((3.5..=7.1).contains(&out), "lava trigger landed {out} tiles out");
    w.now += 1500;
    w.abyss_step();
    assert_eq!(w.map.cells[bomb].ground, WARNING);
    assert_eq!(lava(&w), 0);
    w.now += 600;
    w.abyss_step();
    assert!((1..=5).contains(&lava(&w)));
    w.now += 3000;
    w.abyss_step();
    let full = lava(&w);
    assert!((6..=29).contains(&full));
    w.defeat_entity(idol).unwrap();
    w.now += 1400;
    w.abyss_step();
    assert!(stem.iter().all(|&i| w.map.cells[i].ground == FLOOR));
    assert_eq!(lava(&w), full);
    w.now += 6000;
    w.abyss_step();
    assert_eq!(lava(&w), 0);
    assert_eq!(w.map.cells[bomb].ground, WARNING);
}

#[test]
fn abyss_minion_and_idol_volleys() {
    use crate::encounter::attacks::{Prediction, abyss_schedule};
    let degrees = |kind, age, projectile, heading| {
        abyss_schedule(kind, age)
            .snapshot(heading)
            .into_iter()
            .filter(|(p, _)| *p == projectile)
            .map(|(_, a)| a.to_degrees().round() as i32)
            .collect::<Vec<_>>()
    };
    for kind in 0x66d..=0x672 {
        let schedule = abyss_schedule(kind, 1000);
        assert!(matches!(schedule.attacks[0].predict, Prediction::Chance(c) if c == 0.5));
        assert_eq!(schedule.attacks[0].range, 10.);
        let spread = if kind == 0x66d { vec![-18, -9, 0, 9, 18] } else { vec![-9, 0, 9] };
        assert_eq!(degrees(kind, 1000, 0, 0.), spread);
        assert!(degrees(kind, 500, 0, 0.).is_empty());
    }
    assert!(degrees(IDOL, 200, 0, 1.).is_empty());
    assert_eq!(degrees(IDOL, 400, 0, 1.), vec![-120, -60, 0, 60, 120, 180]);
    assert_eq!(degrees(IDOL, 800, 2, 1.), vec![-135, -45, 45, 135]);
    assert_eq!(degrees(IDOL, 1200, 3, 0.), vec![-20, 0, 20]);
    assert_eq!(degrees(IDOL, 1600, 3, 0.), vec![-20, 0, 20]);
    assert!(degrees(IDOL, 1400, 3, 0.).is_empty());
}

#[test]
fn abyss_chamber_checkers_walkways_and_treasure_packs() {
    let content = Content::load(std::path::Path::new("data")).unwrap();
    let mut packs = 0;
    for seed in 0..32 {
        let map = abyss::generate(&content, seed).unwrap();
        let width = map.width as usize;
        let boss = map.cells.iter().position(|c| c.object == Some(MALPHAS)).unwrap();
        let mut arms = 0;
        for (i, c) in map.cells.iter().enumerate() {
            if c.object == Some(BRIDGE) {
                assert!(
                    content.grounds[&c.ground] == 1. && !content.hazards.contains_key(&c.ground),
                    "seed {seed}: a bridge slows or hurts"
                );
            }
            if c.ground == 0x69 {
                let far = [(i % width, boss % width), (i / width, boss / width)]
                    .map(|(a, b)| (a as f32 - b as f32 + 0.5).abs())
                    .into_iter()
                    .fold(0f32, f32::max);
                assert!(far < 2. || (8.5..=19.5).contains(&far), "seed {seed}: checker at {far}");
                arms += usize::from(far > 15.);
            }
        }
        assert!(arms > 0, "seed {seed}: no checker blocks in the arms");
        for region in 16..19 {
            let pack: BTreeSet<u16> = map
                .cells
                .iter()
                .filter(|c| c.region == region)
                .filter_map(|c| c.object.filter(|k| (0x66d..=0x672).contains(k)).map(|k| (k, c.ground)))
                .map(|(k, ground)| {
                    assert_ne!(ground, FLOOR, "seed {seed}: a treasure guard stands in the entrance");
                    k
                })
                .collect();
            let count = map
                .cells
                .iter()
                .filter(|c| c.region == region && c.object.is_some_and(|k| (0x66d..=0x672).contains(&k)))
                .count();
            if map.cells.iter().any(|c| c.region == region) {
                packs += 1;
                assert!((3..=6).contains(&count), "seed {seed}: treasure pack of {count}");
                assert!(pack.iter().all(|k| *k <= 0x670) || pack.iter().all(|k| *k >= 0x671));
            }
        }
    }
    assert!(packs > 0);
}

#[test]
fn abyss_exit_at_chamber_centre_and_safe_ground() {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let mut w = World::new(content.clone(), Arc::new(abyss::generate(&content, 0).unwrap())).unwrap();
    w.name = "Abyss of Demons".into();
    w.encounter = true;
    let boss = w.entities.values().find(|e| e.kind == MALPHAS).unwrap().id;
    let home = w.entities[&boss].home;
    let width = w.map.width as usize;
    let centre = |i: usize| Pos {
        x: (i % width) as f32 + 0.5,
        y: (i / width) as f32 + 0.5,
    };
    let lava = (0..w.map.cells.len())
        .find(|&i| {
            let d = centre(i).distance(home);
            w.map.cells[i].ground == LAVA && w.map.cells[i].object.is_none() && (7. ..10.).contains(&d)
        })
        .unwrap();
    let pos = centre(lava);
    let old = home.y as usize * width + home.x as usize;
    assert!(w.cells.remove(old, boss));
    w.entities.get_mut(&boss).unwrap().pos = pos;
    w.cells.insert(lava, boss, true);
    w.defeat_entity(boss).unwrap();
    assert_eq!(w.map.cells[lava].ground, 0x36);
    let portal = w.entities.values().find(|e| e.kind == 0x704).unwrap();
    assert!(portal.pos.distance(home) <= 2.01, "portal {:?} not at the centre {home:?}", portal.pos);
}
