use super::*;
use crate::condition::{INVINCIBLE, INVULNERABLE, PARALYZED, bit};
use crate::endgame::{CELLAR, HENCHMAN_GROUPS, ORYX2, ORYX2_TAUNT_MS, Wave};

fn cellar() -> (Directory, i32) {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let mut d = Directory::test_with_seed(std::path::Path::new("data"), content, 16, 4512).unwrap();
    d.clock.set_paused(true);
    let world = d.instance(CELLAR, None, None).unwrap();
    (d, world)
}

fn oryx(w: &World) -> (i32, Pos) {
    let e = w.entities.values().find(|e| e.kind == ORYX2).unwrap();
    (e.id, e.pos)
}

fn wall(w: &World, x: i32, y: i32) -> bool {
    x < 0
        || y < 0
        || x >= w.map.width
        || y >= w.map.height
        || w.map.cells[(y * w.map.width + x) as usize].object.is_some()
}

#[test]
fn cellar_barrels_cluster_along_walls_and_wine_pools_are_scenery() {
    let (d, world) = cellar();
    let w = &d.worlds[&world];
    let barrels: BTreeSet<_> = w
        .entities
        .values()
        .filter(|e| e.kind == 0xde5)
        .map(|e| (e.pos.x as i32, e.pos.y as i32))
        .collect();
    // The old rule put one barrel in each of the 38 inside corners.
    assert!(barrels.len() > 38 * 3, "{} barrels", barrels.len());
    for &(x, y) in &barrels {
        assert!(
            (-4..=4).any(|d| wall(w, x + d, y) || wall(w, x, y + d)),
            "barrel at {x},{y} stands away from the walls"
        );
        assert_ne!(w.map.cells[(y * w.map.width + x) as usize].region, 1);
    }
    // Some corners hold a full pile: a barrel with barrels on both inner sides and diagonally.
    assert!(barrels.iter().any(|&(x, y)| {
        [(1, 1), (1, -1), (-1, 1), (-1, -1)]
            .iter()
            .any(|&(dx, dy)| {
                barrels.contains(&(x + dx, y))
                    && barrels.contains(&(x, y + dy))
                    && barrels.contains(&(x + dx, y + dy))
            })
    }));
    // Clusters, not singles: most barrels touch another barrel.
    let touching = barrels
        .iter()
        .filter(|&&(x, y)| {
            [(0, -1), (0, 1), (-1, 0), (1, 0)]
                .iter()
                .any(|&(dx, dy)| barrels.contains(&(x + dx, y + dy)))
        })
        .count();
    assert!(touching * 10 >= barrels.len() * 9);
    let puddles: Vec<_> = w.entities.values().filter(|e| e.kind == 0xde6).collect();
    assert!(puddles.len() > 50, "{} wine pools", puddles.len());
    // Aesthetic only: walkable, harmless scenery on plain floor.
    for p in &puddles {
        assert!(w.walkable(p.pos));
        let ground = w.map.cell(p.pos.x, p.pos.y).unwrap().ground;
        assert!(!w.content.hazards.contains_key(&ground));
    }
    assert!(!w.content.objects[&0xde6].enemy);
}

#[test]
fn oryx2_taunts_his_hp_to_the_whole_cellar_every_twenty_seconds() {
    let (mut d, world) = cellar();
    let mut ch = Character::fresh(d.content.get(0x323).unwrap()).unwrap();
    ch.account = 1;
    ch.id = 1;
    ch.name = "Listener".into();
    let (packets, mut inbox) = mpsc::channel(4096);
    let (lost, _) = watch::channel(None);
    let w = d.worlds.get_mut(&world).unwrap();
    w.enter(
        ch,
        Some(Output {
            trace: None,
            packets,
            lost,
        }),
    )
    .unwrap();
    let (id, pos) = oryx(w);
    // The listener is nowhere near him.
    assert!(w.players.values().all(|p| p.pos.distance(pos) > 30.));
    let mut taunts = |w: &mut World| {
        w.now += 50;
        w.cellar_step();
        std::iter::from_fn(|| inbox.try_recv().ok())
            .filter(|p| p.id == wire::TEXT && p.body.windows(9).any(|b| b == b"hitpoints"))
            .count()
    };
    assert_eq!(taunts(w), 1);
    let quiet: usize = (1..ORYX2_TAUNT_MS / 50).map(|_| taunts(w)).sum();
    assert_eq!(quiet, 0);
    assert_eq!(taunts(w), 1);
    w.entities.get_mut(&id).unwrap().hp = 0;
    w.defeat_entity(id).unwrap();
    let death = std::iter::from_fn(|| inbox.try_recv().ok())
        .filter(|p| p.id == wire::TEXT && p.body.windows(6).any(|b| b == b"return"))
        .count();
    assert_eq!(death, 1);
}

