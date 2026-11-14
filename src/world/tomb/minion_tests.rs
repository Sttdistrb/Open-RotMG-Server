use super::*;
use crate::encounter::{
    attacks::{Action, Attack},
    tomb::{minions as m, schedule, xml_speed},
};

const WARRIOR: u16 = 0xd16;
const VETERAN: u16 = 0xd17;
const ASSASSIN: u16 = 0xd18;
const LORD: u16 = 0xd19;
const MUMMY: u16 = 0xd1a;
const SCARAB: u16 = 0xd1b;
const EAGLE: u16 = 0xd3a;
const JACKAL_PRIEST: u16 = 0xd3b;
const LION: u16 = 0xd3c;

/// An open 48×48 Sandstone floor with one player in the middle; the receiver gets that player's packets.
fn site() -> (World, i32, mpsc::Receiver<Packet>) {
    let (mut world, player) = super::super::movement_tests::fixture(0xe0, false);
    let character = world.leave(player).unwrap();
    let map = Map {
        width: 48,
        height: 48,
        cells: vec![
            crate::content::Cell {
                ground: 0xe0,
                object: None,
                config: String::new(),
                terrain: 0,
                region: 0,
            };
            48 * 48
        ],
        spawns: vec![(24.5, 24.5)],
    };
    let mut world = World::new(world.content.clone(), Arc::new(map)).unwrap();
    world.name = "Tomb of the Ancients".into();
    world.encounter = true;
    world.rng = rand::SeedableRng::seed_from_u64(7);
    let (packets, inbox) = mpsc::channel(4096);
    let (lost, _) = watch::channel(None);
    let output = Output {
        trace: None,
        packets,
        lost,
    };
    let player = world.enter(character, Some(output)).unwrap();
    place(&mut world, player, 24.5, 24.5);
    (world, player, inbox)
}

fn place(world: &mut World, player: i32, x: f32, y: f32) {
    world.players.get_mut(&player).unwrap().pos = Pos { x, y };
}
fn spawn(world: &mut World, kind: u16, x: f32, y: f32) -> i32 {
    world.spawn_entity(kind, Pos { x, y }, vec![]).unwrap()
}
fn tick(world: &mut World, id: i32, player: i32) {
    let target = Some(world.players[&player].pos);
    world.tomb_mechanics(id, target).unwrap();
}
fn stage(world: &World, id: i32) -> u64 {
    world.entities[&id].stage.unwrap()
}
fn has(world: &World, id: i32, effect: u8) -> bool {
    world.entities[&id].conditions(world.now) & condition::bit(effect) != 0
}
fn health(world: &mut World, id: i32, percent: i32) {
    let max = world.content.objects[&world.entities[&id].kind].hp;
    world.entities.get_mut(&id).unwrap().hp = max * percent / 100;
}
fn hurt(world: &mut World, id: i32, amount: i32) {
    world.entities.get_mut(&id).unwrap().hp -= amount;
}
fn missing(world: &World, id: i32) -> i32 {
    world.content.objects[&world.entities[&id].kind].hp - world.entities[&id].hp
}
fn near(a: Pos, b: Pos) -> bool {
    a.distance(b) < 1e-3
}
fn movement(world: &World, id: i32, player: i32) -> (Motion, f32) {
    world
        .minion_movement(id, Some(world.players[&player].pos))
        .unwrap()
}
/// (projectile, count, gap°, interval, delay, range ×10, enabled); grenades report projectile 255.
type Shape = (u8, usize, i32, Option<u64>, u64, i32, bool);
fn shape(kind: u16, phase: u64) -> Vec<Shape> {
    schedule(kind, phase, 0, false)
        .attacks
        .iter()
        .map(|a| {
            let projectile = match a.action {
                Action::Shoot { projectile, .. } => projectile,
                Action::Grenade { .. } => 255,
            };
            (
                projectile,
                a.count,
                a.gap.to_degrees().round() as i32,
                a.interval,
                a.delay,
                (a.range * 10.).round() as i32,
                a.enabled,
            )
        })
        .collect()
}
/// Shot directions in whole degrees for a target due east (auto volleys ignore it).
fn angles(attack: &Attack) -> Vec<i32> {
    let mut angles: Vec<_> = attack
        .shots(0, 0.)
        .iter()
        .map(|(_, a)| (a.to_degrees().round() as i32).rem_euclid(360))
        .collect();
    angles.sort_unstable();
    angles
}
fn sorted(mut angles: Vec<i32>) -> Vec<i32> {
    for a in &mut angles {
        *a = a.rem_euclid(360);
    }
    angles.sort_unstable();
    angles
}

