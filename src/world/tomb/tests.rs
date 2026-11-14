use super::*;
use crate::encounter::tomb as weapons;

fn fixture() -> (World, i32) {
    let (mut world, player) = super::super::movement_tests::fixture(0xa0, false);
    let character = world.leave(player).unwrap();
    let map = Arc::new(d::generate(&world.content, 12).unwrap());
    let mut world = World::new(world.content.clone(), map).unwrap();
    world.name = "Tomb of the Ancients".into();
    world.encounter = true;
    let player = world.enter(character, None).unwrap();
    (world, player)
}

pub(super) fn awaken(world: &mut World, player: i32) -> [i32; 3] {
    let objectives: Vec<_> = world
        .actors()
        .filter(|e| e.kind == d::SARCOPHAGUS)
        .map(|e| e.id)
        .collect();
    for id in objectives {
        world
            .damage_enemy(player, id, 1_000_000, true, &[], None)
            .unwrap();
    }
    // Geb's and Bes's statues wake 2 and 4 s after Nut's.
    world.now += 4000;
    let statues: Vec<_> = world
        .actors()
        .filter(|e| d::STATUES.contains(&e.kind))
        .map(|e| e.id)
        .collect();
    for id in statues {
        world.tomb_mechanics(id, None).unwrap();
    }
    let bosses = d::BOSSES.map(|kind| world.actors().find(|e| e.kind == kind).unwrap().id);
    for id in bosses {
        world.tomb_mechanics(id, None).unwrap();
    }
    bosses
}

fn awakened_fixture() -> (World, i32, [i32; 3]) {
    let (mut world, player) = fixture();
    world.rng = rand::SeedableRng::seed_from_u64(1362);
    let bosses = awaken(&mut world, player);
    (world, player, bosses)
}

