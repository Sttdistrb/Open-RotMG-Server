use super::*;
use crate::encounter::attacks::{Action, Aim, Attack, Prediction};
use crate::encounter::tomb::bosses::{self as b, Volley};
use crate::encounter::tomb::{
    ARTIFACTS, ARTIFACTS_TWO, IMPUDENCE, IN_BETWEEN, NEXT_PHASE, ORDER_ONE, ORDER_TWO, RAGE,
    TEAMWORK, WAITING, xml_speed,
};

fn tomb() -> (World, i32) {
    let (mut world, player) = super::super::movement_tests::fixture(0xa0, false);
    let character = world.leave(player).unwrap();
    let map = Arc::new(d::generate(&world.content, 12).unwrap());
    let mut world = World::new(world.content.clone(), map).unwrap();
    world.name = "Tomb of the Ancients".into();
    world.encounter = true;
    world.rng = rand::SeedableRng::seed_from_u64(7);
    let player = world.enter(character, None).unwrap();
    (world, player)
}

fn awakened() -> (World, i32, [i32; 3]) {
    let (mut world, player) = tomb();
    let bosses = super::tests::awaken(&mut world, player);
    (world, player, bosses)
}

fn has(world: &World, id: i32, effect: u8) -> bool {
    world.entities[&id].conditions(world.now) & condition::bit(effect) != 0
}

/// Shot bearings of a volley in whole degrees, sorted.
fn bearings(attack: &Attack) -> Vec<i32> {
    let mut angles: Vec<_> = attack
        .shots(0, 0.)
        .iter()
        .map(|(_, a)| (a.to_degrees().round() as i32).rem_euclid(360))
        .collect();
    angles.sort();
    angles
}

fn sorted(angles: impl IntoIterator<Item = i32>) -> Vec<i32> {
    let mut angles: Vec<_> = angles.into_iter().map(|a| a.rem_euclid(360)).collect();
    angles.sort();
    angles
}

fn projectile(attack: &Attack) -> u8 {
    match attack.action {
        Action::Shoot { projectile, .. } => projectile,
        Action::Grenade { .. } => panic!("grenade"),
    }
}

fn plan(kind: u16, phase: u64, age: u64) -> Vec<Attack> {
    b::schedule(kind, phase, age, 1, None).unwrap().attacks
}

#[test]
fn hp_transitions_are_strict_fractions_of_max_hp() {
    let t = |kind, phase, age, hp| {
        let max = match kind {
            d::NUT => 80000,
            d::GEB => 90000,
            _ => 100000,
        };
        b::transition(kind, phase, age, hp, max).unwrap()
    };
    assert_eq!(t(d::NUT, WAITING, 0, 79120), None);
    assert_eq!(t(d::NUT, WAITING, 0, 79119), Some(IMPUDENCE));
    assert_eq!(t(d::GEB, WAITING, 0, 89009), Some(IMPUDENCE));
    assert_eq!(t(d::BES, IMPUDENCE, 0, 97900), None);
    assert_eq!(t(d::BES, IMPUDENCE, 0, 97899), Some(TEAMWORK));
    assert_eq!(t(d::NUT, TEAMWORK, 0, 72000), None);
    assert_eq!(t(d::NUT, TEAMWORK, 0, 71999), Some(ORDER_ONE));
    assert_eq!(t(d::GEB, TEAMWORK, 0, 64799), Some(ORDER_ONE));
    assert_eq!(t(d::BES, TEAMWORK, 0, 69999), Some(ORDER_ONE));
    assert_eq!(t(d::NUT, ORDER_ONE, 0, 55999), Some(ORDER_TWO));
    assert_eq!(t(d::GEB, ORDER_ONE, 0, 53999), Some(ORDER_TWO));
    assert_eq!(t(d::BES, ORDER_ONE, 0, 54999), Some(ORDER_TWO));
    assert_eq!(t(d::NUT, ORDER_TWO, 0, 39999), Some(ARTIFACTS));
    assert_eq!(t(d::GEB, ARTIFACTS, 0, 17999), Some(ARTIFACTS_TWO));
    assert_eq!(t(d::BES, ARTIFACTS, 0, 25000), None);
    assert_eq!(t(d::BES, ARTIFACTS, 0, 24999), Some(ARTIFACTS_TWO));
    assert_eq!(t(d::NUT, ARTIFACTS_TWO, 0, 4799), Some(RAGE));
    assert_eq!(t(d::GEB, ARTIFACTS_TWO, 0, 5399), Some(RAGE));
    assert_eq!(t(d::NUT, RAGE, 999_999, 1), None);
}

