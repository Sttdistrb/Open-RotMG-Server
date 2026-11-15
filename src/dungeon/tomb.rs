use crate::{
    content::{Cell, Content, Map},
    encounter::{Motion, Profile},
};
use anyhow::{Result, ensure};
use rand::{Rng, SeedableRng, seq::SliceRandom};
use std::f32::consts::TAU;

pub const PORTAL: u16 = 0x72c;
pub const SPHINX: u16 = 0xd54;
pub const NUT: u16 = 0xd26;
pub const GEB: u16 = 0xd27;
pub const BES: u16 = 0xd28;
pub const BOSSES: [u16; 3] = [NUT, GEB, BES];
pub const STATUES: [u16; 3] = [0xd3d, 0xd3e, 0xd3f];
pub const ANCHOR: u16 = 0xd25;
pub const SARCOPHAGUS: u16 = 0xd29;
pub const TREASURE: u16 = 0xd2c;
pub const SWITCH: u16 = 0xd37;
pub const TRAP: u16 = 0xd38;
pub const DISABLED_TRAP: u16 = 0xd39;
pub const EXIT: u16 = 0xd40;
pub const QUICKSAND: u8 = 0xbf;
pub const MISSING_TILE: u8 = 0xe3;
pub const WALL: u16 = 0x1dd;

pub fn immortal(kind: u16) -> bool {
    matches!(kind, ANCHOR | 0xd31..=0xd39 | 0xd3d..=0xd3f)
}

pub fn initial_condition(kind: u16) -> i32 {
    if matches!(kind, ANCHOR | SWITCH | TRAP | 0xd3d..=0xd3f) {
        crate::condition::bit(crate::condition::INVULNERABLE)
    } else if BOSSES.contains(&kind) {
        crate::condition::bit(crate::condition::ARMORED)
    } else {
        0
    }
}

pub fn contains(kind: u16) -> bool {
    (0xd10..=0xd3f).contains(&kind)
}

pub fn profile(kind: u16) -> Option<Profile> {
    contains(kind).then_some(Profile {
        motion: Motion::Stationary,
        speed: 0.,
        interval: 50,
        range: 30.,
    })
}

pub fn validate(content: &Content, kind: u16) -> Result<()> {
    ensure!(contains(kind), "unknown Tomb actor {kind:#x}");
    let count = match kind {
        NUT => 9,
        GEB => 6,
        BES => 5,
        0xd11 | 0xd13 | 0xd15 | 0xd3c => 4,
        0xd3a => 3,
        0xd1a | 0xd1b | 0xd1c..=0xd1e | 0xd2a | 0xd2b | 0xd3b => 2,
        ANCHOR | TREASURE | 0xd2d..=0xd30 | SWITCH..=0xd3f => 0,
        _ => 1,
    };
    for index in 0..count {
        ensure!(
            content.get(kind)?.projectiles.contains_key(&index),
            "Tomb actor {kind:#x} lacks selected projectile {index}"
        );
    }
    Ok(())
}

// The Release 7.0 dungeon definition (data/reference/release-7.0/xml/dungeons.xml, "Tomb of the Ancients"): a 256-tile map;
// the start room is the boss arena; a main branch of 7 rooms ends in a 28-32 tile sarcophagus room; 4 sub-branches of
// 3-5 rooms end in a 12-radius Gold Tile treasure circle (15 %) or a 24-28 tile Missing Tile sarcophagus room (85 %);
// rooms are 20-28 tile rectangles joined by 2-wide, 10-long Sandstone halls. Five event rooms per Tomb match the
// May 2012 wiki: https://web.archive.org/web/20120516152646id_/http://forums.wildshadow.com/wiki/realm-mad-god/tomb-ancients
pub const SIZE: i32 = 256;
const MAIN_BRANCH: usize = 7;
const SUB_BRANCHES: usize = 4;
const HALL: i32 = 10;
const TREASURE_RADIUS: i32 = 12;
const TREASURE_CHANCE: f64 = 0.15;
/// Half-width of the boss arena floor (37×37 inside its walls in 2012 minimaps); the original
/// `tombOfTheAncientsBoss.jm` is not public: https://archive.org/details/youtube-Igu8lFDRHg0 t=1244, t=1980.
const ARENA: i32 = 18;
const SANDSTONE: u8 = 0xe0;
const CRACKED: u8 = 0xe1;
const SAND_COVERED: u8 = 0xe2;
const GOLD: u8 = 0xe4;
/// Quicksand streaks (see `generate`): their share of the floor, the spacing of the cell grid whose borders they
/// follow, and the warp and edge jitter of those borders, in tiles. Estimates fitted to 2012 footage.
const STREAK_SHARE: f64 = 0.10;
const STREAK_CELL: f32 = 56.;
const STREAK_WARP: f32 = 5.;
const STREAK_RAGGED: f32 = 1.5;
/// A streak may reach at most half of a 10-tile hall, never all of it (owner rule). 2012 halls show 2-5 sinking tiles
/// where a room's streak meets the hall: https://archive.org/details/youtube-Igu8lFDRHg0 t=112, 203, 721, 779.
const HALL_STREAK: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Start,
    Default,
    End,
    Objective,
    Treasure,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}
