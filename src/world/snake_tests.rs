use super::*;

fn swarm_fixture(offset: f32) -> (World, i32, i32) {
    use crate::dungeon::snake::{BOSS, SWARM};
    let (mut world, player) = super::movement_tests::fixture(0x18, false);
    world.name = "Snake Pit".into();
    world.encounter = true;
    world.rng = rand::rngs::StdRng::seed_from_u64(1363);
    let center = Pos { x: 16.5, y: 16.5 };
    world.players.get_mut(&player).unwrap().pos = center;
    let boss = world.spawn_entity(BOSS, center, vec![]).unwrap();
    for _ in 0..161 {
        world.now += 50;
        world.npc_step();
    }
    assert_eq!(world.entities[&boss].stage, Some(1));
    let center = world.entities[&boss].pos;
    let swarm = world
        .spawn_entity(
            SWARM,
            Pos {
                x: center.x + offset,
                y: center.y,
            },
            vec![],
        )
        .unwrap();
    world
        .entities
        .get_mut(&swarm)
        .unwrap()
        .parent
        .set(Some(boss), swarm, &mut world.timed_ids);
    world.players.values_mut().next().unwrap().pos = Pos {
        x: center.x + 5.,
        y: center.y,
    };
    (world, boss, swarm)
}

#[test]
fn stheno_swarm_uses_protect_speed_and_one_tile_inner_range() {
    for offset in [1.5, 3.] {
        let (mut world, boss, swarm) = swarm_fixture(offset);
        let start = world.entities[&swarm].pos;
        world.now += 50;
        world.npc_step();
        let end = world.entities[&swarm].pos;
        let expected = (5.55 * 0.3 + 0.74) * 0.05;
        eprintln!(
            "swarm approach: offset={offset} start={start:?} end={end:?} expected_step={expected}"
        );
        assert!((start.distance(end) - expected).abs() < 0.0001);
        let leader = world.entities[&boss].pos;
        assert!(end.distance(leader) < start.distance(leader));
        assert!(
            end.x < start.x,
            "swarm followed the player, not its own boss"
        );
    }
}

#[test]
fn stheno_swarm_wanders_on_top_and_reprotects_only_beyond_two_tiles() {
    let (mut world, boss, swarm) = swarm_fixture(0.);
    let start = world.entities[&swarm].pos;
    for _ in 0..4 {
        world.now += 50;
        world.npc_step();
    }
    let e = &world.entities[&swarm];
    eprintln!(
        "swarm on top: start={start:?} end={:?} following={:?}",
        e.pos, e.following
    );
    assert!(
        e.pos.distance(start) > 0.1,
        "protected swarm froze on its boss"
    );
    assert_eq!(e.following, Following::Resting);
    for (distance, expected) in [(1.5, Following::Resting), (2.3, Following::Acquired)] {
        let pos = world.entities[&swarm].pos;
        world
            .position_entity(
                boss,
                Pos {
                    x: pos.x + distance,
                    y: pos.y,
                },
            )
            .unwrap();
        world.now += 50;
        world.npc_step();
        assert_eq!(world.entities[&swarm].following, expected);
    }
}

#[test]
fn stheno_swarm_never_pursues_a_player_without_its_parent() {
    let (mut world, boss, swarm) = swarm_fixture(3.);
    world.remove_entity(boss);
    assert!(world.entities.contains_key(&swarm));
    let start = world.entities[&swarm].pos;
    world.now += 50;
    world.npc_step();
    assert_eq!(world.entities[&swarm].pos.distance(start), 0.);
}