#[test]
fn minion_volleys_follow_the_reference_states() {
    let ring6 = (0, 6, 60, Some(4000), 0, 0, true);
    // Minions.
    assert_eq!(shape(0xd10, 0), [(0, 2, 10, Some(800), 0, 80, true)]);
    assert_eq!(shape(0xd12, 0), [(0, 1, 0, Some(1200), 0, 80, true)]);
    assert_eq!(shape(0xd14, 0), [(0, 1, 0, Some(800), 0, 90, true)]);
    // Masters: Wait and Swarm share their volleys; OrderKamakaze switches to projectiles 2 and 3.
    for phase in [0, m::SWARM] {
        assert_eq!(
            shape(0xd11, phase),
            [
                ring6,
                (0, 4, 25, Some(800), 0, 110, true),
                (1, 1, 0, Some(800), 0, 110, true)
            ]
        );
        assert_eq!(
            shape(0xd13, phase),
            [
                ring6,
                (0, 2, 9, Some(1200), 0, 110, true),
                (1, 1, 0, Some(600), 0, 110, true)
            ]
        );
        assert_eq!(
            shape(0xd15, phase),
            [
                ring6,
                (0, 8, 45, Some(800), 0, 140, true),
                (1, 1, 0, Some(800), 0, 140, true)
            ]
        );
    }
    let kamikaze = [
        (2, 4, 25, Some(800), 0, 110, true),
        (3, 1, 0, Some(800), 0, 110, true),
    ];
    assert_eq!(shape(0xd11, m::KAMIKAZE)[1..], kamikaze);
    assert_eq!(shape(0xd13, m::KAMIKAZE)[0], ring6);
    assert_eq!(shape(0xd15, m::KAMIKAZE), kamikaze, "no ring for Blue");
    for (phase, state) in [(0, 0), (m::SWARM, 1), (m::KAMIKAZE, 2)] {
        assert_eq!(schedule(0xd11, phase, 0, false).state, state);
    }
    // The 6-ring leaves at 30° + 60°k whatever the target.
    let master = schedule(0xd11, 0, 0, false);
    assert_eq!(angles(&master.attacks[0]), [30, 90, 150, 210, 270, 330]);
    // Jackals; the Lord's volleys are top-level, so its promotions keep one clock.
    assert_eq!(shape(WARRIOR, 0), [(0, 2, 5, Some(1000), 0, 80, true)]);
    assert_eq!(shape(VETERAN, 0), [(0, 1, 0, Some(900), 0, 80, true)]);
    assert_eq!(shape(ASSASSIN, 0), [(0, 2, 9, Some(800), 0, 80, true)]);
    for phase in [0, m::RANK1, m::RANK2] {
        assert_eq!(
            shape(LORD, phase),
            [ring6, (0, 2, 10, Some(1000), 0, 80, true)]
        );
        assert_eq!(schedule(LORD, phase, 0, false).state, 0);
    }
    // Scarab: 6-ring of its paralysing claw, 2 bites from 1.2 s and a claw every 2.4 s, both within 1 tile.
    assert_eq!(
        shape(SCARAB, 0),
        [
            (1, 6, 60, Some(4000), 0, 0, true),
            (0, 2, 9, Some(800), 1200, 10, true),
            (1, 1, 0, Some(2400), 0, 10, true)
        ]
    );
    // Bloated Mummy: each heat state fires faster.
    assert_eq!(shape(MUMMY, 0), [ring6]);
    for (phase, single, (count, volley)) in [
        (m::STOVE, 1800, (6, 2400)),
        (m::HEATING, 1400, (6, 2400)),
        (m::HALF, 1000, (6, 2000)),
        (m::BOILING, 600, (6, 1600)),
        (m::BOILING_OVER, 400, (8, 1200)),
    ] {
        assert_eq!(
            shape(MUMMY, phase),
            [
                ring6,
                (0, 1, 0, Some(single), 0, 100, true),
                (1, count, 34, Some(volley), 0, 100, true)
            ],
            "mummy state {phase}"
        );
    }
    assert_eq!(shape(MUMMY, m::EXPLODE), [ring6]);
    // Explode: 12 shots 30° apart, one of them straight back at the target.
    for (kind, phase) in [(MUMMY, m::MUMMY_EXPLODING), (0xd12, m::EXPLODING)] {
        let explode = schedule(kind, phase, 0, false);
        assert_eq!(explode.attacks.len(), 1);
        assert_eq!(explode.attacks[0].interval, None);
        assert_eq!(
            angles(&explode.attacks[0]),
            (0..12).map(|n| n * 30).collect::<Vec<_>>()
        );
    }
}

