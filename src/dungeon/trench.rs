use crate::{
    content::{Cell, Content, Map},
    encounter::{Motion, Profile},
};
use anyhow::{Result, bail, ensure};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};

pub const NAME: &str = "Ocean Trench";
pub const HERMIT: u16 = 0xd61;
pub const THESSAL: u16 = 0x1706;
pub const WOUNDED: u16 = 0x1704;
pub const GIFT: u16 = 0x1705;
pub const SPAWNER: u16 = 0x1701;
pub const BEAST: u16 = 0x1707;
pub const BOMB: u16 = 0x1702;
pub const SHARD: u16 = 0x1703;
pub const FISHMAN_WARRIOR: u16 = 0x1700;
pub const FISHMAN: u16 = 0x1708;
pub const SEA_HORSE: u16 = 0x1709;
pub const SEA_MARE: u16 = 0x170a;
pub const INK: u16 = 0x170b;
pub const SQUID: u16 = 0x170c;
pub const SLURP_HOME: u16 = 0x170d;
pub const SLURP: u16 = 0x170e;
pub const VENT: u16 = 0x731;
pub const FLOOR: u8 = 0x2e;
const WALL: u16 = 0x1713;
const SEAWEED: u16 = 0x1710;
const CORAL: u16 = 0x1711;
/// Deep Sea Beasts guard the four bubble spots north, east, south and west of Thessal, their spawners 12 tiles out and
/// the vents at the lobe tips 13 out: whole-map minimaps https://www.youtube.com/watch?v=WFcQwMhz9SE (2012-05-29) t=105
/// (11.7-12.9 tiles) and https://www.youtube.com/watch?v=ONyp1a7aN8s (2012-04-10) t=550 (12.4-13.4 tiles). Estimate:
/// those minimaps are zoomed out, so the distance is good to about a tile or two.
pub const BEAST_SPOT: i32 = 12;
pub const ROSTER: &[u16] = &[
    0xd61, 0xd62, 0xd63, 0xd64, 0xd65, 0x1700, 0x1701, 0x1702, 0x1703, 0x1704, 0x1705, 0x1706,
    0x1707, 0x1708, 0x1709, 0x170a, 0x170b, 0x170c, 0x170d, 0x170e,
];

pub fn initial_condition(kind: u16) -> i32 {
    // Release 7.0 server data (early 2013), xml/dungeons/oceanTrench.xml: spawners, coral bombs and the
    // wounded Thessal carry `Invincible`.
    if matches!(kind, SPAWNER | BOMB | SHARD | WOUNDED) {
        crate::condition::bit(crate::condition::INVINCIBLE)
    } else {
        0
    }
}

pub fn profile(kind: u16) -> Option<Profile> {
    ROSTER.contains(&kind).then_some(Profile {
        motion: Motion::Stationary,
        speed: 0.,
        interval: 50,
        range: 30.,
    })
}

pub fn validate(content: &Content, kind: u16) -> Result<()> {
    ensure!(ROSTER.contains(&kind), "unknown ocean encounter {kind:#x}");
    let indices: &[u8] = match kind {
        HERMIT | BEAST => &[0, 1, 2, 3],
        // Thessal and her wounded form fire Thunder Swirl, Super Trident and Yellow Wall; the Trident (1) is unused.
        THESSAL | WOUNDED => &[0, 2, 3],
        FISHMAN_WARRIOR => &[0, 1, 2],
        0xd62 | 0xd64 | FISHMAN | SEA_MARE | SQUID | SLURP => &[0, 1],
        0xd65 | SPAWNER | GIFT | SLURP_HOME => &[],
        _ => &[0],
    };
    for index in indices {
        ensure!(
            content.get(kind)?.projectiles.contains_key(index),
            "ocean encounter {kind:#x} lacks selected projectile {index}"
        );
    }
    Ok(())
}

