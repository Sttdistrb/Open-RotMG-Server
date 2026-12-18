use super::*;
use crate::dungeon::jungle;

fn arena(seed: u64) -> (World, i32) {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let map = jungle::generate(&content, seed).unwrap();
    let world = World::new(content, Arc::new(map)).unwrap();
    let id = world.actors().find(|e| e.kind == jungle::BOSS).unwrap().id;
    (world, id)
}

fn snakes(w: &World, coil: i32) -> usize {
    w.actors()
        .filter(|e| e.kind == jungle::SNAKE && e.quest == Some(coil))
        .count()
}

fn add_snakes(w: &mut World, coil: i32, at: Pos, count: usize) {
    for _ in 0..count {
        let id = w.spawn_entity(jungle::SNAKE, at, vec![]).unwrap();
        w.entities
            .get_mut(&id)
            .unwrap()
            .quest
            .set(Some(coil), id, &mut w.quest_ids);
    }
}

#[test]
fn boss_arena_has_dark_cobble_spears_braziers_and_diagonal_totems() {
    let content = Content::load(std::path::Path::new("data")).unwrap();
    let disc = (-5i32..=5)
        .flat_map(|dy| (-5i32..=5).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| dx * dx + dy * dy <= 20)
        .collect::<Vec<_>>();
    let mut holes = 0;
    for seed in [1, 7, 42, 2012] {
        let map = jungle::generate(&content, seed).unwrap();
        let width = map.width as i32;
        let at = |x: i32, y: i32| &map.cells[(y * width + x) as usize];
        let i = map
            .cells
            .iter()
            .position(|c| c.object == Some(jungle::BOSS))
            .unwrap() as i32;
        let (bx, by) = (i % width, i / width);
        assert_eq!(at(bx, by).ground, 0x01);
        assert!(map.cells.iter().all(|c| c.ground != 0x02));
        let cobble = disc
            .iter()
            .filter(|(dx, dy)| at(bx + dx, by + dy).ground == 0x01)
            .count();
        assert!(cobble * 10 >= disc.len() * 7 && cobble <= disc.len());
        holes += disc.len() - cobble;
        for (dx, dy) in [(-6, -6), (6, -6), (-6, 6), (6, 6)] {
            assert_eq!(at(bx + dx, by + dy).object, Some(jungle::BOSS_TOTEM));
        }
        let near = |kind: u16, lo: i32, hi: i32| {
            (-11i32..=11)
                .flat_map(|dy| (-11i32..=11).map(move |dx| (dx, dy)))
                .filter(|(dx, dy)| (lo * lo..=hi * hi).contains(&(dx * dx + dy * dy)))
                .filter(|(dx, dy)| at(bx + dx, by + dy).object == Some(kind))
                .count()
        };
        assert!(near(jungle::SPEAR, 5, 9) >= 15);
        assert_eq!(near(jungle::BRAZIER, 9, 11), 8);
        let totems = map
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| c.object == Some(jungle::TOTEM))
            .map(|(i, _)| (i as i32 % width, i as i32 / width))
            .collect::<Vec<_>>();
        assert!(!totems.is_empty());
        for (tx, ty) in totems {
            for (dx, dy) in [(-3, -3), (3, -3), (-3, 3), (3, 3)] {
                assert_eq!(at(tx + dx, ty + dy).object, Some(jungle::BRAZIER));
            }
        }
    }
    assert!(holes > 0);
}

#[tokio::test]
async fn mixcoatl_exit_opens_at_his_arena_centre_not_where_he_died() {
    let (mut w, boss) = arena(31);
    w.name = "Forbidden Jungle".into();
    w.encounter = true;
    let store = crate::store::Store::open(std::path::Path::new(":memory:"), &w.content).unwrap();
    let account = store.list("jungler".into()).await.unwrap();
    let character = store
        .create(account.id, w.content.get(crate::content::WIZARD).unwrap())
        .await
        .unwrap();
    let player = w.enter(character, None).unwrap();
    let died = w.entities[&boss].pos;
    w.players.get_mut(&player).unwrap().pos = died;
    // His last phase chases players, so his death point and his arena centre differ.
    let centre = Pos {
        x: died.x - 7.,
        y: died.y,
    };
    let contributor = w.players[&player].character.id;
    let e = w.entities.get_mut(&boss).unwrap();
    e.home = centre;
    e.damage.insert(contributor, 1);
    w.defeat_entity(boss).unwrap();
    let exit = w.clear_exit.unwrap();
    assert_eq!(w.entities[&exit].kind, 0x704);
    assert!(w.entities[&exit].pos.distance(centre) < 2.1);
    assert!(w.entities[&exit].pos.distance(died) > 4.);
}