#[test]
fn turrets_fire_the_reference_patterns_on_their_cycles() {
    // Thunder: twelve 2-shot volleys 0.2 s apart, turning 15° each, then silence.
    let thunder = schedule(0xd32, 0, 0, false);
    assert_eq!(thunder.attacks.len(), 12);
    for (n, attack) in thunder.attacks.iter().enumerate() {
        assert_eq!((attack.delay, attack.interval), (200 * n as u64, None));
        assert_eq!(angles(attack), [15 * n as i32, 15 * n as i32 + 180]);
    }
    assert!(schedule(0xd32, 1, 0, false).attacks.is_empty());
    // Centre Fire: three 3-shot fans at 0/120/240°, then 60/180/300°, every 0.4 s.
    for (phase, base) in [(1, 0), (2, 60)] {
        let fire = schedule(0xd34, phase, 0, false);
        let all: Vec<_> = fire.attacks.iter().flat_map(angles).collect();
        let expected: Vec<_> = [0, 120, 240]
            .into_iter()
            .flat_map(|a| [-10, 0, 10].map(|d| base + a + d))
            .collect();
        assert_eq!(sorted(all), sorted(expected));
        assert!(fire.attacks.iter().all(|a| a.interval == Some(400)));
    }
    assert!(schedule(0xd34, 0, 0, false).attacks.is_empty());
    // Centre Thunder misses the target on purpose: ±45° and ±135°.
    let cross = schedule(0xd35, 0, 0, false);
    assert_eq!(shape(0xd35, 0), [(0, 4, 90, Some(800), 0, 200, true)]);
    assert_eq!(angles(&cross.attacks[0]), [45, 135, 225, 315]);
    // Centre Frost: ±40°, ±120° and one at the target, every 0.2 s within 6 tiles.
    let frost = schedule(0xd36, 0, 0, false);
    assert_eq!(angles(&frost.attacks[0]), [40, 120, 240, 320]);
    assert_eq!(angles(&frost.attacks[1]), [0]);
    assert_eq!(shape(0xd36, 0)[1], (0, 1, 0, Some(200), 0, 60, true));
    assert_eq!(shape(0xd31, 1), [(0, 1, 0, Some(200), 0, 80, true)]);
    assert!(shape(0xd31, 0).is_empty());
    assert_eq!(shape(0xd33, 0), [(0, 1, 0, Some(200), 0, 70, true)]);
    assert!(shape(0xd33, 1).is_empty());

    let attacking = |world: &World, id| world.entities[&id].extra_stats.contains(&(61, 1));
    // Fire: arms with a player within 7, disarms once none is within 8.
    let (mut world, player, _inbox) = site();
    let fire = spawn(&mut world, 0xd31, 24.5, 32.);
    tick(&mut world, fire, player);
    assert_eq!((stage(&world, fire), attacking(&world, fire)), (0, false));
    place(&mut world, player, 24.5, 25.1);
    tick(&mut world, fire, player);
    assert_eq!((stage(&world, fire), attacking(&world, fire)), (1, true));
    place(&mut world, player, 24.5, 24.1);
    tick(&mut world, fire, player);
    assert_eq!(stage(&world, fire), 1, "still within 8");
    place(&mut world, player, 24.5, 23.9);
    tick(&mut world, fire, player);
    assert_eq!((stage(&world, fire), attacking(&world, fire)), (0, false));
    // Thunder: 3 s on, 2 s off, with or without players. Frost: 2 s on, 2 s off.
    for (kind, on) in [(0xd32, 3000), (0xd33, 2000)] {
        let (mut world, player, _inbox) = site();
        let turret = spawn(&mut world, kind, 24.5, 34.5);
        place(&mut world, player, 24.5, 4.5);
        tick(&mut world, turret, player);
        assert_eq!(
            (stage(&world, turret), attacking(&world, turret)),
            (0, true)
        );
        world.now += on - 1;
        tick(&mut world, turret, player);
        assert_eq!(stage(&world, turret), 0);
        world.now += 1;
        tick(&mut world, turret, player);
        assert_eq!(
            (stage(&world, turret), attacking(&world, turret)),
            (1, false)
        );
        world.now += 2000;
        tick(&mut world, turret, player);
        assert_eq!(stage(&world, turret), 0);
    }
    // Centre Fire: wakes within 10, alternates its fan sets every 2.2 s, sleeps beyond 11.
    let (mut world, player, _inbox) = site();
    let centre = spawn(&mut world, 0xd34, 24.5, 35.);
    tick(&mut world, centre, player);
    assert_eq!(stage(&world, centre), 0);
    place(&mut world, player, 24.5, 25.5);
    tick(&mut world, centre, player);
    assert_eq!(
        (stage(&world, centre), attacking(&world, centre)),
        (1, true)
    );
    world.now += 2200;
    tick(&mut world, centre, player);
    assert_eq!(stage(&world, centre), 2);
    world.now += 2200;
    tick(&mut world, centre, player);
    assert_eq!(stage(&world, centre), 1);
    place(&mut world, player, 24.5, 23.5);
    tick(&mut world, centre, player);
    assert_eq!(
        (stage(&world, centre), attacking(&world, centre)),
        (0, false)
    );
    // Centre Thunder and Frost rest 2 s and restart only with a player within 20 or 6.
    for (kind, reach) in [(0xd35, 20.), (0xd36, 6.)] {
        let (mut world, player, _inbox) = site();
        let turret = spawn(&mut world, kind, 24.5, 40.5);
        place(&mut world, player, 24.5, 40.5 - reach - 1.);
        tick(&mut world, turret, player);
        assert_eq!(stage(&world, turret), 0);
        world.now += 2000;
        tick(&mut world, turret, player);
        assert_eq!(stage(&world, turret), 1);
        world.now += 5000;
        tick(&mut world, turret, player);
        assert_eq!(stage(&world, turret), 1, "{kind:#x} waits for a player");
        place(&mut world, player, 24.5, 40.5 - reach + 1.);
        tick(&mut world, turret, player);
        assert_eq!(stage(&world, turret), 0);
    }
    // Only the centre turrets are Stasis Immune.
    for kind in 0xd31..=0xd36 {
        let (mut world, player, _inbox) = site();
        let turret = spawn(&mut world, kind, 24.5, 30.5);
        tick(&mut world, turret, player);
        world
            .apply_condition(turret, condition::STASIS, 1000)
            .unwrap();
        assert_eq!(has(&world, turret, condition::STASIS), kind <= 0xd33);
        assert!(d::immortal(kind));
    }
}