/// The Ocean Trench is generated each run (2012 minimaps of four different runs differ while the start and boss rooms
/// repeat: https://www.youtube.com/watch?v=ONyp1a7aN8s (2012-04-10) t=550, https://www.youtube.com/watch?v=WFcQwMhz9SE
/// (2012-05-29) t=105, https://www.youtube.com/watch?v=dYnYtn3-66k (2012-06-20) and
/// https://www.youtube.com/watch?v=czYguQ9HzTc (2012-09-07, Production Build #123.5.1)). The Release 7.0 server data
/// (early 2013, data/reference/release-7.0/xml/dungeons.xml) gives the same kit: a 128 x 128 map, a main branch of the
/// start room, circle rooms and the boss room, 4 side branches of 1-2 circles, circle radius 6-13 and straight 3-wide
/// hallways 3-6 tiles long. The Wild Shadow wiki's example layout minimap (https://i.imgur.com/vTdbu.png, on
/// https://web.archive.org/web/20130508110511/https://forums.wildshadow.com/wiki/realm-mad-god/ocean-trench, "Last
/// updated: build 122.0.1") has 11 circles between the start and boss rooms and 7 side circles in 4 branches.
/// The trench lays the main branch alone, as 2012 players remember it: one chain from the start room through the
/// circles to the boss room, every hallway joining two rooms. The 2012 Wild Shadow wiki example map shows side
/// branches, and 2012 minimaps a few short hallway stubs that lead nowhere (WFcQwMhz9SE t=105, ONyp1a7aN8s t=299 and
/// t=550); neither is laid.
pub const SIZE: i32 = 128;
const PATH_CIRCLES: usize = 11;
/// Tuning: side branches of 1-2 circles off the main branch; 4 restores the Release 7.0 data and the wiki map.
const SIDE_BRANCHES: usize = 0;

/// Start room, as traced from the wiki minimap: a 17 x 17 rounded square whose 21-vent disc is the spawn (the vent
/// disc and an arch five tiles north show in czYguQ9HzTc t=6), the Portal of Cowardice at `P`, the exit on the east.
const START: [&str; 17] = [
    "     %%%%%%%%%%%    ",
    "   %%%.........%%%  ",
    "   %.............%  ",
    "  %%......P......%% ",
    "  %...............% ",
    "  %................ ",
    "  %......vvv....... ",
    "  %.....vvvvv...... ",
    "  %.....vvvvv.....% ",
    "  %.....vvvvv.....% ",
    "  %......vvv......% ",
    "  %...............% ",
    "  %...............% ",
    "  %%.............%% ",
    "   %.............%  ",
    "   %%%.........%%%  ",
    "     %%%%%%%%%%%    ",
];
/// Template origin (column, row), exit direction and the exit lane's offset across it.
const START_CENTRE: (i32, i32) = (10, 8);
const START_EXIT: Door = ((1, 0), (0, -2), 8);

/// Boss room, as traced from the wiki minimap: 33 x 33 with four lobes, four crescent rocks at the diagonals, Thessal
/// at `T`, the Deep Sea Beast spots `B` 12 tiles out on the cardinals and vents at the lobe tips 13 out (the 2012
/// minimaps put the beasts 11.7-13.4 tiles from her). The entrance hallway comes in at the top.
const BOSS: [&str; 34] = [
    "                 #...#            ",
    "               ###...#            ",
    "             ###.....#            ",
    "            ##.......##           ",
    "     ########....v....########    ",
    "    ##...........B...........##   ",
    "    #.........................#   ",
    "    #.........................#   ",
    "    #.........................#   ",
    "    #.....%%%.........%%%.....#   ",
    "    #....%%%%.........%%%%....#   ",
    "    #....%%%...........%%%....#   ",
    "   ##....%%.............%%....##  ",
    "  ##...........................## ",
    "  #.............................# ",
    " ##.............................##",
    " #...............................#",
    " #..vB...........T...........Bv..#",
    " #...............................#",
    " ##.............................##",
    "  #.............................# ",
    "  ##...........................## ",
    "   ##....%%.............%%....##  ",
    "    #....%%%...........%%%....#   ",
    "    #....%%%%.........%%%%....#   ",
    "    #.....%%%.........%%%.....#   ",
    "    #.........................#   ",
    "    #.........................#   ",
    "    #.........................#   ",
    "    ##...........B...........##   ",
    "     ########....v....########    ",
    "            ##.......##           ",
    "             ###...###            ",
    "               #####              ",
];
const BOSS_CENTRE: (i32, i32) = (17, 17);
const BOSS_ENTRY: Door = ((0, -1), (2, 0), 17);

/// A template doorway: direction, the lane's offset across it, and the distance from the template origin to the
/// doorway tile.
type Door = ((i32, i32), (i32, i32), i32);

/// Rotates a template offset by `turns` quarter turns clockwise (screen y down).
fn turn((x, y): (i32, i32), turns: u8) -> (i32, i32) {
    (0..turns).fold((x, y), |(x, y), _| (-y, x))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Start(u8),
    Circle(f32),
    Boss(u8),
}

#[derive(Clone, Copy, Debug)]
struct Room {
    x: i32,
    y: i32,
    shape: Shape,
}

