use super::*;
use crate::{
    condition,
    dungeon::lab,
    encounter::{Anchor, Motion},
};

fn arena() -> (World, i32) {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let map = lab::generate(&content, 12351).unwrap();
    let world = World::new(content, Arc::new(map)).unwrap();
    let id = world.actors().find(|e| e.kind == lab::CREATION).unwrap().id;
    (world, id)
}

#[test]
fn creation_door_requires_boss_and_every_coil_in_either_order() {
    for boss_first in [false, true] {
        let (mut w, id) = arena();
        let home = w.entities[&id].home;
        w.lab_mechanics(id, Some(home), 0).unwrap();
        assert_eq!(w.entities[&id].stage, None);
        assert!(matches!(w.lab_movement(id).0, Motion::Stationary));
        let coils: Vec<_> = w
            .actors()
            .filter(|e| e.kind == lab::TESLA)
            .map(|e| e.id)
            .collect();
        assert!(!coils.is_empty());
        if boss_first {
            w.cleared = true;
        }
        for coil in coils {
            w.lab_mechanics(id, Some(home), 0).unwrap();
            assert_eq!(w.entities[&id].stage, None);
            assert!(w.entities.values().any(|e| e.kind == lab::DOOR));
            w.remove_entity(coil);
        }
        w.lab_mechanics(id, Some(home), 0).unwrap();
        // The open door leaves the Creation in its Release 7.0 Ini state until a player comes within 10 tiles.
        assert_eq!(w.entities[&id].stage, boss_first.then_some(lab::hc::INI));
        w.cleared = true;
        w.lab_mechanics(id, Some(home), 0).unwrap();
        assert_eq!(w.entities[&id].stage, Some(lab::hc::INI));
        assert!(!w.entities.values().any(|e| e.kind == lab::DOOR));
    }
}

/// Each attack of an actor's current Lab schedule: (projectile, shots, gap in degrees, cooldown, delay, range).
fn volleys(w: &World, id: i32) -> Vec<(u8, usize, f32, Option<u64>, u64, f32)> {
    let elapsed = w.now - w.entities[&id].activated.unwrap_or(w.now);
    let schedule = w.npc_attack_schedule(id, elapsed).unwrap().unwrap();
    schedule
        .attacks
        .iter()
        .map(|a| {
            assert!(matches!(
                a.predict,
                crate::encounter::attacks::Prediction::None
            ));
            let crate::encounter::attacks::Action::Shoot { projectile, .. } = a.action else {
                panic!("Lab grenade")
            };
            let gap = (a.gap.to_degrees() * 10.).round() / 10.;
            (projectile, a.count, gap, a.interval, a.delay, a.range)
        })
        .collect()
}

/// The bearing of an actor's first shot from attack `slot` (fixed rings).
fn first_bearing(w: &World, id: i32, slot: usize) -> f32 {
    let elapsed = w.now - w.entities[&id].activated.unwrap_or(w.now);
    let a = w.npc_attack_schedule(id, elapsed).unwrap().unwrap().attacks[slot];
    ((a.shots(0, 0.)[0].1.to_degrees() * 10.).round() / 10.).rem_euclid(360.)
}

/// Enters `stage` now, as the Lab's own phase entry does.
fn enter(w: &mut World, id: i32, stage: u64) {
    let e = w.entities.get_mut(&id).unwrap();
    e.stage = Some(stage);
    e.activated = Some(w.now);
}

/// Advances `ms` and runs the actor's Lab mechanics with its phase clock.
fn advance(w: &mut World, id: i32, ms: u64, target: Option<Pos>) -> Option<u64> {
    w.now += ms;
    let elapsed = w.now - w.entities[&id].activated.unwrap_or(w.now);
    w.lab_mechanics(id, target, elapsed).unwrap();
    w.entities[&id].stage
}

#[test]
fn horrific_creation_runs_its_release_7_state_machine() {
    use lab::hc::*;
    let (mut w, id) = arena();
    let home = w.entities[&id].home;
    let (player, _) = listener(&mut w, 1, Some(home));
    let at = |w: &mut World, dx: f32| {
        w.players.get_mut(&player).unwrap().pos = Pos {
            x: home.x + dx,
            y: home.y,
        };
    };
    let invincible =
        |w: &World| w.entities[&id].condition & condition::bit(condition::INVINCIBLE) != 0;
    let texture = |w: &World| {
        w.entities[&id]
            .extra_stats
            .iter()
            .find(|(stat, _)| *stat == 61)
            .map_or(0, |(_, v)| *v)
    };
    let maximum = w.content.objects[&lab::CREATION].hp;
    // Ini until a player is within 10; FirstNormal's Wave volley: 3 x 25 degrees every 0.65 s within 6.
    enter(&mut w, id, INI);
    at(&mut w, 10.5);
    assert_eq!(advance(&mut w, id, 0, None), Some(INI));
    at(&mut w, 9.5);
    assert_eq!(advance(&mut w, id, 0, None), Some(FIRST));
    assert!(invincible(&w));
    assert_eq!(volleys(&w, id), [(1, 3, 25., Some(650), 0, 6.)]);
    assert_eq!(
        w.lab_movement(id),
        (Motion::WanderHome { radius: 3.85 }, lab::xml_speed(0.45))
    );
    // Nobody within 6: Charge at 15 tiles/s (cooldown 0.8 s, range 10), leashed to 11 tiles.
    at(&mut w, 6.5);
    assert_eq!(advance(&mut w, id, 0, None), Some(CHARGE));
    let charge = Motion::Charge {
        sight: 10.,
        cooldown: 800,
        delay: 0,
        stop: 0.1,
        idle: 0.,
    };
    assert_eq!(w.lab_movement(id), (charge, lab::xml_speed(3.)));
    assert_eq!(lab::xml_speed(3.) / 1.5, 15.);
    assert!(volleys(&w, id).is_empty());
    // Within 1.6: Charge Slow, an 8-shot Shockwave ring every 0.8 s; within 3 after 0.2 s: Charge Up1.
    at(&mut w, 1.5);
    assert_eq!(advance(&mut w, id, 0, None), Some(SLOW));
    assert_eq!(volleys(&w, id), [(5, 8, 45., Some(800), 0, 0.)]);
    at(&mut w, 2.5);
    assert_eq!(advance(&mut w, id, 199, None), Some(SLOW));
    let size = w.entities[&id].size;
    assert_eq!(advance(&mut w, id, 1, None), Some(UP1));
    assert!(invincible(&w) && volleys(&w, id).is_empty());
    assert_eq!(w.lab_movement(id).0, Motion::Stationary);
    // Two seconds of wind-up (ChangeSize 2: +20), then the Energy rings by HP: at full HP one ring offset 22.5 degrees.
    assert_eq!(advance(&mut w, id, 1999, None), Some(UP1));
    assert_eq!(advance(&mut w, id, 1, None), Some(UP1X));
    assert_eq!((w.entities[&id].size, texture(&w)), (size + 20, 1));
    let rings = |w: &World| {
        let elapsed = w.now - w.entities[&id].activated.unwrap();
        let s = w.npc_attack_schedule(id, elapsed).unwrap().unwrap();
        s.attacks.iter().map(|a| a.enabled).collect::<Vec<_>>()
    };
    assert_eq!(
        volleys(&w, id),
        [
            (4, 8, 45., None, 0, 0.),
            (4, 8, 45., None, 400, 0.),
            (4, 10, 36., None, 800, 0.)
        ]
    );
    assert_eq!(rings(&w), [true, false, false]);
    assert_eq!(first_bearing(&w, id, 0), 22.5);
    w.entities.get_mut(&id).unwrap().hp = maximum * 7 / 10 - 1;
    assert_eq!(rings(&w), [true, true, false]);
    assert_eq!(first_bearing(&w, id, 1), 0.);
    w.entities.get_mut(&id).unwrap().hp = maximum * 4 / 10 - 1;
    assert_eq!(rings(&w), [true, true, true]);
    assert_eq!(first_bearing(&w, id, 2), 18.);
    // Charge Up2 (+10), then its Explode chosen on entry by HP, then Normal after 0.75 s.
    for (hp, variant, expected) in [
        (maximum, UP2X, vec![(4, 8, 45., None, 0, 0.)]),
        (
            maximum * 7 / 10 - 1,
            UP2X_70,
            vec![(4, 8, 45., None, 0, 0.), (6, 8, 45., None, 600, 0.)],
        ),
        (
            maximum * 4 / 10 - 1,
            UP2X_40,
            vec![(4, 10, 36., None, 0, 0.), (6, 10, 36., None, 600, 0.)],
        ),
    ] {
        w.entities.get_mut(&id).unwrap().hp = hp;
        enter(&mut w, id, UP1X);
        assert_eq!(advance(&mut w, id, 1000, None), Some(UP2));
        let size = w.entities[&id].size;
        assert_eq!(advance(&mut w, id, 1000, None), Some(variant));
        assert_eq!(w.entities[&id].size, (size + 10).min(300));
        assert_eq!(volleys(&w, id), expected);
        assert_eq!(advance(&mut w, id, 749, None), Some(variant));
        assert_eq!(advance(&mut w, id, 1, None), Some(NORMAL));
        assert_eq!(texture(&w), 0);
    }
    // Normal: after 4 s with nobody within 6, Charge at 60 % HP or more, ShootBlast below.
    for (hp, next) in [(maximum * 6 / 10, CHARGE), (maximum * 6 / 10 - 1, BLAST)] {
        w.entities.get_mut(&id).unwrap().hp = hp;
        enter(&mut w, id, NORMAL);
        at(&mut w, 6.5);
        assert_eq!(advance(&mut w, id, 3999, None), Some(NORMAL));
        assert_eq!(advance(&mut w, id, 1, None), Some(next));
    }
    // ShootBlast: centre for 1.2 s, flash 2 s, then a Blast every 0.4 s within 13 until 9.2 s.
    assert_eq!(w.lab_movement(id), (home_motion(1.), lab::xml_speed(1.2)));
    assert_eq!(volleys(&w, id), [(6, 1, 0., Some(400), 3200, 13.)]);
    assert_eq!(advance(&mut w, id, 3200, None), Some(BLAST));
    assert_eq!(texture(&w), 1);
    assert_eq!(w.lab_movement(id).0, Motion::Stationary);
    // At 9 s a player within 7 sends it charging; otherwise it blasts again from 12 s.
    at(&mut w, 6.9);
    assert_eq!(advance(&mut w, id, 5799, None), Some(BLAST));
    assert_eq!(advance(&mut w, id, 1, None), Some(CHARGE));
    enter(&mut w, id, BLAST);
    at(&mut w, 7.5);
    assert_eq!(advance(&mut w, id, 11999, None), Some(BLAST));
    let entry = w.entities[&id].activated;
    assert_eq!(advance(&mut w, id, 1, None), Some(BLAST));
    assert_ne!(w.entities[&id].activated, entry);
    // CloseAttack: an 8-shot ring every second, then Normal after 4 s.
    enter(&mut w, id, CLOSE);
    assert_eq!(volleys(&w, id), [(5, 8, 45., Some(1000), 0, 0.)]);
    assert_eq!(advance(&mut w, id, 4000, None), Some(NORMAL));
    // StayCloseToSpawn 12.5 at 15 tiles/s overrides every state.
    w.entities.get_mut(&id).unwrap().pos.x = home.x + 12.6;
    assert_eq!(w.lab_movement(id), (home_motion(12.), lab::xml_speed(3.)));
}