#[test]
fn guardians_circle_through_sthenos_phases_without_stalling_on_cover() {
    let (fixture, player) = super::movement_tests::fixture(0x18, false);
    for seed in [855, 12351] {
        let map = crate::dungeon::snake_pit(&fixture.content, seed).unwrap();
        let mut world = World::new(fixture.content.clone(), Arc::new(map)).unwrap();
        world.name = "Snake Pit".into();
        world.encounter = true;
        let boss = world
            .actors()
            .find(|e| e.kind == crate::dungeon::snake::BOSS)
            .unwrap()
            .id;
        let center = world.entities[&boss].pos;
        let player = world
            .enter(fixture.players[&player].character.clone(), None)
            .unwrap();
        world.players.get_mut(&player).unwrap().pos = Pos {
            x: center.x - 3.,
            y: center.y,
        };
        let mut stalled = BTreeMap::new();
        let mut stages = BTreeSet::new();
        for tick in 1..=680 {
            world.now = tick * 50;
            world.npc_step();
            stages.insert(world.entities[&boss].stage.unwrap());
            let pets: Vec<_> = world
                .actors()
                .filter(|e| e.kind == crate::dungeon::snake::PET && e.parent == Some(boss))
                .collect();
            assert_eq!(pets.len(), 4);
            for pet in pets {
                assert!(
                    world.walkable(pet.pos),
                    "guardian entered cover: seed {seed}, pet {}",
                    pet.id
                );
                let idle = stalled.entry(pet.id).or_insert(0);
                *idle = if pet.last_step.distance(Pos { x: 0., y: 0. }) < 0.01 {
                    *idle + 1
                } else {
                    0
                };
                assert!(
                    *idle < 20,
                    "guardian stalled for one second: seed {seed}, tick {tick}, pet {}, position {:?}",
                    pet.id,
                    pet.pos
                );
            }
        }
        assert_eq!(stages, BTreeSet::from([0, 1, 2, 3]));
        assert!(
            world
                .actors()
                .filter(|e| matches!(e.kind, 0x170 | 0x172))
                .all(|e| !world.walkable(e.pos))
        );
    }
}

#[test]
fn stheno_guardians_orbit_eight_tiles_out_at_eleven_tiles_per_second() {
    let (fixture, player) = super::movement_tests::fixture(0x18, false);
    let map = crate::dungeon::snake_pit(&fixture.content, 855).unwrap();
    let mut world = World::new(fixture.content.clone(), Arc::new(map)).unwrap();
    world.name = "Snake Pit".into();
    world.encounter = true;
    let boss = world
        .actors()
        .find(|e| e.kind == crate::dungeon::snake::BOSS)
        .unwrap()
        .id;
    let center = world.entities[&boss].pos;
    let player = world
        .enter(fixture.players[&player].character.clone(), None)
        .unwrap();
    world.players.get_mut(&player).unwrap().pos = Pos {
        x: center.x - 3.,
        y: center.y,
    };
    world.now = 50;
    world.npc_step();
    let pet = world
        .actors()
        .find(|e| e.kind == crate::dungeon::snake::PET && e.parent == Some(boss))
        .unwrap()
        .id;
    let mut samples = Vec::new();
    for tick in 2..=60 {
        world.now = tick * 50;
        world.npc_step();
        let boss_pos = world.entities[&boss].pos;
        let pos = world.entities[&pet].pos;
        samples.push((
            (pos.y - boss_pos.y).atan2(pos.x - boss_pos.x),
            pos.distance(boss_pos),
        ));
    }
    // Release 7.0 server data: Orbit radius 8, speed 2.2 (11 tiles/s), so 11 / 8 rad/s.
    let step = 11. / 8. * 0.05;
    let mut moving = Vec::new();
    for pair in samples.windows(2) {
        let mut delta = pair[1].0 - pair[0].0;
        if delta > std::f32::consts::PI {
            delta -= std::f32::consts::TAU;
        } else if delta < -std::f32::consts::PI {
            delta += std::f32::consts::TAU;
        }
        if delta.abs() >= 0.01 {
            moving.push(delta.abs());
        }
    }
    eprintln!("guardian: steps {moving:?} radii {samples:?}");
    assert!(
        moving.len() >= 45,
        "guardian barely moved: {}",
        moving.len()
    );
    let mean = moving.iter().sum::<f32>() / moving.len() as f32;
    assert!(
        (mean - step).abs() < 0.005,
        "mean turn {mean}, expected {step}"
    );
    assert!(
        samples[10..]
            .iter()
            .all(|(_, radius)| (radius - 8.).abs() < 0.6),
        "guardian left its eight-tile ring"
    );
}