#[test]
fn timeouts_loop_through_waiting_in_between_and_next_phase() {
    let t = |kind, phase, age, hp| b::transition(kind, phase, age, hp, 100000).unwrap();
    // Impudence and TeamWork fall back to Waiting, which re-enters them at once while HP stays low.
    assert_eq!(t(d::NUT, IMPUDENCE, 11950, 98000), None);
    assert_eq!(t(d::NUT, IMPUDENCE, 12000, 98000), Some(WAITING));
    assert_eq!(t(d::NUT, WAITING, 0, 98000), Some(IMPUDENCE));
    assert_eq!(t(d::NUT, TEAMWORK, 30000, 95000), Some(WAITING));
    assert_eq!(t(d::GEB, TEAMWORK, 30000, 95000), None);
    assert_eq!(t(d::GEB, TEAMWORK, 60000, 95000), Some(WAITING));
    assert_eq!(t(d::BES, TEAMWORK, 60000, 95000), Some(WAITING));
    // Order states time out after 20 s (Bes's OrderPain 30 s); the timeout is listed first.
    assert_eq!(t(d::NUT, ORDER_ONE, 20000, 10000), Some(IN_BETWEEN));
    assert_eq!(t(d::NUT, ORDER_TWO, 20000, 80000), Some(IN_BETWEEN));
    assert_eq!(t(d::BES, ORDER_TWO, 20000, 50000), None);
    assert_eq!(t(d::BES, ORDER_TWO, 30000, 50000), Some(IN_BETWEEN));
    // InBetween only watches for GoInsane until its 10 s are up.
    assert_eq!(t(d::NUT, IN_BETWEEN, 5000, 30000), None);
    assert_eq!(t(d::NUT, IN_BETWEEN, 9950, 5999), Some(RAGE));
    assert_eq!(t(d::NUT, IN_BETWEEN, 10000, 5999), Some(NEXT_PHASE));
    // NextPhase routes by HP; above the next band it returns to InBetween, never to the first order state.
    assert_eq!(t(d::NUT, NEXT_PHASE, 0, 75000), None);
    assert_eq!(t(d::NUT, NEXT_PHASE, 2000, 75000), Some(IN_BETWEEN));
    assert_eq!(t(d::NUT, NEXT_PHASE, 0, 69999), Some(ORDER_TWO));
    assert_eq!(t(d::NUT, NEXT_PHASE, 0, 49999), Some(ARTIFACTS));
    assert_eq!(t(d::NUT, NEXT_PHASE, 0, 29999), Some(ARTIFACTS_TWO));
    assert_eq!(t(d::NUT, NEXT_PHASE, 0, 5999), Some(RAGE));
    // Geb's and Bes's lists name earlier states; HP then chains onwards one transition at a time.
    assert_eq!(t(d::GEB, NEXT_PHASE, 0, 59999), Some(ORDER_TWO));
    assert_eq!(t(d::GEB, NEXT_PHASE, 0, 39999), Some(ORDER_ONE));
    assert_eq!(t(d::GEB, ORDER_ONE, 0, 39999), Some(ORDER_TWO));
    assert_eq!(t(d::GEB, ORDER_TWO, 0, 39999), Some(ARTIFACTS));
    assert_eq!(t(d::GEB, NEXT_PHASE, 0, 19999), Some(ORDER_TWO));
    assert_eq!(t(d::BES, NEXT_PHASE, 0, 54999), Some(ORDER_TWO));
    assert_eq!(t(d::BES, NEXT_PHASE, 0, 39999), Some(ORDER_ONE));
    assert_eq!(t(d::BES, NEXT_PHASE, 0, 24999), Some(ORDER_TWO));
}

#[test]
fn order_state_times_out_into_the_in_between_loop() {
    let (mut world, _, [nut, ..]) = awakened();
    let max = world.content.objects[&d::NUT].hp;
    world.entities.get_mut(&nut).unwrap().hp = max * 85 / 100;
    world.tomb_enter(nut, ORDER_ONE).unwrap();
    let start = world.now;
    let mut seen = vec![(ORDER_ONE, 0)];
    for t in (50..=36000).step_by(50) {
        world.now = start + t;
        world.tomb_mechanics(nut, None).unwrap();
        let stage = world.entities[&nut].stage.unwrap();
        if seen.last().unwrap().0 != stage {
            seen.push((stage, t));
        }
    }
    assert_eq!(
        seen,
        [
            (ORDER_ONE, 0),
            (IN_BETWEEN, 20000),
            (NEXT_PHASE, 30000),
            (IN_BETWEEN, 32000)
        ]
    );
}

#[test]
fn conditions_apply_once_per_state_entry() {
    use condition::{ARMOR_BROKEN, ARMORED, INVULNERABLE, STASIS_IMMUNE};
    let (mut world, _, [nut, geb, bes]) = awakened();
    // Waiting: Armored and Stasis Immune for the whole state.
    assert!(has(&world, bes, ARMORED) && has(&world, bes, STASIS_IMMUNE));
    let start = world.now;
    world.tomb_enter(bes, ORDER_TWO).unwrap();
    world.tomb_enter(geb, IMPUDENCE).unwrap();
    world.tomb_enter(nut, RAGE).unwrap();
    let window = |world: &mut World, id, effect, ms| {
        world.now = start + ms - 50;
        let before = has(world, id, effect);
        world.now = start + ms;
        before && !has(world, id, effect)
    };
    // Bes's OrderPain: Invulnerable 4 s, Stasis Immune 6 s, Armored 10 s.
    assert!(window(&mut world, bes, INVULNERABLE, 4000));
    assert!(window(&mut world, bes, STASIS_IMMUNE, 6000));
    assert!(window(&mut world, bes, ARMORED, 10000));
    // Impudence: Invulnerable 2 s and Armored 12 s for Geb too; Stasis Immune throughout.
    assert!(window(&mut world, geb, INVULNERABLE, 2000));
    assert!(window(&mut world, geb, ARMORED, 12000));
    assert!(has(&world, geb, STASIS_IMMUNE));
    // GoInsane: Invulnerable 2 s and Stasis Immune 5 s, and no Armored for Nut.
    world.now = start;
    assert!(!has(&world, nut, ARMORED));
    assert!(window(&mut world, nut, INVULNERABLE, 2000));
    assert!(window(&mut world, nut, STASIS_IMMUNE, 5000));
    // InBetween strips the state's Armored and breaks armor for 3 s.
    world.now = start;
    world.tomb_enter(bes, IN_BETWEEN).unwrap();
    assert!(!has(&world, bes, ARMORED));
    assert!(window(&mut world, bes, ARMOR_BROKEN, 3000));
    world.now = start + 9000;
    assert!(has(&world, bes, STASIS_IMMUNE));
    // Bes's Artifacts1 trades Armored for Armor Broken 4 s.
    world.now = start;
    world.tomb_enter(bes, ARTIFACTS_TWO).unwrap();
    assert!(!has(&world, bes, ARMORED) && has(&world, bes, STASIS_IMMUNE));
    assert!(window(&mut world, bes, ARMOR_BROKEN, 4000));
    assert!(window(&mut world, bes, INVULNERABLE, 6000));
}