impl Rect {
    fn sized(x0: i32, y0: i32, w: i32, h: i32) -> Self {
        Self {
            x0,
            y0,
            x1: x0 + w - 1,
            y1: y0 + h - 1,
        }
    }
    pub fn center(&self) -> (i32, i32) {
        ((self.x0 + self.x1) / 2, (self.y0 + self.y1) / 2)
    }
    fn clear_of(&self, other: &Rect, gap: i32) -> bool {
        self.x1 + gap < other.x0
            || other.x1 + gap < self.x0
            || self.y1 + gap < other.y0
            || other.y1 + gap < self.y0
    }
}

/// One generated room and the hall that joins it to the room it grew from.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub room: Room,
    pub rect: Rect,
    pub hall: Option<Rect>,
}

fn room_size(room: Room, rng: &mut impl Rng) -> (i32, i32) {
    match room {
        Room::Start => (2 * ARENA + 1, 2 * ARENA + 1),
        Room::Default => (rng.gen_range(20..=28), rng.gen_range(20..=28)),
        Room::End => (rng.gen_range(28..=32), rng.gen_range(28..=32)),
        Room::Objective => (rng.gen_range(24..=28), rng.gen_range(24..=28)),
        Room::Treasure => (2 * TREASURE_RADIUS + 1, 2 * TREASURE_RADIUS + 1),
    }
}

fn attach(placed: &[Placed], parent: usize, room: Room, rng: &mut impl Rng) -> Option<Placed> {
    let (w, h) = room_size(room, rng);
    let from = placed[parent].rect;
    for _ in 0..40 {
        let horizontal = rng.gen_bool(0.5);
        let forward = rng.gen_bool(0.5);
        // The 2-wide hall needs a 4-tile overlap so it never runs along a wall; circles meet it on their axis.
        let (rect, hall) = if horizontal {
            let x0 = if forward {
                from.x1 + 1 + HALL
            } else {
                from.x0 - HALL - w
            };
            let y0 = rng.gen_range(from.y0 - h + 6..=from.y1 - 5);
            let rect = Rect::sized(x0, y0, w, h);
            // Halls run along the middle of the span the two rooms share.
            let y = if room == Room::Treasure {
                rect.center().1
            } else {
                (from.y0.max(rect.y0) + from.y1.min(rect.y1)) / 2
            };
            if y < from.y0 + 2 || y > from.y1 - 3 {
                continue;
            }
            let (a, b) = if forward {
                (from.x1 + 1, x0 - 1)
            } else {
                (x0 + w, from.x0 - 1)
            };
            (
                rect,
                Rect {
                    x0: a,
                    y0: y,
                    x1: b,
                    y1: y + 1,
                },
            )
        } else {
            let y0 = if forward {
                from.y1 + 1 + HALL
            } else {
                from.y0 - HALL - h
            };
            let x0 = rng.gen_range(from.x0 - w + 6..=from.x1 - 5);
            let rect = Rect::sized(x0, y0, w, h);
            let x = if room == Room::Treasure {
                rect.center().0
            } else {
                (from.x0.max(rect.x0) + from.x1.min(rect.x1)) / 2
            };
            if x < from.x0 + 2 || x > from.x1 - 3 {
                continue;
            }
            let (a, b) = if forward {
                (from.y1 + 1, y0 - 1)
            } else {
                (y0 + h, from.y0 - 1)
            };
            (
                rect,
                Rect {
                    x0: x,
                    y0: a,
                    x1: x + 1,
                    y1: b,
                },
            )
        };
        let inside = rect.x0 >= 3 && rect.y0 >= 3 && rect.x1 < SIZE - 3 && rect.y1 < SIZE - 3;
        // Rooms keep a wall and a gap from every other room and hall; the new hall only touches its two rooms.
        let free = placed.iter().enumerate().all(|(i, p)| {
            rect.clear_of(&p.rect, 3)
                && p.hall.is_none_or(|h| rect.clear_of(&h, 3))
                && (i == parent || hall.clear_of(&p.rect, 2))
                && p.hall.is_none_or(|h| hall.clear_of(&h, 2))
        });
        if inside && free {
            return Some(Placed {
                room,
                rect,
                hall: Some(hall),
            });
        }
    }
    None
}

