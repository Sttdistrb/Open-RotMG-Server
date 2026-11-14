// Grand Sphinx 0xd54 and Horrid Reaper 0xd55 against the Release 7.0 server XML (data/reference/release-7.0/xml/encounters.xml).
use super::*;
use crate::encounter::{
    Anchor, Motion,
    attacks::{Action, Aim, Prediction},
    landmarks::{schedule, sphinx},
    tomb::xml_speed,
};
use rand::rngs::mock::StepRng;

const SPHINX: u16 = crate::dungeon::tomb::SPHINX;
const REAPER: u16 = 0xd55;
const HOME: Pos = Pos { x: 32.5, y: 32.5 };
const WARNING_LINE: &str = "You hide like cowards... but you can't hide from this!";

fn arena() -> (World, i32, mpsc::Receiver<Packet>) {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let map = Map {
        width: 64,
        height: 64,
        cells: vec![
            crate::content::Cell {
                ground: 0x61,
                object: None,
                config: String::new(),
                terrain: 0,
                region: 0,
            };
            64 * 64
        ],
        spawns: vec![(HOME.x, HOME.y)],
    };
    let mut w = World::new(content, Arc::new(map)).unwrap();
    w.rng = rand::rngs::StdRng::seed_from_u64(0xd54);
    let mut ch = Character::fresh(w.content.get(0x30e).unwrap()).unwrap();
    ch.id = 1;
    ch.account = 1;
    let (packets, inbox) = mpsc::channel(4096);
    let (lost, _) = watch::channel(None);
    let player = w
        .enter(
            ch,
            Some(Output {
                trace: None,
                packets,
                lost,
            }),
        )
        .unwrap();
    (w, player, inbox)
}

fn place(w: &mut World, player: i32, dx: f32) {
    w.players.get_mut(&player).unwrap().pos = Pos {
        x: HOME.x + dx,
        y: HOME.y,
    };
}

fn spawn_sphinx(w: &mut World) -> i32 {
    let root = w.spawn_entity(SPHINX, HOME, vec![]).unwrap();
    w.landmark_mechanics(root, None, 0).unwrap();
    root
}

fn step(w: &mut World, id: i32, now: u64) {
    w.now = now;
    w.landmark_mechanics(id, None, 0).unwrap();
}

fn stage(w: &World, id: i32) -> u64 {
    w.entities[&id].stage.unwrap()
}

fn shielded(w: &World, id: i32) -> bool {
    w.entities[&id].conditions(w.now) & crate::condition::bit(crate::condition::INVULNERABLE) != 0
}

fn drain(inbox: &mut mpsc::Receiver<Packet>) -> Vec<Packet> {
    std::iter::from_fn(|| inbox.try_recv().ok()).collect()
}

/// (speaker name, speaker id, text) of every chat line.
fn lines(packets: &[Packet]) -> Vec<(String, i32, String)> {
    packets
        .iter()
        .filter(|p| p.id == wire::TEXT)
        .map(|p| {
            let mut r = wire::Reader::new(&p.body);
            let name = r.utf().unwrap();
            let object = r.i32().unwrap();
            r.i32().unwrap();
            r.u8().unwrap();
            r.utf().unwrap();
            (name, object, r.utf().unwrap())
        })
        .collect()
}

/// (object, repeats, colour) of every Flash.
fn flashes(packets: &[Packet]) -> Vec<(i32, f32, u32)> {
    packets
        .iter()
        .filter(|p| p.id == wire::SHOW_EFFECT && p.body[0] == 15)
        .map(|p| {
            let mut r = wire::Reader::new(&p.body);
            r.u8().unwrap();
            let id = r.i32().unwrap();
            assert_eq!(r.f32().unwrap(), 0.2);
            let repeats = r.f32().unwrap();
            r.f32().unwrap();
            r.f32().unwrap();
            (id, repeats, r.i32().unwrap() as u32)
        })
        .collect()
}

/// Shot headings in whole degrees, 0-359, sorted.
fn degrees(shots: &[(u8, f32)]) -> Vec<i32> {
    let mut out: Vec<_> = shots
        .iter()
        .map(|(_, a)| (a.to_degrees().round() as i32).rem_euclid(360))
        .collect();
    out.sort_unstable();
    out
}

