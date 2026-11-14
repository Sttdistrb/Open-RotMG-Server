use super::*;

fn trench() -> (World, i32, Pos) {
    let (mut w, player) = crate::world::movement_tests::fixture(0x2e, false);
    w.name = crate::dungeon::trench::NAME.into();
    let pos = w.players[&player].pos;
    (w, player, pos)
}

fn at(pos: Pos, dx: f32, dy: f32) -> Pos {
    Pos {
        x: pos.x + dx,
        y: pos.y + dy,
    }
}

/// Shots `id` fires `t` ms into its current state.
fn shots_at(w: &mut World, id: i32, target: Pos, t: u64) -> Vec<(u8, f32)> {
    let now = w.now;
    w.entities.get_mut(&id).unwrap().activated = Some(now - t);
    w.trench_shots(id, target).unwrap()
}

fn degrees(shots: &[(u8, f32)], index: u8) -> Vec<i32> {
    let mut out: Vec<i32> = shots
        .iter()
        .filter(|(i, _)| *i == index)
        .map(|(_, a)| (a.to_degrees().round() as i32).rem_euclid(360))
        .collect();
    out.sort();
    out
}

#[test]
fn thessal_alternates_trident_pairs_and_eight_swirl_rings_above_half_health() {
    let (mut w, _, pos) = trench();
    w.now = 100_000;
    let boss = w
        .spawn_entity(THESSAL, Pos { x: 16.5, y: 16.5 }, vec![])
        .unwrap();
    w.trench_mechanics(boss, Some(pos), 0).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(10));
    // One Coral Bomb Big onto the player and four to the diagonals.
    assert_eq!(w.trench_births.len(), 5);
    let first = shots_at(&mut w, boss, pos, 0);
    assert_eq!(
        degrees(&first, 2),
        vec![35, 55, 125, 145, 215, 235, 305, 325]
    );
    let second = shots_at(&mut w, boss, pos, 600);
    assert_eq!(
        degrees(&second, 2),
        vec![10, 80, 100, 170, 190, 260, 280, 350]
    );
    assert!(shots_at(&mut w, boss, pos, 50).is_empty());
    assert_eq!(degrees(&shots_at(&mut w, boss, pos, 1600), 2).len(), 8);
    assert_eq!(degrees(&shots_at(&mut w, boss, pos, 2200), 2).len(), 8);
    // Thunder 0.2 s after the 5.2 s Trident state: a ring of 8 every 2 s, one shot at 55 degrees.
    w.trench_mechanics(boss, Some(pos), 5350).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(10));
    assert!(shots_at(&mut w, boss, pos, 5300).is_empty());
    w.trench_mechanics(boss, Some(pos), 5400).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(11));
    let ring = shots_at(&mut w, boss, pos, 0);
    assert_eq!(
        degrees(&ring, 0),
        vec![10, 55, 100, 145, 190, 235, 280, 325]
    );
    assert!(shots_at(&mut w, boss, pos, 1000).is_empty());
    assert_eq!(shots_at(&mut w, boss, pos, 2000).len(), 8);
    assert!(
        shots_at(&mut w, boss, pos, 0).iter().all(|(i, _)| *i != 1),
        "no Trident"
    );
    w.trench_mechanics(boss, Some(pos), 5600).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(10));
}

#[test]
fn thessal_flashes_then_fires_yellow_wall_rings_below_half_and_speeds_up_below_a_fifth() {
    let (mut w, _, pos) = trench();
    w.now = 100_000;
    let boss = w
        .spawn_entity(THESSAL, Pos { x: 16.5, y: 16.5 }, vec![])
        .unwrap();
    w.trench_mechanics(boss, Some(pos), 0).unwrap();
    w.entities.get_mut(&boss).unwrap().hp = 34_000;
    w.trench_mechanics(boss, Some(pos), 300).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(22));
    assert_eq!(
        w.entities[&boss].condition & condition::bit(condition::INVINCIBLE),
        0,
        "she keeps taking damage through the flash"
    );
    for t in (0..2000).step_by(50) {
        assert!(shots_at(&mut w, boss, pos, t).is_empty(), "flash at {t}");
    }
    for t in [2000, 3400, 4800] {
        let wall = shots_at(&mut w, boss, pos, t);
        assert_eq!(wall.len(), 30);
        assert!(degrees(&wall, 3).contains(&55));
    }
    assert!(shots_at(&mut w, boss, pos, 2700).is_empty());
    w.trench_mechanics(boss, Some(pos), 5600).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(20));
    assert_eq!(shots_at(&mut w, boss, pos, 1000).len(), 8);
    w.trench_mechanics(boss, Some(pos), 5400).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(21));
    assert_eq!(degrees(&shots_at(&mut w, boss, pos, 1600), 0).len(), 16);
    assert!(shots_at(&mut w, boss, pos, 1200).is_empty());
    w.entities.get_mut(&boss).unwrap().hp = 13_000;
    w.trench_mechanics(boss, Some(pos), 100).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(32));
    w.trench_mechanics(boss, Some(pos), 5600).unwrap();
    w.trench_mechanics(boss, Some(pos), 5400).unwrap();
    assert_eq!(w.entities[&boss].stage, Some(31));
    assert_eq!(shots_at(&mut w, boss, pos, 1200).len(), 16);
}