#[test]
fn stheno_summons_at_most_six_snakes_for_twelve_seconds_and_each_decays_after_six() {
    use crate::dungeon::snake::{BOSS, SWARM};
    let (mut world, player) = super::movement_tests::fixture(0x18, false);
    world.name = "Snake Pit".into();
    world.encounter = true;
    let center = Pos { x: 16.5, y: 16.5 };
    world.players.get_mut(&player).unwrap().pos = Pos {
        x: center.x - 3.,
        y: center.y,
    };
    let boss = world.spawn_entity(BOSS, center, vec![]).unwrap();
    let mut born = BTreeMap::new();
    let mut most = 0;
    let mut last_birth = 0;
    for tick in 1..=600 {
        world.now = tick * 50;
        world.npc_step();
        world.mechanic_expiry();
        let activated = world.entities[&boss].activated.unwrap();
        let swarm: Vec<_> = world
            .actors()
            .filter(|e| e.kind == SWARM && e.parent == Some(boss))
            .map(|e| (e.id, *e.expires))
            .collect();
        most = most.max(swarm.len());
        for (id, expires) in swarm {
            let birth = *born.entry(id).or_insert(world.now);
            last_birth = last_birth.max(birth - activated);
            assert_eq!(expires, Some(birth + 6000), "swarm {id} decay");
        }
        for (&id, &birth) in &born {
            if world.now >= birth + 6050 {
                assert!(!world.entities.contains_key(&id), "swarm {id} outlived 6 s");
            }
        }
    }
    eprintln!(
        "swarm: most {most}, born {}, last birth {last_birth}",
        born.len()
    );
    assert_eq!(most, 6);
    assert!(born.values().all(|&birth| birth >= 8000));
    assert!((8000..20000).contains(&last_birth), "{last_birth}");
}

#[test]
fn stheno_opens_her_shield_one_second_in_four_and_shuts_while_snakes_clear() {
    use crate::dungeon::snake::shield;
    let open =
        |from: u64, to: u64| (from..to).step_by(50).filter(|&t| !shield(t)).count() as u64 * 50;
    assert_eq!(open(0, 8000), 2000);
    assert!(!shield(0) && !shield(950) && shield(1000) && !shield(4000) && shield(5000));
    assert_eq!(open(8000, 25000), 3000);
    assert!(!shield(16000) && shield(20000) && shield(24950));
    assert_eq!(open(25000, 31000), 3000);
    assert!(!shield(26450) && shield(26500) && !shield(29000) && shield(30500));
}

#[test]
fn stheno_daggers_pair_toward_the_player_and_rings_leave_him_a_gap() {
    use crate::encounter::attacks::{Action, schedule};
    let angles = |elapsed: u64| {
        let mut shots: Vec<_> = schedule(0x917, 7500, elapsed)
            .unwrap()
            .snapshot(0.)
            .iter()
            .map(|&(index, angle)| (index, angle.to_degrees().round() as i32))
            .collect();
        shots.sort();
        shots
    };
    let daggers = [(0, -135), (0, -45), (0, -40), (0, 40), (0, 45), (0, 135)];
    let mut opening = daggers.to_vec();
    opening.push((0, 0));
    opening.sort();
    assert_eq!(angles(0), opening);
    assert_eq!(angles(700), daggers);
    assert_eq!(angles(1400), daggers);
    assert_eq!(angles(1000), [(0, 0)]);
    assert!(angles(350).is_empty());
    let snakes = [(0, -90), (0, 0), (0, 90)];
    assert!(angles(8000).is_empty());
    assert_eq!(angles(8500), snakes);
    assert_eq!(angles(9300), snakes);
    assert!(angles(8000 + 12_500).is_empty());
    let ring = [(1, -150), (1, -90), (1, -30), (1, 30), (1, 90), (1, 150)];
    assert_eq!(angles(25_000), ring);
    assert_eq!(angles(25_400), ring);
    assert!(angles(25_200).is_empty());
    let bombs = schedule(0x917, 7500, 25_000).unwrap();
    assert!(bombs.attacks.iter().any(|a| matches!(
        a.action,
        Action::Grenade { radius, damage: 100 } if radius == 2.7
    ) && a.interval == Some(1000)));
    assert!(bombs.attacks.iter().all(|a| a.range == 8.));
}