#[test]
fn impudence_fires_two_auto_spinner_rings_a_second_apart() {
    for (kind, index) in [(d::NUT, 7), (d::GEB, 3), (d::BES, 3)] {
        let rings = plan(kind, IMPUDENCE, 0);
        for (ring, delay) in rings.iter().zip([0, 1000]) {
            assert_eq!(projectile(ring), index);
            assert_eq!(
                (ring.count, ring.delay, ring.interval),
                (20, delay, Some(10000))
            );
            assert_eq!(bearings(ring), sorted((0..20).map(|k| 18 * k)));
        }
    }
    assert!(plan(d::NUT, WAITING, 0).iter().all(|a| !a.enabled));
    assert!(plan(d::BES, NEXT_PHASE, 0).iter().all(|a| !a.enabled));
}

#[test]
fn auto_volleys_leave_from_ninety_degrees_and_targeted_fans_centre_on_the_aim() {
    let nut = plan(d::NUT, TEAMWORK, 0);
    // 1×P6 every 6 s (predictive .6), then auto rings with their offsets, then 1×P5 every 0.8 s.
    assert_eq!(
        (projectile(&nut[0]), nut[0].count, nut[0].interval),
        (6, 1, Some(6000))
    );
    assert!(matches!(nut[0].predict, Prediction::Chance(c) if c == 0.6));
    assert_eq!(bearings(&nut[1]), [90, 210, 330]);
    assert_eq!((nut[1].interval, nut[1].delay), (Some(6000), 4000));
    assert_eq!(bearings(&nut[2]), [0, 90, 180, 270]);
    assert_eq!(bearings(&nut[3]), sorted((0..5).map(|k| 18 + 72 * k)));
    assert_eq!(bearings(&nut[4]), sorted((0..6).map(|k| 30 + 60 * k)));
    assert_eq!((nut[4].interval, nut[4].delay), (Some(8000), 10000));
    assert_eq!((projectile(&nut[5]), nut[5].interval), (5, Some(800)));
    // Nut's OrderProtection keeps only three rings.
    let protection = plan(d::NUT, ORDER_ONE, 0);
    let own: Vec<_> = protection.iter().filter(|a| a.enabled).collect();
    assert_eq!(own.len(), 3);
    assert!(own.iter().all(|a| matches!(a.aim, Aim::Fixed(_))));
    assert_eq!(
        own.iter().map(|a| a.delay).collect::<Vec<_>>(),
        [4200, 3400, 2800]
    );
    // Bes: 8 shields every 1.2 s in TeamWork, 9 in OrderSupport, 10 at 18+36k later.
    let bes = plan(d::BES, TEAMWORK, 0);
    assert_eq!(bearings(&bes[1]), sorted((0..8).map(|k| 45 * k)));
    assert_eq!(bes[1].interval, Some(1200));
    assert_eq!((bes[2].count, bes[2].gap.to_degrees().round()), (3, 100.));
    assert_eq!(bearings(&bes[2]), [0, 100, 260]);
    let support = plan(d::BES, ORDER_ONE, 0);
    assert_eq!(bearings(&support[2]), sorted((0..9).map(|k| 10 + 40 * k)));
    assert_eq!(support[2].interval, Some(1200));
    let pain = plan(d::BES, ORDER_TWO, 0);
    assert_eq!(pain[1].interval, Some(1000));
    assert_eq!(
        bearings(&plan(d::BES, ARTIFACTS, 0)[1]),
        sorted((0..10).map(|k| 18 + 36 * k))
    );
    assert_eq!(plan(d::BES, ARTIFACTS_TWO, 0)[1].interval, Some(900));
    let rage = plan(d::BES, RAGE, 0);
    assert_eq!(
        (projectile(&rage[3]), rage[3].count, rage[3].interval),
        (4, 12, Some(800))
    );
    assert!(matches!(rage[3].aim, Aim::Target));
    // Geb's OrderSupport ring of 10 boomerangs at 18+36k every 5 s.
    let geb = plan(d::GEB, ORDER_TWO, 0);
    assert_eq!(bearings(&geb[1]), sorted((0..10).map(|k| 18 + 36 * k)));
    assert_eq!(plan(d::GEB, ORDER_ONE, 0)[1].count, 8);
}

