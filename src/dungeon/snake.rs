use crate::content::{Cell, Content, Map};
use anyhow::{Result, ensure};
use rand::{Rng, SeedableRng, seq::SliceRandom};

pub const BOSS: u16 = 0x917;
pub const PET: u16 = 0x918;
// The guardians orbit 8 tiles out at speed 2.2, i.e. 11 tiles/s (Release 7.0 server data, early 2013; XML speed s is 5s
// tiles/s). 2012 footage agrees: 7.9-8.7 tiles out and 65-72 degrees/s (9-10 tiles/s between jabs) in
// https://www.youtube.com/watch?v=8ywHK3x9Eew (2012-08-22) t=703.6-705.2. The engine moves an orbiter speed / 1.5 tiles/s.
pub const PET_RADIUS: f32 = 8.;
pub const PET_TILES_PER_SECOND: f32 = 11.;
pub fn pet_speed() -> f32 {
    PET_TILES_PER_SECOND * 1.5
}
pub const SWARM: u16 = 0x919;
pub const GUARD: u16 = 0xe26;
pub const BUTTON: u16 = 0xe27;
pub const SPAWNER: u16 = 0xe28;
pub const DART: u16 = 0xe25;
pub const GUARD_RAGE_HP: i32 = 3300;
pub const GRATE: u16 = 0x173;
pub const PILLAR: u16 = 0x17b;
const RAGS: u16 = 0x1f9;
const DARK_TILE: u16 = 0x1f8;
pub const PYTHONS: [u16; 3] = [0x225, 0x226, 0x227];
pub const GREATER: [u16; 2] = [0x228, 0x229];
const SUB_BRANCHES: usize = 10;
const TREASURE_ENTRY_RISE: i32 = 12;
// A placed room's centre and half extents.
type Body = ((i32, i32), (i32, i32));
// Keep bounds and darts on the eleven-tile rails of this later inactive template: https://github.com/ossimc82/fabiano-swagger-of-doom/blob/6fd20aad4a7905b13f25389c68368a942a2b68cb/maps/wmap%27s/snakepit%20treasure%20test.wmap
const TREASURE_HALF_WIDTH: i32 = 5;

// Daggers 8 s, snakes 17 s, blind rings and bombs 6 s: the ring phase starts every 31 s and the snakes 13 s after it in
// https://www.youtube.com/watch?v=8ywHK3x9Eew (2012-08-22) t=577, 608, 677.5, 690.5, 708.5. Release 7.0 server data (early 2013)
// has the same 8 s and 12 + 5 s states but an 8 s ring phase, which the 2012 cycle contradicts.
pub fn phase(elapsed: u64) -> (u64, u64) {
    let cycle = elapsed / 31_000;
    let t = elapsed % 31_000;
    let (phase, age) = match t {
        0..8000 => (0, t),
        8000..25000 => (1, t - 8000),
        _ => (2, t - 25000),
    };
    (cycle * 3 + phase, age)
}

pub fn initial_condition(kind: u16) -> i32 {
    match kind {
        BOSS => crate::condition::bit(crate::condition::INVULNERABLE),
        BUTTON | SPAWNER | DART => crate::condition::bit(crate::condition::INVINCIBLE),
        _ => 0,
    }
}

// The snakes are summoned for the first 12 s of their phase; the last 5 s are a shielded "chance to clear snakes".
pub const SWARM_MS: u64 = 12_000;

// Open 1 s of every 4 s while daggering and summoning, 1.5 s of every 4 s in the ring phase, shut while the snakes are cleared
// (Release 7.0 server data, early 2013). The 2012 wiki agrees: "only vulnerable for short periods during her standby and
// dagger attack phases, and for a longer time during her blind and bomb spam phase":
// https://web.archive.org/web/20120613202714/http://forums.wildshadow.com/wiki/realm-mad-god/stheno-snake-queen
pub fn shield(elapsed: u64) -> bool {
    let (stage, age) = phase(elapsed);
    match stage % 3 {
        0 => age % 4000 >= 1000,
        1 => age >= SWARM_MS || age % 4000 >= 1000,
        _ => age % 4000 >= 1500,
    }
}