#[test]
fn snake_pit_maps_grow_to_two_dozen_rooms_with_varied_grates() {
    use crate::dungeon::snake::{BOSS, BUTTON, GRATE, PILLAR};
    let (fixture, _) = super::movement_tests::fixture(0x18, false);
    let mut grateless = 0;
    let mut treasures = 0;
    for seed in 0..40 {
        let map = crate::dungeon::snake_pit(&fixture.content, seed).unwrap();
        let w = map.width;
        let at = |x: i32, y: i32| &map.cells[(y * w + x) as usize];
        // Rooms are floor regions joined only through hallway ground (Brown Quad).
        let floor = |x: i32, y: i32| !matches!(at(x, y).ground, 0xff | 0x16);
        let mut room = vec![usize::MAX; map.cells.len()];
        let mut rooms = 0;
        for start in 0..map.cells.len() as i32 {
            let (sx, sy) = (start % w, start / w);
            if !floor(sx, sy) || room[start as usize] != usize::MAX {
                continue;
            }
            let mut stack = vec![(sx, sy)];
            room[start as usize] = rooms;
            while let Some((x, y)) = stack.pop() {
                for (nx, ny) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                    let i = (ny * w + nx) as usize;
                    if floor(nx, ny) && room[i] == usize::MAX {
                        room[i] = rooms;
                        stack.push((nx, ny));
                    }
                }
            }
            rooms += 1;
        }
        let mut grates = vec![0; rooms];
        let mut snakes = vec![0; rooms];
        for (i, cell) in map.cells.iter().enumerate() {
            match cell.object {
                Some(GRATE) => grates[room[i]] += 1,
                Some(0x225..=0x229) => snakes[room[i]] += 1,
                _ => {}
            }
        }
        let count = |kind| map.cells.iter().filter(|c| c.object == Some(kind)).count();
        assert_eq!(count(BOSS), 1, "seed {seed}");
        assert_eq!(count(PILLAR), 4, "seed {seed}");
        let buttons: Vec<_> = (0..map.cells.len() as i32)
            .filter(|&i| map.cells[i as usize].object == Some(BUTTON))
            .collect();
        for &b in &buttons {
            assert_eq!(
                at(b % w, b / w - 3).object,
                Some(GRATE),
                "seed {seed} alcove grate"
            );
        }
        treasures += buttons.len();
        assert!((18..=32).contains(&rooms), "seed {seed}: {rooms} rooms");
        assert!(grates.iter().all(|&n| n <= 9), "seed {seed}: {grates:?}");
        assert!(snakes.iter().all(|&n| n <= 16), "seed {seed}: {snakes:?}");
        grateless += grates
            .iter()
            .zip(&snakes)
            .filter(|&(&g, &s)| g == 0 && s > 0)
            .count();
    }
    eprintln!("grateless rooms {grateless}, treasure rooms {treasures}");
    assert!(grateless > 0);
    assert!(treasures > 0);
}

#[test]
fn snake_pit_pythons_take_the_2012_wiki_speeds_and_ranges() {
    use crate::encounter::{Motion, profile};
    let speed = |kind| profile(kind).unwrap().speed / 1.5;
    assert!((speed(0x223) - 4.).abs() < 1e-4 && (speed(0x224) - 4.5).abs() < 1e-4);
    assert!((speed(0x226) - 2.5).abs() < 1e-4);
    for kind in [0x227, 0x228, 0x229] {
        assert!((speed(kind) - 5.).abs() < 1e-4, "{kind:#x}");
    }
    let fire = profile(0x225).unwrap();
    assert!(matches!(fire.motion, Motion::Charge { cooldown: 2000, .. }));
    assert!((fire.speed / 1.5 - 15.).abs() < 1e-4);
    assert_eq!((fire.range, profile(0x227).unwrap().range), (3., 3.));
    assert_eq!(profile(0x226).unwrap().interval, 300);
    let triple: Vec<_> = crate::encounter::phased_attacks(0x225, 200, 0., 0)
        .iter()
        .map(|&(_, angle)| angle.to_degrees().round() as i32)
        .collect();
    assert_eq!(triple, [-9, 0, 9], "Fire Python triple");
}

#[test]
fn sthenos_realm_portal_rises_at_the_arena_centre() {
    let (fixture, player) = super::movement_tests::fixture(0x18, false);
    let map = crate::dungeon::snake_pit(&fixture.content, 855).unwrap();
    let mut world = World::new(fixture.content.clone(), Arc::new(map)).unwrap();
    world.name = "Snake Pit".into();
    world.encounter = true;
    let boss = world
        .actors()
        .find(|e| e.kind == crate::dungeon::snake::BOSS)
        .unwrap()
        .id;
    let home = world.entities[&boss].home;
    let player = world
        .enter(fixture.players[&player].character.clone(), None)
        .unwrap();
    world.players.get_mut(&player).unwrap().pos = Pos {
        x: home.x - 3.,
        y: home.y,
    };
    world
        .position_entity(
            boss,
            Pos {
                x: home.x + 4.,
                y: home.y,
            },
        )
        .unwrap();
    world.defeat_entity(boss).unwrap();
    let exit = world.clear_exit.unwrap();
    assert_eq!(world.entities[&exit].kind, 0x704);
    let pos = world.entities[&exit].pos;
    assert!(
        pos.distance(home) <= 2.01,
        "portal at {pos:?}, arena centre {home:?}"
    );
}