#[test]
fn swarm_masters_keep_six_minions_and_order_them_by_health() {
    for master_kind in [0xd11, 0xd13, 0xd15] {
        let kind = master_kind - 1;
        let (mut world, player, _inbox) = site();
        let master = spawn(&mut world, master_kind, 24.5, 30.5);
        tick(&mut world, master, player);
        let minions = world.tomb_owned(master, kind);
        assert_eq!(minions.len(), 6, "startWithMinions");
        for &minion in &minions {
            let e = &world.entities[&minion];
            assert_eq!(e.tomb.as_ref().unwrap().anchor, Some(master));
            assert!(near(e.pos, world.entities[&master].pos));
        }
        // One replacement per 1.4 s while fewer than six of its own live.
        world.remove_entity(minions[0]);
        world.remove_entity(minions[1]);
        world.now += 1399;
        tick(&mut world, master, player);
        assert_eq!(world.tomb_owned(master, kind).len(), 4);
        world.now += 1;
        tick(&mut world, master, player);
        assert_eq!(world.tomb_owned(master, kind).len(), 5);
        world.now += 1400;
        tick(&mut world, master, player);
        world.now += 1400;
        tick(&mut world, master, player);
        assert_eq!(world.tomb_owned(master, kind).len(), 6);
        // Wait: the minions Protect their master at 6 tiles/s.
        let minion = world.tomb_owned(master, kind)[0];
        tick(&mut world, minion, player);
        assert_eq!(
            movement(&world, minion, player),
            (
                Motion::Protect {
                    anchor: Anchor::BoundEntity(master),
                    distance: 0.2
                },
                xml_speed(1.2)
            )
        );
        // Swarm below 60 %: they rush players at 9 tiles/s.
        health(&mut world, master, 59);
        tick(&mut world, master, player);
        assert_eq!(stage(&world, master), m::SWARM);
        let rush = movement(&world, minion, player);
        assert!(
            matches!(rush.0, Motion::Follow { stop, .. } if stop == 1.2)
                && rush.1 == xml_speed(1.8),
            "{rush:?}"
        );
        // OrderKamakaze below 15 %: a minion within 2 tiles of a player explodes.
        health(&mut world, master, 14);
        tick(&mut world, master, player);
        assert_eq!(stage(&world, master), m::KAMIKAZE);
        world
            .position_entity(minion, Pos { x: 24.5, y: 26.4 })
            .unwrap();
        tick(&mut world, minion, player);
        assert_eq!(stage(&world, minion), m::EXPLODING);
        world.npc_step();
        assert_eq!(
            world.bullets.iter().filter(|b| b.owner == minion).count(),
            12
        );
        world.now += 50;
        tick(&mut world, minion, player);
        assert!(!world.entities.contains_key(&minion));
        // Without a master of their colour they fall back on their own Follow.
        let orphan = spawn(&mut world, kind, 4.5, 4.5);
        tick(&mut world, orphan, player);
        let own = movement(&world, orphan, player);
        let (stop, speed) = match kind {
            0xd10 => (2., 0.6),
            0xd12 => (1., 0.6),
            _ => (4., 1.8),
        };
        assert!(
            matches!(own.0, Motion::Follow { stop: s, .. } if s == stop)
                && own.1 == xml_speed(speed),
            "{own:?}"
        );
        // Masters Follow at 3/3.5/4 tiles/s down to 6/7/8 tiles.
        let (motion, speed) = movement(&world, master, player);
        let (stop, rate) = match master_kind {
            0xd11 => (6., 0.6),
            0xd13 => (7., 0.7),
            _ => (8., 0.8),
        };
        assert!(
            matches!(motion, Motion::Follow { stop: s, sight, .. } if s == stop && sight == 10.)
        );
        assert_eq!(speed, xml_speed(rate));
    }
}