/// Lays out the start arena, the main branch and the four sub-branches.
pub fn layout(rng: &mut impl Rng) -> Result<Vec<Placed>> {
    for _ in 0..500 {
        let start = Rect::sized(
            SIZE / 2 - ARENA,
            SIZE / 2 - ARENA,
            2 * ARENA + 1,
            2 * ARENA + 1,
        );
        let mut placed = vec![Placed {
            room: Room::Start,
            rect: start,
            hall: None,
        }];
        let mut complete = true;
        for n in 1..=MAIN_BRANCH {
            let room = if n == MAIN_BRANCH {
                Room::End
            } else {
                Room::Default
            };
            match attach(&placed, n - 1, room, rng) {
                Some(p) => placed.push(p),
                None => {
                    complete = false;
                    break;
                }
            }
        }
        for branch in 0..SUB_BRANCHES {
            if !complete {
                break;
            }
            let length = rng.gen_range(3..=5);
            // Sub-branches grow from the main branch; one leaves the arena itself, which has two or more exits in
            // 2012 minimaps (estimate): https://archive.org/details/youtube-Igu8lFDRHg0 t=1980
            let mut parent = if branch == 0 {
                0
            } else {
                rng.gen_range(1..MAIN_BRANCH)
            };
            for n in 1..=length {
                let room = if n < length {
                    Room::Default
                } else if rng.gen_bool(TREASURE_CHANCE) {
                    Room::Treasure
                } else {
                    Room::Objective
                };
                match attach(&placed, parent, room, rng) {
                    Some(p) => {
                        placed.push(p);
                        parent = placed.len() - 1;
                    }
                    None => {
                        complete = false;
                        break;
                    }
                }
            }
        }
        if complete {
            return Ok(placed);
        }
    }
    anyhow::bail!("Tomb layout did not fit after 500 attempts")
}