#[test]
fn geb_tosses_targeted_grenades_and_an_auto_grenade_south() {
    let team = plan(d::GEB, TEAMWORK, 0);
    let grenades: Vec<_> = team
        .iter()
        .filter_map(|a| match a.action {
            Action::Grenade { radius, damage } => Some((radius, damage, a.interval, a.delay)),
            Action::Shoot { .. } => None,
        })
        .collect();
    assert_eq!(
        grenades,
        [(3., 120, Some(3500), 0), (4., 160, Some(6000), 0)]
    );
    let artifacts = plan(d::GEB, ARTIFACTS, 0);
    let auto = artifacts
        .iter()
        .find(|a| matches!(a.action, Action::Grenade { radius, .. } if radius == 10.))
        .unwrap();
    assert!(matches!(auto.aim, Aim::Fixed(a) if (a.to_degrees() - 90.).abs() < 1e-3));
    assert_eq!((auto.range, auto.interval), (6., Some(2000)));
    let rage = plan(d::GEB, RAGE, 0);
    let damages: Vec<_> = rage
        .iter()
        .filter_map(|a| match a.action {
            Action::Grenade { damage, .. } => Some((damage, a.range)),
            Action::Shoot { .. } => None,
        })
        .collect();
    assert_eq!(damages, [(120, 12.), (150, 12.)]);
}

#[test]
fn in_between_spirals_step_fifteen_degrees_on_fixed_bearings() {
    // Nut: pairs {θ-9, θ} every 0.4 s, 0° to 180° then 360° down to 195°.
    for k in 0..25u64 {
        let theta = if k <= 12 {
            15 * k as i32
        } else {
            360 - 15 * (k as i32 - 13)
        };
        let spiral = &plan(d::NUT, IN_BETWEEN, 400 * k)[0];
        assert!(spiral.enabled, "Nut spiral {k}");
        assert_eq!(projectile(spiral), 8);
        assert_eq!(bearings(spiral), sorted([theta - 9, theta]));
        assert!(!plan(d::NUT, IN_BETWEEN, 400 * k + 200)[0].enabled);
        // Bes: five shields 5° apart centred on θ.
        let bes = &plan(d::BES, IN_BETWEEN, 400 * k)[0];
        assert_eq!(bearings(bes), sorted((-2..=2).map(|n| theta + 5 * n)));
    }
    // Geb: fireball pairs every 0.8 s through the south half only.
    for k in 0..13u64 {
        let spiral = &plan(d::GEB, IN_BETWEEN, 800 * k)[0];
        assert_eq!(projectile(spiral), 4);
        assert_eq!(bearings(spiral), sorted([15 * k as i32 - 9, 15 * k as i32]));
        assert!(!plan(d::GEB, IN_BETWEEN, 800 * k + 400)[0].enabled);
    }
    // InBetween's parent shots keep their offsets.
    let nut = plan(d::NUT, IN_BETWEEN, 0);
    assert_eq!(
        nut[1..6].iter().map(|a| a.delay).collect::<Vec<_>>(),
        [2000, 2200, 2400, 2800, 4000]
    );
}

#[test]
fn go_insane_spirals_loop_their_child_tables() {
    // Nut: 3×P8 at 0 and 0.3 s into each 0.5 s child, 2×P6 at 0.2 s into odd children.
    let at = |age| plan(d::NUT, RAGE, age);
    assert_eq!(bearings(&at(0)[0]), [0, 9, 351]);
    assert_eq!(bearings(&at(300)[0]), [0, 9, 351]);
    assert!(!at(100)[0].enabled && !at(100)[1].enabled);
    assert_eq!(bearings(&at(200)[1]), [171, 180]);
    assert_eq!(bearings(&at(500)[0]), [6, 15, 24]);
    assert!(!at(700)[1].enabled);
    assert_eq!(bearings(&at(1200)[1]), [201, 210]);
    // Spiral18 lasts 0.2 s and fires once.
    assert_eq!(bearings(&at(8500)[0]), [291, 300, 309]);
    assert!(!at(8800)[0].enabled);
    assert_eq!(bearings(&at(8700)[0]), [276, 285, 294]);
    assert_eq!(bearings(&at(8900)[1]), [96, 105]);
    // Spiral26 then the loop restarts 13.4 s in.
    assert_eq!(bearings(&at(12200)[0]), [171, 180, 189]);
    assert_eq!(bearings(&at(13400)[0]), [0, 9, 351]);
    // Geb: single bolts at +θ and -θ, twice per 0.8 s child.
    let geb = |age| plan(d::GEB, RAGE, age);
    assert_eq!(bearings(&geb(0)[0]), [0]);
    assert!(!geb(0)[1].enabled);
    assert_eq!(
        (bearings(&geb(400)[0]), bearings(&geb(400)[1])),
        (vec![15], vec![345])
    );
    assert_eq!(bearings(&geb(900)[0]), [15]);
    assert_eq!(bearings(&geb(1200)[1]), [330]);
    assert_eq!(bearings(&geb(9200)[0]), [180]);
    assert!(!geb(9200)[1].enabled);
    assert_eq!(bearings(&geb(10600)[0]), [0]);
    // Bes: Spiral21 repeats 255° and Spiral26 waits 1.8 s.
    let bes = |age| plan(d::BES, RAGE, age);
    assert_eq!(
        bearings(&bes(7600)[0]),
        sorted((-2..=2).map(|n| 285 + 5 * n))
    );
    assert_eq!(
        bearings(&bes(8000)[0]),
        sorted((-2..=2).map(|n| 255 + 5 * n))
    );
    assert_eq!(bearings(&bes(10000)[0]), sorted((-2..=2).map(|n| 5 * n)));
    assert!(!bes(10400)[0].enabled);
    assert_eq!(bearings(&bes(11800)[0]), sorted((-2..=2).map(|n| 5 * n)));
}