fn spread(defaults: &[f32], count: usize, angle: f32) -> Vec<i32> {
    let mut out: Vec<_> = defaults
        .iter()
        .flat_map(|d| {
            (0..count).map(move |i| {
                ((d - angle * (count / 2) as f32 + angle * i as f32).round() as i32).rem_euclid(360)
            })
        })
        .collect();
    out.sort_unstable();
    out
}

#[test]
fn sphinx_waits_for_a_player_within_11_then_cycles_every_30_6_seconds() {
    let (mut w, player, mut inbox) = arena();
    place(&mut w, player, 11.5);
    let root = spawn_sphinx(&mut w);
    assert_eq!(w.landmark_members(root, REAPER).len(), 4);
    w.players.get_mut(&player).unwrap().known.insert(root);
    while inbox.try_recv().is_ok() {}
    step(&mut w, root, 60_000);
    assert_eq!(stage(&w, root), sphinx::START);
    assert!(shielded(&w, root));
    place(&mut w, player, 10.9);
    let start = 60_050;
    step(&mut w, root, start);
    assert_eq!(stage(&w, root), sphinx::WARNING0);
    let mut t = start;
    for (current, duration, shield) in [
        (sphinx::WARNING0, 2000, true),
        (sphinx::FLAME_ON, 7000, false),
        (sphinx::WARNING, 3000, true),
        (sphinx::DEAD_ZED, 8000, false),
        (sphinx::WARNING2, 3000, true),
        (sphinx::BURN, 7600, false),
    ] {
        step(&mut w, root, t + duration - 50);
        assert_eq!(stage(&w, root), current, "time={}", w.now);
        assert_eq!(shielded(&w, root), shield, "stage={current}");
        let dealt = w.damage_enemy(player, root, 1000, true, &[], None).unwrap();
        assert_eq!(dealt == 0, shield, "stage={current}");
        t += duration;
        step(&mut w, root, t);
        assert_ne!(stage(&w, root), current, "time={t}");
    }
    assert_eq!(t - start, 30_600);
    assert_eq!(stage(&w, root), sphinx::WARNING0);
    // A player leaving does not stop the cycle.
    place(&mut w, player, 30.);
    step(&mut w, root, t + 2000);
    assert_eq!(stage(&w, root), sphinx::FLAME_ON);
    let received = drain(&mut inbox);
    let said: Vec<_> = lines(&received)
        .into_iter()
        .filter(|(_, speaker, _)| *speaker == root)
        .collect();
    assert_eq!(
        said,
        vec![("#Grand Sphinx".to_owned(), root, WARNING_LINE.to_owned())]
    );
    let flashed: Vec<_> = flashes(&received)
        .into_iter()
        .filter(|(id, ..)| *id == root)
        .collect();
    assert_eq!(
        flashed,
        [10f32, 15., 15., 10.].map(|repeats| (root, repeats, 0xff00ff00u32))
    );
}