#[test]
fn oryx2_turns_at_thirty_percent_dismisses_nearby_henchmen_and_wanders_invulnerable() {
    let (mut d, world) = cellar();
    let w = d.worlds.get_mut(&world).unwrap();
    let (id, pos) = oryx(w);
    let near = w
        .spawn_entity(
            0x944,
            Pos {
                x: pos.x + 3.,
                y: pos.y,
            },
            vec![],
        )
        .unwrap();
    let far = w
        .spawn_entity(
            0x944,
            Pos {
                x: pos.x - 20.,
                y: pos.y,
            },
            vec![],
        )
        .unwrap();
    w.finale_mechanics(id, None, 0).unwrap();
    let own: Vec<_> = w.summoned_children(id, 0x944).map(|e| e.id).collect();
    assert_eq!(own.len(), 3);
    assert!(own.iter().all(|h| w.entities[h].expires.is_none()));
    w.entities.get_mut(&id).unwrap().hp = 22_499;
    w.now += 1000;
    w.finale_mechanics(id, None, 1000).unwrap();
    let flags = w.entities[&id].condition;
    assert!(flags & bit(INVULNERABLE) != 0 && flags & bit(PARALYZED) == 0);
    let deadline = Some(w.now + 400);
    for henchman in own.iter().chain([&near]) {
        assert_eq!(*w.entities[henchman].expires, deadline);
    }
    assert_eq!(*w.entities[&far].expires, None);
    w.now += 12_000;
    w.finale_mechanics(id, None, 13_000).unwrap();
    assert_eq!(w.entities[&id].condition & bit(INVULNERABLE), 0);
    // No new Henchmen once he has turned.
    assert!(
        w.summoned_children(id, 0x944)
            .all(|e| *e.expires == deadline)
    );
}

#[test]
fn monstrosity_scarab_bursts_into_twelve_red_fire_at_contact_and_is_gone() {
    let (mut d, world) = cellar();
    let w = d.worlds.get_mut(&world).unwrap();
    let (_, pos) = oryx(w);
    let at = Pos {
        x: pos.x + 5.,
        y: pos.y,
    };
    let scarab = w.spawn_entity(0xde2, at, vec![]).unwrap();
    let schedule = w.npc_attack_schedule(scarab, 0).unwrap().unwrap();
    let away = Pos {
        x: at.x + 1.,
        y: at.y,
    };
    assert!(
        w.scheduled_attacks(scarab, Some(away), &schedule)
            .unwrap()
            .is_empty()
    );
    w.now += 50;
    let schedule = w.npc_attack_schedule(scarab, 50).unwrap().unwrap();
    let touch = Pos {
        x: at.x + 0.3,
        y: at.y,
    };
    let shots = w.scheduled_attacks(scarab, Some(touch), &schedule).unwrap();
    assert_eq!(shots.len(), 12);
    let mut angles: Vec<_> = shots
        .iter()
        .map(|(_, a)| (a.to_degrees().round() as i32).rem_euclid(360))
        .collect();
    angles.sort();
    assert_eq!(angles, (0..12).map(|k| k * 30).collect::<Vec<_>>());
    w.emit_enemy_shots(scarab, shots);
    assert_eq!(*w.entities[&scarab].expires, Some(w.now + 50));
}

#[test]
fn aberrant_blaster_is_mortal_and_explodes_toward_a_close_player_after_half_a_second() {
    let (mut d, world) = cellar();
    let w = d.worlds.get_mut(&world).unwrap();
    let (_, pos) = oryx(w);
    let at = Pos {
        x: pos.x + 6.,
        y: pos.y,
    };
    let blaster = w.spawn_entity(0xde4, at, vec![]).unwrap();
    w.finale_mechanics(blaster, None, 0).unwrap();
    assert_eq!(w.entities[&blaster].condition & bit(INVULNERABLE), 0);
    let player = Pos {
        x: at.x + 4.,
        y: at.y,
    };
    let schedule = w.npc_attack_schedule(blaster, 0).unwrap().unwrap();
    assert!(
        w.scheduled_attacks(blaster, Some(player), &schedule)
            .unwrap()
            .is_empty()
    );
    w.now += 500;
    let schedule = w.npc_attack_schedule(blaster, 500).unwrap().unwrap();
    let shots = w
        .scheduled_attacks(blaster, Some(player), &schedule)
        .unwrap();
    assert_eq!(shots.len(), 6);
    w.emit_enemy_shots(blaster, shots);
    assert_eq!(*w.entities[&blaster].expires, Some(w.now + 50));
}

#[test]
fn henchmen_raise_their_group_and_biles_lay_a_dense_invincible_trail() {
    let (mut d, world) = cellar();
    let w = d.worlds.get_mut(&world).unwrap();
    let (_, pos) = oryx(w);
    let henchman = w
        .spawn_entity(
            0x944,
            Pos {
                x: pos.x - 6.,
                y: pos.y + 6.,
            },
            vec![],
        )
        .unwrap();
    w.finale_mechanics(henchman, None, 0).unwrap();
    let group = HENCHMAN_GROUPS[w.entities[&henchman].stage.unwrap() as usize];
    let raised: BTreeSet<u16> = w
        .entities
        .values()
        .filter(|e| e.parent == Some(henchman))
        .map(|e| e.kind)
        .collect();
    assert_eq!(raised, group.into_iter().collect());
    assert!(
        w.entities
            .values()
            .filter(|e| e.parent == Some(henchman))
            .all(|e| e.expires.is_none())
    );
    let orbit = w.entities[&henchman].orbit.unwrap();
    assert!((orbit.radius - 4.5).abs() < 1e-6);
    w.finale_wave(
        henchman,
        Wave {
            kind: 0xdf1,
            count: 1,
            radius: 1.,
            lifetime: u64::MAX,
        },
    )
    .unwrap();
    let bile = w.summoned_children(henchman, 0xdf1).next().unwrap().id;
    assert!(w.entities[&bile].orbit.is_some());
    for k in 0..30u64 {
        w.finale_mechanics(bile, None, k * 200).unwrap();
        w.now += 200;
    }
    let goo: Vec<_> = w.summoned_children(bile, 0xdf0).collect();
    assert_eq!(goo.len(), 20);
    assert!(goo.iter().all(|g| g.condition & bit(INVINCIBLE) != 0));
}