#[test]
fn jackal_lord_promotes_its_escort_and_heals_by_rank() {
    let (mut world, player, _inbox) = site();
    let born = world.now;
    let lord = spawn(&mut world, LORD, 24.5, 30.5);
    tick(&mut world, lord, player);
    assert!(has(&world, lord, condition::ARMORED), "Armored 5 s in Wait");
    let warriors = world.tomb_owned(lord, WARRIOR);
    assert_eq!(warriors.len(), 4);
    // Wait: two hurt Warriors within 15 return to full HP every 2 s.
    for &warrior in &warriors {
        tick(&mut world, warrior, player);
        assert_eq!(
            world.entities[&warrior].tomb.as_ref().unwrap().anchor,
            Some(lord)
        );
        hurt(&mut world, warrior, 500);
    }
    world.now = born + 1999;
    tick(&mut world, lord, player);
    assert!(warriors.iter().all(|w| missing(&world, *w) == 500));
    world.now = born + 2000;
    tick(&mut world, lord, player);
    assert_eq!(
        warriors
            .iter()
            .filter(|w| missing(&world, **w) == 0)
            .count(),
        2
    );
    world.now = born + 4000;
    tick(&mut world, lord, player);
    assert!(warriors.iter().all(|w| missing(&world, *w) == 0));
    assert!(has(&world, lord, condition::ARMORED));
    world.now = born + 5000;
    assert!(!has(&world, lord, condition::ARMORED));
    // MakeMinions: one Warrior per 60 s while fewer than four.
    world.remove_entity(warriors[0]);
    world.now = born + 59999;
    tick(&mut world, lord, player);
    assert_eq!(world.tomb_owned(lord, WARRIOR).len(), 3);
    world.now = born + 60000;
    tick(&mut world, lord, player);
    let warriors = world.tomb_owned(lord, WARRIOR);
    assert_eq!(warriors.len(), 4);
    // PromoteRank1 below 65 %: Armored again, and its Warriors become Veterans 0.2 s later.
    health(&mut world, lord, 64);
    tick(&mut world, lord, player);
    assert_eq!(stage(&world, lord), m::RANK1);
    assert!(has(&world, lord, condition::ARMORED));
    for &warrior in &warriors {
        tick(&mut world, warrior, player);
        assert_eq!(stage(&world, warrior), m::PROMOTING);
    }
    world.now += 199;
    for &warrior in &warriors {
        tick(&mut world, warrior, player);
    }
    assert!(warriors.iter().all(|w| world.entities.contains_key(w)));
    world.now += 1;
    for &warrior in &warriors {
        tick(&mut world, warrior, player);
    }
    assert!(warriors.iter().all(|w| !world.entities.contains_key(w)));
    let veterans: Vec<_> = world
        .actors()
        .filter(|e| e.kind == VETERAN)
        .map(|e| e.id)
        .collect();
    assert_eq!(veterans.len(), 4);
    assert!(
        world.tomb_owned(lord, WARRIOR).is_empty(),
        "promoted Warriors leave the escort count"
    );
    for &veteran in &veterans {
        tick(&mut world, veteran, player);
        assert!(
            has(&world, veteran, condition::ARMORED),
            "Veteran Armored 2 s"
        );
    }
    world.now += 2001;
    assert!(!has(&world, veterans[0], condition::ARMORED));
    // PromoteRank1 mends one Veteran per 2 s.
    hurt(&mut world, veterans[0], 300);
    hurt(&mut world, veterans[1], 300);
    tick(&mut world, lord, player);
    assert_eq!(
        veterans
            .iter()
            .filter(|v| missing(&world, **v) == 300)
            .count(),
        1
    );
    // PromoteRank2 below 35 %: Veterans become Assassins; the Lord heals nobody and keeps 10 tiles away.
    health(&mut world, lord, 34);
    tick(&mut world, lord, player);
    assert_eq!(stage(&world, lord), m::RANK2);
    for &veteran in &veterans {
        tick(&mut world, veteran, player);
    }
    world.now += 200;
    for &veteran in &veterans {
        tick(&mut world, veteran, player);
    }
    let assassins: Vec<_> = world
        .actors()
        .filter(|e| e.kind == ASSASSIN)
        .map(|e| e.id)
        .collect();
    assert_eq!(assassins.len(), 4);
    let straggler = spawn(&mut world, WARRIOR, 24.5, 31.5);
    tick(&mut world, straggler, player);
    hurt(&mut world, straggler, 300);
    world.now += 4000;
    tick(&mut world, lord, player);
    assert_eq!(missing(&world, straggler), 300);
    assert_eq!(
        movement(&world, lord, player),
        (
            Motion::Maintain {
                sight: 15.,
                distance: 10.
            },
            xml_speed(0.8)
        )
    );
    // Escorts: Assassins chase at 8.5 tiles/s; a jackal with no player near walks back to its Lord.
    let (motion, speed) = movement(&world, assassins[0], player);
    assert!(matches!(motion, Motion::Follow { stop, .. } if stop == 2.));
    assert_eq!(speed, xml_speed(1.7));
    world
        .position_entity(straggler, Pos { x: 40.5, y: 40.5 })
        .unwrap();
    assert_eq!(
        world.minion_movement(straggler, None).unwrap(),
        (
            Motion::Protect {
                anchor: Anchor::BoundEntity(lord),
                distance: 4.
            },
            xml_speed(0.7)
        )
    );
}

#[test]
fn bloated_mummy_heats_up_tosses_scarabs_and_explodes_without_reward() {
    let (mut world, player, _inbox) = site();
    let mummy = spawn(&mut world, MUMMY, 24.5, 34.5);
    let origin = world.entities[&mummy].pos;
    place(&mut world, player, 24.5, 22.5);
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), 0, "Simmer");
    place(&mut world, player, 24.5, 26.5);
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::STOVE);
    world.now += 200;
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::HEATING);
    assert_eq!(world.entities[&mummy].size, 80);
    world.now += 100;
    tick(&mut world, mummy, player);
    assert_eq!(world.entities[&mummy].size, 90);
    world.now += 100;
    tick(&mut world, mummy, player);
    assert_eq!(world.entities[&mummy].size, 100);
    let pending = |world: &World| world.entities[&mummy].tomb.as_ref().unwrap().tosses.clone();
    assert!(pending(&world).is_empty(), "nobody within 7 tiles");
    // A Scarab lands on the player's spot 1.5 s after the toss.
    place(&mut world, player, 24.5, 28.5);
    tick(&mut world, mummy, player);
    assert_eq!(pending(&world).len(), 1);
    assert_eq!(
        movement(&world, mummy, player).0,
        Motion::Maintain {
            sight: 10.,
            distance: 10.
        }
    );
    world.now += 1499;
    tick(&mut world, mummy, player);
    assert!(world.tomb_owned(mummy, SCARAB).is_empty());
    world.now += 1;
    tick(&mut world, mummy, player);
    let scarabs = world.tomb_owned(mummy, SCARAB);
    assert_eq!(scarabs.len(), 1);
    assert!(near(
        world.entities[&scarabs[0]].pos,
        Pos { x: 24.5, y: 28.5 }
    ));
    // Scarabs chase within 20 tiles at 12 tiles/s.
    let (motion, speed) = movement(&world, scarabs[0], player);
    assert!(matches!(motion, Motion::Follow { sight, stop, .. } if sight == 20. && stop == 0.2));
    assert_eq!(speed, xml_speed(2.4));
    // HalfPoint, Boiling and BoilingOver follow 3 s apart.
    world.now += 1300;
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::HALF);
    world.now += 3000;
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::BOILING);
    world.now += 3000;
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::BOILING_OVER);
    let stasis_immune = condition::bit(condition::STASIS_IMMUNE);
    assert_ne!(world.entities[&mummy].condition & stasis_immune, 0);
    let around: Vec<_> = [(0., 3.), (0., -3.), (-3., 0.), (3., 0.)]
        .map(|(dx, dy)| Pos {
            x: origin.x + dx,
            y: origin.y + dy,
        })
        .to_vec();
    let landing: Vec<_> = pending(&world).iter().map(|(_, p)| *p).collect();
    for spot in &around {
        assert!(
            landing.iter().any(|p| near(*p, *spot)),
            "{spot:?} not in {landing:?}"
        );
    }
    world.now += 200;
    tick(&mut world, mummy, player);
    assert_eq!(world.entities[&mummy].size, 160);
    assert_eq!(movement(&world, mummy, player).1, xml_speed(0.8));
    world.now += 3800;
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::EXPLODE);
    assert_eq!(world.entities[&mummy].condition & stasis_immune, 0);
    // Explode waits for a player within 8 tiles: 12 shots, then it is gone with no kill credit.
    place(&mut world, player, 24.5, 24.4);
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::EXPLODE);
    place(&mut world, player, 24.5, 27.5);
    tick(&mut world, mummy, player);
    assert_eq!(stage(&world, mummy), m::MUMMY_EXPLODING);
    let character = world.players[&player].character.id;
    world
        .entities
        .get_mut(&mummy)
        .unwrap()
        .damage
        .insert(character, 2000);
    let kills = world.players[&player].character.kills;
    world.npc_step();
    assert_eq!(
        world.bullets.iter().filter(|b| b.owner == mummy).count(),
        12
    );
    let in_flight = pending(&world).len();
    let before = world.tomb_owned(mummy, SCARAB).len();
    world.now += 50;
    tick(&mut world, mummy, player);
    assert!(!world.entities.contains_key(&mummy));
    let released = world.tomb_owned(mummy, SCARAB).len() - before - in_flight;
    assert!(
        (3..=4).contains(&released),
        "Explode releases 3-4, got {released}"
    );
    assert_eq!(world.players[&player].character.kills, kills);
    assert_eq!(world.players[&player].experience_queued, 0);

    // Killed by players: the state it died in sets the Scarab count, and nothing refills them.
    for (state, range) in [
        (0, 0..=0),
        (m::HEATING, 0..=1),
        (m::HALF, 1..=2),
        (m::BOILING, 2..=3),
    ] {
        let (mut world, player, _inbox) = site();
        let mummy = spawn(&mut world, MUMMY, 24.5, 30.5);
        place(&mut world, player, 4.5, 4.5);
        tick(&mut world, mummy, player);
        world.now += 10000;
        tick(&mut world, mummy, player);
        assert!(world.tomb_owned(mummy, SCARAB).is_empty(), "no refill");
        world.entities.get_mut(&mummy).unwrap().stage = Some(state);
        world
            .damage_enemy(player, mummy, 1_000_000, true, &[], None)
            .unwrap();
        assert!(!world.entities.contains_key(&mummy));
        assert!(
            range.contains(&world.tomb_owned(mummy, SCARAB).len()),
            "state {state}"
        );
    }
}