#[test]
fn reapers_leave_only_from_burn_below_twenty_percent() {
    let (mut w, player, mut inbox) = arena();
    place(&mut w, player, 5.);
    let root = spawn_sphinx(&mut w);
    assert_eq!(stage(&w, root), sphinx::WARNING0);
    let reapers = w.landmark_members(root, REAPER);
    assert_eq!(reapers.len(), 4);
    w.players
        .get_mut(&player)
        .unwrap()
        .known
        .extend(reapers.iter().copied().chain([root]));
    let max = w.content.objects[&SPHINX].hp;
    assert_eq!(max, 55000);
    // hitpointsLessThan is only a burn_baby_burn transition.
    w.entities.get_mut(&root).unwrap().hp = max / 5 - 1;
    let mut t = 0;
    for duration in [2000, 7000, 3000, 8000, 3000] {
        step(&mut w, root, t + duration - 50);
        assert_ne!(stage(&w, root), sphinx::NO_MORE_REAPER);
        t += duration;
        step(&mut w, root, t);
    }
    assert_eq!(stage(&w, root), sphinx::BURN);
    assert!(reapers.iter().all(|r| w.entities[r].expires.is_none()));
    // Exactly 20 % is not below 0.2.
    w.entities.get_mut(&root).unwrap().hp = max / 5;
    step(&mut w, root, t + 1000);
    assert_eq!(stage(&w, root), sphinx::BURN);
    w.position_entity(
        reapers[3],
        Pos {
            x: HOME.x - 20.,
            y: HOME.y,
        },
    )
    .unwrap();
    while inbox.try_recv().is_ok() {}
    w.entities.get_mut(&root).unwrap().hp = max / 5 - 1;
    let ordered = t + 1050;
    step(&mut w, root, ordered);
    assert_eq!(stage(&w, root), sphinx::NO_MORE_REAPER);
    assert!(shielded(&w, root));
    for reaper in &reapers[..3] {
        assert_eq!(*w.entities[reaper].expires, Some(ordered + 1000));
    }
    // FollowOrders only hears a Sphinx within 15 tiles.
    assert_eq!(*w.entities[&reapers[3]].expires, None);
    let said: Vec<_> = lines(&drain(&mut inbox))
        .into_iter()
        .filter(|(_, speaker, _)| reapers.contains(speaker))
        .collect();
    assert!(said.len() <= 3);
    for (name, speaker, text) in said {
        assert_eq!(name, "#Horrid Reaper");
        assert!(reapers[..3].contains(&speaker));
        assert_eq!(text, "OOaoaoAaAoaAAOOAoaaoooaa!!!");
    }
    w.position_entity(
        reapers[3],
        Pos {
            x: HOME.x - 14.,
            y: HOME.y,
        },
    )
    .unwrap();
    step(&mut w, root, ordered + 500);
    assert_eq!(*w.entities[&reapers[3]].expires, Some(ordered + 1500));
    w.now = ordered + 1000;
    w.mechanic_expiry();
    assert!(reapers[..3].iter().all(|r| !w.entities.contains_key(r)));
    assert!(w.entities.contains_key(&reapers[3]));
    step(&mut w, root, ordered + 2950);
    assert_eq!(stage(&w, root), sphinx::NO_MORE_REAPER);
    step(&mut w, root, ordered + 3000);
    assert_eq!(stage(&w, root), sphinx::FLAME_ON);
    assert!(!shielded(&w, root));
}