pub fn generate(content: &Content, seed: u64) -> Result<Map> {
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let mut treasure_rng = rand::rngs::StdRng::seed_from_u64(seed ^ 0x7472_6561_7375_7265);
    let mut attempts = 0;
    // Rooms are placed one at a time and a room that would crowd an earlier one tries another side or ends its branch, so
    // the two dozen rooms never need a whole-map retry; only a boxed-in spine starts again.
    let (edges, ordinary, slots, half, centers) = 'layout: loop {
        attempts += 1;
        ensure!(
            attempts <= 100,
            "Snake Pit rooms could not be separated for seed {seed}"
        );
        let directions = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        let start = rng.gen_range(6..=10);
        let mut rooms = vec![(0i32, 0i32)];
        let mut half = vec![(start, start)];
        let mut centers = vec![(0i32, 0i32)];
        let mut bodies: Vec<Body> = vec![((0, 0), (start, start))];
        let mut edges = Vec::new();
        let apart = |bodies: &[Body], center: (i32, i32), size: (i32, i32)| {
            bodies.iter().all(|&((x, y), (w, h))| {
                (x - center.0).abs() >= w + size.0 + 3 || (y - center.1).abs() >= h + size.1 + 3
            })
        };
        // Grow from `parents`; circles of radius 6-10 and necks of 3-6 tiles between room edges (Release 7.0 server data,
        // early 2013); the 2012 footage shows short links: https://www.youtube.com/watch?v=gWLn80rNsxU&t=60
        let grow = |rng: &mut rand::rngs::StdRng,
                    rooms: &mut Vec<(i32, i32)>,
                    half: &mut Vec<(i32, i32)>,
                    centers: &mut Vec<(i32, i32)>,
                    bodies: &mut Vec<Body>,
                    edges: &mut Vec<(usize, usize)>,
                    parents: &[usize],
                    size: Option<i32>| {
            let mut choices: Vec<_> = parents
                .iter()
                .flat_map(|&i| directions.map(|(dx, dy)| (i, (dx, dy))))
                .filter(|&(i, (dx, dy))| !rooms.contains(&(rooms[i].0 + dx, rooms[i].1 + dy)))
                .collect();
            choices.shuffle(rng);
            let size = size.unwrap_or_else(|| rng.gen_range(6..=10));
            let step = 1 + rng.gen_range(3..=6);
            for (parent, (dx, dy)) in choices {
                let center = (
                    centers[parent].0 + dx * (half[parent].0 + size + step),
                    centers[parent].1 + dy * (half[parent].1 + size + step),
                );
                if apart(bodies, center, (size, size)) {
                    edges.push((parent, rooms.len()));
                    rooms.push((rooms[parent].0 + dx, rooms[parent].1 + dy));
                    half.push((size, size));
                    centers.push(center);
                    bodies.push((center, (size, size)));
                    return Some(rooms.len() - 1);
                }
            }
            None
        };
        for parent in 0..6 {
            let size = (parent == 5).then_some(15);
            if grow(
                &mut rng,
                &mut rooms,
                &mut half,
                &mut centers,
                &mut bodies,
                &mut edges,
                &[parent],
                size,
            )
            .is_none()
            {
                continue 'layout;
            }
        }
        // Ten sub-branches of one or two rooms (Release 7.0 server data, early 2013); the 2012-08-22 run's minimap shows at
        // least 19 round rooms besides the start and Stheno's: https://www.youtube.com/watch?v=8ywHK3x9Eew (2012-08-22) t=847
        for _ in 0..SUB_BRANCHES {
            let mut parents: Vec<usize> = (1..rooms.len()).filter(|&i| i != 6).collect();
            for _ in 0..rng.gen_range(1..=2) {
                let Some(room) = grow(
                    &mut rng,
                    &mut rooms,
                    &mut half,
                    &mut centers,
                    &mut bodies,
                    &mut edges,
                    &parents,
                    None,
                ) else {
                    break;
                };
                parents = vec![room];
            }
        }
        let ordinary = rooms.len();
        // Each sub-branch end becomes the treasure room one time in five (one of five branch-end maps, Release 7.0 server data,
        // early 2013); 2012 runs show several in one pit: https://www.youtube.com/watch?v=G9c0cOVoVns (2012-10-14)
        let treasures = (0..SUB_BRANCHES)
            .filter(|_| treasure_rng.gen_bool(0.2))
            .count();
        let mut candidates: Vec<_> = (1..ordinary)
            .filter(|&i| i != 6)
            .flat_map(|i| [-1, 1].map(|dx| (i, dx)))
            .filter(|&(parent, dx)| {
                let pos = (rooms[parent].0 + dx, rooms[parent].1);
                rooms
                    .iter()
                    .enumerate()
                    .all(|(i, &(x, y))| i == parent || (x - pos.0).abs() + (y - pos.1).abs() > 1)
            })
            .collect();
        candidates.shuffle(&mut treasure_rng);
        let slots = candidates.len();
        for (parent, dx) in candidates {
            if rooms.len() - ordinary == treasures {
                break;
            }
            let step = 1 + rng.gen_range(3..=6);
            let center = (
                centers[parent].0 + dx * (half[parent].0 + TREASURE_HALF_WIDTH + step),
                centers[parent].1,
            );
            let body = (center.0, center.1 - TREASURE_ENTRY_RISE);
            if apart(&bodies, body, (TREASURE_HALF_WIDTH, 16)) {
                edges.push((parent, rooms.len()));
                rooms.push((rooms[parent].0 + dx, rooms[parent].1));
                half.push((TREASURE_HALF_WIDTH, 16));
                centers.push(center);
                bodies.push((body, (TREASURE_HALF_WIDTH, 16)));
            }
        }
        break (edges, ordinary, slots, half, centers);
    };
    let min_x = centers.iter().map(|p| p.0).min().unwrap();
    let min_y = centers
        .iter()
        .enumerate()
        .map(|(i, p)| {
            p.1 - if i >= ordinary {
                TREASURE_ENTRY_RISE
            } else {
                0
            }
        })
        .min()
        .unwrap();
    let centers: Vec<_> = centers
        .iter()
        .map(|(x, y)| (x - min_x + 20, y - min_y + 20))
        .collect();
    let width = centers.iter().map(|p| p.0).max().unwrap() + 21;
    let height = centers.iter().map(|p| p.1).max().unwrap() + 21;
    let mut map = Map {
        width,
        height,
        cells: vec![
            Cell {
                ground: 0xff,
                object: None,
                config: String::new(),
                terrain: 0,
                region: 0
            };
            (width * height) as usize
        ],
        spawns: vec![(centers[0].0 as f32 + 0.5, centers[0].1 as f32 + 0.5)],
    };
    // The April 2012 run shows a notched square; sizes match the pinned FSoD map: https://www.youtube.com/watch?v=gWLn80rNsxU&t=120
    let boss = |x: i32, y: i32| x.abs().max(y.abs()) <= 15 && x.abs().min(y.abs()) < 12;
    for (i, &(cx, cy)) in centers.iter().enumerate() {
        if i >= ordinary {
            treasure_room(&mut map, cx, cy);
            continue;
        }
        let radius = half[i].0;
        for y in -radius..=radius {
            for x in -radius..=radius {
                let inside = if i == 6 {
                    boss(x, y)
                } else {
                    x * x + y * y <= radius * radius
                };
                if !inside {
                    continue;
                }
                let cell = &mut map.cells[((cy + y) * width + cx + x) as usize];
                cell.ground = if i == 6
                    && [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                        .iter()
                        .any(|&(x, y)| !boss(x, y))
                {
                    0x32
                } else {
                    match rng.gen_range(0..10) {
                        0 => 0x1e,
                        1 => 0x1f,
                        _ => 0xca,
                    }
                };
            }
        }
        if i != 0 && i != 6 {
            fill_room(&mut map, &mut rng, cx, cy, radius);
        }
    }
    // Narrow bands follow the later map; the original 123.5.1 generator is unrecovered.
    // https://github.com/ossimc82/fabiano-swagger-of-doom/blob/6fd20aad4a7905b13f25389c68368a942a2b68cb/wServer/realm/worlds/maps/snakepit.wmap
    for &(a, b) in &edges {
        let ((x0, y0), (x1, y1)) = (centers[a], centers[b]);
        for y in
            y0.min(y1) - if y0 == y1 { 2 } else { 0 }..=y0.max(y1) + if y0 == y1 { 1 } else { 0 }
        {
            for x in x0.min(x1) - if x0 == x1 { 2 } else { 0 }
                ..=x0.max(x1) + if x0 == x1 { 1 } else { 0 }
            {
                let cell = &mut map.cells[(y * width + x) as usize];
                if cell.ground == 0xff {
                    cell.ground = 0x16;
                    // Hallways are 95 % destructible wall (Release 7.0 server data, early 2013).
                    cell.object = (rng.gen_range(0..20) != 0).then_some(0x172);
                }
            }
        }
    }
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let index = (y * width + x) as usize;
            if map.cells[index].ground == 0xff
                && [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                    .iter()
                    .any(|(x, y)| map.cells[(y * width + x) as usize].ground != 0xff)
            {
                // Drawn walls with lit-candle and holed alternates (Release 7.0 server data, early 2013), as in the 2012
                // screenshots: https://whyigame.wordpress.com/2012/05/31/rotmg-oops-1-snakes-in-a-pit/ (shares are estimates).
                map.cells[index].object = Some(match rng.gen_range(0..10) {
                    0 => 0x1ec,
                    1 => 0x1ee,
                    _ => 0x1ed,
                });
            }
        }
    }
    let (sx, sy) = centers[0];
    for y in -2i32..=2 {
        for x in -2i32..=2 {
            if x.abs() + y.abs() <= 2 {
                map.cells[((sy + y) * width + sx + x) as usize].ground = 0x32;
            }
        }
    }
    map.cells[(sy * width + sx) as usize].region = 1;
    map.cells[(sy * width + sx) as usize].object = Some(0x703);
    // Grey pillars on single grey plates about six tiles from the Portal of Cowardice: https://whyigame.wordpress.com/2012/05/31/rotmg-oops-1-snakes-in-a-pit/ (entrance screenshot) and https://www.youtube.com/watch?v=8ywHK3x9Eew (2012-08-22) t=0-14
    for (dx, dy) in [(-4, -4), (4, -4), (-4, 4), (4, 4)] {
        let cell = &mut map.cells[((sy + dy) * width + sx + dx) as usize];
        cell.ground = 0x32;
        cell.object = Some(PILLAR);
    }
    let (bx, by) = centers[6];
    // Reconstruct the later map's notched shoulders, rim clearance and mixed cover, not rectangular bars: https://github.com/ossimc82/fabiano-swagger-of-doom/blob/6fd20aad4a7905b13f25389c68368a942a2b68cb/wServer/realm/worlds/maps/snakepit.wmap
    for (dx, dy) in [(-10, 0), (10, 0), (0, -10), (0, 10)] {
        for along in -2i32..=2 {
            for thick in -1..=1 {
                if thick == -1 && along.abs() == 2 || thick == 1 && along == 0 {
                    continue;
                }
                let (x, y) = if dx == 0 {
                    (bx + along, by + dy + thick * dy.signum())
                } else {
                    (bx + dx + thick * dx.signum(), by + along)
                };
                map.cells[(y * width + x) as usize].ground = 0x16;
                map.cells[(y * width + x) as usize].object =
                    Some(if dx == 0 && along >= 0 { 0x172 } else { 0x170 });
            }
        }
    }
    map.cells[(by * width + bx) as usize].object = Some(BOSS);
    for cell in &map.cells {
        ensure!(
            content.grounds.contains_key(&cell.ground),
            "unknown Snake Pit ground"
        );
        if let Some(kind) = cell.object {
            content.get(kind)?;
        }
    }
    tracing::info!(
        seed,
        rooms = centers.len(),
        treasure_rooms = centers.len() - ordinary,
        attempts,
        treasure_slots = slots,
        width,
        height,
        "generated branching Snake Pit with diggable tunnels"
    );
    Ok(map)
}