#[test]
fn order_volleys_fire_on_the_order_clock() {
    let order = |kind, phase, volley, age| {
        b::schedule(kind, phase, 3000, 1, Some((volley, age)))
            .unwrap()
            .attacks
    };
    // TeamWork's Remind: the other two bosses fire their own 6×P0 ring at once and 5 s later. Ordered behaviours
    // run beside the follower's own state, so a Waiting follower (which fires nothing itself) shows the ring alone.
    let ring = order(d::BES, WAITING, Volley::Bolts, 0);
    let bolts = ring.iter().filter(|a| a.enabled).collect::<Vec<_>>();
    assert_eq!(bolts.len(), 1);
    assert_eq!(
        (projectile(bolts[0]), bearings(bolts[0])),
        (0, sorted((0..6).map(|k| 30 + 60 * k)))
    );
    assert!(
        order(d::BES, ARTIFACTS, Volley::Bolts, 5000)
            .iter()
            .any(|a| a.enabled && a.count == 6 && projectile(a) == 0)
    );
    // In its own Artifacts state the follower keeps its own volleys beside the ordered ring.
    let own = order(d::BES, ARTIFACTS, Volley::Bolts, 0);
    let none = b::schedule(d::BES, ARTIFACTS, 3000, 1, None)
        .unwrap()
        .attacks;
    assert_eq!(
        own.iter().filter(|a| a.enabled).count(),
        none.iter().filter(|a| a.enabled).count() + 1
    );
    assert!(
        !order(d::BES, ARTIFACTS, Volley::Bolts, 2500)
            .iter()
            .any(|a| a.enabled && a.count == 6 && projectile(a) == 0)
    );
    // Geb's OrderProtection: Bes adds 12 shields every 0.8 s.
    let shields = order(d::BES, WAITING, Volley::Shields, 1600);
    let on: Vec<_> = shields.iter().filter(|a| a.enabled).collect();
    assert_eq!(on.len(), 1);
    assert_eq!(
        (projectile(on[0]), bearings(on[0])),
        (2, sorted((0..12).map(|k| 30 * k)))
    );
    assert!(
        order(d::BES, WAITING, Volley::Shields, 1700)
            .iter()
            .all(|a| !a.enabled)
    );
    // Bes's OrderSupport: Nut adds one aimed Spring Green Arrow every 5 s.
    let arrow = order(d::NUT, WAITING, Volley::Arrow, 0);
    let on: Vec<_> = arrow.iter().filter(|a| a.enabled).collect();
    assert_eq!((projectile(on[0]), on[0].count), (6, 1));
    assert!(matches!(on[0].aim, Aim::Target));
    // The channel layout does not change while an order comes and goes.
    assert_eq!(
        b::schedule(d::NUT, TEAMWORK, 0, 1, None)
            .unwrap()
            .attacks
            .len(),
        b::schedule(d::NUT, TEAMWORK, 0, 1, Some((Volley::Arrow, 0)))
            .unwrap()
            .attacks
            .len()
    );
}