#[test]
fn sphinx_and_reaper_volleys_follow_the_xml_shoot_lines() {
    let cycle: u64 = [
        sphinx::WARNING0,
        sphinx::FLAME_ON,
        sphinx::WARNING,
        sphinx::DEAD_ZED,
        sphinx::WARNING2,
        sphinx::BURN,
    ]
    .iter()
    .map(|s| sphinx::timeline(*s).unwrap().0)
    .sum();
    assert_eq!(cycle, 30_600);
    assert_eq!(
        sphinx::timeline(sphinx::NO_MORE_REAPER),
        Some((3000, sphinx::FLAME_ON))
    );
    assert_eq!(sphinx::timeline(sphinx::START), None);
    let shielded: Vec<_> = (0..=7).filter(|s| sphinx::invulnerable(*s)).collect();
    assert_eq!(shielded, [0, 1, 3, 5, 7]);
    for stage in [
        sphinx::START,
        sphinx::WARNING0,
        sphinx::WARNING,
        sphinx::WARNING2,
    ] {
        assert!(schedule(SPHINX, 55000, stage, 0, 0).attacks.is_empty());
    }
    assert!(
        schedule(SPHINX, 55000, sphinx::NO_MORE_REAPER, 0, 0)
            .attacks
            .is_empty()
    );
    // flame_on: two aimed 3-shot Fireball fans 30° and 120° wide, 0.3 s apart, every 0.6 s within 8 tiles.
    let flame = schedule(SPHINX, 55000, sphinx::FLAME_ON, 0, 0);
    assert_eq!(flame.attacks.len(), 2);
    for (a, (gap, delay)) in flame.attacks.iter().zip([(30, 0), (120, 300)]) {
        assert!(matches!(a.action, Action::Shoot { projectile: 0, .. }));
        assert!(matches!(a.aim, Aim::Target));
        assert!(matches!(a.predict, Prediction::Chance(c) if c == 0.4));
        assert_eq!(
            (a.count, a.interval, a.delay, a.range),
            (3, Some(600), delay, 8.)
        );
        assert_eq!(a.gap.to_degrees().round() as i32, gap);
    }
    assert_eq!(degrees(&flame.attacks[1].shots(0, 0.)), [0, 120, 240]);
    // dead_zed: one pair of fixed 11-shot Zedshot fans per 1 s sub-state, cycling dead_zed1-5.
    let first = schedule(SPHINX, 55000, sphinx::DEAD_ZED, 0, 0).snapshot(1.);
    assert_eq!(
        degrees(&first),
        (5..=75)
            .step_by(7)
            .chain((185..=255).step_by(7))
            .collect::<Vec<i32>>()
    );
    let mut volleys = 0;
    for age in (0..8000).step_by(50) {
        let zed = schedule(SPHINX, 55000, sphinx::DEAD_ZED, 0, age);
        let step = age / 1000;
        assert_eq!((zed.state, zed.age), (100 + step, age % 1000));
        let shots = zed.snapshot(2.);
        if age % 1000 == 0 {
            volleys += 1;
            assert!(shots.iter().all(|(p, _)| *p == 1));
            let (a, b) = sphinx::ZED_ANGLES[(step % 5) as usize];
            assert_eq!(degrees(&shots), spread(&[a, b], 11, 7.), "age={age}");
        } else {
            assert!(shots.is_empty(), "age={age}");
        }
    }
    assert_eq!(volleys, 8);
    // burn_baby_burn: aimed Hellfire pairs at 0, 0.5, 1.5 and 2 s, an 8-shot fan at 2.5 s and a 9-shot auto ring at 1 s,
    // each every 2 s within 10 tiles.
    let burn = schedule(SPHINX, 55000, sphinx::BURN, 0, 0);
    let aimed: Vec<_> = burn
        .attacks
        .iter()
        .filter(|a| matches!(a.aim, Aim::Target))
        .map(|a| {
            assert!(matches!(a.action, Action::Shoot { projectile: 2, .. }));
            assert_eq!(a.gap.to_degrees().round() as i32, 6);
            (a.count, a.delay, a.interval, a.range)
        })
        .collect();
    assert_eq!(
        aimed,
        [0, 500, 1500, 2000]
            .map(|delay| (2, delay, Some(2000), 10.))
            .into_iter()
            .chain([(8, 2500, Some(2000), 10.)])
            .collect::<Vec<(usize, u64, Option<u64>, f32)>>()
    );
    let ring = schedule(SPHINX, 55000, sphinx::BURN, 0, 1000).snapshot(0.);
    assert_eq!(degrees(&ring), (20..360).step_by(40).collect::<Vec<i32>>());
    let total: usize = (0..7600)
        .step_by(50)
        .map(|age| {
            schedule(SPHINX, 55000, sphinx::BURN, 0, age)
                .snapshot(0.)
                .len()
        })
        .sum();
    assert_eq!(total, 4 * 2 + 4 * 2 + 4 * 9 + 4 * 2 + 3 * 2 + 3 * 8);
    // Horrid Reaper: aimed missiles while following, a 6-shot Black Missile ring every 0.6 s in splash_damage.
    let slow = schedule(REAPER, 6000, sphinx::REAPER_SLOW_FOLLOW, 0, 0).attacks;
    let fast = schedule(REAPER, 6000, sphinx::REAPER_FAST_FOLLOW, 0, 0).attacks;
    for (attacks, projectile, interval, delay) in [(&slow, 1, 400, 600), (&fast, 0, 200, 400)] {
        assert_eq!(attacks.len(), 1);
        let a = attacks[0];
        assert!(matches!(a.action, Action::Shoot { projectile: p, .. } if p == projectile));
        assert!(matches!(a.aim, Aim::Target));
        assert!(matches!(a.predict, Prediction::Chance(c) if c == 0.4));
        assert_eq!(
            (a.count, a.interval, a.delay, a.range),
            (1, Some(interval), delay, 8.)
        );
    }
    let splash = schedule(REAPER, 6000, sphinx::REAPER_SPLASH, 0, 600).snapshot(1.);
    assert!(splash.iter().all(|(p, _)| *p == 0));
    assert_eq!(degrees(&splash), [30, 90, 150, 210, 270, 330]);
    for stage in [
        sphinx::REAPER_BREAK,
        sphinx::REAPER_BREAK2,
        sphinx::REAPER_DIE,
    ] {
        assert!(schedule(REAPER, 6000, stage, 0, 0).attacks.is_empty());
    }
}