// Each round room rolls two enemy slots, grates (2-4) or a python pack (5-8) or a greater-snake pack (5-8), plus floor litter
// (Release 7.0 server data, early 2013). Rooms without grates were part of 2012 runs: https://whyigame.wordpress.com/2012/05/31/rotmg-oops-1-snakes-in-a-pit/
fn fill_room(map: &mut Map, rng: &mut impl Rng, cx: i32, cy: i32, radius: i32) {
    let inner = radius - 1;
    let mut cells: Vec<(i32, i32)> = (-inner..=inner)
        .flat_map(|y| (-inner..=inner).map(move |x| (x, y)))
        .filter(|&(x, y)| x * x + y * y <= inner * inner)
        .collect();
    cells.shuffle(rng);
    let mut kinds = Vec::new();
    for (grates, pythons) in [(0.4, 0.3), (0.3, 0.4)] {
        let roll: f64 = rng.r#gen();
        if roll < grates {
            kinds.extend(std::iter::repeat_n(GRATE, rng.gen_range(2..=4)));
        } else {
            let pack: &[u16] = if roll < grates + pythons {
                &PYTHONS
            } else {
                &GREATER
            };
            for _ in 0..rng.gen_range(5..=8) {
                kinds.push(*pack.choose(rng).expect("snake pack is nonempty"));
            }
        }
    }
    kinds.extend(std::iter::repeat_n(RAGS, rng.gen_range(0..=8)));
    kinds.extend(std::iter::repeat_n(DARK_TILE, rng.gen_range(0..=3)));
    for (kind, (x, y)) in kinds.into_iter().zip(cells) {
        map.cells[((cy + y) * map.width + cx + x) as usize].object = Some(kind);
    }
}