#[test]
fn circle_phases_resume_around_generated_room_pillars() {
    for kind in d::BOSSES {
        for (dx, dy) in [(-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
            let (mut world, player, bosses) = awakened_fixture();
            let id = bosses[d::BOSSES.iter().position(|k| *k == kind).unwrap()];
            let phase = weapons::IN_BETWEEN;
            world.tomb_enter(id, phase).unwrap();
            let anchor = world.entities[&id].tomb.as_ref().unwrap().anchor.unwrap();
            let center = world.entities[&anchor].pos;
            let hp = world.content.objects[&kind].hp / 2;
            let e = world.entities.get_mut(&id).unwrap();
            e.hp = hp;
            let orbit = e.orbit.as_mut().unwrap();
            orbit.radius = 9.9;
            orbit.direction = -dx * dy;
            let orbit = *orbit;
            world
                .position_entity(
                    id,
                    Pos {
                        x: center.x,
                        y: center.y + dy * orbit.radius,
                    },
                )
                .unwrap();
            world.players.get_mut(&player).unwrap().pos = center;
            let pillar = Pos {
                x: center.x + dx * 7.,
                y: center.y + dy * 7.,
            };
            assert!(!world.walkable(pillar));
            let mut contact = false;
            let mut beyond = false;
            let mut stalled = 0;
            let mut longest_stall = 0;
            for _ in 0..120 {
                let old = world.entities[&id].pos;
                world.now += 50;
                world.npc_step();
                let e = &world.entities[&id];
                assert!(world.walkable(e.pos), "{kind:#x}: entered a pillar");
                assert_eq!(e.stage, Some(phase));
                assert!((hp..=world.content.objects[&kind].hp).contains(&e.hp));
                assert_eq!(e.orbit.unwrap().speed, orbit.speed);
                assert_eq!(e.orbit.unwrap().radius, orbit.radius);
                assert_eq!(e.orbit.unwrap().direction, orbit.direction);
                assert!(old.distance(e.pos) <= orbit.speed / 1.5 * 0.05 + 0.001);
                contact |= e.pos.distance(pillar) < 1.;
                beyond |= dx * (e.pos.x - center.x) > 8. && dy * (e.pos.y - center.y) < 7.;
                stalled = if e.pos.distance(old) < 0.001 {
                    stalled + 50
                } else {
                    0
                };
                longest_stall = longest_stall.max(stalled);
            }
            assert!(contact, "{kind:#x}: fixture missed the pillar");
            assert!(
                beyond,
                "{kind:#x}: circle never passed pillar {pillar:?}; stalled {longest_stall}ms at {:?}",
                world.entities[&id].pos
            );
            assert!(longest_stall < 1000, "{kind:#x}: stalled {longest_stall}ms");
        }
    }
}

#[test]
fn circle_entry_reanchors_after_each_phase_and_guard_duty() {
    use weapons::{ORDER_ONE, ORDER_TWO, TEAMWORK};
    // (follower, orderer, orderer state): Geb's OrderSupport, Nut's OrderPain and Nut's OrderProtection.
    for (slot, caller_slot, caller_phase) in
        [(0, 1, ORDER_TWO), (1, 0, ORDER_TWO), (2, 0, ORDER_ONE)]
    {
        let (mut world, _, bosses) = awakened_fixture();
        let id = bosses[slot];
        let anchor = world.entities[&id].tomb.as_ref().unwrap().anchor.unwrap();
        let center = world.entities[&anchor].pos;
        for phase in (0..=9).filter(|phase| *phase != weapons::RAGE) {
            world.tomb_enter(id, phase).unwrap();
            assert_eq!(world.entities[&id].tomb.as_ref().unwrap().circling, None);
            let pos = Pos {
                x: center.x + 2.,
                y: center.y - 3.,
            };
            world.position_entity(id, pos).unwrap();
            world.entities.get_mut(&id).unwrap().phase = 99.;
            assert!(matches!(
                world.tomb_movement(id, None).unwrap().0,
                Motion::Orbit { .. }
            ));
            assert_eq!(world.entities[&id].phase, (-3_f32).atan2(2.));
            world.entities.get_mut(&id).unwrap().phase = 1.;
            world.tomb_movement(id, None).unwrap();
            assert_eq!(world.entities[&id].phase, 1.);
        }
        world.tomb_enter(id, weapons::WAITING).unwrap();
        let caller = bosses[caller_slot];
        world.tomb_enter(caller, caller_phase).unwrap();
        world
            .entities
            .get_mut(&id)
            .unwrap()
            .tomb
            .as_mut()
            .unwrap()
            .listen = Some(caller);
        world.tomb_mechanics(id, None).unwrap();
        assert_eq!(world.tomb_guard(id), Some(caller));
        assert!(matches!(
            world.tomb_movement(id, None).unwrap().0,
            Motion::Orbit { anchor: Anchor::BoundEntity(c), .. } if c == caller
        ));
        assert_eq!(
            world.entities[&id].tomb.as_ref().unwrap().circling,
            Some(caller)
        );
        world
            .position_entity(
                id,
                Pos {
                    x: center.x - 4.,
                    y: center.y + 2.,
                },
            )
            .unwrap();
        world.tomb_enter(caller, TEAMWORK).unwrap();
        world.tomb_mechanics(id, None).unwrap();
        assert_eq!(world.tomb_guard(id), None);
        assert!(matches!(
            world.tomb_movement(id, None).unwrap().0,
            Motion::Orbit { anchor: Anchor::BoundEntity(a), .. } if a == anchor
        ));
        assert_eq!(world.entities[&id].phase, 2_f32.atan2(-4.));
    }
}

#[test]
fn circle_clock_keeps_slow_and_paralysis_rules() {
    for kind in d::BOSSES {
        let (mut world, player, bosses) = awakened_fixture();
        let id = bosses[d::BOSSES.iter().position(|k| *k == kind).unwrap()];
        let anchor = world.entities[&id].tomb.as_ref().unwrap().anchor.unwrap();
        let center = world.entities[&anchor].pos;
        world
            .position_entity(
                id,
                Pos {
                    x: center.x + 5.,
                    y: center.y,
                },
            )
            .unwrap();
        world.players.get_mut(&player).unwrap().pos = center;
        world.tomb_movement(id, None).unwrap();
        for effect in [None, Some(condition::SLOWED), Some(condition::PARALYZED)] {
            world.entities.get_mut(&id).unwrap().statuses.clear();
            if let Some(effect) = effect {
                world.apply_condition(id, effect, 1000).unwrap();
            }
            let old = world.entities[&id].pos;
            let angle = world.entities[&id].phase;
            let orbit = world.entities[&id].orbit.unwrap();
            world.now += 50;
            world.npc_step();
            let e = &world.entities[&id];
            let fraction = match effect {
                Some(condition::PARALYZED) => 0.,
                Some(condition::SLOWED) => 0.5,
                _ => 1.,
            };
            let expected = orbit.speed / 1.5 * 0.05 * fraction;
            assert!((e.phase - angle - orbit.direction * expected / orbit.radius).abs() < 0.00001);
            assert!((old.distance(e.pos) - expected).abs() < 0.001);
            assert_eq!(
                e.orbit.unwrap().direction,
                if fraction == 0. {
                    -orbit.direction
                } else {
                    orbit.direction
                }
            );
        }
    }
}

#[test]
fn selected_boss_projectiles_preserve_return_reach_and_parametric_motion() {
    let (world, _) = fixture();
    let near = |actual: (f32, f32), expected: (f32, f32)| {
        assert!(
            (actual.0 - expected.0).abs() < 0.0001 && (actual.1 - expected.1).abs() < 0.0001,
            "{actual:?} != {expected:?}"
        );
    };
    // Firing trigger ranges are not the client-defined outward reach of returning shots.
    for (kind, index, reach, turn_ms) in [
        (d::NUT, 1, 8., 2000.),
        (d::NUT, 2, 8., 2000.),
        (d::NUT, 3, 4., 2000.),
        (d::NUT, 4, 8., 2000.),
        (d::GEB, 1, 7.2, 1800.),
        (d::BES, 1, 15., 2500.),
    ] {
        let shot = &world.content.get(kind).unwrap().projectiles[&index];
        assert!(shot.boomerang && shot.multi_hit && !shot.passes_cover);
        assert_eq!(shot.lifetime, 2. * turn_ms);
        for (time, distance) in [
            (0., 0.),
            (turn_ms / 2., reach / 2.),
            (turn_ms, reach),
            (turn_ms * 1.5, reach / 2.),
            (turn_ms * 2., 0.),
        ] {
            near(shot.offset(0, 0., time), (distance, 0.));
            near(
                shot.offset(1, std::f32::consts::FRAC_PI_2, time),
                (0., distance),
            );
        }
    }
    let fireball = &world.content.get(d::GEB).unwrap().projectiles[&4];
    assert!(fireball.parametric && !fireball.multi_hit);
    for id in 0..4 {
        let x = 3. * 0.5_f32.sqrt() * if id % 2 == 0 { -1. } else { 1. };
        let y = if id < 2 { 3. } else { -3. };
        near(fireball.offset(id, 0., 250.), (x, y));
        near(
            fireball.offset(id, std::f32::consts::FRAC_PI_2, 250.),
            (-y, x),
        );
        near(fireball.offset(id, 0., 2000.), (0., 0.));
    }
}

#[test]
fn each_generated_sarcophagus_owns_eight_worshippers() {
    let (world, _) = fixture();
    for sarcophagus in world.actors().filter(|e| e.kind == d::SARCOPHAGUS) {
        let guards: Vec<_> = world
            .actors()
            .filter(|e| {
                matches!(e.kind, 0xd2a | 0xd2b)
                    && e.tomb.as_ref().unwrap().anchor == Some(sarcophagus.id)
            })
            .collect();
        assert_eq!(guards.len(), 8, "sarcophagus at {:?}", sarcophagus.pos);
        assert_eq!(guards.iter().filter(|e| e.kind == 0xd2a).count(), 4);
        assert_eq!(guards.iter().filter(|e| e.kind == 0xd2b).count(), 4);
    }
}

fn objective_with_worshipper(world: &World, kind: u16) -> (i32, i32) {
    let sarcophagus = world
        .actors()
        .filter(|e| e.kind == d::SARCOPHAGUS)
        .map(|e| e.id)
        .min()
        .unwrap();
    let worshipper = world
        .actors()
        .filter(|e| e.kind == kind && e.tomb.as_ref().unwrap().anchor == Some(sarcophagus))
        .map(|e| e.id)
        .min()
        .unwrap();
    (sarcophagus, worshipper)
}

#[test]
fn worshippers_heal_their_sarcophagus_in_reference_steps() {
    for kind in [0xd2a, 0xd2b] {
        let (mut world, _) = fixture();
        let (sarcophagus, healer) = objective_with_worshipper(&world, kind);
        let max = world.content.objects[&d::SARCOPHAGUS].hp;
        world.entities.get_mut(&sarcophagus).unwrap().hp = max - 5000;
        world.tomb_mechanics(healer, None).unwrap();
        assert_eq!(world.entities[&sarcophagus].hp, max - 4800);
        world.tomb_mechanics(healer, None).unwrap();
        assert_eq!(
            world.entities[&sarcophagus].hp,
            max - 4800,
            "0.4 s cooldown"
        );
        world.now += 400;
        world.tomb_mechanics(healer, None).unwrap();
        assert_eq!(world.entities[&sarcophagus].hp, max - 4600);
        // Below 85 % (priest) or 75 % (priestess) the worshipper attacks and heals only 100.
        let e = world.entities.get_mut(&healer).unwrap();
        e.hp = world.content.objects[&kind].hp * 7 / 10;
        world.now += 400;
        world.tomb_mechanics(healer, None).unwrap();
        assert_eq!(
            world.entities[&healer].stage,
            Some(crate::encounter::tomb::WORSHIP_ATTACK)
        );
        assert_eq!(world.entities[&sarcophagus].hp, max - 4500);
        assert_eq!(world.entities[&healer].size, 130);
    }
}

#[test]
fn sarcophagus_rests_worshippers_and_stuns_in_eighteen_second_cycles() {
    let (mut world, _) = fixture();
    let (sarcophagus, priest) = objective_with_worshipper(&world, 0xd2a);
    let pos = world.entities[&sarcophagus].pos;
    let max = world.content.objects[&0xd2a].hp;
    let e = world.entities.get_mut(&priest).unwrap();
    e.pos = pos;
    e.hp = max - 1000;
    world.tomb_mechanics(sarcophagus, None).unwrap();
    assert_eq!(world.entities[&priest].hp, max - 840);
    assert_eq!(world.entities[&sarcophagus].stage, Some(0));
    let full = world.content.objects[&d::SARCOPHAGUS].hp;
    world.entities.get_mut(&sarcophagus).unwrap().hp = full * 79 / 100;
    world.now += 300;
    world.tomb_mechanics(sarcophagus, None).unwrap();
    assert_eq!(world.entities[&sarcophagus].stage, Some(1));
    assert_eq!(world.entities[&priest].hp, max - 680);
    world.now += 18000;
    world.tomb_mechanics(sarcophagus, None).unwrap();
    assert_eq!(world.entities[&sarcophagus].stage, Some(2));
    world.tomb_mechanics(sarcophagus, None).unwrap();
    assert_eq!(
        world.entities[&sarcophagus].stage,
        Some(3),
        "still below 80 %"
    );
    let calm = crate::encounter::tomb::schedule(d::SARCOPHAGUS, 2, 0, false);
    assert!(calm.attacks.is_empty());
    let stun = crate::encounter::tomb::schedule(d::SARCOPHAGUS, 3, 0, false);
    let shape: Vec<_> = stun
        .attacks
        .iter()
        .map(|a| (a.count, a.delay, a.gap.to_degrees().round()))
        .collect();
    assert_eq!(shape, [(12, 0, 30.), (16, 1000, 22.), (20, 2000, 18.)]);
    // Auto volleys leave from 90° - angle * (count / 2) whatever the target.
    for (attack, first) in stun.attacks.iter().zip([-90., -86., -90.]) {
        let shots = attack.shots(0, 1.234);
        assert!((shots[0].1.to_degrees() - first).abs() < 1e-3, "{shots:?}");
    }
}

#[test]
fn worshipper_volleys_follow_the_reference_states() {
    use crate::encounter::tomb::{WORSHIP_ATTACK, WORSHIP_FOCUS_ATTACK, schedule};
    let shape = |kind, phase| -> Vec<_> {
        schedule(kind, phase, 0, false)
            .attacks
            .iter()
            .map(|a| (a.count, a.interval))
            .collect()
    };
    assert!(shape(0xd2a, 0).is_empty());
    assert!(shape(0xd2b, 1).is_empty());
    assert_eq!(
        shape(0xd2a, 2),
        [(6, Some(8000)), (1, Some(1200)), (2, Some(1500))]
    );
    assert_eq!(
        shape(0xd2a, WORSHIP_ATTACK),
        [(6, Some(8000)), (1, Some(600)), (3, Some(1200))]
    );
    assert_eq!(
        shape(0xd2b, WORSHIP_ATTACK),
        [(6, Some(8000)), (1, Some(1600)), (3, Some(800))]
    );
    assert_eq!(
        shape(0xd2b, WORSHIP_FOCUS_ATTACK),
        [(6, Some(8000)), (2, Some(1800)), (4, Some(800))]
    );
}

#[test]
fn worshippers_flash_then_explode_and_break_their_sarcophagus_armor() {
    use crate::encounter::tomb::{WORSHIP_EXPLODE, WORSHIP_FLASH, WORSHIP_FOCUS_ATTACK};
    let (mut world, _) = fixture();
    let (sarcophagus, priest) = objective_with_worshipper(&world, 0xd2b);
    world.tomb_mechanics(priest, None).unwrap();
    let max = world.content.objects[&0xd2b].hp;
    let e = world.entities.get_mut(&priest).unwrap();
    e.stage = Some(WORSHIP_FOCUS_ATTACK);
    e.activated = Some(world.now);
    e.hp = max / 20;
    world.tomb_mechanics(priest, None).unwrap();
    assert_eq!(world.entities[&priest].stage, Some(WORSHIP_FLASH));
    assert_ne!(
        world.entities[&priest].condition & condition::bit(condition::INVULNERABLE),
        0
    );
    world.now += 1000;
    world.tomb_mechanics(priest, None).unwrap();
    assert_eq!(world.entities[&priest].stage, Some(WORSHIP_EXPLODE));
    let ring = crate::encounter::tomb::schedule(0xd2b, WORSHIP_EXPLODE, 0, false);
    let angles: Vec<_> = ring.attacks[0]
        .shots(0, 2.)
        .iter()
        .map(|(_, a)| a.to_degrees().round() as i32)
        .collect();
    assert_eq!(angles, (0..12).map(|n| n * 30).collect::<Vec<_>>());
    world.now += 50;
    world.tomb_mechanics(priest, None).unwrap();
    assert!(!world.entities.contains_key(&priest));
    assert_ne!(
        world.entities[&sarcophagus].conditions(world.now)
            & condition::bit(condition::ARMOR_BROKEN),
        0
    );
}

#[test]
fn treasure_sarcophagus_shields_then_tosses_a_jar_per_eighth() {
    let (mut world, _) = fixture();
    let Some(treasure) = world.actors().find(|e| e.kind == d::TREASURE).map(|e| e.id) else {
        return;
    };
    let max = world.content.objects[&d::TREASURE].hp;
    let jars = |world: &World| {
        world
            .actors()
            .filter(|e| (0xd2d..=0xd30).contains(&e.kind))
            .map(|e| (e.kind, e.pos))
            .collect::<Vec<_>>()
    };
    world.tomb_mechanics(treasure, None).unwrap();
    // Yell starts below 99.9 % (`hitpointsLessThan="0.999"`): 49950 of 50000 HP is not yet below it.
    world.entities.get_mut(&treasure).unwrap().hp = max * 999 / 1000;
    world.tomb_mechanics(treasure, None).unwrap();
    assert_eq!(world.entities[&treasure].stage, Some(0));
    world.entities.get_mut(&treasure).unwrap().hp = max * 999 / 1000 - 1;
    world.tomb_mechanics(treasure, None).unwrap();
    assert_eq!(world.entities[&treasure].stage, Some(1));
    assert_ne!(
        world.entities[&treasure].conditions(world.now) & condition::bit(condition::INVULNERABLE),
        0
    );
    assert!(jars(&world).is_empty());
    world.entities.get_mut(&treasure).unwrap().hp = max * 94 / 100;
    world.tomb_mechanics(treasure, None).unwrap();
    let origin = world.entities[&treasure].pos;
    let first = jars(&world);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, 0xd2d);
    assert!((first[0].1.distance(origin) - 7.).abs() < 1e-3);
    // One gate per step: the next jar waits for 87.5 %.
    world.tomb_mechanics(treasure, None).unwrap();
    assert_eq!(jars(&world).len(), 1);
    world.entities.get_mut(&treasure).unwrap().hp = max * 87 / 100;
    world.tomb_mechanics(treasure, None).unwrap();
    assert_eq!(jars(&world).len(), 2);
    assert_eq!(
        crate::loot::damage_threshold(&world.content, d::TREASURE),
        max / 20
    );
    assert!(crate::loot::private(0xd2a) && crate::loot::private(0xd2d));
}