fn home_motion(distance: f32) -> Motion {
    Motion::Protect {
        anchor: Anchor::Home,
        distance,
    }
}

#[test]
fn horrific_creation_pet_heals_big_groups_moves_east_and_leaves_after_six_point_six_seconds() {
    use lab::hc::*;
    let (mut w, id) = arena();
    let home = w.entities[&id].home;
    // A Hexxer vat of the Creation's own room.
    let vat = w
        .actors()
        .filter(|e| e.kind == lab::HEXXER)
        .map(|e| e.pos)
        .min_by(|a, b| home.distance(*a).total_cmp(&home.distance(*b)))
        .unwrap();
    let mut players: Vec<_> = (1..=14)
        .map(|n| {
            listener(
                &mut w,
                n,
                Some(Pos {
                    x: vat.x,
                    y: vat.y + 20.,
                }),
            )
            .0
        })
        .collect();
    let near = players.remove(0);
    let maximum = w.content.objects[&lab::CREATION].hp;
    for (crowd, healed, exit) in [(1, 0, NORMAL), (9, 250, CLOSE), (14, 500, NORMAL)] {
        for (n, p) in std::iter::once(near)
            .chain(players.iter().copied())
            .enumerate()
        {
            w.players.get_mut(&p).unwrap().pos = Pos {
                x: vat.x + 4.,
                y: vat.y + if n < crowd { 0. } else { 20. },
            };
        }
        enter(&mut w, id, FIRST);
        let e = w.entities.get_mut(&id).unwrap();
        e.pos = vat;
        e.hp = maximum - 2000;
        // Onto the Bad Vat: the pet, damageable, in one of the six pet textures.
        assert_eq!(advance(&mut w, id, 0, None), Some(PET));
        assert_eq!(
            w.entities[&id].condition & condition::bit(condition::INVINCIBLE),
            0
        );
        let texture = w.entities[&id].extra_stats.iter().find(|(s, _)| *s == 61);
        assert!(matches!(texture, Some((_, 2..=7))));
        assert_eq!(
            w.lab_movement(id),
            (Motion::Pace { distance: 1. }, lab::xml_speed(1.))
        );
        assert_eq!(advance(&mut w, id, 399, None), Some(PET));
        assert_eq!(w.entities[&id].hp, maximum - 2000);
        assert_eq!(advance(&mut w, id, 1, None), Some(PET));
        assert_eq!(w.entities[&id].hp, maximum - 2000 + healed);
        // After 5 s it moves 11.7 tiles east at 10 tiles/s and keeps that goal.
        advance(&mut w, id, 4600, None);
        let start = w.entities[&id].pos;
        let (leave, speed) = w.lab_movement(id);
        assert_eq!(speed / 1.5, 10.);
        assert_eq!(
            leave,
            Motion::Protect {
                anchor: Anchor::Point {
                    x: start.x + 11.7,
                    y: start.y,
                },
                distance: 0.1,
            }
        );
        w.entities.get_mut(&id).unwrap().motion = Some(leave);
        w.entities.get_mut(&id).unwrap().pos.x += 3.;
        assert_eq!(w.lab_movement(id).0, leave);
        // At 6.6 s: Normal with a player within 6, CloseAttack without.
        w.entities.get_mut(&id).unwrap().pos = vat;
        if exit == CLOSE {
            for p in std::iter::once(near).chain(players.iter().copied()) {
                w.players.get_mut(&p).unwrap().pos.y += 20.;
            }
        }
        assert_eq!(advance(&mut w, id, 1599, None), Some(PET));
        assert_eq!(advance(&mut w, id, 1, None), Some(exit));
        assert_ne!(
            w.entities[&id].condition & condition::bit(condition::INVINCIBLE),
            0
        );
    }
}

#[test]
fn lab_minions_shoot_their_release_7_volleys() {
    let (mut w, _) = arena();
    let (_, home) = doctor(&w);
    let spot = Pos {
        x: home.x - 8.,
        y: home.y + 3.,
    };
    for (kind, stage, expected) in [
        (0x979, 0, vec![(0, 2, 30., Some(1500), 0, 6.)]),
        (0x1e25, 0, vec![(0, 2, 30., Some(1500), 0, 6.)]),
        (0x12aa, 0, vec![(0, 2, 60., Some(1000), 0, 8.)]),
        (0x981, 0, vec![]),
        (0x981, 1, vec![(0, 1, 0., Some(500), 0, 7.)]),
        (0x1e23, 2, vec![(0, 1, 0., Some(500), 0, 7.)]),
        (0x980, 0, vec![]),
        (0x1e24, 1, vec![(0, 1, 0., Some(750), 0, 4.5)]),
        (0x980, 2, vec![(1, 1, 0., Some(900), 0, 5.)]),
        (0x980, 3, vec![(2, 8, 45., None, 1000, 0.)]),
        (0x982, 0, vec![(0, 3, 30., Some(1500), 0, 8.5)]),
        (
            0x982,
            1,
            vec![
                (1, 2, 60., Some(5000), 0, 5.),
                (1, 2, 15., Some(5000), 0, 5.),
            ],
        ),
        (0x983, 0, vec![]),
        (0x983, 1, vec![(0, 3, 30., Some(1000), 0, 9.)]),
        (0x983, 2, vec![(1, 3, 30., Some(1200), 0, 9.)]),
        (0x983, 3, vec![(2, 3, 30., Some(1100), 0, 9.)]),
        (0x983, 4, vec![(3, 3, 30., Some(1000), 0, 9.)]),
    ] {
        let id = w.spawn_entity(kind, spot, vec![]).unwrap();
        enter(&mut w, id, stage);
        let found = volleys(&w, id);
        assert_eq!(found, expected, "{kind:#x} stage {stage}");
        for (projectile, ..) in found {
            assert!(
                w.content.objects[&kind]
                    .projectiles
                    .contains_key(&projectile)
            );
        }
        if kind == 0x980 && stage == 3 {
            assert_eq!(first_bearing(&w, id, 0), 0.);
        }
        w.remove_entity(id);
    }
    // The Escaped Experiment's two engaged movement sub-states share one shot clock.
    let id = w.spawn_entity(0x981, spot, vec![]).unwrap();
    enter(&mut w, id, 1);
    let state = |w: &World| w.npc_attack_schedule(id, 0).unwrap().unwrap().state;
    let engaged = state(&w);
    w.entities.get_mut(&id).unwrap().stage = Some(2);
    assert_eq!(state(&w), engaged);
    // Defense Turrets, gas and potions keep their fixed volleys.
    for (kind, angle) in [(0x990, 0.), (0x991, std::f32::consts::PI)] {
        let id = w.spawn_entity(kind, spot, vec![]).unwrap();
        assert!(w.npc_attack_schedule(id, 0).unwrap().is_none());
        assert_eq!(w.lab_shots(id), [(0, angle)]);
    }
}