#[test]
fn thessal_bomb_tosses_follow_the_part_timers_and_land_after_a_throw() {
    let (mut w, _, pos) = trench();
    w.now = 100_000;
    let boss = w
        .spawn_entity(THESSAL, Pos { x: 16.5, y: 16.5 }, vec![])
        .unwrap();
    w.trench_mechanics(boss, Some(pos), 0).unwrap();
    assert_eq!(w.trench_births.len(), 5);
    w.now += 2550;
    w.trench_mechanics(boss, Some(pos), 2550).unwrap();
    assert_eq!(w.trench_births.len(), 5, "no second toss before 2.6 s");
    w.now += 50;
    w.trench_mechanics(boss, Some(pos), 2600).unwrap();
    assert_eq!(w.trench_births.len(), 6);
    w.now = 104_100;
    w.trench_birth_step();
    let bombs: Vec<_> = w.actors().filter(|e| e.kind == BOMB).collect();
    assert!(!bombs.is_empty());
    assert!(
        bombs.iter().any(|b| b.pos.distance(pos) < 0.01),
        "a bomb lands on the player"
    );
    assert!(bombs.iter().all(|b| b.parent.is_none()));
    assert_ne!(
        bombs[0].condition & condition::bit(condition::INVINCIBLE),
        0,
        "coral bombs are invincible"
    );
}

#[test]
fn coral_bombs_split_and_burst_into_five_spikes_without_waiting_for_players() {
    let (mut w, _, pos) = trench();
    w.now = 100_000;
    let big = w.spawn_entity(BOMB, at(pos, 6., 6.), vec![]).unwrap();
    w.entities.get_mut(&big).unwrap().activated = Some(w.now);
    w.trench_mechanics(big, None, 0).unwrap();
    assert_eq!(w.trench_births.len(), 6);
    assert!(
        w.trench_births
            .iter()
            .all(|t| t.kind == SHARD && (t.position.distance(at(pos, 6., 6.)) - 1.5).abs() < 0.01)
    );
    let bullets = w.bullets.len();
    w.trench_mechanics(big, None, 750).unwrap();
    assert_eq!(w.bullets.len(), bullets);
    w.trench_mechanics(big, None, 800).unwrap();
    assert_eq!(w.bullets.len(), bullets + 5);
    assert!(w.entities[&big].expires.is_some());
    let small = w.spawn_entity(SHARD, at(pos, -6., 6.), vec![]).unwrap();
    w.trench_mechanics(small, None, 0).unwrap();
    w.trench_mechanics(small, None, 400).unwrap();
    assert_eq!(w.bullets.len(), bullets + 10);
}

#[test]
fn each_spawner_keeps_one_beast_and_replaces_it_only_on_its_21_second_beat() {
    let (mut w, _, pos) = trench();
    w.now = 100_000;
    w.spawn_entity(THESSAL, at(pos, 0., 10.), vec![]).unwrap();
    let spawner = w.spawn_entity(SPAWNER, at(pos, 6., 0.), vec![]).unwrap();
    assert_ne!(
        w.entities[&spawner].condition & condition::bit(condition::INVINCIBLE),
        0
    );
    w.trench_mechanics(spawner, None, 0).unwrap();
    let beasts = |w: &World| {
        w.actors()
            .filter(|e| e.kind == BEAST)
            .map(|e| e.id)
            .collect::<Vec<_>>()
    };
    let first = beasts(&w);
    assert_eq!(first.len(), 1);
    w.now += 10_000;
    w.trench_mechanics(spawner, None, 0).unwrap();
    assert_eq!(beasts(&w), first);
    w.remove_entity(first[0]);
    w.now += 10_000;
    w.trench_mechanics(spawner, None, 0).unwrap();
    assert!(beasts(&w).is_empty(), "no replacement before 21 s");
    w.now += 1_000;
    w.trench_mechanics(spawner, None, 0).unwrap();
    assert_eq!(beasts(&w).len(), 1);
    let thessal = w.actors().find(|e| e.kind == THESSAL).unwrap().id;
    w.remove_entity(thessal);
    w.trench_mechanics(spawner, None, 0).unwrap();
    assert!(
        w.entities[&spawner].expires.is_some(),
        "spawners decay with Thessal"
    );
}