#[test]
fn mixcoatl_fireball_phase_is_one_aimed_stream() {
    let schedule = crate::encounter::jungle::schedule(jungle::BOSS, 2, 0);
    assert_eq!(schedule.attacks.len(), 1);
    let attack = &schedule.attacks[0];
    assert!(matches!(
        attack.action,
        crate::encounter::attacks::Action::Shoot { projectile: 2, .. }
    ));
    assert_eq!(
        (attack.count, attack.interval, attack.delay),
        (1, Some(300), 0)
    );
}

#[test]
fn coil_keeps_tossing_and_hatching_past_the_old_cap_until_the_guard() {
    let (mut w, boss) = arena(5);
    let home = w.entities[&boss].home;
    w.spawn_coil_site(home).unwrap();
    let coil = w.actors().find(|e| e.kind == jungle::COIL).unwrap().id;
    // 150 live snakes: far past the old 16 slots and the 32-member encounter limit.
    add_snakes(&mut w, coil, home, 150);
    w.coil_mechanics(coil, 0).unwrap();
    w.now += 3000;
    w.coil_mechanics(coil, 3000).unwrap();
    assert_eq!(w.pending_named(coil, Some(jungle::EGG)), 1);
    w.now += 1500;
    w.named_birth_step();
    let egg = w
        .actors()
        .find(|e| e.kind == jungle::EGG && e.quest == Some(coil))
        .unwrap()
        .id;
    w.coil_mechanics(egg, 0).unwrap();
    w.now += 5000;
    w.coil_mechanics(egg, 5000).unwrap();
    assert!(!w.entities.contains_key(&egg));
    let hatched = snakes(&w, coil);
    assert!((151..=152).contains(&hatched));
    // At the performance guard the coil stops tossing.
    let missing = jungle::COIL_GUARD - 1 - hatched;
    add_snakes(&mut w, coil, home, missing);
    assert_eq!(snakes(&w, coil), jungle::COIL_GUARD - 1);
    w.now += 5000;
    w.coil_mechanics(coil, 11000).unwrap();
    assert_eq!(w.pending_named(coil, Some(jungle::EGG)), 0);
}

/// Cost of one world step with a full temple at the performance guard; run with `--ignored --nocapture`.
#[tokio::test]
#[ignore]
async fn coil_guard_step_cost() {
    let (mut w, boss) = arena(5);
    let store = crate::store::Store::open(std::path::Path::new(":memory:"), &w.content).unwrap();
    let account = store.list("jungler".into()).await.unwrap();
    let character = store
        .create(account.id, w.content.get(crate::content::WIZARD).unwrap())
        .await
        .unwrap();
    let player = w.enter(character, None).unwrap();
    let home = w.entities[&boss].home;
    w.players.get_mut(&player).unwrap().pos = home;
    w.spawn_coil_site(home).unwrap();
    let coil = w.actors().find(|e| e.kind == jungle::COIL).unwrap().id;
    let mut timings = Vec::new();
    for count in [0, jungle::COIL_GUARD - 1] {
        let missing = count - snakes(&w, coil).min(count);
        add_snakes(&mut w, coil, home, missing);
        for _ in 0..20 {
            w.step();
        }
        let started = std::time::Instant::now();
        for _ in 0..200 {
            w.step();
        }
        timings.push((snakes(&w, coil), started.elapsed().as_micros() / 200));
    }
    println!("snakes and mean world step (us): {timings:?}");
}