#[test]
fn rampage_cyborg_charges_then_follows_enrages_and_self_destructs() {
    let (mut w, _) = arena();
    let (_, home) = doctor(&w);
    let spot = Pos {
        x: home.x - 8.,
        y: home.y + 3.,
    };
    let id = w.spawn_entity(0x980, spot, vec![]).unwrap();
    let away = |d: f32| Pos {
        x: spot.x + d,
        y: spot.y,
    };
    // Ini: Wander .4 until a player is within 15.
    assert_eq!(advance(&mut w, id, 0, Some(away(15.5))), None);
    assert_eq!(w.lab_movement(id), (Motion::Wander, lab::xml_speed(0.4)));
    assert_eq!(advance(&mut w, id, 0, Some(away(14.5))), Some(1));
    // Engaged: a charge at 7 tiles/s, then a 2.6 s Follow at 2.5 tiles/s.
    let (charge, speed) = w.lab_movement(id);
    assert_eq!(
        charge,
        Motion::Charge {
            sight: 12.,
            cooldown: 2600,
            delay: 0,
            stop: 0.1,
            idle: 0.
        }
    );
    assert!((speed / 1.5 - 7.).abs() < 1e-4);
    let player = away(6.);
    w.entities.get_mut(&id).unwrap().motion = Some(charge);
    let goal = w.charge_goal(id, Some(player), charge, speed).unwrap();
    assert_eq!((goal.x, goal.y), (player.x, player.y));
    advance(&mut w, id, 50, Some(player));
    assert_eq!(w.lab_movement(id).0, charge);
    w.entities.get_mut(&id).unwrap().pos = player;
    assert!(w.charge_goal(id, Some(player), charge, speed).is_none());
    advance(&mut w, id, 50, Some(player));
    let follow = Motion::Follow {
        sight: 7.,
        stop: 2.,
        idle: 0.,
        duration: 30000,
        cooldown: 5000,
    };
    assert_eq!(w.lab_movement(id), (follow, lab::xml_speed(0.5)));
    w.now += 2599;
    assert_eq!(w.lab_movement(id).0, follow);
    w.now += 1;
    assert_eq!(w.lab_movement(id).0, charge);
    // Enrage after 15 s: 10 tiles/s charges, a 4 tiles/s Follow stopping at 1, growing to 150 at 2.5 a second.
    let base = w.content.objects[&0x980].size;
    let since = w.now - w.entities[&id].activated.unwrap();
    assert_eq!(advance(&mut w, id, 14999 - since, Some(player)), Some(1));
    assert_eq!(advance(&mut w, id, 1, Some(player)), Some(2));
    assert_eq!(w.lab_movement(id).1 / 1.5, 10.);
    w.now = w.entities[&id].next_aux + 2600;
    w.entities.get_mut(&id).unwrap().next_aux = w.now + 1;
    assert_eq!(
        w.lab_movement(id),
        (
            Motion::Follow {
                sight: 8.,
                stop: 1.,
                idle: 0.,
                duration: 30000,
                cooldown: 5000
            },
            lab::xml_speed(0.8)
        )
    );
    w.lab_mechanics(id, Some(player), 4000).unwrap();
    assert_eq!(w.entities[&id].size, (base + 10).min(150));
    w.lab_mechanics(id, Some(player), 30000).unwrap();
    assert_eq!(w.entities[&id].size, 150);
    // Below 30 % HP: Explode, standing, its ring 1 s later, then gone.
    let maximum = w.content.objects[&0x980].hp;
    w.entities.get_mut(&id).unwrap().hp = (maximum * 3 + 9) / 10;
    assert_eq!(advance(&mut w, id, 0, Some(player)), Some(2));
    w.entities.get_mut(&id).unwrap().hp -= 1;
    assert_eq!(advance(&mut w, id, 0, Some(player)), Some(3));
    assert_eq!(w.lab_movement(id).0, Motion::Stationary);
    advance(&mut w, id, 999, Some(player));
    assert_eq!(*w.entities[&id].expires, None);
    advance(&mut w, id, 1, Some(player));
    assert_eq!(*w.entities[&id].expires, Some(w.now + 50));
}

#[test]
fn crusher_charges_and_grows_through_its_rage_stages_for_good() {
    let (mut w, _) = arena();
    let (_, home) = doctor(&w);
    let id = w.spawn_entity(0x983, home, vec![]).unwrap();
    let maximum = w.content.objects[&0x983].hp;
    let base = w.content.objects[&0x983].size;
    let player = |d: f32| Pos {
        x: home.x,
        y: home.y + d,
    };
    assert_eq!(advance(&mut w, id, 0, Some(player(10.5))), None);
    assert_eq!(advance(&mut w, id, 0, Some(player(9.5))), Some(1));
    assert_eq!(
        w.lab_movement(id),
        (
            Motion::Charge {
                sight: 7.,
                cooldown: 2000,
                delay: 0,
                stop: 0.1,
                idle: lab::xml_speed(0.6)
            },
            lab::xml_speed(1.)
        )
    );
    // Below 75 %: EngagedOne, growing 6 a second to 200; healed back to full it stays enraged.
    w.entities.get_mut(&id).unwrap().hp = maximum * 3 / 4 - 1;
    assert_eq!(advance(&mut w, id, 0, Some(player(3.))), Some(2));
    assert_eq!(w.entities[&id].size, base);
    advance(&mut w, id, 5000, Some(player(3.)));
    assert_eq!(w.entities[&id].size, (base + 30).min(200));
    w.entities.get_mut(&id).unwrap().hp = maximum;
    advance(&mut w, id, 5000, Some(player(3.)));
    assert_eq!(
        (w.entities[&id].stage, w.entities[&id].size),
        (Some(2), (base + 60).min(200))
    );
    for (hp, stage, size) in [(maximum / 2 - 1, 3, 235), (maximum / 4 - 1, 4, 265)] {
        w.entities.get_mut(&id).unwrap().hp = hp;
        assert_eq!(advance(&mut w, id, 0, Some(player(3.))), Some(stage));
        advance(&mut w, id, 10000, Some(player(3.)));
        assert_eq!(w.entities[&id].size, size);
    }
}

#[test]
fn enforcer_backs_off_and_switches_volleys_within_four_tiles_and_mini_bots_stay_leashed() {
    let (mut w, _) = arena();
    let (_, home) = doctor(&w);
    let id = w.spawn_entity(0x982, home, vec![]).unwrap();
    let player = |d: f32| Pos {
        x: home.x,
        y: home.y + d,
    };
    advance(&mut w, id, 0, Some(player(4.5)));
    assert_eq!(w.lab_movement(id), (Motion::Wander, lab::xml_speed(0.6)));
    assert_eq!(advance(&mut w, id, 0, Some(player(3.9))), Some(1));
    assert_eq!(
        w.lab_movement(id),
        (Motion::Retreat { distance: 5. }, lab::xml_speed(0.8))
    );
    assert_eq!(volleys(&w, id).len(), 2);
    assert_eq!(advance(&mut w, id, 0, Some(player(4.1))), Some(0));
    assert_eq!(volleys(&w, id), [(0, 3, 30., Some(1500), 0, 8.5)]);
    // Mini Bots: Follow bursts (2 s on, 2.6 s off) at 4.5 tiles/s; StayCloseToSpawn 5 (10 for a cage's) at 2.
    for (kind, leash) in [(0x979, 5.), (0x1e25, 10.)] {
        let id = w.spawn_entity(kind, home, vec![]).unwrap();
        let follow = Motion::Follow {
            sight: 8.,
            stop: 5.,
            idle: lab::xml_speed(0.6),
            duration: 2000,
            cooldown: 2600,
        };
        assert_eq!(w.lab_movement(id), (follow, lab::xml_speed(0.9)));
        w.entities.get_mut(&id).unwrap().pos.x += leash - 0.1;
        assert_eq!(w.lab_movement(id).0, follow);
        w.entities.get_mut(&id).unwrap().pos.x += 0.2;
        assert_eq!(
            w.lab_movement(id),
            (home_motion(leash - 0.5), lab::xml_speed(0.4))
        );
    }
}