fn switch_lines(inbox: &mut mpsc::Receiver<Packet>) -> Vec<String> {
    std::iter::from_fn(|| inbox.try_recv().ok())
        .filter(|p| p.id == wire::TEXT)
        .filter_map(|p| {
            let mut r = wire::Reader::new(&p.body);
            let name = r.utf().unwrap();
            let (_object, _stars, _bubble) = (r.i32().unwrap(), r.i32().unwrap(), r.u8().unwrap());
            let _recipient = r.utf().unwrap();
            let text = r.utf().unwrap();
            (name == "#Switch").then_some(text)
        })
        .collect()
}

#[test]
fn bomb_switch_tosses_six_traps_and_counts_down_in_chat() {
    let (mut world, player, mut inbox) = site();
    let switch = spawn(&mut world, d::SWITCH, 24.5, 24.5);
    let origin = world.entities[&switch].pos;
    world.players.get_mut(&player).unwrap().known.insert(switch);
    place(&mut world, player, 24.5, 40.5);
    let born = world.now;
    tick(&mut world, switch, player);
    let traps = |world: &World| -> Vec<i32> {
        world
            .actors()
            .filter(|e| e.kind == d::TRAP)
            .map(|e| e.id)
            .collect()
    };
    world.now = born + 1499;
    tick(&mut world, switch, player);
    assert!(traps(&world).is_empty(), "tossed traps land after 1.5 s");
    world.now = born + 1500;
    tick(&mut world, switch, player);
    let tossed = traps(&world);
    assert_eq!(tossed.len(), 6);
    let mut found = [0; 6];
    for &trap in &tossed {
        let e = &world.entities[&trap];
        let brain = e.tomb.as_ref().unwrap();
        assert_eq!((brain.anchor, brain.producer), (Some(switch), Some(switch)));
        assert_eq!(
            (e.pos.x.fract(), e.pos.y.fract()),
            (0.5, 0.5),
            "tile centre"
        );
        let distance = e.pos.distance(origin);
        assert!(
            (4.29..=9.71).contains(&distance),
            "7 ± 2 tiles, got {distance}"
        );
        let angle = (e.pos.y - origin.y)
            .atan2(e.pos.x - origin.x)
            .to_degrees()
            .rem_euclid(360.);
        let slot = ((angle / 60.).round() as usize) % 6;
        assert!(
            (angle - slot as f32 * 60.)
                .abs()
                .min(360. - (angle - slot as f32 * 60.).abs())
                < 12.
        );
        found[slot] += 1;
    }
    assert_eq!(found, [1; 6], "one trap at each of 0°, 60° … 300°");
    // Each trap bombs its own plate every 3 s, but only while a player can see it.
    let trap = tossed[0];
    let plate = world.entities[&trap].pos;
    tick(&mut world, trap, player);
    assert!(world.grenades.is_empty());
    world.players.get_mut(&player).unwrap().known.insert(trap);
    world.now += 3000;
    tick(&mut world, trap, player);
    assert_eq!(world.grenades.len(), 1);
    let grenade = &world.grenades[0];
    assert!(near(
        grenade.position,
        Pos {
            x: plate.x + 0.2,
            y: plate.y
        }
    ));
    assert_eq!((grenade.radius, grenade.damage), (4.2, 120));
    world.now += 2999;
    tick(&mut world, trap, player);
    assert_eq!(world.grenades.len(), 1);
    world.now += 1;
    tick(&mut world, trap, player);
    assert_eq!(world.grenades.len(), 2);
    // Countdown: 0.6 s on the plate, then "1", "2", "3" and "*click*" 1.2 s apart; stepping off restarts it.
    switch_lines(&mut inbox);
    place(&mut world, player, 24.5, 24.5);
    tick(&mut world, switch, player);
    assert_eq!(stage(&world, switch), m::WAIT);
    world.now += 599;
    tick(&mut world, switch, player);
    assert_eq!(stage(&world, switch), m::WAIT);
    world.now += 1;
    tick(&mut world, switch, player);
    world.now += 1200;
    tick(&mut world, switch, player);
    place(&mut world, player, 26., 24.5);
    tick(&mut world, switch, player);
    assert_eq!(stage(&world, switch), m::WAIT);
    place(&mut world, player, 24.5, 24.5);
    let pressed = world.now;
    for _ in 0..4 {
        world.now += if world.now == pressed { 600 } else { 1200 };
        tick(&mut world, switch, player);
    }
    assert_eq!(world.now - pressed, 4200);
    assert_eq!(stage(&world, switch), m::DONE);
    assert_eq!(
        switch_lines(&mut inbox),
        ["1", "2", "1", "2", "3", "*click*"]
    );
    assert!(world.entities[&switch].extra_stats.contains(&(61, 1)));
    assert!(traps(&world).is_empty());
    assert_eq!(
        world
            .entities
            .values()
            .filter(|e| e.kind == d::DISABLED_TRAP)
            .count(),
        6
    );
}