impl Room {
    /// A template room's single doorway: direction, lane offset and distance from the origin to the doorway tile.
    fn door(&self) -> Option<Door> {
        match self.shape {
            Shape::Start(t) => Some((turn(START_EXIT.0, t), turn(START_EXIT.1, t), START_EXIT.2)),
            Shape::Boss(t) => Some((turn(BOSS_ENTRY.0, t), turn(BOSS_ENTRY.1, t), BOSS_ENTRY.2)),
            Shape::Circle(_) => None,
        }
    }
    fn template(&self) -> Option<(&'static [&'static str], (i32, i32), u8)> {
        match self.shape {
            Shape::Start(t) => Some((&START, START_CENTRE, t)),
            Shape::Boss(t) => Some((&BOSS, BOSS_CENTRE, t)),
            Shape::Circle(_) => None,
        }
    }
    /// Template characters at map positions.
    fn tiles(&self) -> Vec<(i32, i32, char)> {
        let Some((rows, (ox, oy), t)) = self.template() else {
            return Vec::new();
        };
        rows.iter()
            .enumerate()
            .flat_map(|(r, row)| {
                row.chars()
                    .enumerate()
                    .filter(|(_, c)| *c != ' ')
                    .map(move |(c, ch)| {
                        let (dx, dy) = turn((c as i32 - ox, r as i32 - oy), t);
                        (self.x + dx, self.y + dy, ch)
                    })
            })
            .collect()
    }
    /// Every tile the room covers: a circle's floor, or a template's floor and rock.
    fn footprint(&self) -> Vec<(i32, i32)> {
        match self.shape {
            Shape::Circle(r) => {
                let e = r.ceil() as i32;
                (self.y - e..=self.y + e)
                    .flat_map(|y| (self.x - e..=self.x + e).map(move |x| (x, y)))
                    .filter(|&(x, y)| ((x - self.x).pow(2) + (y - self.y).pow(2)) as f32 <= r * r)
                    .collect()
            }
            _ => self.tiles().into_iter().map(|(x, y, _)| (x, y)).collect(),
        }
    }
}

type Hall = (i32, i32, i32, i32);

fn rect(a: (i32, i32), b: (i32, i32)) -> Hall {
    // A 3-wide hallway centred on the line from `a` to `b`.
    if a.1 == b.1 {
        (a.0.min(b.0), a.1 - 1, a.0.max(b.0), a.1 + 1)
    } else {
        (a.0 - 1, a.1.min(b.1), a.0 + 1, a.1.max(b.1))
    }
}

fn hall_tiles(h: Hall) -> impl Iterator<Item = (i32, i32)> {
    (h.1..=h.3).flat_map(move |y| (h.0..=h.2).map(move |x| (x, y)))
}

/// Occupancy marks: 0 free, 1 hallway, 2 + room index.
const HALL: u16 = 1;

struct Layout {
    rooms: Vec<Room>,
    halls: Vec<Hall>,
    occupied: Vec<u16>,
}