#[test]
fn followers_lock_onto_the_first_listened_boss_and_obey_only_it() {
    let (mut world, player) = tomb();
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
    let start = world.now;
    let find = |world: &World, kind| world.actors().find(|e| e.kind == kind).map(|e| e.id);
    let statue = |world: &World, n: usize| find(world, d::STATUES[n]);
    let nut = find(&world, d::NUT).unwrap();
    let (geb_statue, bes_statue) = (statue(&world, 1).unwrap(), statue(&world, 2).unwrap());
    assert!(find(&world, d::GEB).is_none() && find(&world, d::BES).is_none());
    world.tomb_mechanics(nut, None).unwrap();
    let listen = |world: &World, id| world.entities[&id].tomb.as_ref().unwrap().listen;
    assert_eq!(listen(&world, nut), None);
    // The statues wake 2 and 4 s after Nut's, each at its own place.
    let geb_site = world.entities[&geb_statue].pos;
    world.now = start + 1950;
    world.tomb_mechanics(geb_statue, None).unwrap();
    assert!(find(&world, d::GEB).is_none());
    world.now = start + 2000;
    world.tomb_mechanics(geb_statue, None).unwrap();
    let geb = find(&world, d::GEB).unwrap();
    let at = world.entities[&geb].pos;
    assert_eq!((at.x, at.y), (geb_site.x, geb_site.y));
    world.tomb_mechanics(bes_statue, None).unwrap();
    assert!(find(&world, d::BES).is_none());
    world.tomb_mechanics(geb, None).unwrap();
    assert_eq!(listen(&world, geb), Some(nut));
    // Nut searched at once, found nobody, and looks again 3 s later: only Geb is awake by then.
    world.now = start + 2950;
    world.tomb_mechanics(nut, None).unwrap();
    assert_eq!(listen(&world, nut), None);
    world.now = start + 3000;
    world.tomb_mechanics(nut, None).unwrap();
    assert_eq!(listen(&world, nut), Some(geb));
    world.now = start + 4000;
    world.tomb_mechanics(bes_statue, None).unwrap();
    let bes = find(&world, d::BES).unwrap();
    world.tomb_mechanics(bes, None).unwrap();
    let pos = world.entities[&bes].pos;
    let closer = [nut, geb]
        .into_iter()
        .min_by(|a, c| {
            world.entities[a]
                .pos
                .distance(pos)
                .total_cmp(&world.entities[c].pos.distance(pos))
        })
        .unwrap();
    assert_eq!(listen(&world, bes), Some(closer));
    // Bes's own orders reach nobody while Nut and Geb listen to each other.
    world.tomb_enter(bes, ORDER_ONE).unwrap();
    world.tomb_mechanics(nut, None).unwrap();
    assert_eq!(world.tomb_guard(nut), None);
    // Nut's OrderPain makes Geb invulnerable 2 s, flash and circle Nut at radius 1.
    world.tomb_enter(nut, ORDER_TWO).unwrap();
    world.tomb_mechanics(geb, None).unwrap();
    assert_eq!(world.tomb_guard(geb), Some(nut));
    assert!(has(&world, geb, condition::INVULNERABLE));
    let (radius, speed) = world.entities[&geb].tomb.as_ref().unwrap().guard_orbit;
    assert!((0.5..=1.5).contains(&radius));
    assert!((xml_speed(1.7 * 0.8) - 1e-3..=xml_speed(1.7 * 1.2) + 1e-3).contains(&speed));
    assert!(matches!(
        world.tomb_movement(geb, None).unwrap(),
        (Motion::Orbit { anchor: Anchor::BoundEntity(c), radius: r }, s) if c == nut && r == radius && s == speed
    ));
    // When the listened boss dies the follower searches again at once.
    world.now = start + 6000;
    world.entities.get_mut(&geb).unwrap().statuses.clear();
    world
        .damage_enemy(player, geb, 10_000_000, true, &[], None)
        .unwrap();
    assert!(!world.entities.contains_key(&geb));
    world.tomb_mechanics(nut, None).unwrap();
    assert_eq!(listen(&world, nut), Some(bes));
}

#[test]
fn remind_orders_renew_every_six_seconds() {
    let (mut world, _, [nut, geb, bes]) = awakened();
    for (id, target) in [(nut, geb), (bes, geb)] {
        world
            .entities
            .get_mut(&id)
            .unwrap()
            .tomb
            .as_mut()
            .unwrap()
            .listen = Some(target);
    }
    world.tomb_enter(geb, TEAMWORK).unwrap();
    let start = world.now;
    for id in [nut, bes] {
        world.tomb_mechanics(id, None).unwrap();
        assert!(has(&world, id, condition::INVULNERABLE));
        assert!(has(&world, id, condition::STASIS_IMMUNE));
        assert_eq!(world.tomb_guard(id), None);
    }
    let volley = |world: &World, id| {
        world
            .tomb_boss_schedule(id, world.now - world.entities[&id].activated.unwrap())
            .unwrap()
            .attacks
            .iter()
            .any(|a| a.enabled && projectile(a) == 0 && a.count == 6)
    };
    assert!(volley(&world, nut));
    world.now = start + 2000;
    world.tomb_mechanics(geb, None).unwrap();
    world.tomb_mechanics(nut, None).unwrap();
    assert!(!has(&world, nut, condition::INVULNERABLE));
    assert!(!volley(&world, nut));
    world.now = start + 5000;
    assert!(volley(&world, nut));
    // The Remind child re-enters: the order starts again.
    world.now = start + 6000;
    world.tomb_mechanics(geb, None).unwrap();
    world.tomb_mechanics(nut, None).unwrap();
    assert!(has(&world, nut, condition::INVULNERABLE));
    assert!(volley(&world, nut));
    assert_eq!(world.entities[&geb].tomb.as_ref().unwrap().reminds, 2);
    // Geb's OrderProtection orders Bes alone: an 8 t/s orbit and 12 shields every 0.8 s.
    world.tomb_enter(geb, ORDER_ONE).unwrap();
    world.tomb_mechanics(bes, None).unwrap();
    world.tomb_mechanics(nut, None).unwrap();
    assert_eq!(world.tomb_guard(bes), Some(geb));
    assert_eq!(world.tomb_guard(nut), None);
    assert!(
        world
            .tomb_boss_schedule(bes, 0)
            .unwrap()
            .attacks
            .iter()
            .any(|a| a.enabled && projectile(a) == 2 && a.count == 12)
    );
}