fn treasure_room(map: &mut Map, cx: i32, cy: i32) {
    // Floor rails, a button alcove and a lower side entry are visible here; dimensions are reconstructed: https://www.youtube.com/watch?v=o90GtXTf9Mw&t=720
    let cy = cy - TREASURE_ENTRY_RISE;
    let inside = |x: i32, y: i32| {
        y.abs() <= 16
            && x.abs()
                <= match y {
                    ..=-11 | 7..=9 => 2,
                    _ => TREASURE_HALF_WIDTH,
                }
    };
    for dy in -16i32..=16 {
        for dx in -TREASURE_HALF_WIDTH..=TREASURE_HALF_WIDTH {
            if !inside(dx, dy) {
                continue;
            }
            let edge = [(dx - 1, dy), (dx + 1, dy), (dx, dy - 1), (dx, dy + 1)]
                .iter()
                .any(|&(x, y)| !inside(x, y));
            map.cells[((cy + dy) * map.width + cx + dx) as usize].ground = if edge {
                0x32
            } else if dx.abs() <= 1 && (dy + 12).abs() <= 1 {
                0xc3
            } else {
                0xca
            };
        }
    }
    map.cells[((cy - 12) * map.width + cx) as usize].object = Some(BUTTON);
    // A snake grate sits at the head of the button alcove: https://www.youtube.com/watch?v=Sm5wbpLSd2A (2012-06-13) t=33-36
    map.cells[((cy - 15) * map.width + cx) as usize].object = Some(GRATE);
    map.cells[(cy * map.width + cx) as usize].object = Some(SPAWNER);
    for dy in [-4, -2, 0, 2, 4] {
        for dx in [-TREASURE_HALF_WIDTH, TREASURE_HALF_WIDTH] {
            map.cells[((cy + dy) * map.width + cx + dx) as usize].object = Some(DART);
        }
    }
}