#[tokio::test]
async fn lab_cage_children_do_not_duplicate_boss_rewards_or_clear() {
    let (mut w, _) = arena();
    w.name = "Mad Lab".into();
    w.encounter = true;
    let store = crate::store::Store::open(std::path::Path::new(":memory:"), &w.content).unwrap();
    let boss = w.actors().find(|e| e.kind == lab::BOSS).unwrap().id;
    let home = w.entities[&boss].home;
    let mut players = Vec::new();
    for name in ["contributor", "bystander"] {
        let account = store.list(name.into()).await.unwrap();
        let character = store
            .create(account.id, w.content.get(crate::content::WIZARD).unwrap())
            .await
            .unwrap();
        let id = w.enter(character, None).unwrap();
        w.players.get_mut(&id).unwrap().pos = home;
        players.push(id);
    }
    w.lab_mechanics(boss, Some(home), 0).unwrap();
    w.lab_mechanics(boss, Some(home), 20000).unwrap();
    // The cages release 2 s into the bubble (PreSummon).
    w.now += 2000;
    w.lab_mechanics(boss, Some(home), 2000).unwrap();
    let children: Vec<_> = w
        .actors()
        .filter(|e| e.parent == Some(boss) && matches!(e.kind, 0x1e23..=0x1e25))
        .map(|e| e.id)
        .collect();
    assert_eq!(children.len(), 4);
    w.lab_mechanics(boss, Some(home), 0).unwrap();
    assert_eq!(
        w.actors()
            .filter(|e| matches!(e.kind, 0x1e23..=0x1e25))
            .count(),
        4
    );
    let contributor = &w.players[&players[0]].character;
    let owner = contributor.account;
    w.entities
        .get_mut(&boss)
        .unwrap()
        .damage
        .insert(contributor.id, 1);
    // Comparator threshold is integer damage, not 32% HP: https://github.com/moistosaurus/realm-src/blob/1855c017eab870d13f0b61b1cf0b9e66a01922ff/wServer/logic/loot/Loots.cs#L106
    w.defeat_entity(boss).unwrap();
    assert!(w.cleared);
    assert_eq!(w.players[&players[0]].clears_queued.iter().sum::<u64>(), 1);
    assert_eq!(w.players[&players[1]].clears_queued.iter().sum::<u64>(), 0);
    let exit = w.clear_exit.unwrap();
    assert!(!w.entities[&exit].published);
    assert_eq!(w.entities[&exit].kind, 0x704);
    assert!(w.entities[&exit].pos.distance(home) < 2.1);
    let bags: Vec<_> = w.bag_expiry.keys().copied().collect();
    assert!(bags.iter().any(|id| w.entities[id].items.contains(&0xa35)));
    assert!(
        bags.iter()
            .all(|id| w.entities[id].extra_stats.contains(&(54, owner)))
    );
    for id in children {
        assert_eq!(*w.entities[&id].parent, None);
        w.defeat_entity(id).unwrap();
    }
    assert_eq!(w.bag_expiry.len(), bags.len());
    assert_eq!(w.clear_exit, Some(exit));
    assert_eq!(w.players[&players[0]].clears_queued.iter().sum::<u64>(), 1);
}

#[tokio::test]
async fn horrific_creation_guarantees_defense_potion_to_each_contributor() {
    let (mut w, creation) = arena();
    w.name = "Mad Lab".into();
    w.encounter = true;
    let store = crate::store::Store::open(std::path::Path::new(":memory:"), &w.content).unwrap();
    let home = w.entities[&creation].home;
    let mut ids = Vec::new();
    for name in ["top", "chip", "bystander"] {
        let account = store.list(name.into()).await.unwrap();
        let character = store
            .create(account.id, w.content.get(crate::content::WIZARD).unwrap())
            .await
            .unwrap();
        let id = w.enter(character, None).unwrap();
        w.players.get_mut(&id).unwrap().pos = home;
        ids.push(id);
    }
    let top = w.players[&ids[0]].character.id;
    let chip = w.players[&ids[1]].character.id;
    let owners = [
        w.players[&ids[0]].character.account,
        w.players[&ids[1]].character.account,
    ];
    w.entities
        .get_mut(&creation)
        .unwrap()
        .damage
        .insert(top, 50);
    w.entities
        .get_mut(&creation)
        .unwrap()
        .damage
        .insert(chip, 1);
    w.defeat_entity(creation).unwrap();
    assert!(!w.cleared);
    let bags: Vec<_> = w.bag_expiry.keys().copied().collect();
    assert_eq!(bags.len(), 2);
    for account in owners {
        let bag = bags
            .iter()
            .find(|id| w.entities[id].extra_stats.contains(&(54, account)))
            .unwrap();
        assert_eq!(
            w.entities[bag]
                .items
                .iter()
                .filter(|item| **item == 0xa20)
                .count(),
            1
        );
    }
}

#[test]
fn dr_terrible_bags_take_the_colour_of_their_highest_bag_type() {
    // A bag shows its items' highest BagType (0 brown, 1 purple, 2 cyan, 3 blue, 4 white), Loots.cs ShowBag:
    // https://github.com/Zolmex/kithio-as3-source/blob/d15f321edcce0ef890001890c6991c25a1b0f718/Server%20Source/wServer/logic/loot/Loots.cs.
    // A white-bag item (the Wine Cellar Incantation) turns Dr Terrible's bag white. The Scepter of Fulmination is a
    // cyan-bag item (BagType 2 in the 123.5.1 client data), so beside his blue Wisdom it shows blue.
    let (mut w, _) = arena();
    let character = super::movement_tests::fixture(0x18, false)
        .0
        .players
        .values()
        .next()
        .unwrap()
        .character
        .clone();
    let id = w.enter(character, None).unwrap();
    let boss = w.actors().find(|e| e.kind == lab::BOSS).unwrap().id;
    let contributor = w.players[&id].character.id;
    w.entities
        .get_mut(&boss)
        .unwrap()
        .damage
        .insert(contributor, 1);
    let boss = w.entities[&boss].clone();
    let (mut white, mut scepter) = (false, false);
    for _ in 0..5000 {
        w.lab_loot(&boss).unwrap();
        for bag in w.bag_expiry.keys().copied().collect::<Vec<_>>() {
            let bag = w.remove_entity(bag);
            let has = |item: i32| bag.items.contains(&item);
            if has(crate::endgame::INCANTATION.into()) {
                assert_eq!(bag.kind, 0x509);
                white = true;
            } else if has(0xc30) {
                assert_eq!(bag.kind, if has(0xa35) { 0x508 } else { 0x507 });
                scepter = true;
            }
        }
        if white && scepter {
            return;
        }
    }
    panic!("no Wine Cellar Incantation or Scepter of Fulmination in 5000 of Dr Terrible's bags");
}

#[test]
fn lab_pool_remedy_is_actor_driven_source_aware_and_player_local() {
    let (mut w, first) = super::movement_tests::fixture(0xa7, false);
    let pool = condition::bit(condition::HEXED) | condition::bit(condition::SPEEDY) | STUNNED;
    let mut other = w.players[&first].character.clone();
    other.id = 2;
    other.account = 2;
    let second = w.enter(other, None).unwrap();
    w.players.get_mut(&second).unwrap().pos.x = 12.5;
    w.players.get_mut(&first).unwrap().lab_conditions = pool;
    w.lab_step();
    assert_eq!(w.players[&first].lab_conditions, pool);
    w.players.get_mut(&first).unwrap().lab_conditions = 0;
    let green = w.players[&first].pos;
    w.spawn_entity(lab::HEXXER, green, vec![]).unwrap();
    // The Hexxer also strips Invisible from the player it hexes.
    w.players
        .get_mut(&first)
        .unwrap()
        .statuses
        .insert(condition::INVISIBLE, (0, 100000));
    w.lab_step();
    assert_eq!(w.players[&first].conditions(w.now), pool);
    assert_eq!(w.players[&second].conditions(w.now), 0);
    w.players.get_mut(&first).unwrap().pos.x = 12.5;
    w.lab_step();
    assert_eq!(w.players[&first].lab_conditions, pool);
    let blue = w.players[&first].pos;
    w.spawn_entity(lab::DEHEXXER, blue, vec![]).unwrap();
    w.players.get_mut(&second).unwrap().pos = green;
    for effect in [
        condition::HEXED,
        condition::STUNNED,
        condition::SPEEDY,
        condition::QUIET,
    ] {
        w.players
            .get_mut(&first)
            .unwrap()
            .statuses
            .insert(effect, (0, 1000));
    }
    w.lab_step();
    let cured = &w.players[&first];
    assert_eq!(cured.lab_conditions, 0);
    assert!(!cured.statuses.contains_key(&condition::HEXED));
    assert_eq!(
        cured.conditions(w.now),
        STUNNED | condition::bit(condition::SPEEDY) | condition::bit(condition::QUIET)
    );
    assert_eq!(w.players[&second].lab_conditions, pool);
    w.now = 1000;
    w.lab_step();
    assert_eq!(w.players[&first].conditions(w.now), 0);
    assert_eq!(w.players[&second].conditions(w.now), pool);
}