#[test]
fn tomb_gang_obeys_orders_through_its_health_states() {
    // Eagle Sentry volleys by state.
    assert_eq!(
        shape(EAGLE, 0),
        [
            (2, 5, 72, Some(5000), 0, 0, true),
            (2, 2, 1, Some(1200), 1000, 100, true),
            (0, 3, 20, Some(1200), 3000, 100, true),
            (1, 2, 1, Some(1200), 0, 60, false),
            (1, 2, 1, Some(1000), 0, 60, false)
        ]
    );
    assert_eq!(shape(EAGLE, 1)[0], (2, 6, 60, Some(6000), 0, 0, true));
    assert_eq!(shape(EAGLE, 4)[0], (2, 7, 51, Some(6000), 0, 0, true));
    assert_eq!(shape(EAGLE, 4)[2].4, 1000);
    // Jackal Priest: 6-ring every 6 s, every 4 s and with projectile 1 in its last two states.
    assert_eq!(
        shape(JACKAL_PRIEST, 0),
        [
            (0, 6, 60, Some(6000), 0, 0, true),
            (0, 1, 0, Some(1200), 0, 140, true)
        ]
    );
    assert_eq!(shape(JACKAL_PRIEST, 2)[1].3, Some(1000));
    assert_eq!(
        shape(JACKAL_PRIEST, 3),
        [
            (0, 6, 60, Some(4000), 0, 0, true),
            (1, 1, 0, Some(1200), 0, 140, true)
        ]
    );
    // Lion Archer: paralyse ring every 6 s and its grenades.
    let lion = shape(LION, 0);
    assert_eq!(
        lion[..2],
        [
            (3, 5, 72, Some(6000), 0, 0, true),
            (0, 3, 9, Some(1100), 0, 90, true)
        ]
    );
    assert!(lion[2..].iter().all(|a| !a.6), "no order");
    assert_eq!(shape(LION, 1)[2], (255, 1, 0, Some(3000), 0, 50, true));
    assert_eq!(shape(LION, 3)[1], (0, 2, 1, Some(1200), 0, 60, true));
    assert_eq!(shape(LION, 4)[0], (3, 6, 60, Some(6000), 0, 0, true));
    assert_eq!(shape(LION, 4)[2], (255, 1, 0, Some(800), 0, 65, true));

    let (mut world, player, _inbox) = site();
    let eagle = spawn(&mut world, EAGLE, 20.5, 30.5);
    let priest = spawn(&mut world, JACKAL_PRIEST, 24.5, 30.5);
    let lion = spawn(&mut world, LION, 28.5, 30.5);
    let born = world.now;
    for id in [eagle, priest, lion] {
        tick(&mut world, id, player);
    }
    // The Priest mends the Eagle Sentry by 100 every 1.6 s.
    hurt(&mut world, eagle, 300);
    world.now = born + 1599;
    tick(&mut world, priest, player);
    assert_eq!(missing(&world, eagle), 300);
    world.now = born + 1600;
    tick(&mut world, priest, player);
    assert_eq!(missing(&world, eagle), 200);
    // OrderSentry below 80 %: the Priest shields itself 0.4 s; its Eagle Sentry is Armored 4 s and gains projectile 1.
    health(&mut world, priest, 79);
    tick(&mut world, priest, player);
    assert_eq!(stage(&world, priest), 1);
    assert!(has(&world, priest, condition::INVULNERABLE));
    tick(&mut world, eagle, player);
    assert_eq!(stage(&world, eagle), m::ORDER);
    assert!(has(&world, eagle, condition::ARMORED));
    let ordered = schedule(EAGLE, m::ORDER, 0, false);
    assert_eq!(
        ordered.state, 0,
        "orders do not restart the Eagle's own volleys"
    );
    assert_eq!(
        ordered
            .attacks
            .iter()
            .map(|a| a.enabled)
            .collect::<Vec<_>>(),
        [true, true, true, true, false]
    );
    // OrderArcher below 55 %: the order moves to the Lion Archer.
    health(&mut world, priest, 54);
    tick(&mut world, priest, player);
    assert_eq!(stage(&world, priest), 2);
    tick(&mut world, eagle, player);
    assert_eq!(stage(&world, eagle), 0);
    tick(&mut world, lion, player);
    assert_eq!(stage(&world, lion), m::ORDER);
    assert!(has(&world, lion, condition::ARMORED));
    let enabled: Vec<_> = shape(LION, m::ORDER).iter().map(|a| a.6).collect();
    assert_eq!(
        enabled,
        [
            true, true, true, true, true, false, false, false, false, false, false
        ]
    );
    // The Lion's OrderPriest below 80 %: a 0.5 s shield, grenades, and the Priest mends it by 100 every 1.2 s.
    health(&mut world, lion, 79);
    tick(&mut world, lion, player);
    assert_eq!(stage(&world, lion), 1 + m::ORDER);
    assert!(has(&world, lion, condition::INVULNERABLE));
    tick(&mut world, priest, player);
    assert_eq!(stage(&world, priest), 2 + m::ORDER);
    world.now += 1199;
    tick(&mut world, priest, player);
    assert_eq!(
        missing(&world, lion),
        world.content.objects[&LION].hp * 21 / 100
    );
    world.now += 1;
    tick(&mut world, priest, player);
    assert_eq!(
        missing(&world, lion),
        world.content.objects[&LION].hp * 21 / 100 - 100
    );
    // InForKill below 80 %: the Eagle Sentry circles 8 tiles out at 8 tiles/s, Armored 3 s.
    health(&mut world, eagle, 79);
    tick(&mut world, eagle, player);
    assert_eq!(stage(&world, eagle), 1);
    assert!(has(&world, eagle, condition::ARMORED));
    let circle = Motion::Orbit {
        anchor: Anchor::Player,
        radius: 8.,
    };
    assert_eq!(movement(&world, eagle, player), (circle, xml_speed(1.6)));
    assert_eq!(world.entities[&eagle].orbit.unwrap().radius, 8.);
    assert_eq!(movement(&world, lion, player), (circle, xml_speed(1.)));
    assert_eq!(
        movement(&world, priest, player),
        (
            Motion::Maintain {
                sight: 10.,
                distance: 6.
            },
            xml_speed(1.2)
        )
    );
    // Without its Priest the Lion listens to the Eagle Sentry, whose OrderArcher lends it projectile 0 volleys.
    world.remove_entity(priest);
    health(&mut world, eagle, 54);
    tick(&mut world, eagle, player);
    assert_eq!(stage(&world, eagle), 2);
    tick(&mut world, lion, player);
    assert_eq!(stage(&world, lion), 1 + 3 * m::ORDER);
    let enabled: Vec<_> = shape(LION, 1 + 3 * m::ORDER).iter().map(|a| a.6).collect();
    assert_eq!(enabled[9..], [true, true, true]);
    assert!(enabled[3..9].iter().all(|on| !on));
}