#[test]
fn numbered_artifacts_keep_stasis_and_original_boss_bindings_across_player_reentry() {
    let (mut world, player) = fixture();
    let bosses = awaken(&mut world, player);
    let boss = |kind| bosses[d::BOSSES.iter().position(|k| *k == kind).unwrap()];
    for id in bosses {
        world.tomb_enter(id, weapons::ARTIFACTS).unwrap();
        world.tomb_mechanics(id, None).unwrap();
    }
    // protecteeId: artifact 1 of a set does not always orbit its maker.
    let bindings = [
        (0xd1c, d::NUT),
        (0xd1d, d::BES),
        (0xd1e, d::GEB),
        (0xd1f, d::GEB),
        (0xd20, d::BES),
        (0xd21, d::NUT),
        (0xd22, d::BES),
        (0xd23, d::GEB),
        (0xd24, d::NUT),
    ];
    let mut artifacts = Vec::new();
    for (kind, bound) in bindings {
        let producer = boss([d::NUT, d::GEB, d::BES][usize::from((kind - 0xd1c) / 3)]);
        let owned = world.tomb_owned(producer, kind);
        assert_eq!(owned.len(), 1, "{kind:#x}");
        let id = owned[0];
        world.entities.get_mut(&id).unwrap().activated = Some(world.now);
        world.tomb_mechanics(id, None).unwrap();
        let anchor = boss(bound);
        assert_eq!(
            world.entities[&id].tomb.as_ref().unwrap().anchor,
            Some(anchor)
        );
        world.apply_condition(id, condition::STASIS, 1000).unwrap();
        assert_ne!(
            world.entities[&id].conditions(world.now) & condition::bit(condition::STASIS),
            0
        );
        artifacts.push((id, producer, anchor, world.entities[&id].hp));
    }
    let saved = world.leave(player).unwrap();
    assert_eq!(saved.tombs, 0);
    let reentered = world.enter(saved, None).unwrap();
    assert_ne!(reentered, player);
    assert_eq!(world.players[&reentered].character.id, 1);
    let start = world.now;
    for &(id, producer, anchor, hp) in &artifacts {
        let e = &world.entities[&id];
        assert_eq!(
            (
                e.tomb.as_ref().unwrap().producer,
                e.tomb.as_ref().unwrap().anchor,
                e.hp
            ),
            (Some(producer), Some(anchor), hp)
        );
        assert_eq!(e.statuses[&condition::STASIS], (start, start + 1000));
    }
    world.now = start + 1000;
    for &(id, _, _, _) in &artifacts {
        let flags = world.entities[&id].conditions(world.now);
        assert_eq!(flags & condition::bit(condition::STASIS), 0);
        assert_ne!(flags & condition::bit(condition::STASIS_IMMUNE), 0);
    }
    // Past Bes's 6 s Artifacts invulnerability.
    world.now = start + 7000;
    let lost = boss(d::BES);
    let position = world.entities[&lost].pos;
    world
        .damage_enemy(reentered, lost, 1_000_000, true, &[], None)
        .unwrap();
    assert!(!world.entities.contains_key(&lost));
    for &(id, producer, anchor, _) in &artifacts {
        assert!(world.entities.contains_key(&id));
        world.tomb_mechanics(id, Some(position)).unwrap();
        assert_eq!(
            world.entities[&id].tomb.as_ref().unwrap().producer,
            Some(producer)
        );
        let motion = world.tomb_movement(id, Some(position)).unwrap().0;
        if anchor == lost {
            // The artifact outlives its boss and follows players instead.
            let stop = weapons::bosses::artifact_motion(world.entities[&id].kind).1;
            assert_eq!(
                motion,
                Motion::Follow {
                    sight: 20.,
                    stop,
                    idle: 0.,
                    duration: 30000,
                    cooldown: 5000
                }
            );
            assert_eq!(world.entities[&id].tomb.as_ref().unwrap().anchor, None);
        } else {
            assert!(
                matches!(motion, Motion::Orbit { anchor: Anchor::BoundEntity(a), .. } if a == anchor)
            );
        }
    }
    // Orbit looks for a new protectee of its kind 20 s after a miss.
    let replacement = world.spawn_entity(d::BES, position, vec![]).unwrap();
    let orphan = artifacts.iter().find(|a| a.2 == lost).unwrap().0;
    world.now += 19950;
    world.tomb_mechanics(orphan, Some(position)).unwrap();
    assert_eq!(world.entities[&orphan].tomb.as_ref().unwrap().anchor, None);
    world.now += 50;
    world.tomb_mechanics(orphan, Some(position)).unwrap();
    assert_eq!(
        world.entities[&orphan].tomb.as_ref().unwrap().anchor,
        Some(replacement)
    );
    assert_eq!(world.players[&reentered].character.tombs, 0);
    assert_eq!(
        world
            .actors()
            .filter(|e| (0xd1c..=0xd24).contains(&e.kind))
            .count(),
        9
    );
}