#[test]
fn reapers_run_the_fixed_cycle_and_protect_their_sphinx() {
    let (mut w, player, _inbox) = arena();
    place(&mut w, player, 30.);
    let root = spawn_sphinx(&mut w);
    assert_eq!(stage(&w, root), sphinx::START);
    // Wander 0.55 inside 12 tiles of the spawn point, StayCloseToSpawn beyond.
    assert_eq!(
        w.sphinx_movement(root).unwrap(),
        (Motion::Wander, xml_speed(0.55))
    );
    assert!((xml_speed(0.55) - 4.125).abs() < 1e-5);
    w.position_entity(
        root,
        Pos {
            x: HOME.x + 12.5,
            y: HOME.y,
        },
    )
    .unwrap();
    assert_eq!(
        w.sphinx_movement(root).unwrap(),
        (
            Motion::Protect {
                anchor: Anchor::Home,
                distance: 12.
            },
            xml_speed(0.55)
        )
    );
    w.position_entity(root, HOME).unwrap();
    let reaper = w.landmark_members(root, REAPER)[0];
    let start = 1000;
    step(&mut w, reaper, start);
    assert_eq!(stage(&w, reaper), sphinx::REAPER_BREAK);
    let follow = Motion::Follow {
        sight: 10.,
        stop: 2.5,
        idle: 0.,
        duration: 0,
        cooldown: 0,
    };
    let mut t = start;
    let (wander, slow, fast) = (
        (Motion::Wander, xml_speed(3.)),
        (follow, xml_speed(0.5)),
        (follow, xml_speed(0.8)),
    );
    for (current, duration, movement) in [
        (sphinx::REAPER_BREAK, 2000, wander),
        (sphinx::REAPER_SLOW_FOLLOW, 4500, slow),
        (sphinx::REAPER_FAST_FOLLOW, 3000, fast),
        (sphinx::REAPER_BREAK2, 3500, wander),
        (sphinx::REAPER_SPLASH, 6500, (Motion::Stationary, 0.)),
    ] {
        step(&mut w, reaper, t + duration - 50);
        assert_eq!(stage(&w, reaper), current, "time={}", w.now);
        assert_eq!(w.sphinx_movement(reaper).unwrap(), movement);
        assert!(shielded(&w, reaper));
        t += duration;
        step(&mut w, reaper, t);
    }
    assert_eq!(t - start, 19_500);
    assert_eq!(stage(&w, reaper), sphinx::REAPER_SLOW_FOLLOW);
    // Protect: beyond protectionRange 10 the Reaper walks back at speed 1 until within reprotectRange 2.
    let protect = (
        Motion::Protect {
            anchor: Anchor::QuestMember(SPHINX),
            distance: 2.,
        },
        xml_speed(1.),
    );
    let entered = t;
    let at = |w: &mut World, dx: f32, now: u64| {
        w.position_entity(
            reaper,
            Pos {
                x: HOME.x + dx,
                y: HOME.y,
            },
        )
        .unwrap();
        step(w, reaper, now);
        w.sphinx_movement(reaper).unwrap()
    };
    // Beyond acquireRange 18 there is no protectee to return to.
    for (dx, expected) in [
        (-12., protect),
        (-5., protect),
        (-1.5, slow),
        (-5., slow),
        (-19., slow),
        (-12., protect),
    ] {
        t += 50;
        assert_eq!(at(&mut w, dx, t), expected, "dx={dx}");
    }
    // A state change clears a reprotect in progress; splash_damage has no Protect.
    assert_eq!(at(&mut w, -5., entered + 4500), fast);
    assert_eq!(stage(&w, reaper), sphinx::REAPER_FAST_FOLLOW);
    step(&mut w, reaper, entered + 7500);
    assert_eq!(stage(&w, reaper), sphinx::REAPER_BREAK2);
    let splash = entered + 11_000;
    assert_eq!(at(&mut w, -12., splash), (Motion::Stationary, 0.));
    assert_eq!(stage(&w, reaper), sphinx::REAPER_SPLASH);
    // noneExist Grand Sphinx: only splash_damage sends a Reaper to die.
    w.remove_entity(root);
    step(&mut w, reaper, splash + 50);
    assert_eq!(stage(&w, reaper), sphinx::REAPER_DIE);
    assert_eq!(*w.entities[&reaper].expires, Some(splash + 50));
    let other = w
        .actors()
        .find(|e| e.kind == REAPER && e.id != reaper)
        .unwrap()
        .id;
    step(&mut w, other, 50_000);
    assert_eq!(stage(&w, other), sphinx::REAPER_BREAK);
    step(&mut w, other, 52_000);
    assert_eq!(stage(&w, other), sphinx::REAPER_SLOW_FOLLOW);
    assert_eq!(*w.entities[&other].expires, None);
}

