use super::*;

#[test]
fn lair_generated_rooms_keep_coherent_families_and_reachable_enemies() {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let groups = crate::dungeon::undead::GROUPS;
    let mut seen = BTreeSet::new();
    for seed in [0, 1, 2, 3, 858, 12351, 54321, u64::MAX] {
        let map = crate::dungeon::undead::generate(&content, seed).unwrap();
        let mut families = BTreeMap::<u8, BTreeMap<usize, usize>>::new();
        let mut traps = BTreeMap::<u8, usize>::new();
        for cell in &map.cells {
            let Some(kind) = cell.object else { continue };
            if matches!(kind, 0xda2 | 0xda3) {
                *traps.entry(cell.region).or_default() += 1;
            }
            let Some(family) = groups.iter().position(|g| g.0.contains(&kind)) else {
                continue;
            };
            *families
                .entry(cell.region)
                .or_default()
                .entry(family)
                .or_default() += 1;
        }
        assert!(families.len() >= 30);
        for counts in families.values() {
            // One Release 7.0 group per room, with its full count.
            assert_eq!(counts.len(), 1);
            let (&family, &count) = counts.iter().next().unwrap();
            assert!((groups[family].2..=groups[family].3).contains(&count));
            seen.insert(family);
        }
        assert!(traps.values().all(|count| *count <= 2));
        let (x, y) = map.spawns[0];
        let start = y as i32 * map.width + x as i32;
        let world = World::new(content.clone(), Arc::new(map)).unwrap();
        let mut visited = BTreeSet::from([start]);
        let mut queue = vec![start];
        let point = |i| Pos {
            x: (i % world.map.width) as f32 + 0.5,
            y: (i / world.map.width) as f32 + 0.5,
        };
        let mut i = 0;
        while i < queue.len() {
            for next in [
                queue[i] - 1,
                queue[i] + 1,
                queue[i] - world.map.width,
                queue[i] + world.map.width,
            ] {
                if world.walkable(point(next)) && visited.insert(next) {
                    queue.push(next);
                }
            }
            i += 1;
        }
        assert!(
            world
                .actors()
                .filter(|e| world.content.objects[&e.kind].enemy)
                .all(|e| visited.contains(&(e.pos.y as i32 * world.map.width + e.pos.x as i32))),
            "unreachable enemy in lair seed {seed}"
        );
    }
    // Bats and spectres now hold rooms of their own.
    assert_eq!(seen.len(), groups.len());
}

#[test]
fn serialized_development_map_preserves_schema_and_private_visibility() {
    let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
    let map = Map {
        width: 8,
        height: 8,
        cells: vec![
            crate::content::Cell {
                ground: 0x18,
                object: None,
                config: String::new(),
                terrain: 0,
                region: 0
            };
            64
        ],
        spawns: vec![(4.5, 4.5)],
    };
    let mut world = World::new(content, Arc::new(map)).unwrap();
    let mut character = Character::fresh(world.content.get(0x30e).unwrap()).unwrap();
    character.account = 101;
    character.id = 1001;
    let player = world.enter(character, None).unwrap();
    let public = world
        .loot_bag(Pos { x: 2.5, y: 2.5 }, None, vec![0xa1f])
        .unwrap();
    let own = world
        .loot_bag(Pos { x: 3.5, y: 2.5 }, Some(101), vec![0xa1f])
        .unwrap();
    let other = world
        .loot_bag(Pos { x: 4.5, y: 2.5 }, Some(202), vec![0xa1f])
        .unwrap();
    for (observer, account) in [(None, -1), (Some(player), 101)] {
        let actual: serde_json::Value =
            serde_json::from_slice(&world.inspect_map(observer).unwrap()).unwrap();
        let entities: Vec<_> = world
            .entities
            .values()
            .filter(|e| e.accessible(account))
            .collect();
        assert_eq!(
            actual,
            serde_json::json!({"width":8,"height":8,"blocked":[],"entities":entities})
        );
        let ids: Vec<_> = actual["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_i64().unwrap() as i32)
            .collect();
        assert!(ids.contains(&public));
        assert_eq!(ids.contains(&own), observer.is_some());
        assert!(!ids.contains(&other));
    }
    world.entities.get_mut(&public).unwrap().pos.x = 2.3;
    let actual: serde_json::Value =
        serde_json::from_slice(&world.inspect_map(None).unwrap()).unwrap();
    let serialized = actual["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == public)
        .unwrap();
    assert_eq!(
        serialized["pos"]["x"].as_f64().unwrap() as f32,
        world.entities[&public].pos.x
    );
    assert!(world.inspect_map(Some(i32::MAX)).is_err());
}