impl Layout {
    fn new() -> Self {
        Self {
            rooms: Vec::new(),
            halls: Vec::new(),
            occupied: vec![0; (SIZE * SIZE) as usize],
        }
    }
    fn mark(&mut self, tiles: impl Iterator<Item = (i32, i32)>, tag: u16) {
        for (x, y) in tiles {
            self.occupied[(y * SIZE + x) as usize] = tag;
        }
    }
    /// True when every tile is inside the map and nothing but `allow` lies within `margin` tiles of it.
    fn free(&self, tiles: &[(i32, i32)], margin: i32, allow: Option<u16>) -> bool {
        tiles.iter().all(|&(x, y)| {
            x >= 3
                && y >= 3
                && x <= SIZE - 4
                && y <= SIZE - 4
                && (-margin..=margin).all(|dy| {
                    (-margin..=margin).all(|dx| {
                        let tag = self.occupied[((y + dy) * SIZE + x + dx) as usize];
                        tag == 0 || Some(tag) == allow
                    })
                })
        })
    }
    fn add_room(&mut self, room: Room) -> usize {
        self.rooms.push(room);
        let tag = self.rooms.len() as u16 + 1;
        self.mark(room.footprint().into_iter(), tag);
        self.rooms.len() - 1
    }
    fn add_hall(&mut self, hall: Hall) {
        self.halls.push(hall);
        self.mark(hall_tiles(hall), HALL);
    }
    /// The hallway's own tiles outside room `from` keep a tile clear of everything except `from`.
    fn hall_clear(&self, hall: Hall, from: usize, margin: i32) -> bool {
        let own = from as u16 + 2;
        let open: Vec<_> = hall_tiles(hall)
            .filter(|&(x, y)| {
                x < 0
                    || y < 0
                    || x >= SIZE
                    || y >= SIZE
                    || self.occupied[(y * SIZE + x) as usize] != own
            })
            .collect();
        self.free(&open, margin, Some(own))
    }
    /// Joins a new room beyond room `from` with a straight 3-wide hallway of 3-6 open tiles. `d` is the direction for a
    /// circle `from`; a template `from` always uses its own doorway. A boss room turns its entry towards `from`.
    fn grow(
        &mut self,
        rng: &mut StdRng,
        from: usize,
        d: (i32, i32),
        mut shape: Shape,
    ) -> Option<usize> {
        let a = self.rooms[from];
        let (d, lane, near) = match a.door() {
            Some((dir, offset, reach)) => (dir, (a.x + offset.0, a.y + offset.1), reach),
            None => {
                let Shape::Circle(r) = a.shape else {
                    unreachable!()
                };
                let s = shift(rng, r);
                (d, (a.x + d.1.abs() * s, a.y + d.0.abs() * s), edge(r, s))
            }
        };
        let length = rng.gen_range(3..=6);
        let (x, y) = match shape {
            Shape::Circle(r) => {
                let s = shift(rng, r);
                let along = near + length + 1 + edge(r, s);
                (
                    lane.0 + d.0 * along + d.1.abs() * s,
                    lane.1 + d.1 * along + d.0.abs() * s,
                )
            }
            Shape::Boss(_) => {
                // The boss entry faces back along the hallway.
                let turns = (0..4u8).find(|t| turn(BOSS_ENTRY.0, *t) == (-d.0, -d.1))?;
                shape = Shape::Boss(turns);
                let offset = turn(BOSS_ENTRY.1, turns);
                let along = near + length + 1 + BOSS_ENTRY.2;
                (
                    lane.0 + d.0 * along - offset.0,
                    lane.1 + d.1 * along - offset.1,
                )
            }
            Shape::Start(_) => return None,
        };
        let room = Room { x, y, shape };
        // One tile into each room so the hallway always meets floor.
        let start = (lane.0 + d.0 * (near - 1), lane.1 + d.1 * (near - 1));
        let end = (
            lane.0 + d.0 * (near + length + 2),
            lane.1 + d.1 * (near + length + 2),
        );
        let hall = rect(start, end);
        if !self.free(&room.footprint(), 2, None) || !self.hall_clear(hall, from, 1) {
            return None;
        }
        let id = self.add_room(room);
        self.add_hall(hall);
        Some(id)
    }
}

const DIRS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// A hallway lane's offset from a circle's centre, keeping three tiles of the circle on either side.
fn shift(rng: &mut StdRng, r: f32) -> i32 {
    let mouth = (r as i32 - 3).max(0);
    rng.gen_range(-mouth..=mouth)
}

/// The last floor tile of a circle of radius `r` along a lane `s` tiles off its centre.
fn edge(r: f32, s: i32) -> i32 {
    (r * r - (s * s) as f32).sqrt().floor() as i32
}