#[test]
fn sphinx_loot_rows_and_thresholds_follow_the_xml() {
    let content = Content::load(std::path::Path::new("data")).unwrap();
    assert_eq!(content.objects[&SPHINX].hp, 55000);
    // The lowest line threshold (Vitality, 2 %) gates eligibility.
    assert_eq!(crate::loot::damage_threshold(&content, SPHINX), 1100);
    for (item, below, at) in [
        (0xa34, 1099, 1100),
        (0xa35, 8249, 8250),
        (0xc08, 4124, 4125),
    ] {
        assert!(!crate::loot::item_qualified(SPHINX, item, below, 55000));
        assert!(crate::loot::item_qualified(SPHINX, item, at, 55000));
    }
    for (item, rate) in [(0xa34, 0.12), (0xa35, 0.2), (0xc08, 0.002)] {
        for (p, expected) in [(rate * 0.99, true), (rate * 1.01, false)] {
            let sample = (p * u64::MAX as f64) as u64 & !u64::from(u32::MAX);
            assert_eq!(
                crate::loot::rewards(&content, SPHINX, &mut StepRng::new(sample, 0))
                    .contains(&item),
                expected,
                "{item:#x} cutoff {p}"
            );
        }
    }
}

#[test]
fn sphinx_contributors_get_no_forced_vitality_or_wisdom() {
    let (mut w, player, _inbox) = arena();
    let character = w.players[&player].character.id;
    let root = w.spawn_entity(SPHINX, HOME, vec![]).unwrap();
    let mut defeated = w.remove_entity(root);
    let mut drops = BTreeMap::<(i32, i32), usize>::new();
    for (damage, trials) in [(1099, 20), (1100, 100)] {
        defeated.damage.clear();
        defeated.damage.insert(character, damage);
        for seed in 0..trials {
            w.rng = rand::rngs::StdRng::seed_from_u64(seed);
            w.drop_loot(&defeated).unwrap();
            for bag in w.bag_expiry.keys().copied().collect::<Vec<_>>() {
                for item in w.entities[&bag].items.iter().filter(|item| **item >= 0) {
                    *drops.entry((damage, *item)).or_default() += 1;
                }
                w.remove_entity(bag);
            }
        }
    }
    // Below the 2 % Vitality threshold nothing drops; at 2 % only Vitality can, at its own 12 %.
    let vitality = drops.remove(&(1100, 0xa34)).unwrap_or(0);
    assert!(
        (1..=30).contains(&vitality),
        "{vitality} Vitality in 100 kills"
    );
    assert!(drops.is_empty(), "{drops:x?}");
}
