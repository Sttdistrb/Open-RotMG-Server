use super::*;
use crate::{
    condition,
    dungeon::spider::{self, ATTACK_MS, BOSS, xml_speed},
    encounter::{Anchor, Motion},
};

/// A generated Spider Den with one invincible player `distance` tiles east of Arachna.
fn den(distance: f32) -> (World, i32, i32) {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let map = spider::generate(&content, 7).unwrap();
    let mut w = World::new(content, Arc::new(map)).unwrap();
    w.name = "Spider Den".into();
    w.encounter = true;
    let boss = w.actors().find(|e| e.kind == BOSS).unwrap().id;
    let (fixture, id) = super::movement_tests::fixture(0x18, false);
    let player = w
        .enter(fixture.players[&id].character.clone(), None)
        .unwrap();
    let home = w.entities[&boss].pos;
    let p = w.players.get_mut(&player).unwrap();
    p.pos = Pos {
        x: home.x + distance,
        y: home.y,
    };
    p.statuses.insert(condition::INVINCIBLE, (0, u64::MAX));
    (w, boss, player)
}
fn shielded(w: &World, boss: i32) -> bool {
    w.entities[&boss].condition & condition::bit(condition::INVULNERABLE) != 0
}

#[test]
fn arachna_wakes_within_eleven_tiles_or_on_her_first_hit() {
    // Dormant she takes damage (she was invulnerable from spawn before) and ignores a player 11.5 tiles away.
    let (mut w, boss, player) = den(11.5);
    for _ in 0..40 {
        w.step();
    }
    assert_eq!(w.entities[&boss].stage, None);
    assert!(!shielded(&w, boss));
    // Within 11 tiles (10 before) she tosses her web and is shielded until the attack phase.
    w.players.get_mut(&player).unwrap().pos.x -= 0.6;
    w.step();
    assert_eq!(w.entities[&boss].stage, Some(0));
    assert!(shielded(&w, boss));
    for _ in 0..ATTACK_MS / 50 {
        w.step();
    }
    assert_eq!(w.entities[&boss].stage, Some(2));
    assert!(!shielded(&w, boss));
    // From 15 tiles a first hit wakes her (only proximity did before).
    let (mut w, boss, _) = den(15.);
    for _ in 0..40 {
        w.step();
    }
    assert_eq!(w.entities[&boss].stage, None);
    w.entities.get_mut(&boss).unwrap().hp -= 1;
    w.step();
    assert_eq!(w.entities[&boss].stage, Some(0));
}

#[test]
fn arachna_backs_away_within_seven_tiles_and_is_leashed_on_a_three_second_poll() {
    let (mut w, boss, _) = den(30.);
    let home = w.entities[&boss].home;
    let east = |d: f32| {
        Some(Pos {
            x: home.x + d,
            y: home.y,
        })
    };
    w.now = 10_000;
    // Still while she sets her web.
    assert_eq!(
        w.spider_movement(boss, east(3.), ATTACK_MS - 50),
        (Motion::Stationary, 0.)
    );
    // Then she backs away from the nearest player within 7 tiles at 4.5 tiles/s and otherwise wanders at 5.5 (WanderHome 10 before).
    assert_eq!(
        w.spider_movement(boss, east(7.), ATTACK_MS),
        (Motion::Retreat { distance: 7. }, xml_speed(0.9))
    );
    let wander = (Motion::Wander, 5.5 * 1.5);
    assert_eq!(w.spider_movement(boss, east(7.1), ATTACK_MS), wander);
    // The leash looks every 3 s: 8 tiles out she keeps wandering until the next poll, then walks home at 5 tiles/s until back inside 7.
    let leash = (
        Motion::Protect {
            anchor: Anchor::Home,
            distance: 7.,
        },
        xml_speed(1.),
    );
    w.entities.get_mut(&boss).unwrap().pos.y = home.y + 8.;
    w.now = 12_950;
    assert_eq!(w.spider_movement(boss, None, ATTACK_MS), wander);
    w.now = 13_000;
    assert_eq!(w.spider_movement(boss, None, ATTACK_MS), leash);
    w.now = 13_500;
    assert_eq!(w.spider_movement(boss, east(1.), ATTACK_MS), leash);
    w.entities.get_mut(&boss).unwrap().pos.y = home.y + 6.9;
    assert_eq!(w.spider_movement(boss, None, ATTACK_MS), wander);
    w.entities.get_mut(&boss).unwrap().pos.y = home.y + 8.;
    w.now = 16_450;
    assert_eq!(w.spider_movement(boss, None, ATTACK_MS), wander);
    w.now = 16_500;
    assert_eq!(w.spider_movement(boss, None, ATTACK_MS), leash);
}

#[test]
fn arachna_fires_one_bucket_volley_per_server_tick() {
    // A player at her side stays in range and sight while she backs off and the leash pulls her back.
    let (mut w, boss, _) = den(0.);
    let mut volleys = vec![];
    let start = loop {
        w.step();
        if w.entities[&boss].stage == Some(0) {
            break w.now;
        }
    };
    while w.now < start + ATTACK_MS + 30_000 {
        w.step();
        let shots: Vec<_> = (w.bullets.iter())
            .filter(|b| b.owner == boss && b.born == w.now)
            .collect();
        if !shots.is_empty() {
            volleys.push((w.now - start - ATTACK_MS, shots.len(), shots[0].spec.speed));
        }
    }
    // Silent until 3 s after the toss, then at most one entry per 200 ms tick: an aimed Green Magic (speed 5.6) from entry, 0.8 or
    // 1.0 s apart; a Green Blob (speed 4) 1.8 or 2.0 s apart; a ring of 12 every 3.8 s. Before, the three timers ran independently:
    // Green Magic every 0.75 s, blobs every 1.5 s and rings every 3.2 s, sometimes on the same tick.
    let at = |count: usize, speed: f32| -> Vec<u64> {
        (volleys.iter())
            .filter(|v| v.1 == count && v.2 == speed)
            .map(|v| v.0)
            .collect()
    };
    let (magic, blob, ring) = (at(1, 56.), at(1, 40.), at(12, 56.));
    assert_eq!(magic.len() + blob.len() + ring.len(), volleys.len());
    assert!(volleys.iter().all(|v| v.0 % 200 == 0));
    let gaps = |t: &[u64]| -> Vec<u64> { t.windows(2).map(|w| w[1] - w[0]).collect() };
    assert_eq!((magic[0], blob[0], ring[0]), (0, 1400, 200));
    assert!(
        gaps(&magic).iter().all(|g| [800, 1000].contains(g)),
        "{magic:?}"
    );
    assert!(
        gaps(&blob).iter().all(|g| [1800, 2000].contains(g)),
        "{blob:?}"
    );
    assert!(gaps(&ring).iter().all(|&g| g == 3800), "{ring:?}");
}

#[test]
fn arachna_wanders_beyond_the_old_two_tile_tether() {
    // Nothing but StayCloseToSpawn's 3 s poll holds her near the web; dungeon Wander keeps others within 2 tiles of home.
    let (mut w, boss, _) = den(10.);
    let mut farthest = 0f32;
    for _ in 0..600 {
        w.step();
        let e = &w.entities[&boss];
        farthest = farthest.max(e.pos.distance(e.home));
    }
    assert_eq!(w.entities[&boss].stage, Some(2));
    assert!(farthest > 2.5, "{farthest}");
}