#[test]
fn lab_pools_leave_the_l_room_walkway_dry() {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let map = lab::generate(&content, 12351).unwrap();
    let mut w = World::new(content, Arc::new(map)).unwrap();
    let mut character = super::movement_tests::fixture(0xa9, false)
        .0
        .players
        .values()
        .next()
        .unwrap()
        .character
        .clone();
    character.id = 7;
    character.account = 7;
    let id = w.enter(character, None).unwrap();
    let ground = |w: &World, x: i32, y: i32| w.map.cells[(y * w.map.width + x) as usize].ground;
    // A grate walkway tile beside a green vat, and a Hexxer on that vat tile, so the walkway lies in its 3x3.
    let (dry, wet) = (0..w.map.height)
        .flat_map(|y| (0..w.map.width).map(move |x| (x, y)))
        .filter(|&(x, y)| ground(&w, x, y) == 0xd2)
        .find_map(|(x, y)| {
            [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                .into_iter()
                .find(|&(a, b)| ground(&w, a, b) == lab::BAD_VAT)
                .map(|vat| ((x, y), vat))
        })
        .expect("a grate walkway beside a Hexxer vat");
    let hexxer = Pos {
        x: wet.0 as f32 + 0.5,
        y: wet.1 as f32 + 0.5,
    };
    w.spawn_entity(lab::HEXXER, hexxer, vec![]).unwrap();
    for ((x, y), hexed) in [(dry, false), (wet, true)] {
        let player = w.players.get_mut(&id).unwrap();
        player.lab_conditions = 0;
        player.pos = Pos {
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
        };
        w.lab_step();
        assert_eq!(w.players[&id].lab_conditions != 0, hexed, "({x}, {y})");
    }
}

#[test]
fn lab_pool_blue_precedence_pause_and_terminal_player_cleanup() {
    let (mut w, id) = super::movement_tests::fixture(0xa9, false);
    let pool = condition::bit(condition::HEXED) | condition::bit(condition::SPEEDY) | STUNNED;
    let position = w.players[&id].pos;
    w.lab_step();
    assert_eq!(w.players[&id].conditions(w.now), 0);
    w.spawn_entity(lab::HEXXER, position, vec![]).unwrap();
    let blue = w.spawn_entity(lab::DEHEXXER, position, vec![]).unwrap();
    w.lab_step();
    assert_eq!(w.players[&id].conditions(w.now), 0);
    w.remove_entity(blue);
    w.players.get_mut(&id).unwrap().paused = true;
    w.lab_step();
    assert_eq!(w.players[&id].lab_conditions, 0);
    w.players.get_mut(&id).unwrap().paused = false;
    w.lab_step();
    assert_eq!(w.players[&id].lab_conditions, pool);
    for terminal in 0..3 {
        let player = w.players.get_mut(&id).unwrap();
        player.lab_conditions = pool;
        player.character.alive = terminal != 0;
        player.death_pending = terminal == 1;
        player.departing = terminal == 2;
        player.statuses.insert(condition::QUIET, (0, 1000));
        w.lab_step();
        assert_eq!(w.players[&id].lab_conditions, 0);
        assert_eq!(
            w.players[&id].conditions(w.now),
            condition::bit(condition::QUIET)
        );
    }
}

fn doctor(w: &World) -> (i32, Pos) {
    let id = w.actors().find(|e| e.kind == lab::BOSS).unwrap().id;
    (id, w.entities[&id].home)
}

/// Runs Dr Terrible's mechanics at `now` with his real phase clock, then lands due tosses.
fn tick(w: &mut World, boss: i32, now: u64) {
    w.now = now;
    let elapsed = now - w.entities[&boss].activated.unwrap_or(now);
    w.lab_mechanics(boss, None, elapsed).unwrap();
    w.lab_step();
}

fn listener(w: &mut World, n: i32, pos: Option<Pos>) -> (i32, mpsc::Receiver<Packet>) {
    let mut character = Character::fresh(w.content.get(crate::content::WIZARD).unwrap()).unwrap();
    character.id = n;
    character.account = n;
    character.name = format!("Listener{n}");
    let id = w.enter(character, None).unwrap();
    let (packets, inbox) = mpsc::channel(256);
    let (lost, _) = watch::channel(None);
    let p = w.players.get_mut(&id).unwrap();
    p.tx = Some(Output {
        trace: None,
        packets,
        lost,
    });
    if let Some(pos) = pos {
        p.pos = pos;
    }
    (id, inbox)
}

fn said(inbox: &mut mpsc::Receiver<Packet>) -> Vec<(String, String)> {
    std::iter::from_fn(|| inbox.try_recv().ok())
        .filter(|p| p.id == wire::TEXT)
        .map(|p| {
            let mut r = wire::Reader::new(&p.body);
            let name = r.utf().unwrap();
            r.i32().unwrap();
            r.i32().unwrap();
            r.u8().unwrap();
            r.utf().unwrap();
            (name, r.utf().unwrap())
        })
        .collect()
}

/// Flash effects received: (entity, period in tenths of a second, repeats).
fn flashes(inbox: &mut mpsc::Receiver<Packet>) -> BTreeSet<(i32, u32, u32)> {
    std::iter::from_fn(|| inbox.try_recv().ok())
        .filter(|p| p.id == wire::SHOW_EFFECT)
        .filter_map(|p| {
            let mut r = wire::Reader::new(&p.body);
            (r.u8().unwrap() == 15).then(|| {
                let id = r.i32().unwrap();
                let period = (r.f32().unwrap() * 10.).round() as u32;
                (id, period, r.f32().unwrap() as u32)
            })
        })
        .collect()
}

#[test]
fn dr_terrible_gas_warns_five_seconds_then_bursts_every_two_from_a_random_safe_corner() {
    let (mut w, _) = arena();
    let (boss, home) = doctor(&w);
    let spawners: Vec<_> = w
        .actors()
        .filter(|e| (0x993..=0x996).contains(&e.kind))
        .map(|e| (e.id, e.kind))
        .collect();
    assert_eq!(spawners.len(), 4);
    assert_eq!(lab::profile(0x993).interval, 2000);
    let bubble = w
        .entities
        .values()
        .find(|e| e.kind == lab::BUBBLE)
        .unwrap()
        .id;
    let texture = |w: &World| {
        w.entities[&bubble]
            .extra_stats
            .iter()
            .find(|(stat, _)| *stat == 61)
            .map_or(0, |(_, v)| *v)
    };
    let (player, mut inbox) = listener(
        &mut w,
        1,
        Some(Pos {
            x: home.x - 6.,
            y: home.y,
        }),
    );
    w.players
        .get_mut(&player)
        .unwrap()
        .known
        .extend(spawners.iter().map(|(id, _)| *id));
    let firing = |w: &World| {
        spawners
            .iter()
            .filter(|(id, _)| !w.lab_shots(*id).is_empty())
            .map(|(id, _)| *id)
            .collect::<BTreeSet<_>>()
    };
    let mut safe = BTreeSet::new();
    for cycle in 0..12u64 {
        let t = cycle * 40000;
        tick(&mut w, boss, t);
        let warned: BTreeSet<_> = spawners
            .iter()
            .filter(|(id, _)| w.entities[id].stage == Some(2))
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(warned.len(), 3);
        safe.extend(
            spawners
                .iter()
                .filter(|(id, _)| !warned.contains(id))
                .map(|(_, kind)| *kind),
        );
        // PreSpawn: 5 s of flashing (0.5 s x 10) and no gas.
        let warn = |repeats: u32| -> BTreeSet<(i32, u32, u32)> {
            warned.iter().map(|id| (*id, 5, repeats)).collect()
        };
        assert_eq!(flashes(&mut inbox), warn(10));
        tick(&mut w, boss, t + 4999);
        assert!(firing(&w).is_empty());
        // SpawnGas: the three warned spawners burst 18 shots 20 degrees apart, flashing on (0.5 s x 40).
        tick(&mut w, boss, t + 5000);
        assert_eq!(flashes(&mut inbox), warn(40));
        assert_eq!(firing(&w), warned);
        for id in &warned {
            assert_eq!(w.entities[id].next_shot, w.now);
            let shots = w.lab_shots(*id);
            assert_eq!(shots.len(), 18);
            assert!(
                shots
                    .windows(2)
                    .all(|s| ((s[1].1 - s[0].1).to_degrees() - 20.).abs() < 1e-3)
            );
        }
        tick(&mut w, boss, t + 19999);
        assert_eq!(firing(&w), warned);
        // StopGasSpawnNow at the bubble; the bubble flickers every 0.5 s.
        tick(&mut w, boss, t + 20000);
        assert!(firing(&w).is_empty());
        let first = texture(&w);
        assert!(matches!(first, 1 | 2));
        tick(&mut w, boss, t + 20500);
        assert_eq!(texture(&w), 3 - first);
        tick(&mut w, boss, t + 39999);
        assert!(firing(&w).is_empty());
    }
    assert!(safe.len() > 1, "the safe corner never moved: {safe:x?}");
}

#[test]
fn dr_terrible_cages_flash_then_keep_one_minion_each_refilled_every_four_seconds() {
    let (mut w, _) = arena();
    let (boss, home) = doctor(&w);
    let cages: Vec<_> = w
        .entities
        .values()
        .filter(|e| e.kind == lab::CAGE)
        .map(|e| e.pos)
        .collect();
    // Two cages on each side wall; none at the north door or the south entrance.
    assert_eq!(cages.len(), 4);
    assert!(
        cages
            .iter()
            .all(|c| (c.x - home.x).abs() == 9. && (c.y - home.y).abs() == 1.)
    );
    let caged = |w: &World| -> BTreeMap<i32, Pos> {
        w.actors()
            .filter(|e| e.parent == Some(boss) && matches!(e.kind, 0x1e23..=0x1e25))
            .map(|e| (e.id, e.home))
            .collect()
    };
    let one_each = |released: &BTreeMap<i32, Pos>| {
        cages
            .iter()
            .all(|c| released.values().filter(|h| h.distance(*c) < 0.1).count() == 1)
    };
    tick(&mut w, boss, 0);
    // PreSummon: the bubble opens with nobody released for 2 s.
    tick(&mut w, boss, 20000);
    tick(&mut w, boss, 21999);
    assert!(caged(&w).is_empty());
    tick(&mut w, boss, 22000);
    let first = caged(&w);
    assert_eq!(first.len(), 4);
    assert!(one_each(&first));
    // A killed minion is replaced at its cage's next 4 s check while the bubble lasts.
    let (&dead, &cage) = first.iter().next().unwrap();
    w.remove_entity(dead);
    tick(&mut w, boss, 25999);
    assert_eq!(caged(&w).len(), 3);
    tick(&mut w, boss, 26000);
    let second = caged(&w);
    assert!(one_each(&second) && !second.contains_key(&dead));
    assert!(second.values().any(|h| h.distance(cage) < 0.1));
    // Never more than four alive: a fifth cage stays empty.
    let extra = w
        .spawn_entity(
            lab::CAGE,
            Pos {
                x: home.x - 9.,
                y: home.y + 3.,
            },
            vec![],
        )
        .unwrap();
    tick(&mut w, boss, 30000);
    assert!(caged(&w).keys().eq(second.keys()));
    w.remove_entity(extra);
    // Out of the bubble nobody is replaced.
    let (&dead, _) = second.iter().next().unwrap();
    w.remove_entity(dead);
    for now in (40000..62000).step_by(1000) {
        tick(&mut w, boss, now);
        assert_eq!(caged(&w).len(), 3, "{now}");
    }
    tick(&mut w, boss, 62000);
    assert_eq!(caged(&w).len(), 4);
    let mut kinds = BTreeSet::new();
    for k in 2..12 {
        for id in caged(&w).into_keys() {
            w.remove_entity(id);
        }
        tick(&mut w, boss, 40000 * k);
        tick(&mut w, boss, 40000 * k + 20000);
        tick(&mut w, boss, 40000 * k + 22000);
        let released = caged(&w);
        assert!(released.len() == 4 && one_each(&released));
        kinds.extend(released.keys().map(|id| w.entities[id].kind));
    }
    assert_eq!(kinds, BTreeSet::from([0x1e23, 0x1e24, 0x1e25]));
}

#[test]
fn dr_terrible_experiments_walk_to_him_and_heal_him_inside_his_bubble_up_to_full() {
    let (mut w, _) = arena();
    let (boss, home) = doctor(&w);
    tick(&mut w, boss, 0);
    tick(&mut w, boss, 20000);
    assert_ne!(
        w.entities[&boss].condition & condition::bit(condition::INVINCIBLE),
        0
    );
    let maximum = w.content.objects[&lab::BOSS].hp;
    w.entities.get_mut(&boss).unwrap().hp = maximum - 700;
    let healer = w
        .spawn_entity(
            0x1e23,
            Pos {
                x: home.x + 6.,
                y: home.y,
            },
            vec![],
        )
        .unwrap();
    w.entities
        .get_mut(&healer)
        .unwrap()
        .parent
        .set(Some(boss), healer, &mut w.timed_ids);
    // Ini wanders until a player is within 10; engaged, it walks to him once more than 5 tiles off, until within 2.
    w.lab_mechanics(healer, None, 0).unwrap();
    assert_eq!(
        w.lab_movement(healer),
        (Motion::Wander, lab::xml_speed(0.9))
    );
    w.lab_mechanics(healer, Some(home), 0).unwrap();
    w.lab_mechanics(healer, Some(home), 0).unwrap();
    assert_eq!(
        w.lab_movement(healer),
        (
            Motion::Protect {
                anchor: Anchor::Parent,
                distance: 2.
            },
            lab::xml_speed(1.)
        )
    );
    let (player, mut inbox) = listener(&mut w, 1, Some(home));
    w.players
        .get_mut(&player)
        .unwrap()
        .known
        .extend([boss, healer]);
    let hp = |w: &World| w.entities[&boss].hp;
    w.entities.get_mut(&healer).unwrap().pos.x = home.x + 4.;
    w.lab_mechanics(healer, None, 0).unwrap();
    assert_eq!(hp(&w), maximum - 700);
    w.entities.get_mut(&healer).unwrap().pos.x = home.x + 2.;
    for (wait, expected) in [(0, 200), (0, 200), (2499, 200), (1, 0), (2500, 0)] {
        w.now += wait;
        w.lab_mechanics(healer, None, 0).unwrap();
        assert_eq!(hp(&w), maximum - expected);
    }
    let shown: Vec<_> = std::iter::from_fn(|| inbox.try_recv().ok())
        .filter(|p| p.id == wire::NOTIFICATION)
        .map(|p| {
            let mut r = wire::Reader::new(&p.body);
            assert_eq!(r.i32().unwrap(), boss);
            r.utf().unwrap()
        })
        .collect();
    assert_eq!(shown, ["+500", "+200"]);
    // Within 2 tiles it stops and waits by him.
    w.entities.get_mut(&healer).unwrap().pos.x = home.x + 1.5;
    w.lab_mechanics(healer, None, 0).unwrap();
    assert_eq!(w.lab_movement(healer), (Motion::Stationary, 0.));
}

#[test]
fn dr_terrible_tosses_potions_then_turrets_at_players_within_five_tiles() {
    let (mut w, _) = arena();
    let (boss, home) = doctor(&w);
    let near = Pos {
        x: home.x + 4.,
        y: home.y,
    };
    let far = Pos {
        x: home.x - 6.,
        y: home.y,
    };
    assert!(w.walkable(near) && w.walkable(far));
    let player = listener(&mut w, 1, Some(near)).0;
    let mut seen = BTreeSet::new();
    let mut landed = Vec::new();
    let mut run = |w: &mut World, span: std::ops::Range<u64>| {
        for now in span.step_by(250) {
            tick(w, boss, now);
            for e in w.actors().filter(|e| {
                e.parent == Some(boss) && matches!(e.kind, 0x978 | 0x12aa) && seen.insert(e.id)
            }) {
                assert!(near.distance(e.pos) < 0.01);
                landed.push((now, e.kind));
            }
        }
    };
    run(&mut w, 0..60000);
    w.players.get_mut(&player).unwrap().pos = far;
    run(&mut w, 60000..100000);
    // Per 20 s out phase: GreenPotion tosses at 0, 2, 4, 6 and 8 s, AutomatedTurret at 10, 13, 16 and 19 s, each landing
    // 1.5 s later; nothing from the bubble or at a player 6 tiles away.
    let phase = |t: u64| {
        [0, 2000, 4000, 6000, 8000]
            .map(|s| (t + s + 1500, 0x978u16))
            .into_iter()
            .chain([10000, 13000, 16000, 19000].map(|s| (t + s + 1500, 0x12aau16)))
    };
    assert_eq!(landed, phase(0).chain(phase(40000)).collect::<Vec<_>>());
}

#[test]
fn dr_terrible_rage_stays_out_without_gas_or_turrets() {
    let (mut w, _) = arena();
    let (boss, home) = doctor(&w);
    listener(
        &mut w,
        1,
        Some(Pos {
            x: home.x + 4.,
            y: home.y,
        }),
    );
    tick(&mut w, boss, 0);
    w.entities.get_mut(&boss).unwrap().hp = w.content.objects[&lab::BOSS].hp / 5 - 1;
    let mut landed = Vec::new();
    for now in (250..=60000).step_by(250) {
        let before = w.actors().filter(|e| e.parent == Some(boss)).count();
        tick(&mut w, boss, now);
        let e = &w.entities[&boss];
        assert_eq!(e.stage, Some(8));
        assert_eq!(e.condition & condition::bit(condition::INVINCIBLE), 0);
        assert!(
            w.actors()
                .filter(|e| (0x993..=0x996).contains(&e.kind))
                .all(|e| w.lab_shots(e.id).is_empty())
        );
        if w.actors().filter(|e| e.parent == Some(boss)).count() > before {
            landed.push(now);
        }
    }
    assert_eq!(
        landed,
        [1500, 1750, 9750, 17750, 25750, 33750, 41750, 49750, 57750]
    );
    assert!(!w.actors().any(|e| e.kind == 0x12aa));
    assert_eq!(
        w.actors()
            .filter(|e| e.parent == Some(boss) && e.kind == 0x978)
            .count(),
        9
    );
}

/// One state's Say: at most one line, from `lines`, by `speaker`.
fn hear(inbox: &mut mpsc::Receiver<Packet>, speaker: &str, lines: &[&str]) -> usize {
    let got = said(inbox);
    assert!(got.len() <= 1, "{got:?}");
    for (name, text) in &got {
        assert_eq!(name, speaker);
        assert!(lines.contains(&text.as_str()), "unexpected taunt {text}");
    }
    got.len()
}

#[test]
fn lab_bosses_taunt_per_state_at_their_release_7_chances() {
    use super::lab::{FEED_TAUNTS, POTION_TAUNTS, RAGE_TAUNTS, RETREAT_TAUNTS, TURRET_TAUNTS};
    use lab::hc::*;
    let (mut w, creation) = arena();
    w.rng = rand::rngs::StdRng::seed_from_u64(7);
    let (boss, home) = doctor(&w);
    let (near_id, mut near) = listener(
        &mut w,
        1,
        Some(Pos {
            x: home.x - 6.,
            y: home.y,
        }),
    );
    let (away_id, mut away) = listener(&mut w, 2, None);
    assert!(w.players[&away_id].pos.distance(home) >= 20.);
    let dr = "#Dr Terrible";
    // One Say per sub-state: GreenPotion and AutomatedTurret .25, SummonMonster .25, HideInBubble 1 s later .5.
    let mut counts = [0; 4];
    for cycle in 0..400u64 {
        let t = cycle * 40000;
        tick(&mut w, boss, t);
        counts[0] += hear(&mut near, dr, POTION_TAUNTS);
        tick(&mut w, boss, t + 9999);
        assert_eq!(hear(&mut near, dr, &[]), 0);
        tick(&mut w, boss, t + 10000);
        counts[1] += hear(&mut near, dr, TURRET_TAUNTS);
        tick(&mut w, boss, t + 20000);
        counts[2] += hear(&mut near, dr, FEED_TAUNTS);
        tick(&mut w, boss, t + 20999);
        assert_eq!(hear(&mut near, dr, &[]), 0);
        tick(&mut w, boss, t + 21000);
        counts[3] += hear(&mut near, dr, RETREAT_TAUNTS);
        tick(&mut w, boss, t + 35000);
        assert_eq!(hear(&mut near, dr, &[]), 0);
    }
    for (count, chance) in counts.into_iter().zip([0.25, 0.25, 0.25, 0.5]) {
        let rate = count as f64 / 400.;
        assert!((rate - chance).abs() < 0.1, "{counts:?}");
    }
    // FinalState: .25 from the four rage lines.
    let maximum = w.content.objects[&lab::BOSS].hp;
    let mut rage = 0;
    for _ in 0..150 {
        let e = w.entities.get_mut(&boss).unwrap();
        e.stage = None;
        e.hp = maximum;
        let now = w.now + 1000;
        tick(&mut w, boss, now);
        hear(&mut near, dr, POTION_TAUNTS);
        w.entities.get_mut(&boss).unwrap().hp = maximum / 5 - 1;
        tick(&mut w, boss, now + 50);
        assert_eq!(w.entities[&boss].stage, Some(8));
        rage += hear(&mut near, dr, RAGE_TAUNTS);
    }
    assert!((rage as f64 / 150. - 0.25).abs() < 0.15, "{rage}");
    assert!(said(&mut away).is_empty());
    // Horrific Creation's death and door lines reach every player in the Lab.
    let defeated = w.remove_entity(boss);
    w.lab_death(&defeated).unwrap();
    let hc = "#Horrific Creation";
    for inbox in [&mut near, &mut away] {
        assert_eq!(hear(inbox, hc, &["WHO KILL MASTER? RAHHHH!"]), 1);
    }
    w.cleared = true;
    let coils: Vec<_> = w
        .actors()
        .filter(|e| e.kind == lab::TESLA)
        .map(|e| e.id)
        .collect();
    for coil in coils {
        w.remove_entity(coil);
    }
    w.lab_mechanics(creation, None, 0).unwrap();
    for inbox in [&mut near, &mut away] {
        assert_eq!(
            hear(inbox, hc, &["Me door is open. Come let me crush you!"]),
            1
        );
    }
    // Its fight lines reach only players near it: Charge Up1 .85, Charge Up2 .25 + .25, ShootBlast .5 then .85.
    let spot = w.entities[&creation].home;
    let at = |w: &mut World, id: i32, dy: f32| {
        w.players.get_mut(&id).unwrap().pos = Pos {
            x: spot.x,
            y: spot.y + dy,
        }
    };
    at(&mut w, away_id, 40.);
    at(&mut w, near_id, 60.);
    let (fighter, mut close) = listener(&mut w, 3, None);
    let mut heard = [0; 5];
    for _ in 0..100 {
        at(&mut w, fighter, 2.5);
        enter(&mut w, creation, SLOW);
        assert_eq!(advance(&mut w, creation, 200, None), Some(UP1));
        heard[0] += hear(
            &mut close,
            hc,
            &[
                "You hurt master!",
                "You no hurt me.",
                "Attacks no hurt me!!!",
            ],
        );
        enter(&mut w, creation, UP1X);
        assert_eq!(advance(&mut w, creation, 1000, None), Some(UP2));
        let lines = said(&mut close);
        heard[1] += lines.iter().filter(|(_, t)| t == "RAHHHHHHHHH").count();
        heard[2] += lines
            .iter()
            .filter(|(_, t)| t == "Little people's attacks tickle.")
            .count();
        assert!(lines.iter().all(|(name, text)| name == hc
            && matches!(
                text.as_str(),
                "RAHHHHHHHHH" | "Little people's attacks tickle."
            )));
        w.entities.get_mut(&creation).unwrap().hp = maximum / 2;
        at(&mut w, fighter, 8.);
        enter(&mut w, creation, NORMAL);
        assert_eq!(advance(&mut w, creation, 4000, None), Some(BLAST));
        advance(&mut w, creation, 1200, None);
        advance(&mut w, creation, 2000, None);
        heard[3] += hear(&mut close, hc, &["What, you scared???"]);
        advance(&mut w, creation, 6000, None);
        heard[4] += hear(
            &mut close,
            hc,
            &["Me can do this all day!", "You stay still!"],
        );
    }
    let rates = heard.map(|n| n as f64 / 100.);
    for (rate, chance) in rates.into_iter().zip([0.85, 0.25, 0.25, 0.5, 0.85]) {
        assert!((rate - chance).abs() < 0.17, "{heard:?}");
    }
    assert!(said(&mut away).is_empty());
}

#[test]
fn dungeon_escaped_experiment_protects_and_heals_every_damaged_crusher_within_eight_tiles() {
    let (mut w, _) = arena();
    let (_, home) = doctor(&w);
    let maximum = w.content.objects[&0x983].hp;
    let crushers: Vec<_> = [3., 7.5, 8.5]
        .into_iter()
        .map(|d| {
            let id = w
                .spawn_entity(
                    0x983,
                    Pos {
                        x: home.x,
                        y: home.y + d,
                    },
                    vec![],
                )
                .unwrap();
            w.entities.get_mut(&id).unwrap().hp = maximum - 1000;
            id
        })
        .collect();
    let healer = w.spawn_entity(0x981, home, vec![]).unwrap();
    let player = Some(Pos {
        x: home.x - 9.9,
        y: home.y,
    });
    assert_eq!(advance(&mut w, healer, 0, player), Some(1));
    let hp = |w: &World| {
        crushers
            .iter()
            .map(|id| maximum - w.entities[id].hp)
            .collect::<Vec<_>>()
    };
    // Its Heal starts on a 3 s cooldown, then +300 to every damaged Crusher within 8 every 3 s.
    advance(&mut w, healer, 2999, player);
    assert_eq!(hp(&w), [1000, 1000, 1000]);
    advance(&mut w, healer, 1, player);
    assert_eq!(hp(&w), [700, 700, 1000]);
    advance(&mut w, healer, 2999, player);
    assert_eq!(hp(&w), [700, 700, 1000]);
    advance(&mut w, healer, 1, player);
    assert_eq!(hp(&w), [400, 400, 1000]);
    // Nobody to heal: it looks again every second.
    for id in &crushers {
        w.entities.get_mut(id).unwrap().hp = maximum;
    }
    advance(&mut w, healer, 3000, player);
    w.entities.get_mut(&crushers[0]).unwrap().hp = maximum - 1000;
    advance(&mut w, healer, 999, player);
    assert_eq!(hp(&w), [1000, 0, 0]);
    advance(&mut w, healer, 1, player);
    assert_eq!(hp(&w), [700, 0, 0]);
    // Protect: to the nearest Crusher once it is more than 5 (and at most 8) tiles off, until within 2; StayCloseToSpawn 5.
    for id in crushers {
        w.remove_entity(id);
    }
    let crusher = w
        .spawn_entity(
            0x983,
            Pos {
                x: home.x + 6.,
                y: home.y,
            },
            vec![],
        )
        .unwrap();
    assert_eq!(advance(&mut w, healer, 0, player), Some(2));
    assert_eq!(
        w.lab_movement(healer),
        (
            Motion::Protect {
                anchor: Anchor::Kind(0x983),
                distance: 2.
            },
            lab::xml_speed(1.)
        )
    );
    w.entities.get_mut(&healer).unwrap().pos.x = home.x + 4.5;
    assert_eq!(advance(&mut w, healer, 0, player), Some(1));
    assert_eq!(w.lab_movement(healer), (Motion::Wander, lab::xml_speed(1.)));
    w.entities.get_mut(&healer).unwrap().pos.x = home.x + 5.5;
    assert_eq!(
        w.lab_movement(healer),
        (home_motion(4.5), lab::xml_speed(0.5))
    );
    w.remove_entity(crusher);
}

#[test]
fn turret_attacks_decay_half_a_second_after_dr_terrible_dies() {
    let (mut w, _) = arena();
    let (boss, home) = doctor(&w);
    let turret = w
        .spawn_entity(
            0x12aa,
            Pos {
                x: home.x + 3.,
                y: home.y,
            },
            vec![],
        )
        .unwrap();
    w.entities
        .get_mut(&turret)
        .unwrap()
        .parent
        .set(Some(boss), turret, &mut w.timed_ids);
    assert_eq!(*w.entities[&turret].expires, None);
    let defeated = w.remove_entity(boss);
    w.lab_death(&defeated).unwrap();
    assert_eq!(*w.entities[&turret].expires, Some(w.now + 500));
}

#[test]
fn enforcer_death_releases_one_to_three_mini_bots() {
    let (mut w, _) = arena();
    let (_, home) = doctor(&w);
    let mut counts = BTreeSet::new();
    for _ in 0..60 {
        let enforcer = w.spawn_entity(0x982, home, vec![]).unwrap();
        let defeated = w.remove_entity(enforcer);
        w.lab_death(&defeated).unwrap();
        let bots: Vec<_> = w
            .actors()
            .filter(|e| e.kind == 0x979 && e.pos.distance(home) < 0.5)
            .map(|e| e.id)
            .collect();
        counts.insert(bots.len());
        for id in bots {
            w.remove_entity(id);
        }
    }
    assert_eq!(counts, BTreeSet::from([1, 2, 3]));
}

#[tokio::test]
async fn lab_minions_leave_public_potions_and_owner_only_equipment() {
    let (mut w, _) = arena();
    w.name = "Mad Lab".into();
    w.encounter = true;
    let store = crate::store::Store::open(std::path::Path::new(":memory:"), &w.content).unwrap();
    let (_, home) = doctor(&w);
    let account = store.list("minion-hunter".into()).await.unwrap();
    let character = store
        .create(account.id, w.content.get(crate::content::WIZARD).unwrap())
        .await
        .unwrap();
    let player = w.enter(character, None).unwrap();
    w.players.get_mut(&player).unwrap().pos = home;
    let (character, owner) = {
        let c = &w.players[&player].character;
        (c.id, c.account)
    };
    let spot = Pos {
        x: home.x,
        y: home.y + 3.,
    };
    let (mut public, mut cage_public, mut owned) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    // 2000 kills (was 300): the Release 7.0 potion rates are 2-3 %, not 10 %.
    for seed in 0..2000u64 {
        w.rng = rand::rngs::StdRng::seed_from_u64(seed);
        // Dungeon Experiments and Cyborgs carry owner-only equipment lists; Dr Terrible's cage minions none.
        let kind = [0x981, 0x1e23, 0x980, 0x1e24][seed as usize % 4];
        let id = w.spawn_entity(kind, spot, vec![]).unwrap();
        w.entities
            .get_mut(&id)
            .unwrap()
            .damage
            .insert(character, 100);
        w.defeat_entity(id).unwrap();
        for bag in w.bag_expiry.keys().copied().collect::<Vec<_>>() {
            let bag = w.remove_entity(bag);
            let items: Vec<_> = bag
                .items
                .iter()
                .copied()
                .filter(|item| *item >= 0)
                .collect();
            if bag.extra_stats.contains(&(54, owner)) {
                assert!(!(0x1e23..=0x1e25).contains(&kind), "{kind:#x}: equipment");
                assert_ne!(bag.kind, 0x500, "{kind:#x}: owner-only bags are coloured");
                assert!(items.iter().all(|item| !matches!(item, 0xa22 | 0xa23)));
                owned.extend(items);
            } else {
                assert!(bag.extra_stats.iter().all(|(stat, _)| *stat != 54));
                assert_eq!(bag.kind, 0x500, "{kind:#x}: public bags are brown");
                assert!(items.iter().all(|item| matches!(item, 0xa22 | 0xa23)));
                if (0x1e23..=0x1e25).contains(&kind) {
                    cage_public.extend(items.iter().copied());
                }
                public.extend(items);
            }
        }
    }
    assert_eq!(public, BTreeSet::from([0xa22, 0xa23]));
    // Dr Terrible's cage minions leave Magic potions only.
    assert_eq!(cage_public, BTreeSet::from([0xa23]));
    assert!(!owned.is_empty());
}

#[test]
fn acid_room_turrets_fire_on_their_own_beats_not_in_waves() {
    let (mut w, _) = arena();
    w.encounter = true;
    let turrets: BTreeMap<_, _> = w
        .actors()
        .filter(|e| matches!(e.kind, 0x990 | 0x991))
        .map(|e| (e.id, (e.kind, e.home)))
        .collect();
    assert_eq!(turrets.len(), 54);
    let xs: Vec<_> = turrets.values().map(|(_, p)| p.x).collect();
    let ys: Vec<_> = turrets.values().map(|(_, p)| p.y).collect();
    let mid = |v: &[f32]| {
        (v.iter().copied().fold(f32::MAX, f32::min) + v.iter().copied().fold(f32::MIN, f32::max))
            / 2.
    };
    let (fixture, id) = super::movement_tests::fixture(0x18, false);
    let player = w
        .enter(fixture.players[&id].character.clone(), None)
        .unwrap();
    let p = w.players.get_mut(&player).unwrap();
    p.pos = Pos {
        x: mid(&xs).floor() + 0.5,
        y: mid(&ys).floor() + 0.5,
    };
    p.statuses.insert(condition::INVINCIBLE, (0, u64::MAX));
    // Ten seconds in the middle of the acid room: per turret one Green Star every 3 s on its own beat.
    let mut shots: BTreeMap<i32, Vec<u64>> = BTreeMap::new();
    for _ in 0..200 {
        w.step();
        let now = w.now;
        let fired: Vec<_> = w
            .bullets
            .iter()
            .filter(|b| b.born == now && turrets.contains_key(&b.owner))
            .map(|b| b.owner)
            .collect();
        // Never a wave: at most one turret of each wall in any tick.
        assert!(fired.len() <= 2, "{} turrets fired at {now}", fired.len());
        for id in fired {
            shots.entry(id).or_default().push(now);
        }
    }
    assert!(shots.len() >= 20, "only {} turrets reached", shots.len());
    for times in shots.values() {
        assert!(times.windows(2).all(|t| t[1] - t[0] == 3000), "{times:?}");
    }
    // Wall neighbours stand at least a third of a second apart in the beat.
    for (id, times) in &shots {
        let (kind, home) = turrets[id];
        for (other, theirs) in &shots {
            let (k, h) = turrets[other];
            if k == kind && (h.y - home.y - 1.).abs() < 0.1 {
                let gap = (times[0] % 3000).abs_diff(theirs[0] % 3000);
                assert!(
                    gap.min(3000 - gap) >= 300,
                    "{kind:#x} rows {} and {}",
                    home.y,
                    h.y
                );
            }
        }
    }
}

#[test]
fn creation_room_stays_dark_and_refuses_blinks_until_its_walls_fall() {
    use super::sight::tests::{blink, refused};
    const CLOAK: u16 = 0xa5a;
    let (mut w, creation) = arena();
    w.name = lab::NAME.into();
    let walls: Vec<_> = w
        .entities
        .values()
        .filter(|e| e.kind == lab::DOOR)
        .map(|e| e.pos)
        .collect();
    assert_eq!(walls.len(), 4);
    assert!(w.content.objects[&lab::DOOR].blocks_sight);
    let x = walls.iter().map(|p| p.x).sum::<f32>() / 4.;
    // A Rogue in Dr Terrible's room just south of the sealed neck; a free tile beside the Horrific Creation.
    let outside = Pos {
        x: x.floor() + 0.5,
        y: walls[0].y + 1.,
    };
    let h = w.entities[&creation].pos;
    let inside = Pos {
        x: h.x,
        y: h.y + 2.,
    };
    assert!(w.walkable(outside) && w.walkable(inside) && outside.distance(inside) < 20.);
    let (fixture, id) = super::movement_tests::fixture(0x18, false);
    let player = w
        .enter(fixture.players[&id].character.clone(), None)
        .unwrap();
    w.players.get_mut(&player).unwrap().pos = outside;
    let tile = (inside.x as i16, inside.y as i16);
    w.updates(player, true).unwrap();
    let p = &w.players[&player];
    assert!(!p.tiles.contains(&tile), "the sealed room leaked terrain");
    assert!(
        !p.known.contains(&creation),
        "the sealed room leaked the Creation"
    );
    // Dr Terrible's room itself is in plain sight, to its far corners.
    let dr = w.actors().find(|e| e.kind == lab::BOSS).unwrap().home;
    let corner = (dr.x as i16 - 10, dr.y as i16);
    assert!(p.tiles.contains(&(dr.x as i16, dr.y as i16)) && p.tiles.contains(&corner));
    refused(&mut w, player, CLOAK, inside);
    // Dr Terrible dead and every coil gone: the walls drop and the room appears without the player moving.
    let coils: Vec<_> = w
        .actors()
        .filter(|e| e.kind == lab::TESLA)
        .map(|e| e.id)
        .collect();
    for coil in coils {
        w.remove_entity(coil);
    }
    w.cleared = true;
    w.lab_mechanics(creation, None, 0).unwrap();
    assert!(!w.entities.values().any(|e| e.kind == lab::DOOR));
    assert_eq!(w.players[&player].tile_scan, None);
    w.updates(player, false).unwrap();
    let p = &w.players[&player];
    assert!(p.tiles.contains(&tile) && p.known.contains(&creation));
    blink(&mut w, player, CLOAK, inside).unwrap();
    let p = &w.players[&player];
    assert_eq!((p.pos.x, p.pos.y), (inside.x, inside.y));
}