/// Smooth value noise in [0, 1] on a `cell`-tile lattice.
fn value_noise(seed: u64, cell: i32) -> impl Fn(i32, i32) -> f32 {
    let n = (SIZE / cell + 2) as usize;
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let lattice: Vec<f32> = (0..n * n).map(|_| rng.r#gen()).collect();
    move |x, y| {
        let (fx, fy) = (x as f32 / cell as f32, y as f32 / cell as f32);
        let (ix, iy) = (fx.floor() as usize, fy.floor() as usize);
        let smooth = |t: f32| t * t * (3. - 2. * t);
        let (tx, ty) = (smooth(fx.fract()), smooth(fy.fract()));
        let at = |i: usize, j: usize| lattice[j * n + i];
        let top = at(ix, iy) + (at(ix + 1, iy) - at(ix, iy)) * tx;
        let bottom = at(ix, iy + 1) + (at(ix + 1, iy + 1) - at(ix, iy + 1)) * tx;
        top + (bottom - top) * ty
    }
}
/// Worley F2 − F1 on a jittered `cell`-tile grid: near zero along the borders between neighbouring cells, which form a
/// network of streaks meeting in Y and X joins. Sites keep 0.4 cells apart, so no cell is small enough to sink whole.
/// Valid for points up to one cell outside the map.
fn cell_borders(seed: u64, cell: f32) -> impl Fn(f32, f32) -> f32 {
    let n = (SIZE as f32 / cell).ceil() as usize + 6;
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let sites: Vec<(f32, f32)> = (0..n * n)
        .map(|i| {
            let (gx, gy) = ((i % n) as f32 - 3., (i / n) as f32 - 3.);
            (
                (gx + rng.gen_range(0.2..0.8)) * cell,
                (gy + rng.gen_range(0.2..0.8)) * cell,
            )
        })
        .collect();
    move |x, y| {
        let (gx, gy) = (
            ((x / cell).floor() as i64 + 3) as usize,
            ((y / cell).floor() as i64 + 3) as usize,
        );
        let (mut f1, mut f2) = (f32::MAX, f32::MAX);
        for j in gy - 2..=gy + 2 {
            for i in gx - 2..=gx + 2 {
                let (sx, sy) = sites[j * n + i];
                let d = (x - sx).hypot(y - sy);
                if d < f1 {
                    f2 = f1;
                    f1 = d;
                } else if d < f2 {
                    f2 = d;
                }
            }
        }
        f2 - f1
    }
}
fn index(x: i32, y: i32) -> usize {
    (y * SIZE + x) as usize
}
fn put(map: &mut Map, x: i32, y: i32, kind: u16) -> Result<()> {
    let cell = &mut map.cells[index(x, y)];
    ensure!(
        cell.ground != 0xff && cell.object.is_none(),
        "blocked Tomb placement {kind:#x} at {x},{y}"
    );
    cell.object = Some(kind);
    Ok(())
}

/// The four room `<Enemies>` blocks of the Release 7.0 definition, one pick per block; chances below 1 leave a
/// chance of nothing (estimate: the generator code is not public).
fn add(
    packs: &mut Vec<(u16, bool)>,
    rng: &mut impl Rng,
    group: &[u16],
    count: usize,
    centre: bool,
) {
    for _ in 0..count {
        packs.push((*group.choose(rng).expect("Tomb pack group"), centre));
    }
}
fn room_packs(rng: &mut impl Rng) -> Vec<(u16, bool)> {
    const GANG: [u16; 3] = [0xd3a, 0xd3b, 0xd3c];
    const TURRETS: [u16; 3] = [0xd31, 0xd32, 0xd33];
    const CENTRE_TURRETS: [u16; 3] = [0xd34, 0xd35, 0xd36];
    const SWARMS: [u16; 3] = [0xd11, 0xd13, 0xd15];
    const JACKALS: [u16; 3] = [0xd16, 0xd17, 0xd18];
    let mut packs = Vec::new();
    let roll = rng.gen_range(0. ..1.);
    if roll < 0.7 {
        add(&mut packs, rng, &[SWITCH], 1, true);
    } else if roll < 0.8 {
        add(&mut packs, rng, &[0xd1a], 1, false);
    } else {
        add(&mut packs, rng, &CENTRE_TURRETS, 1, true);
    }
    let roll = rng.gen_range(0. ..1.);
    if roll < 0.4 {
        add(&mut packs, rng, &[0xd19], 1, false);
    } else if roll < 0.6 {
        let count = rng.gen_range(3..=4);
        add(&mut packs, rng, &GANG, count, false);
    } else {
        add(&mut packs, rng, &TURRETS, 1, false);
    }
    let roll = rng.gen_range(0. ..1.);
    if roll < 0.4 {
        add(&mut packs, rng, &[0xd1a], 2, false);
    } else if roll < 0.6 {
        let count = rng.gen_range(2..=3);
        add(&mut packs, rng, &GANG, count, false);
    } else if roll < 0.8 {
        add(&mut packs, rng, &TURRETS, 1, false);
    }
    // Block 4's chances (0.2, 0.4, 1.0) add up to 1.6, so they are normalised (estimate).
    let roll = rng.gen_range(0. ..1.6);
    if roll < 0.2 {
        add(&mut packs, rng, &SWARMS, 3, false);
    } else if roll < 0.6 {
        add(&mut packs, rng, &GANG, 4, false);
    } else {
        add(&mut packs, rng, &JACKALS, 2, false);
    }
    packs
}

pub fn generate(content: &Content, seed: u64) -> Result<Map> {
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let placed = layout(&mut rng)?;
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
        spawns: vec![],
    };
    for p in &placed {
        let r = p.rect;
        let (cx, cy) = r.center();
        for y in r.y0..=r.y1 {
            for x in r.x0..=r.x1 {
                let ground = match p.room {
                    Room::Treasure => {
                        if 4 * ((x - cx).pow(2) + (y - cy).pow(2))
                            > (2 * TREASURE_RADIUS + 1).pow(2)
                        {
                            continue;
                        }
                        GOLD
                    }
                    Room::Objective => MISSING_TILE,
                    _ => SANDSTONE,
                };
                map.cells[index(x, y)].ground = ground;
            }
        }
    }
    for p in &placed {
        let Some(h) = p.hall else { continue };
        for y in h.y0..=h.y1 {
            for x in h.x0..=h.x1 {
                map.cells[index(x, y)].ground = SANDSTONE;
            }
        }
        if p.room == Room::Treasure {
            // Carry the hall on to the circle's rim.
            let (cx, cy) = p.rect.center();
            let horizontal = h.y1 == h.y0 + 1;
            for lane in 0..2 {
                let (mut x, mut y) = if horizontal {
                    (if h.x1 < cx { h.x1 + 1 } else { h.x0 - 1 }, h.y0 + lane)
                } else {
                    (h.x0 + lane, if h.y1 < cy { h.y1 + 1 } else { h.y0 - 1 })
                };
                while map.cells[index(x, y)].ground == 0xff {
                    map.cells[index(x, y)].ground = SANDSTONE;
                    if horizontal {
                        x += (cx - x).signum();
                    } else {
                        y += (cy - y).signum();
                    }
                }
            }
        }
    }
    // perlinMod Missing Tile contour bands and perlinProb Sand Covered / Cracked Sandstone on Sandstone. The reference
    // noise functions are not public; scales are fitted to 2012 minimaps (estimate):
    // https://archive.org/details/youtube-Igu8lFDRHg0 t=1980
    let bands = (
        value_noise(seed ^ 0x6261_6e64, 23),
        value_noise(seed ^ 0x7374_7265, 9),
    );
    let sand = value_noise(seed ^ 0x7361_6e64, 11);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let cell = &mut map.cells[index(x, y)];
            if cell.ground == 0xff {
                continue;
            }
            if cell.ground == SANDSTONE {
                let level = 0.65 * bands.0(x, y) + 0.35 * bands.1(x, y);
                let noise = sand(x, y);
                cell.ground = if ((level * 36.).floor() as i32).rem_euclid(9) == 0 {
                    MISSING_TILE
                } else if rng.gen_bool(f64::from(0.05 * noise)) {
                    CRACKED
                } else if rng.gen_bool(f64::from(0.01 * noise)) {
                    SAND_COVERED
                } else {
                    SANDSTONE
                };
            }
        }
    }
    // cgNoise Quicksand on any floor: the reference names no ground restriction, and its noise function is not public.
    // In 2012 footage it lies in streaks 2-3 tiles wide that wind across rooms and branch in Y and X joins, over
    // Sandstone, the Missing Tile sarcophagus rooms and the Gold treasure circle alike, on about a tenth of the floor
    // outside the arena: https://archive.org/details/youtube-Igu8lFDRHg0 t=250, 379, 539, 1980 (2012-08-29) and
    // https://www.youtube.com/watch?v=oyh-tQzquBA t=179 (2012-06-19). Here they follow the warped borders of a jittered
    // cell grid, and the floor nearest those borders sinks up to a fixed share, so it does not swing with the seed
    // (estimates).
    let borders = cell_borders(seed ^ 0x7175_6963, STREAK_CELL);
    let warp = (
        value_noise(seed ^ 0x7761_7270, 13),
        value_noise(seed ^ 0x7761_7271, 13),
    );
    let ragged = value_noise(seed ^ 0x7261_6767, 3);
    let gap = |x: i32, y: i32| {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        borders(
            fx + STREAK_WARP * (2. * warp.0(x, y) - 1.),
            fy + STREAK_WARP * (2. * warp.1(x, y) - 1.),
        ) + STREAK_RAGGED * ragged(x, y)
    };
    let arena = placed[0].rect;
    let (ax, ay) = arena.center();
    // Owner rules, not 2012 evidence: the spawn and its portal stay firm, and so do the hall into a treasure room and
    // the floor of that room within 3 tiles of it.
    let mut firm = vec![false; map.cells.len()];
    for y in ay - 1..=ay + 3 {
        for x in ax - 2..=ax + 2 {
            firm[index(x, y)] = true;
        }
    }
    for p in placed.iter().filter(|p| p.room == Room::Treasure) {
        let (h, r) = (p.hall.expect("treasure hall"), p.rect);
        for y in h.y0 - 3..=h.y1 + 3 {
            for x in h.x0 - 3..=h.x1 + 3 {
                let inside = |q: &Rect| (q.x0..=q.x1).contains(&x) && (q.y0..=q.y1).contains(&y);
                if inside(&h) || inside(&r) {
                    firm[index(x, y)] = true;
                }
            }
        }
    }
    let floor = map.cells.iter().filter(|c| c.ground != 0xff).count();
    let mut levels = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let i = index(x, y);
            if map.cells[i].ground != 0xff && !firm[i] {
                levels.push((gap(x, y), i));
            }
        }
    }
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut sinking = vec![false; map.cells.len()];
    for &(_, i) in levels.iter().take((floor as f64 * STREAK_SHARE) as usize) {
        sinking[i] = true;
    }
    // A streak that would sink more than half of a hall is left out of that hall.
    for h in placed.iter().filter_map(|p| p.hall) {
        let along_x = h.y1 == h.y0 + 1;
        let (a, b) = if along_x { (h.x0, h.x1) } else { (h.y0, h.y1) };
        let slice = |s: i32| {
            if along_x {
                [index(s, h.y0), index(s, h.y1)]
            } else {
                [index(h.x0, s), index(h.x1, s)]
            }
        };
        if (a..=b)
            .filter(|&s| slice(s).iter().any(|&i| sinking[i]))
            .count()
            > HALL_STREAK
        {
            for s in a..=b {
                for i in slice(s) {
                    sinking[i] = false;
                }
            }
        }
    }
    for (cell, sinks) in map.cells.iter_mut().zip(&sinking) {
        if *sinks {
            cell.ground = QUICKSAND;
        }
    }
    let (cx, cy) = arena.center();
    // A lighter square ring through four hollow pillars at (±13, ±13), not a circular moat:
    // https://archive.org/details/youtube-Igu8lFDRHg0 t=1244 (2012-08-29, minimap at zoom 2).
    for y in cy - ARENA..=cy + ARENA {
        for x in cx - ARENA..=cx + ARENA {
            if (12..=14).contains(&(x - cx).abs().max((y - cy).abs()))
                && map.cells[index(x, y)].ground != QUICKSAND
            {
                map.cells[index(x, y)].ground = SAND_COVERED;
            }
        }
    }
    for (dx, dy) in [(-13, -13), (13, -13), (-13, 13), (13, 13)] {
        for y in cy + dy - 1..=cy + dy + 1 {
            for x in cx + dx - 1..=cx + dx + 1 {
                if x != cx + dx || y != cy + dy {
                    map.cells[index(x, y)].object = Some(WALL);
                }
                map.cells[index(x, y)].ground = 0xff;
            }
        }
    }
    for (dx, dy) in [(-7, -7), (7, -7), (-7, 7), (7, 7)] {
        put(&mut map, cx + dx, cy + dy, WALL)?;
    }
    put(&mut map, cx, cy, ANCHOR)?;
    put(&mut map, cx, cy + 1, EXIT)?;
    for (dx, dy, kind) in [
        (-3, -2, STATUES[0]),
        (-2, 4, STATUES[1]),
        (4, 0, STATUES[2]),
    ] {
        put(&mut map, cx + dx, cy + dy, kind)?;
    }
    map.cells[index(cx, cy + 1)].region = 1;
    map.spawns = vec![(cx as f32 + 0.5, cy as f32 + 1.5)];
    let mut treasures = 0;
    for p in &placed[1..] {
        let (cx, cy) = p.rect.center();
        match p.room {
            Room::Treasure => {
                treasures += 1;
                put(&mut map, cx, cy, TREASURE)?;
            }
            Room::Objective | Room::End => {
                put(&mut map, cx, cy, SARCOPHAGUS)?;
                // The sarcophagus tosses four Priests 6 tiles out on the axes and four Priestesses 7.5 out on the diagonals.
                for n in 0..8 {
                    let angle = n as f32 * TAU / 8.;
                    let radius = if n % 2 == 0 { 6. } else { 7.5 };
                    put(
                        &mut map,
                        cx + (radius * angle.cos()).round() as i32,
                        cy + (radius * angle.sin()).round() as i32,
                        if n % 2 == 0 { 0xd2a } else { 0xd2b },
                    )?;
                }
            }
            Room::Default => {
                let r = p.rect;
                for (kind, centre) in room_packs(&mut rng) {
                    let spot = if centre {
                        Some((cx, cy))
                    } else {
                        (0..60)
                            .map(|_| {
                                (
                                    rng.gen_range(r.x0 + 2..=r.x1 - 2),
                                    rng.gen_range(r.y0 + 2..=r.y1 - 2),
                                )
                            })
                            .find(|&(x, y)| {
                                (x - cx).abs().max((y - cy).abs()) > 2
                                    && (-2..=2).all(|dy| {
                                        (-2..=2).all(|dx| {
                                            map.cells[index(x + dx, y + dy)].object.is_none()
                                        })
                                    })
                            })
                    };
                    if let Some((x, y)) = spot
                        && map.cells[index(x, y)].object.is_none()
                    {
                        if kind == SWITCH {
                            map.cells[index(x, y)].ground = SANDSTONE;
                        }
                        put(&mut map, x, y, kind)?;
                    }
                }
            }
            Room::Start => {}
        }
    }
    for y in 1..SIZE - 1 {
        for x in 1..SIZE - 1 {
            if map.cells[index(x, y)].ground == 0xff
                && map.cells[index(x, y)].object.is_none()
                && [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                    .into_iter()
                    .any(|(x, y)| map.cells[index(x, y)].ground != 0xff)
            {
                map.cells[index(x, y)].object = Some(WALL);
            }
        }
    }
    // ConnectedWall.draw requires a valid shape before its first frame, including isolated pillars.
    for y in 0..map.height {
        for x in 0..map.width {
            if map.cells[index(x, y)].object != Some(WALL) {
                continue;
            }
            let mut connection = 0_u32;
            for (nx, ny) in [(x, y - 1), (x + 1, y), (x, y + 1), (x - 1, y)] {
                let joined = (0..map.width).contains(&nx)
                    && (0..map.height).contains(&ny)
                    && map.cells[index(nx, ny)].object == Some(WALL);
                connection = (connection << 8) | if joined { 1 } else { 2 };
            }
            map.cells[index(x, y)].config = format!("conn:{connection}");
        }
    }
    for c in &map.cells {
        ensure!(
            content.grounds.contains_key(&c.ground),
            "unknown Tomb ground {:#x}",
            c.ground
        );
        if let Some(kind) = c.object {
            content.get(kind)?;
        }
    }
    tracing::info!(
        seed,
        rooms = placed.len(),
        treasures,
        sarcophagi = map
            .cells
            .iter()
            .filter(|c| c.object == Some(SARCOPHAGUS))
            .count(),
        "generated Tomb layout"
    );
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn walkable(content: &Content, c: &Cell) -> bool {
        content.grounds[&c.ground] > 0.
            && c.object
                .is_none_or(|k| !content.objects[&k].blocks || content.objects[&k].enemy)
    }

    #[test]
    fn layouts_follow_the_reference_branch_definition() {
        let mut treasures = 0;
        let mut sarcophagi = 0;
        for seed in 0..200 {
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            let placed = layout(&mut rng).unwrap();
            assert_eq!(placed[0].room, Room::Start);
            let main: Vec<_> = placed[1..=MAIN_BRANCH].iter().collect();
            assert!(
                main[..MAIN_BRANCH - 1]
                    .iter()
                    .all(|p| p.room == Room::Default)
            );
            assert_eq!(main[MAIN_BRANCH - 1].room, Room::End);
            assert!((MAIN_BRANCH + 1 + 4 * 3..=MAIN_BRANCH + 1 + 4 * 5).contains(&placed.len()));
            let ends: Vec<_> = placed
                .iter()
                .filter(|p| matches!(p.room, Room::Objective | Room::Treasure | Room::End))
                .collect();
            assert_eq!(ends.len(), 5, "five event rooms per Tomb");
            treasures += ends.iter().filter(|p| p.room == Room::Treasure).count();
            sarcophagi += ends.iter().filter(|p| p.room != Room::Treasure).count();
            for p in &placed[1..] {
                let (w, h) = (p.rect.x1 - p.rect.x0 + 1, p.rect.y1 - p.rect.y0 + 1);
                let range = match p.room {
                    Room::Default => 20..=28,
                    Room::Objective => 24..=28,
                    Room::End => 28..=32,
                    _ => 25..=25,
                };
                assert!(range.contains(&w) && range.contains(&h), "{p:?}");
                let hall = p.hall.unwrap();
                let (hw, hh) = (hall.x1 - hall.x0 + 1, hall.y1 - hall.y0 + 1);
                assert!((hw, hh) == (HALL, 2) || (hw, hh) == (2, HALL), "{hall:?}");
            }
        }
        // 4 sub-branch ends at 15 %: 120 expected treasure rooms in 200 Tombs.
        assert!((80..=165).contains(&treasures), "{treasures}");
        assert_eq!(sarcophagi + treasures, 1000);
    }

    #[test]
    fn every_generated_room_is_reachable_from_the_arena() {
        let content = Content::load(std::path::Path::new("data")).unwrap();
        for seed in [0, 7, 12, 99] {
            let map = generate(&content, seed).unwrap();
            let (sx, sy) = map.spawns[0];
            let mut seen = vec![false; map.cells.len()];
            let mut queue = VecDeque::from([(sy as i32 * map.width + sx as i32) as usize]);
            while let Some(i) = queue.pop_front() {
                if !seen[i] && walkable(&content, &map.cells[i]) {
                    seen[i] = true;
                    let w = map.width as usize;
                    queue.extend([i - 1, i + 1, i - w, i + w]);
                }
            }
            for (i, c) in map.cells.iter().enumerate() {
                if matches!(c.object, Some(SARCOPHAGUS | TREASURE | SWITCH)) {
                    let w = map.width as usize;
                    assert!(
                        [i - 1, i + 1, i - w, i + w].iter().any(|n| seen[*n]),
                        "seed {seed}: {:?} at {} cut off",
                        c.object,
                        i
                    );
                }
            }
            let objectives = map
                .cells
                .iter()
                .filter(|c| c.object == Some(SARCOPHAGUS))
                .count();
            let treasure = map
                .cells
                .iter()
                .filter(|c| c.object == Some(TREASURE))
                .count();
            assert_eq!(objectives + treasure, 5);
            assert!(objectives >= 1);
        }
    }

    #[test]
    fn quicksand_lies_in_streaks_off_whole_halls_and_treasure_doors() {
        let content = Content::load(std::path::Path::new("data")).unwrap();
        let (mut treasures, mut sunk_circles, mut sunk_sarcophagus_rooms) = (0, 0, 0);
        let (mut sinking_total, mut near_firm) = (0, 0);
        for seed in 0..40 {
            let map = generate(&content, seed).unwrap();
            let placed = layout(&mut rand::rngs::StdRng::seed_from_u64(seed)).unwrap();
            let sinks = |x: i32, y: i32| map.cells[index(x, y)].ground == QUICKSAND;
            // A tenth of the floor in every Tomb (2012 footage; before, the noisiest eighth). The arena's four pillars
            // leave the floor after the pass, so the share can sit a hair above the target.
            let floor = map.cells.iter().filter(|c| c.ground != 0xff).count();
            let sinking = map.cells.iter().filter(|c| c.ground == QUICKSAND).count();
            let share = sinking as f64 / floor as f64;
            assert!(
                (0.09..=0.101).contains(&share),
                "seed {seed}: quicksand {share}"
            );
            // The spawn and its portal stay firm.
            let (sx, sy) = (map.spawns[0].0 as i32, map.spawns[0].1 as i32);
            assert!(
                (sy - 2..=sy + 2).all(|y| (sx - 2..=sx + 2).all(|x| !sinks(x, y))),
                "seed {seed}: quicksand at the spawn"
            );
            for p in &placed[1..] {
                // A streak may reach into a hall, but never more than half of it.
                let h = p.hall.unwrap();
                let wet = if h.y1 == h.y0 + 1 {
                    (h.x0..=h.x1)
                        .filter(|&x| sinks(x, h.y0) || sinks(x, h.y1))
                        .count()
                } else {
                    (h.y0..=h.y1)
                        .filter(|&y| sinks(h.x0, y) || sinks(h.x1, y))
                        .count()
                };
                assert!(
                    wet <= HALL_STREAK,
                    "seed {seed}: {wet} sinking tiles in {h:?}"
                );
                let r = p.rect;
                let cells: Vec<(i32, i32)> = (r.y0..=r.y1)
                    .flat_map(|y| (r.x0..=r.x1).map(move |x| (x, y)))
                    .collect();
                let sunk = cells.iter().any(|&(x, y)| sinks(x, y));
                match p.room {
                    Room::Treasure => {
                        // The hall into a treasure room and the floor within 3 tiles of it stay firm.
                        treasures += 1;
                        assert_eq!(wet, 0, "seed {seed}: quicksand in a treasure hall");
                        let door = |x: i32, y: i32| {
                            (h.x0 - x).max(x - h.x1).max(h.y0 - y).max(y - h.y1) <= 3
                        };
                        assert!(
                            cells.iter().all(|&(x, y)| !door(x, y) || !sinks(x, y)),
                            "seed {seed}: quicksand at a treasure door"
                        );
                        sunk_circles += usize::from(sunk);
                    }
                    Room::Objective => sunk_sarcophagus_rooms += usize::from(sunk),
                    _ => {}
                }
            }
            // Streaks 2-3 tiles wide, not pools: firm ground lies within 2 tiles of almost every sinking tile (98 %
            // over 100 seeds; 92 % for the old round patches).
            for y in 0..SIZE {
                for x in 0..SIZE {
                    if sinks(x, y) {
                        sinking_total += 1;
                        near_firm += usize::from(
                            (y - 2..=y + 2).any(|y| (x - 2..=x + 2).any(|x| !sinks(x, y))),
                        );
                    }
                }
            }
        }
        assert!(
            near_firm as f64 >= 0.97 * sinking_total as f64,
            "{near_firm} of {sinking_total} sinking tiles near firm ground"
        );
        // cgNoise has no ground restriction: streaks also cross the Missing Tile sarcophagus rooms and the Gold circle.
        assert!(treasures > 0 && sunk_circles > 0 && sunk_sarcophagus_rooms > 0);
    }

    /// `TOMB_DUMP=dir [TOMB_SEEDS=a,b] cargo test --release dump_layouts -- --ignored` writes each seed's text map and
    /// object list for review.
    #[test]
    #[ignore]
    fn dump_layouts() {
        let Ok(dir) = std::env::var("TOMB_DUMP") else {
            return;
        };
        let content = Content::load(std::path::Path::new("data")).unwrap();
        let seeds: Vec<u64> = std::env::var("TOMB_SEEDS").map_or_else(
            |_| (0..8).collect(),
            |list| list.split(',').map(|s| s.parse().unwrap()).collect(),
        );
        for seed in seeds {
            let map = generate(&content, seed).unwrap();
            let objects: String = map
                .cells
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.object.filter(|k| *k != WALL).map(|k| (i as i32, k)))
                .map(|(i, k)| {
                    format!(
                        "{k:#x} {} {}
",
                        i % map.width,
                        i / map.width
                    )
                })
                .collect();
            std::fs::write(format!("{dir}/tomb-{seed}-objects.txt"), objects).unwrap();
            let mut out = String::new();
            for y in 0..map.height {
                for x in 0..map.width {
                    let c = &map.cells[(y * map.width + x) as usize];
                    out.push(match (c.object, c.ground) {
                        (Some(WALL), _) => '#',
                        (Some(SARCOPHAGUS), _) => 'S',
                        (Some(TREASURE), _) => 'T',
                        (Some(ANCHOR), _) => 'A',
                        (Some(SWITCH), _) => 'w',
                        (Some(0xd2a | 0xd2b), _) => 'p',
                        (Some(_), _) => 'e',
                        (None, 0xff) => ' ',
                        (None, QUICKSAND) => 'q',
                        (None, MISSING_TILE) => 'm',
                        (None, GOLD) => 'g',
                        (None, _) => '.',
                    });
                }
                out.push('\n');
            }
            std::fs::write(format!("{dir}/tomb-{seed}.txt"), out).unwrap();
        }
    }
}