#[test]
fn nut_heals_per_state_in_target_order() {
    let (mut world, _, [nut, geb, bes]) = awakened();
    let near = world.entities[&nut].pos;
    for id in [geb, bes] {
        world
            .position_entity(
                id,
                Pos {
                    x: near.x + 1.,
                    y: near.y,
                },
            )
            .unwrap();
    }
    let run = |world: &mut World, phase, ms: u64| -> (i32, i32) {
        for id in [geb, bes] {
            let e = world.entities.get_mut(&id).unwrap();
            e.hp = world.content.objects[&e.kind].hp - 1000;
        }
        world.tomb_enter(nut, phase).unwrap();
        let start = world.now;
        for t in (50..=ms).step_by(50) {
            world.now = start + t;
            world.tomb_mechanics(nut, None).unwrap();
        }
        let gained = |id: i32| {
            world.entities[&id].hp - (world.content.objects[&world.entities[&id].kind].hp - 1000)
        };
        (gained(geb), gained(bes))
    };
    // TeamWork: Bes 40 per 0.5 s, 100 to the first damaged of Bes/Geb per 1.2 s, 100 to both within 6 tiles per 2 s.
    assert_eq!(run(&mut world, TEAMWORK, 2000), (100, 4 * 40 + 100 + 100));
    // OrderProtection: Geb alone, 100 per 0.5 s.
    assert_eq!(run(&mut world, ORDER_ONE, 2000), (400, 0));
    // OrderPain: none.
    assert_eq!(run(&mut world, ORDER_TWO, 2000), (0, 0));
    // Artifacts: Geb 40 per 0.5 s.
    assert_eq!(run(&mut world, ARTIFACTS, 1000), (80, 0));
}

#[test]
fn artifact_and_scarab_makers_keep_per_behaviour_caps() {
    let (mut world, _, [nut, geb, _]) = awakened();
    let count = |world: &World, kind| {
        world
            .actors()
            .filter(|e| e.kind == kind && e.tomb.as_ref().unwrap().producer.is_some())
            .count()
    };
    world.tomb_enter(nut, ARTIFACTS).unwrap();
    let start = world.now;
    world.tomb_mechanics(nut, None).unwrap();
    for kind in 0xd1c..=0xd1e {
        assert_eq!(count(&world, kind), 1);
    }
    let sphinx = world.actors().find(|e| e.kind == 0xd1c).unwrap().id;
    world.tomb_mechanics(sphinx, None).unwrap();
    // Artifacts spawn Invulnerable for 4 s.
    world.now = start + 3950;
    assert!(has(&world, sphinx, condition::INVULNERABLE));
    world.now = start + 4000;
    assert!(!has(&world, sphinx, condition::INVULNERABLE));
    for (ms, alive) in [(27950, 1), (28000, 2), (56000, 3), (84000, 3)] {
        world.now = start + ms;
        world.tomb_mechanics(nut, None).unwrap();
        for kind in 0xd1c..=0xd1e {
            assert_eq!(count(&world, kind), alive, "{kind:#x} at {ms}");
        }
    }
    // Artifacts1's makers are new behaviours with caps of their own.
    world.now = start + 90000;
    world.tomb_enter(nut, ARTIFACTS_TWO).unwrap();
    world.tomb_mechanics(nut, None).unwrap();
    for kind in 0xd1c..=0xd1e {
        assert_eq!(count(&world, kind), 4);
    }
    // Geb's InBetween scarab makers run at 4, 6 and 8 s, the first child of each on entry.
    world.tomb_enter(geb, IN_BETWEEN).unwrap();
    let start = world.now;
    for (ms, alive) in [(0, 3), (4000, 4), (6000, 5), (8000, 7)] {
        world.now = start + ms;
        world.tomb_mechanics(geb, None).unwrap();
        assert_eq!(count(&world, b::SCARAB), alive, "scarabs at {ms}");
    }
}

#[test]
fn artifacts_aim_like_the_reference() {
    let attacks = |kind| crate::encounter::tomb::schedule(kind, 0, 0, false).attacks;
    let sphinx = attacks(0xd1c);
    assert_eq!(
        (sphinx[0].count, sphinx[0].interval, sphinx[0].range),
        (1, Some(2400), 16.)
    );
    assert_eq!(bearings(&sphinx[1]), [135, 225]);
    assert_eq!(projectile(&sphinx[1]), 1);
    let nile = attacks(0xd20);
    assert_eq!(nile[0].interval, Some(2400));
    assert_eq!(
        (bearings(&nile[1]), nile[1].interval),
        (vec![90, 210, 330], Some(5000))
    );
    let pyramid = attacks(0xd24);
    assert_eq!(
        (bearings(&pyramid[0]), pyramid[0].interval),
        (vec![90, 210, 330], Some(3000))
    );
    assert_eq!(b::artifact_motion(0xd22), (2., 1.6));
}