#[test]
fn deep_sea_beasts_fire_all_four_blasts_hunt_after_thessal_and_explode_near_death() {
    let (mut w, _, pos) = trench();
    w.now = 100_000;
    let boss = w.spawn_entity(THESSAL, at(pos, 0., 12.), vec![]).unwrap();
    let beast = w.spawn_entity(BEAST, at(pos, 5., 0.), vec![]).unwrap();
    w.trench_mechanics(beast, Some(pos), 0).unwrap();
    assert_eq!(w.entities[&beast].stage, Some(0));
    // Client size 60 grows to 120 at 300 a second (`ChangeSize maxSize 120 rate 60`).
    assert_eq!(w.entities[&beast].size, 75);
    for _ in 0..4 {
        w.trench_mechanics(beast, Some(pos), 50).unwrap();
    }
    assert_eq!(w.entities[&beast].size, 120);
    let volley = shots_at(&mut w, beast, pos, 800);
    assert_eq!(
        volley.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert!(shots_at(&mut w, beast, pos, 600).is_empty());
    w.remove_entity(boss);
    w.trench_mechanics(beast, Some(pos), 100).unwrap();
    assert_eq!(w.entities[&beast].stage, Some(1));
    assert_eq!(shots_at(&mut w, beast, pos, 600).len(), 4);
    let bullets = w.bullets.len();
    w.entities.get_mut(&beast).unwrap().hp = 700;
    w.trench_mechanics(beast, Some(pos), 200).unwrap();
    assert_eq!(w.bullets.len(), bullets + 8);
    assert!(w.entities[&beast].expires.is_some());
}

fn wounded(w: &mut World, pos: Pos) -> i32 {
    let id = w.spawn_entity(WOUNDED, pos, vec![]).unwrap();
    assert_ne!(
        w.entities[&id].condition & condition::bit(condition::INVINCIBLE),
        0
    );
    w.trench_mechanics(id, Some(pos), 0).unwrap();
    w.trench_mechanics(id, Some(pos), 1200).unwrap();
    assert_eq!(w.entities[&id].stage, Some(1));
    id
}

#[test]
fn wounded_thessal_rages_with_a_six_second_suicide_attack_when_the_riddle_goes_unanswered() {
    let (mut w, player, pos) = trench();
    w.now = 100_000;
    let id = wounded(&mut w, at(pos, 2., 0.));
    w.players.get_mut(&player).unwrap().known.insert(id);
    w.trench_response(player, "He lives and reigns").unwrap();
    assert_eq!(w.entities[&id].stage, Some(1));
    w.trench_mechanics(id, Some(pos), 14_950).unwrap();
    assert_eq!(w.entities[&id].stage, Some(1));
    w.trench_mechanics(id, Some(pos), 15_000).unwrap();
    assert_eq!(w.entities[&id].stage, Some(3));
    w.trench_mechanics(id, Some(pos), 400).unwrap();
    assert_eq!(w.entities[&id].stage, Some(4));
    let opening = shots_at(&mut w, id, pos, 0);
    assert_eq!(degrees(&opening, 3).len(), 15);
    assert_eq!(degrees(&opening, 2).len(), 8);
    assert_eq!(degrees(&shots_at(&mut w, id, pos, 800), 0).len(), 15);
    w.trench_mechanics(id, Some(pos), 100).unwrap();
    assert!(!w.trench_births.is_empty(), "coral bombs during the rage");
    w.trench_mechanics(id, Some(pos), 6000).unwrap();
    assert!(w.entities[&id].expires.is_some());
    // Too late: the answer no longer helps.
    w.trench_response(player, "He lives and reigns and conquers the world")
        .unwrap();
    assert_eq!(w.entities[&id].stage, Some(4));
}

#[test]
fn the_period_answer_earns_three_coral_gifts_tossed_six_tiles_out() {
    let (mut w, player, pos) = trench();
    w.now = 100_000;
    let id = wounded(&mut w, at(pos, 2., 0.));
    w.players.get_mut(&player).unwrap().known.insert(id);
    w.trench_response(player, " he LIVES and reigns and conquers the world. ")
        .unwrap();
    assert_eq!(w.entities[&id].stage, Some(2));
    w.trench_mechanics(id, Some(pos), 800).unwrap();
    assert_eq!(w.trench_births.len(), 3);
    for toss in &w.trench_births {
        assert_eq!(toss.kind, GIFT);
        let r = toss.position.distance(at(pos, 2., 0.));
        assert!((5. ..=7.).contains(&r), "gift at {r}");
    }
    w.now += 1500;
    w.trench_birth_step();
    let gifts: Vec<_> = w.actors().filter(|e| e.kind == GIFT).collect();
    assert_eq!(gifts.len(), 3);
    assert!(gifts.iter().all(|g| g.parent.is_none()));
    w.trench_mechanics(id, Some(pos), 4400).unwrap();
    assert!(w.entities[&id].expires.is_some());
}

#[test]
fn thessal_leaves_an_air_pocket_and_rarely_her_wounded_form() {
    let (mut w, _, pos) = trench();
    let boss = w.spawn_entity(THESSAL, at(pos, 3., 3.), vec![]).unwrap();
    let defeated = w.entities[&boss].clone();
    let mut wounded = 0;
    for seed in 0..1000 {
        w.rng = rand::rngs::StdRng::seed_from_u64(seed);
        w.trench_death(&defeated).unwrap();
        wounded += w.actors().filter(|e| e.kind == WOUNDED).count();
        for id in w
            .actors()
            .filter(|e| e.kind == WOUNDED)
            .map(|e| e.id)
            .collect::<Vec<_>>()
        {
            w.remove_entity(id);
        }
    }
    assert!(
        (20..=65).contains(&wounded),
        "4 % wounded form, got {wounded}/1000"
    );
    assert!(
        w.entities
            .values()
            .any(|e| e.kind == VENT && e.pos.distance(defeated.pos) < 0.01)
    );
}

#[test]
fn breath_drains_seven_and_a_quarter_percent_a_second_and_vents_net_about_forty_three() {
    let (mut w, player, pos) = trench();
    w.players.get_mut(&player).unwrap().oxygen = 100;
    let step = |w: &mut World, ms: u64| {
        for _ in 0..ms / 100 {
            w.now += 100;
            let now = w.now;
            w.players.get_mut(&player).unwrap().last_move_at = now;
            w.trench_breath_step();
        }
    };
    w.now = 10_000;
    step(&mut w, 10_000);
    assert_eq!(w.players[&player].oxygen, 27, "100 - 72.5");
    step(&mut w, 4_000);
    assert_eq!(w.players[&player].oxygen, 0);
    let hp = w.players[&player].character.hp;
    step(&mut w, 900);
    assert_eq!(
        w.players[&player].character.hp,
        hp - 60,
        "20 HP every 0.3 s"
    );
    w.spawn_entity(VENT, pos, vec![]).unwrap();
    w.spawn_entity(VENT, pos, vec![]).unwrap();
    step(&mut w, 1_000);
    assert_eq!(w.players[&player].oxygen, 42, "vents do not stack");
    step(&mut w, 2_000);
    assert_eq!(w.players[&player].oxygen, 100);
    let hp = w.players[&player].character.hp;
    w.players.get_mut(&player).unwrap().pos.x += 1.;
    step(&mut w, 1_000);
    assert_eq!(w.players[&player].oxygen, 92);
    assert_eq!(w.players[&player].character.hp, hp);
}

#[test]
fn a_lagging_client_keeps_its_breath() {
    let (mut w, player, _) = trench();
    w.players.get_mut(&player).unwrap().oxygen = 50;
    w.now = 10_000;
    for _ in 0..50 {
        w.now += 100;
        w.trench_breath_step();
    }
    // The first second still drains; afterwards no movement has arrived and the breath holds.
    let held = w.players[&player].oxygen;
    assert!((41..=43).contains(&held), "{held}");
    w.players.get_mut(&player).unwrap().oxygen = 0;
    let hp = w.players[&player].character.hp;
    for _ in 0..20 {
        w.now += 100;
        w.trench_breath_step();
    }
    assert_eq!(w.players[&player].character.hp, hp);
}

#[test]
fn sea_mares_start_with_eight_horses_and_slurp_homes_build_up_their_slurps() {
    let (mut w, _, pos) = trench();
    w.now = 100_000;
    let mare = w.spawn_entity(SEA_MARE, at(pos, 5., 0.), vec![]).unwrap();
    w.trench_mechanics(mare, Some(pos), 0).unwrap();
    assert_eq!(w.actors().filter(|e| e.kind == SEA_HORSE).count(), 8);
    assert_eq!(w.entities[&mare].stage, Some(1));
    let fan = shots_at(&mut w, mare, pos, 600);
    assert_eq!(fan.iter().filter(|(i, _)| *i == 0).count(), 8);
    let home = w
        .spawn_entity(SLURP_HOME, at(pos, -5., 0.), vec![])
        .unwrap();
    w.trench_mechanics(home, Some(pos), 0).unwrap();
    let limit = if w.entities[&home].trench.variant == 1 {
        9
    } else {
        4
    };
    for _ in 0..20 {
        w.now += 750;
        w.trench_mechanics(home, Some(pos), 0).unwrap();
    }
    assert_eq!(w.actors().filter(|e| e.kind == SLURP).count(), limit);
    assert!(
        shots_at(&mut w, home, pos, 0).is_empty(),
        "the home itself never fires"
    );
}