#[test]
fn minion_loot_follows_the_reference_soulbound_lines() {
    let (world, _, _inbox) = site();
    let mut rng: rand::rngs::StdRng = rand::SeedableRng::seed_from_u64(99);
    let rolls = 40000;
    let tally = |kind: u16, rng: &mut rand::rngs::StdRng| {
        let (mut health, mut magic, mut both) = (0, 0, 0);
        for _ in 0..rolls {
            let items = crate::loot::rewards(&world.content, kind, rng);
            assert!(
                items.iter().all(|i| matches!(i, 0xa22 | 0xa23)),
                "{items:?}"
            );
            health += usize::from(items.contains(&0xa22));
            magic += usize::from(items.contains(&0xa23));
            both += usize::from(items.len() == 2);
        }
        let share = |n: usize| n as f64 / rolls as f64;
        (share(health), share(magic), both)
    };
    for kind in [0xd11, 0xd13, 0xd15, LORD, MUMMY] {
        let (health, magic, both) = tally(kind, &mut rng);
        assert!((health - 0.05).abs() < 0.006, "{kind:#x} Health {health}");
        assert!((magic - 0.1).abs() < 0.008, "{kind:#x} Magic {magic}");
        assert!(both > 0, "{kind:#x}: two separate lines");
        assert!(crate::loot::private(kind));
    }
    for kind in [EAGLE, JACKAL_PRIEST, LION] {
        let (health, magic, both) = tally(kind, &mut rng);
        assert!((health - 0.25).abs() < 0.012, "{kind:#x} Health {health}");
        assert!((magic - 0.25).abs() < 0.012, "{kind:#x} Magic {magic}");
        assert_eq!(both, 0, "{kind:#x}: one tier-1 potion line");
        assert!(crate::loot::private(kind));
    }
    for kind in [0xd10, 0xd12, 0xd14, WARRIOR, VETERAN, ASSASSIN, SCARAB] {
        assert_eq!(tally(kind, &mut rng), (0., 0., 0), "{kind:#x}");
        assert!(!crate::loot::private(kind));
    }
}