#[test]
fn rage_movers_leash_then_chase_or_back_away() {
    let (mut world, _, [nut, geb, bes]) = awakened();
    for id in [nut, geb, bes] {
        world.tomb_enter(id, RAGE).unwrap();
    }
    let home = world.entities[&geb].home;
    let near = Pos {
        x: home.x + 4.,
        y: home.y,
    };
    assert_eq!(
        world.tomb_movement(geb, Some(near)).unwrap(),
        (Motion::Retreat { distance: 9. }, xml_speed(1.8))
    );
    let far = Pos {
        x: home.x + 9.5,
        y: home.y,
    };
    assert_eq!(
        world.tomb_movement(geb, Some(far)).unwrap(),
        (Motion::Stationary, 0.)
    );
    // Beyond 7 tiles from its spawn Geb runs home at 20 t/s, but only checks every 10 s.
    let away = Pos {
        x: home.x + 7.5,
        y: home.y,
    };
    world.position_entity(geb, away).unwrap();
    assert_eq!(
        world.tomb_movement(geb, None).unwrap(),
        (Motion::Stationary, 0.),
        "checked on entry, while still home"
    );
    world.now += 10000;
    assert_eq!(
        world.tomb_movement(geb, None).unwrap(),
        (
            Motion::Protect {
                anchor: Anchor::Home,
                distance: 0.
            },
            xml_speed(4.)
        )
    );
    let follow = |cooldown| Motion::Follow {
        sight: 10.,
        stop: 2.4,
        idle: 0.,
        duration: 30000,
        cooldown,
    };
    assert_eq!(
        world.tomb_movement(nut, Some(near)).unwrap(),
        (follow(6000), xml_speed(1.3))
    );
    assert_eq!(
        world.tomb_movement(bes, Some(near)).unwrap(),
        (follow(5000), xml_speed(1.))
    );
}

#[test]
fn orbits_use_reference_radii_and_speeds() {
    let (mut world, _, [nut, geb, bes]) = awakened();
    for (id, phase, radius, speed) in [
        (nut, WAITING, 4.8, 0.6),
        (nut, IN_BETWEEN, 6., 0.8),
        (geb, ARTIFACTS_TWO, 5., 1.1),
        (bes, ORDER_ONE, 4., 0.65),
        (bes, IN_BETWEEN, 8., 0.8),
        (bes, NEXT_PHASE, 4., 1.),
    ] {
        world.tomb_enter(id, phase).unwrap();
        let orbit = world.entities[&id].orbit.unwrap();
        let [r, s] = world.entities[&id].tomb.as_ref().unwrap().variation[phase as usize];
        assert!((0.5..=1.5).contains(&r) && (0.8..=1.2).contains(&s));
        assert!((orbit.radius - radius * r).abs() < 1e-4);
        assert!((orbit.speed - xml_speed(speed * s)).abs() < 1e-4);
    }
}

#[test]
fn taunts_follow_the_reference_speakers_and_odds() {
    assert_eq!(b::wake_line(d::NUT), "ENOUGH OF YOUR VANDALISM!");
    assert_eq!(b::wake_line(d::GEB), "YOU HAVE AWAKENED US!");
    assert_eq!(b::wake_line(d::BES), "THIS WILL NOW BE YOUR TOMB!");
    assert_eq!(
        b::lines(d::BES, IMPUDENCE),
        [(
            0.5,
            "Impudence! I am an immortal, I needn't waste time on you."
        )]
    );
    assert_eq!(
        b::lines(d::GEB, IMPUDENCE),
        [(
            0.5,
            "Impudence! I am an immortal, I needn't take you seriously."
        )]
    );
    for kind in d::BOSSES {
        assert!(b::lines(kind, WAITING).iter().all(|(p, _)| *p == 0.2));
        assert_eq!(b::lines(kind, WAITING).len(), 2);
    }
    assert_eq!(
        b::lines(d::BES, RAGE),
        [(0.5, "The end of your path is here!")]
    );
    assert_eq!(
        b::lines(d::NUT, RAGE),
        [(1., "This cannot be! You shall not succeed!")]
    );
    assert_eq!(
        b::lines(d::BES, ORDER_ONE),
        [(1., "Nut, disable our foes!")]
    );
    assert!(b::lines(d::NUT, ORDER_ONE).is_empty());
    assert_eq!(
        b::remind_line(d::NUT, ORDER_ONE),
        Some("Bes, protect me at once!")
    );
    assert_eq!(
        b::remind_line(d::NUT, ORDER_TWO),
        Some("Geb, eradicate these cretins from our tomb!")
    );
    assert_eq!(
        b::remind_line(d::GEB, ORDER_ONE),
        Some("Bes, protect me at once!")
    );
    assert_eq!(
        b::remind_line(d::GEB, ORDER_TWO),
        Some("Nut, disable our foes!")
    );
    assert_eq!(b::remind_line(d::BES, ORDER_ONE), None);
    assert!(b::reminds(d::BES, ORDER_ONE) && !b::reminds(d::BES, ORDER_TWO));
}

#[test]
fn the_portal_follows_the_last_boss_by_two_seconds() {
    let (mut world, player, bosses) = awakened();
    let anchor = world.actors().find(|e| e.kind == d::ANCHOR).unwrap().id;
    for id in bosses {
        world
            .damage_enemy(player, id, 10_000_000, true, &[], None)
            .unwrap();
    }
    let death = world.now;
    assert_eq!(world.entities[&anchor].stage, Some(1));
    world.now = death + 1950;
    world.tomb_mechanics(anchor, None).unwrap();
    assert!(world.entities.contains_key(&anchor) && !world.cleared);
    world.now = death + 2000;
    world.tomb_mechanics(anchor, None).unwrap();
    assert!(!world.entities.contains_key(&anchor));
    assert!(world.cleared);
}