fn layout(rng: &mut StdRng) -> Result<Layout> {
    let circle = |rng: &mut StdRng| Shape::Circle(rng.gen_range(6.0f32..=13.));
    for _ in 0..400 {
        let mut l = Layout::new();
        let start = Room {
            x: rng.gen_range(16..SIZE - 16),
            y: rng.gen_range(16..SIZE - 16),
            shape: Shape::Start(rng.gen_range(0..4)),
        };
        if !l.free(&start.footprint(), 0, None) {
            continue;
        }
        let mut last = l.add_room(start);
        let mut ok = true;
        for step in 0..=PATH_CIRCLES {
            let shape = if step == PATH_CIRCLES {
                Shape::Boss(0)
            } else {
                circle(rng)
            };
            let mut dirs = DIRS;
            dirs.shuffle(rng);
            match dirs.iter().find_map(|d| l.grow(rng, last, *d, shape)) {
                Some(room) => last = room,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        // Each side branch tries a dozen circles for a free side, then may grow a second room.
        #[allow(clippy::reversed_empty_ranges, reason = "SIDE_BRANCHES is tuned to 0")]
        for _ in 0..SIDE_BRANCHES {
            let circles: Vec<usize> = (0..l.rooms.len())
                .filter(|i| matches!(l.rooms[*i].shape, Shape::Circle(_)))
                .collect();
            let rooms = rng.gen_range(1..=2);
            let mut from = None;
            for _ in 0..12 {
                let base = *circles.choose(rng).expect("path circles");
                let mut dirs = DIRS;
                dirs.shuffle(rng);
                let shape = circle(rng);
                from = dirs.iter().find_map(|d| l.grow(rng, base, *d, shape));
                if from.is_some() {
                    break;
                }
            }
            if let Some(first) = from
                && rooms == 2
            {
                let mut dirs = DIRS;
                dirs.shuffle(rng);
                let shape = circle(rng);
                let _second = dirs.iter().find_map(|d| l.grow(rng, first, *d, shape));
            }
        }
        return Ok(l);
    }
    bail!("Ocean Trench layout found no room for its main branch")
}

/// Release 7.0 room table: two enemy groups per circle room; every 2012 room seen held two kinds (czYguQ9HzTc t=34-58,
/// t=135-141; WFcQwMhz9SE t=10-28).
fn enemy_group(rng: &mut StdRng, second: bool) -> Option<(u16, usize)> {
    let roll: f64 = rng.gen_range(0. ..1.);
    let table: [(f64, u16, usize, usize); 6] = [
        (0.15, SLURP_HOME, 1, 1),
        (
            0.15,
            SQUID,
            if second { 1 } else { 2 },
            if second { 3 } else { 2 },
        ),
        (0.15, SEA_MARE, 1, 2),
        (0.15, SEA_HORSE, 3, 13),
        (0.15, FISHMAN, 3, 6),
        (0.2, FISHMAN_WARRIOR, 1, 2),
    ];
    let mut edge = 0.;
    for (p, kind, min, max) in table {
        edge += p;
        if roll < edge {
            return Some((kind, rng.gen_range(min..=max)));
        }
    }
    None
}

pub fn generate(content: &Content, seed: u64) -> Result<Map> {
    let mut rng = StdRng::seed_from_u64(seed);
    let l = layout(&mut rng)?;
    let mut map = Map {
        width: SIZE,
        height: SIZE,
        cells: vec![
            Cell {
                ground: 0xff,
                object: None,
                config: String::new(),
                terrain: 0,
                region: 0
            };
            (SIZE * SIZE) as usize
        ],
        spawns: Vec::new(),
    };
    let index = |x: i32, y: i32| (y * SIZE + x) as usize;
    for room in &l.rooms {
        if let Shape::Circle(r) = room.shape {
            let e = r.ceil() as i32;
            for y in room.y - e..=room.y + e {
                for x in room.x - e..=room.x + e {
                    if ((x - room.x).pow(2) + (y - room.y).pow(2)) as f32 <= r * r {
                        map.cells[index(x, y)].ground = FLOOR;
                    }
                }
            }
        }
    }
    for h in &l.halls {
        for y in h.1..=h.3 {
            for x in h.0..=h.2 {
                map.cells[index(x, y)].ground = FLOOR;
            }
        }
    }
    for room in &l.rooms {
        for (x, y, ch) in room.tiles() {
            if ch == '#' || ch == '%' {
                // Template rocks stay void; the wall pass below rings them like any other edge.
                map.cells[index(x, y)].ground = 0xff;
                continue;
            }
            map.cells[index(x, y)].ground = FLOOR;
            match ch {
                'v' => map.cells[index(x, y)].object = Some(VENT),
                'B' => map.cells[index(x, y)].object = Some(SPAWNER),
                'T' => map.cells[index(x, y)].object = Some(THESSAL),
                'P' => map.cells[index(x, y)].object = Some(0x703),
                _ => {}
            }
            if matches!(room.shape, Shape::Start(_)) && ch == 'v' {
                map.spawns.push((x as f32 + 0.5, y as f32 + 0.5));
                map.cells[index(x, y)].region = 1;
            }
        }
    }
    // Circle rooms never overlap the templates, so their contents only need free floor.
    let free = |map: &Map, x: i32, y: i32| {
        map.cells[index(x, y)].ground == FLOOR && map.cells[index(x, y)].object.is_none()
    };
    for room in &l.rooms {
        let Shape::Circle(r) = room.shape else {
            continue;
        };
        let inner = |x: i32, y: i32, margin: f32| {
            (((x - room.x).pow(2) + (y - room.y).pow(2)) as f32) <= (r - margin).max(1.).powi(2)
        };
        let e = r.ceil() as i32;
        let mut spots: Vec<(i32, i32)> = (room.y - e..=room.y + e)
            .flat_map(|y| (room.x - e..=room.x + e).map(move |x| (x, y)))
            .filter(|&(x, y)| inner(x, y, 1.))
            .collect();
        spots.shuffle(&mut rng);
        let put = |map: &mut Map, spots: &[(i32, i32)], kind: u16| {
            if let Some(&(x, y)) = spots.iter().find(|&&(x, y)| free(map, x, y)) {
                map.cells[index(x, y)].object = Some(kind);
            }
        };
        // 1-3 vents at random spots and none in hallways, 3-9 Coral and 1-4 Seaweed, no OceanRock (Release 7.0; no
        // grey rock shows in 2012 footage). Players asked for the bubbles to be marked on the map because they were hard
        // to find (forum thread "Build 123 is live!", comment of 2012-04-23,
        // https://web.archive.org/web/20120425/http://forums.wildshadow.com/node/80502).
        for _ in 0..rng.gen_range(1..=3) {
            spots.shuffle(&mut rng);
            put(&mut map, &spots, VENT);
        }
        for _ in 0..rng.gen_range(3..=9) {
            spots.shuffle(&mut rng);
            put(&mut map, &spots, CORAL);
        }
        for _ in 0..rng.gen_range(1..=4) {
            spots.shuffle(&mut rng);
            put(&mut map, &spots, SEAWEED);
        }
        for second in [false, true] {
            let Some((kind, count)) = enemy_group(&mut rng, second) else {
                continue;
            };
            // A loose pack around one spot (estimate: within 3 tiles).
            let centre = *spots
                .iter()
                .find(|&&(x, y)| inner(x, y, 3.))
                .unwrap_or(&(room.x, room.y));
            let mut pack: Vec<(i32, i32)> = spots
                .iter()
                .copied()
                .filter(|&(x, y)| {
                    (x - centre.0).pow(2) + (y - centre.1).pow(2) <= 9 && inner(x, y, 2.)
                })
                .collect();
            pack.shuffle(&mut rng);
            for _ in 0..count {
                put(&mut map, &pack, kind);
            }
        }
    }
    // The start and boss rooms carry the same scattered decor as the circle rooms: at least 7 Coral and 3 Seaweed
    // around the spawn disc (https://www.youtube.com/watch?v=czYguQ9HzTc (2012-09-07) t=6) and Coral and Seaweed
    // across Thessal's room (https://www.youtube.com/watch?v=b_h-_GRqNRk (2012-07-14) t=14.6, t=85).
    for room in l
        .rooms
        .iter()
        .filter(|r| !matches!(r.shape, Shape::Circle(_)))
    {
        let mut spots: Vec<(i32, i32)> = room
            .tiles()
            .into_iter()
            .filter(|&(x, y, ch)| ch == '.' && free(&map, x, y))
            .map(|(x, y, _)| (x, y))
            .collect();
        for (kind, count) in [
            (CORAL, rng.gen_range(3..=9)),
            (SEAWEED, rng.gen_range(1..=4)),
        ] {
            for _ in 0..count {
                spots.shuffle(&mut rng);
                if let Some(&(x, y)) = spots.iter().find(|&&(x, y)| free(&map, x, y)) {
                    map.cells[index(x, y)].object = Some(kind);
                }
            }
        }
    }
    for y in 1..SIZE - 1 {
        for x in 1..SIZE - 1 {
            if map.cells[index(x, y)].ground == 0xff
                && (-1..=1)
                    .any(|dy| (-1..=1).any(|dx| map.cells[index(x + dx, y + dy)].ground == FLOOR))
            {
                map.cells[index(x, y)].object = Some(WALL);
            }
        }
    }
    let boss = l
        .rooms
        .iter()
        .find(|r| matches!(r.shape, Shape::Boss(_)))
        .expect("layout ends in the boss room");
    for (x, y, ch) in boss.tiles() {
        ensure!(
            ch != 'B' || (x - boss.x).abs() + (y - boss.y).abs() == BEAST_SPOT,
            "Deep Sea Beast spot off its bubble spot"
        );
    }
    ensure!(
        map.spawns.len() == 21,
        "Ocean Trench start room lacks its vent disc"
    );
    for c in &map.cells {
        ensure!(
            content.grounds.contains_key(&c.ground),
            "unknown Ocean Trench ground"
        );
        if let Some(kind) = c.object {
            content.get(kind)?;
        }
    }
    tracing::info!(
        seed,
        rooms = l.rooms.len(),
        halls = l.halls.len(),
        "generated Ocean Trench layout"
    );
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn reachable(map: &Map, from: (f32, f32)) -> Vec<bool> {
        let mut seen = vec![false; map.cells.len()];
        let start = (from.1 as i32 * SIZE + from.0 as i32) as usize;
        let mut queue = VecDeque::from([start]);
        seen[start] = true;
        while let Some(i) = queue.pop_front() {
            let (x, y) = (i as i32 % SIZE, i as i32 / SIZE);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = ((y + dy) * SIZE + x + dx) as usize;
                if !seen[n] && map.cells[n].ground == FLOOR {
                    seen[n] = true;
                    queue.push_back(n);
                }
            }
        }
        seen
    }

    #[test]
    fn trench_is_a_connected_map_from_the_vent_disc_to_thessal() {
        let content = Content::load(std::path::Path::new("data")).unwrap();
        for seed in (0..48).chain([12351, u64::MAX]) {
            let map = generate(&content, seed).unwrap();
            assert_eq!((map.width, map.height), (128, 128));
            assert_eq!(map.spawns.len(), 21, "seed {seed}: spawn disc");
            let seen = reachable(&map, map.spawns[0]);
            let floor = map.cells.iter().filter(|c| c.ground == FLOOR).count();
            assert_eq!(
                seen.iter().filter(|s| **s).count(),
                floor,
                "seed {seed}: unreachable floor"
            );
            let count = |kind: u16| map.cells.iter().filter(|c| c.object == Some(kind)).count();
            assert_eq!(count(THESSAL), 1, "seed {seed}");
            assert_eq!(count(SPAWNER), 4, "seed {seed}");
            assert_eq!(count(0x703), 1, "seed {seed}");
            let thessal = map
                .cells
                .iter()
                .position(|c| c.object == Some(THESSAL))
                .unwrap() as i32;
            let (tx, ty) = (thessal % SIZE, thessal / SIZE);
            for (dx, dy) in DIRS {
                let spot = |d: i32| ((ty + dy * d) * SIZE + tx + dx * d) as usize;
                assert_eq!(
                    map.cells[spot(BEAST_SPOT)].object,
                    Some(SPAWNER),
                    "seed {seed}"
                );
                assert_eq!(
                    map.cells[spot(BEAST_SPOT + 1)].object,
                    Some(VENT),
                    "seed {seed}"
                );
            }
            // 21 at the start, 4 at the boss lobe tips, 1-3 in each of the 11 circles.
            assert!(
                count(VENT) >= 21 + 4 + 11,
                "seed {seed}: {} vents",
                count(VENT)
            );
            for (i, c) in map.cells.iter().enumerate() {
                if c.object.is_some_and(|k| k != WALL) {
                    assert_eq!(
                        c.ground, FLOOR,
                        "seed {seed}: object {:?} off the floor at {i}",
                        c.object
                    );
                }
                if c.ground == FLOOR {
                    let (x, y) = (i as i32 % SIZE, i as i32 / SIZE);
                    assert!(
                        x > 1 && y > 1 && x < SIZE - 2 && y < SIZE - 2,
                        "seed {seed}"
                    );
                }
            }
            assert_eq!(count(0x170f), 0, "seed {seed}: no OceanRock");
            for kind in [
                FISHMAN_WARRIOR,
                FISHMAN,
                SEA_MARE,
                SEA_HORSE,
                SQUID,
                SLURP_HOME,
            ] {
                for (i, c) in map.cells.iter().enumerate() {
                    if c.object == Some(kind) {
                        let (x, y) = (i as i32 % SIZE, i as i32 / SIZE);
                        assert!(
                            map.spawns
                                .iter()
                                .all(|s| (x - s.0 as i32).abs() > 9 || (y - s.1 as i32).abs() > 9),
                            "seed {seed}: enemy in the start room"
                        );
                        assert!(
                            (x - tx).pow(2) + (y - ty).pow(2) > 17 * 17,
                            "seed {seed}: room enemy in Thessal's hall"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn trench_is_one_chain_of_eleven_circles_from_start_to_boss_with_no_dead_end_hallways() {
        let content = Content::load(std::path::Path::new("data")).unwrap();
        for seed in (0..256).chain([12351, u64::MAX]) {
            // `generate` lays out its rooms from the same seeded stream first.
            let l = layout(&mut StdRng::seed_from_u64(seed)).unwrap();
            let map = generate(&content, seed).unwrap();
            let shapes: Vec<Shape> = l.rooms.iter().map(|r| r.shape).collect();
            assert_eq!(shapes.len(), PATH_CIRCLES + 2, "seed {seed}: room count");
            assert!(matches!(shapes[0], Shape::Start(_)), "seed {seed}");
            assert!(
                matches!(shapes[PATH_CIRCLES + 1], Shape::Boss(_)),
                "seed {seed}"
            );
            for s in &shapes[1..=PATH_CIRCLES] {
                assert!(
                    matches!(s, Shape::Circle(r) if (6. ..=13.).contains(r)),
                    "seed {seed}: {s:?}"
                );
            }
            assert_eq!(l.halls.len(), l.rooms.len() - 1, "seed {seed}: hallways");
            for h in &l.halls {
                assert_eq!(
                    (h.2 - h.0 + 1).min(h.3 - h.1 + 1),
                    3,
                    "seed {seed}: hall {h:?}"
                );
            }
            let seen = reachable(&map, map.spawns[0]);
            assert!(
                map.cells
                    .iter()
                    .zip(&seen)
                    .all(|(c, s)| *s || c.ground != FLOOR),
                "seed {seed}: unreachable floor"
            );
            // Floor in a room's footprint is that room's; the rest of the rendered floor is hallway.
            let at = |x: i32, y: i32| (y * SIZE + x) as usize;
            let mut owner = vec![None; map.cells.len()];
            for (i, room) in l.rooms.iter().enumerate() {
                for (x, y) in room.footprint() {
                    if map.cells[at(x, y)].ground == FLOOR {
                        owner[at(x, y)] = Some(i);
                    }
                }
            }
            let hall =
                |x: i32, y: i32| map.cells[at(x, y)].ground == FLOOR && owner[at(x, y)].is_none();
            // The room reached walking straight along hallway from (x, y), or None where it ends in a wall.
            let lane = |(mut x, mut y): (i32, i32), (dx, dy): (i32, i32)| {
                while hall(x, y) {
                    (x, y) = (x + dx, y + dy);
                }
                owner[at(x, y)]
            };
            let mut links = vec![Vec::new(); l.rooms.len()];
            let mut done = vec![false; map.cells.len()];
            for y in 0..SIZE {
                for x in 0..SIZE {
                    if let Some(r) = owner[at(x, y)] {
                        for (dx, dy) in DIRS {
                            assert!(
                                owner[at(x + dx, y + dy)].is_none_or(|o| o == r),
                                "seed {seed}: rooms {r} and {:?} touch at ({x}, {y})",
                                owner[at(x + dx, y + dy)]
                            );
                        }
                    }
                    if done[at(x, y)] || !hall(x, y) {
                        continue;
                    }
                    // Flood one hallway: each of its tiles runs straight between two different rooms, and it touches
                    // exactly those two.
                    done[at(x, y)] = true;
                    let (mut todo, mut ends) = (vec![(x, y)], Vec::new());
                    while let Some(t) = todo.pop() {
                        assert!(
                            [(1, 0), (0, 1)].into_iter().any(|(dx, dy)| matches!(
                                (lane(t, (dx, dy)), lane(t, (-dx, -dy))),
                                (Some(a), Some(b)) if a != b
                            )),
                            "seed {seed}: dead-end hallway tile {t:?}"
                        );
                        for (dx, dy) in DIRS {
                            let n = (t.0 + dx, t.1 + dy);
                            if let Some(r) = owner[at(n.0, n.1)] {
                                ends.push(r);
                            } else if hall(n.0, n.1) && !done[at(n.0, n.1)] {
                                done[at(n.0, n.1)] = true;
                                todo.push(n);
                            }
                        }
                    }
                    ends.sort();
                    ends.dedup();
                    assert_eq!(
                        ends.len(),
                        2,
                        "seed {seed}: hallway at ({x}, {y}) joins {ends:?}"
                    );
                    links[ends[0]].push(ends[1]);
                    links[ends[1]].push(ends[0]);
                }
            }
            for (i, s) in shapes.iter().enumerate() {
                let degree = if matches!(s, Shape::Circle(_)) { 2 } else { 1 };
                assert_eq!(
                    links[i].len(),
                    degree,
                    "seed {seed}: room {i} {s:?} links {:?}",
                    links[i]
                );
            }
            // With those degrees, the one path out of the start room must pass every room and end at Thessal.
            let mut path = vec![0];
            while let Some(&next) = links[*path.last().unwrap()]
                .iter()
                .find(|r| !path.contains(r))
            {
                path.push(next);
            }
            assert_eq!(path.len(), l.rooms.len(), "seed {seed}: path {path:?}");
            assert!(
                matches!(shapes[*path.last().unwrap()], Shape::Boss(_)),
                "seed {seed}"
            );
        }
    }

    #[test]
    fn templates_rotate_without_losing_tiles() {
        for t in 0..4 {
            for (rows, centre, n) in [(&START[..], START_CENTRE, 21), (&BOSS[..], BOSS_CENTRE, 4)] {
                let room = Room {
                    x: 64,
                    y: 64,
                    shape: if n == 21 {
                        Shape::Start(t)
                    } else {
                        Shape::Boss(t)
                    },
                };
                let tiles = room.tiles();
                let count = rows
                    .iter()
                    .map(|r| r.chars().filter(|c| *c != ' ').count())
                    .sum::<usize>();
                assert_eq!(tiles.len(), count);
                assert_eq!(tiles.iter().filter(|(_, _, c)| *c == 'v').count(), n);
                let origin = rows[centre.1 as usize]
                    .chars()
                    .nth(centre.0 as usize)
                    .unwrap();
                assert!(tiles.contains(&(64, 64, origin)));
            }
        }
    }
}
