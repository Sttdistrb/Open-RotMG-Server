use crate::content::{Cell, Content, Map};
use anyhow::{Context, Result, ensure};
use rand::{Rng, SeedableRng, seq::SliceRandom};

#[derive(Clone, Copy)]
struct Room {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    depth: usize,
    round: bool,
}
impl Room {
    fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    fn overlaps(self, b: Self, gap: i32) -> bool {
        self.x <= b.x + b.w + gap
            && b.x <= self.x + self.w + gap
            && self.y <= b.y + b.h + gap
            && b.y <= self.y + self.h + gap
    }
}

// Release 7.0 server data (early 2013), dungeons.xml "Undead Lair": 3-wide hallways 1-7 tiles long,
// matching the 2012 example layout's short necks: https://web.archive.org/web/20120425182543/http://forums.wildshadow.com/wiki/realm-mad-god/undead-lair
const HALLWAY: std::ops::RangeInclusive<i32> = 1..=7;
// Rooms keep this much void from every room except the one they hang from.
const SPACING: i32 = 3;

// Release 7.0 server data (early 2013), dungeons.xml "Undead Lair" default room: one enemy group per
// room, as (members, chance, fewest, most). Members of a group are drawn at random.
pub(crate) const GROUPS: [(&[u16], f64, usize, usize); 8] = [
    (&[0xd91, 0xd92, 0xd93, 0xd94, 0xd95], 0.2, 8, 12),
    (&[0xd96, 0xd97, 0xd98], 0.2, 8, 12),
    (&[0xda0, 0xda1], 0.1, 8, 10),
    (&[0xda5, 0xda6], 0.1, 5, 6),
    (&[0xd9b, 0xd9e], 0.1, 3, 6),
    (&[0xda7, 0xda8, 0xda9], 0.1, 5, 7),
    (&[0xd99, 0xd9a], 0.1, 2, 4),
    (&[0xda4], 0.1, 4, 6),
];

/// Septavius the Ghost God.
pub const BOSS: u16 = 0xd90;
/// Septavius's states in order; the cycle repeats from `Spiral`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Rotating armor-piercing triple with an aimed 160-damage shot.
    Spiral,
    /// Green flash before the rings.
    Warning,
    /// Four 12-rings of the 160-damage bullet.
    Rings,
    /// Green flash before the Quiet/Confuse volleys.
    Warning2,
    /// Quiet boomerang triples and Confuse stars.
    Pestilence,
    /// Green flash before the summons.
    Warning3,
    /// Keeps his ghosts topped up and fires aimed triples.
    Summon,
    /// Long green flash before the cycle restarts.
    Restart,
}
// Release 7.0 server data (early 2013), undeadLair.xml "Septavius the Ghost God". 2012 fights show the
// same order and gates: green flash, four rings ~1.5 s apart, Quiet/Confuse, flash, summons; the
// spiral is skipped below 65% HP and Quiet/Confuse cut short below 30% (4hAXInQBD2E 2012-06-28
// t=60-139; fSFnXqOx0Gk 2012-06-29 t=147-330; qxxOtynQTEE 2012-04-14 t=0-82).
pub const PHASE_COUNT: usize = 8;
const PHASES: [Phase; PHASE_COUNT] = [
    Phase::Spiral,
    Phase::Warning,
    Phase::Rings,
    Phase::Warning2,
    Phase::Pestilence,
    Phase::Warning3,
    Phase::Summon,
    Phase::Restart,
];
impl Phase {
    /// The phase of a monotonic stage counter.
    pub fn of(stage: u64) -> Self {
        PHASES[(stage % PHASES.len() as u64) as usize]
    }
    /// The longest time spent in the phase, in milliseconds.
    pub fn length(self) -> u64 {
        match self {
            Self::Spiral => 20000,
            Self::Warning | Self::Warning2 | Self::Warning3 => 2000,
            Self::Rings => 5900,
            Self::Pestilence => 15000,
            Self::Summon => 11000,
            Self::Restart => 4000,
        }
    }
    /// Leaves the phase early once hit points fall below this fraction.
    pub fn exit_below(self) -> Option<f64> {
        match self {
            Self::Spiral => Some(0.65),
            Self::Pestilence => Some(0.3),
            Self::Summon => Some(0.1),
            _ => None,
        }
    }
    /// The green flash shown on entering the phase: (period, duration) in seconds.
    pub fn flash(self) -> Option<(f32, f32)> {
        match self {
            Self::Warning | Self::Warning2 | Self::Warning3 => Some((0.2, 2.)),
            Self::Restart => Some((0.2, 4.)),
            _ => None,
        }
    }
    /// Whether he ignores damage `age` milliseconds into the phase.
    pub fn invulnerable(self, age: u64) -> bool {
        match self {
            // Triforce 1-3, 7 and 8 of each 1.6 s turn are shielded.
            Self::Spiral => matches!(age / 200 % 8, 0..=2 | 6 | 7),
            Self::Warning | Self::Warning2 | Self::Warning3 => true,
            Self::Rings => !(2500..3500).contains(&age),
            // Pestilence 1 and 3 of each 5 s turn are shielded.
            Self::Pestilence => matches!(age % 5000, 0..1500 | 2500..4000),
            Self::Summon => age % 4200 < 3000,
            Self::Restart => false,
        }
    }
    /// Movement as (motion, speed); the data's speed s is 5s tiles/s, this engine moves speed/1.5.
    pub fn movement(self, age: u64) -> (crate::encounter::Motion, f32) {
        use crate::encounter::Motion::{Chase, Stationary, Wander};
        let follow = |sight, stop, speed: f32| (Chase { sight, stop }, speed * 7.5);
        match self {
            Self::Spiral | Self::Warning2 => (Wander, 0.4 * 7.5),
            Self::Warning => follow(9., 2., 0.4),
            Self::Rings => (Wander, 0.6 * 7.5),
            Self::Pestilence if matches!(age % 5000, 1500..2500 | 4000..5000) => {
                follow(9., 2., 0.3)
            }
            Self::Pestilence => (Wander, 0.4 * 7.5),
            Self::Warning3 | Self::Summon => follow(10., 3., 0.2),
            Self::Restart => (Stationary, 0.),
        }
    }
}
/// Ghost Warrior, Mage and Rogue of Septavius kept alive during `Summon`.
pub const SUMMONS: [(u16, usize); 3] = [(0xdb0, 3), (0xdb1, 2), (0xdb2, 2)];

// Period guides establish the room shapes, not the lost official generator's distributions.
pub fn generate(content: &Content, seed: u64) -> Result<Map> {
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    // The boss chamber is about 25-26 tiles across including its walls on the unrotated minimap:
    // fSFnXqOx0Gk (2012-06-29) t=150.
    let mut rooms = vec![Room {
        x: 0,
        y: 0,
        w: 23,
        h: 23,
        depth: 0,
        round: true,
    }];
    let mut edges: Vec<Room> = vec![];
    let mut entrance = None;
    for number in 1..rng.gen_range(32..=40) {
        // Release 7.0 server data (early 2013): 80% rectangles of 6-20 a side, 20% circles of radius
        // 4-10, as in the 2012 example layout's 6-20 rooms and 8-20 round chambers.
        let round = rng.gen_bool(0.2);
        let w = if round {
            rng.gen_range(4..=10) * 2 + 1
        } else {
            rng.gen_range(6..=20)
        };
        let h = if round { w } else { rng.gen_range(6..=20) };
        let gap = rng.gen_range(HALLWAY);
        // Compact arrival with pillar/candle groups: https://www.youtube.com/watch?v=SXTEcrN4bII&t=46s (11-cell raster is a later-map reconstruction, not recovered 123.5.1 dimensions).
        let (w, h, round) = if entrance.is_none() && rooms.iter().any(|r| r.depth == 9) {
            (11, 11, true)
        } else {
            (w, h, round)
        };
        let mut candidates = vec![];
        for (parent, p) in rooms.iter().enumerate() {
            if p.depth == 10 || entrance == Some(parent) || parent == 0 && number > 1 {
                continue;
            }
            let (cx, cy) = p.center();
            for horizontal in [true, false] {
                for positive in [true, false] {
                    for offset in [-2, 0, 2] {
                        let mut r = Room {
                            x: cx - w / 2,
                            y: cy - h / 2,
                            w,
                            h,
                            depth: p.depth + 1,
                            round,
                        };
                        let corridor = if horizontal {
                            r.x = if positive {
                                p.x + p.w + gap
                            } else {
                                p.x - w - gap
                            };
                            r.y += offset;
                            Room {
                                x: if positive { p.x + p.w - 3 } else { r.x + w - 3 },
                                y: cy + offset - 1,
                                w: gap + 6,
                                h: 3,
                                depth: 0,
                                round: false,
                            }
                        } else {
                            r.y = if positive {
                                p.y + p.h + gap
                            } else {
                                p.y - h - gap
                            };
                            r.x += offset;
                            Room {
                                x: cx + offset - 1,
                                y: if positive { p.y + p.h - 3 } else { r.y + h - 3 },
                                w: 3,
                                h: gap + 6,
                                depth: 0,
                                round: false,
                            }
                        };
                        if rooms.iter().enumerate().any(|(i, o)| {
                            r.overlaps(*o, if i == parent { gap - 1 } else { SPACING })
                        }) || edges.iter().any(|e| r.overlaps(*e, 0))
                            || rooms
                                .iter()
                                .enumerate()
                                .any(|(i, o)| i != parent && corridor.overlaps(*o, 0))
                        {
                            continue;
                        }
                        candidates.push((r, corridor));
                    }
                }
            }
        }
        if entrance.is_none() {
            let depth = candidates
                .iter()
                .map(|(r, _)| r.depth)
                .max()
                .context("Undead Lair has no frontier")?;
            candidates.retain(|(r, _)| r.depth == depth);
        }
        let (room, corridor) = *candidates
            .choose(&mut rng)
            .with_context(|| format!("Undead Lair seed {seed}: no placement for room {number}"))?;
        if room.depth == 10 && entrance.is_none() {
            entrance = Some(number);
        }
        rooms.push(room);
        edges.push(corridor);
    }
    let entrance = entrance.context("Undead Lair has no entrance ten rooms from boss")?;
    let min_x = rooms.iter().map(|r| r.x).min().unwrap() - 2;
    let min_y = rooms.iter().map(|r| r.y).min().unwrap() - 2;
    for room in rooms.iter_mut().chain(&mut edges) {
        room.x -= min_x;
        room.y -= min_y;
    }
    let width = rooms.iter().map(|r| r.x + r.w).max().unwrap() + 2;
    let height = rooms.iter().map(|r| r.y + r.h).max().unwrap() + 2;
    ensure!(
        width <= 512 && height <= 512,
        "Undead Lair seed {seed}: map exceeds bounds"
    );
    let mut map = Map {
        width,
        height,
        cells: vec![
            Cell {
                ground: 0xfe,
                object: None,
                config: String::new(),
                terrain: 0,
                region: 0
            };
            (width * height) as usize
        ],
        spawns: vec![],
    };
    for (number, room) in rooms.iter().enumerate() {
        let (cx, cy) = room.center();
        let mut sites = vec![];
        for y in room.y..room.y + room.h {
            for x in room.x..room.x + room.w {
                let (dx, dy) = (x - cx, y - cy);
                let radius = dx * dx + dy * dy;
                let limit = if number == entrance {
                    32
                } else {
                    (room.w / 2).pow(2)
                };
                if room.round && radius > limit {
                    continue;
                }
                let i = (y * width + x) as usize;
                map.cells[i].region = number as u8 + 2; // room identity, region 1 marks the spawn
                map.cells[i].ground = if number == 0 && (13..=18).contains(&radius)
                    || (number == 0 || number == entrance) && radius <= 1
                {
                    0x65
                } else if rng.gen_ratio(1, 32) {
                    0xd4
                } else {
                    5
                };
                // Hallways are carved through room edges afterwards and clear their cells.
                let hallway = edges
                    .iter()
                    .any(|c| (c.x..c.x + c.w).contains(&x) && (c.y..c.y + c.h).contains(&y));
                if number != 0 && number != entrance && !hallway {
                    sites.push(i);
                }
            }
        }
        if number != 0 && number != entrance {
            sites.shuffle(&mut rng);
            let (members, _, fewest, most) = *GROUPS
                .choose_weighted(&mut rng, |group| group.1)
                .context("Undead Lair enemy groups have no weight")?;
            let mut placements: Vec<u16> = (0..rng.gen_range(fewest..=most))
                .map(|_| *members.choose(&mut rng).unwrap())
                .collect();
            // Release 7.0 room furniture: 0-2 Big Candles, 0-3 Small Candles, 0-4 Pools of Blood,
            // and a Burst Trap and a Blast Trap at 50% each.
            for (kind, most) in [(0x1801, 2), (0x1802, 3), (0x1803, 4)] {
                placements.extend(std::iter::repeat_n(kind, rng.gen_range(0..=most)));
            }
            for kind in [0xda2, 0xda3] {
                if rng.gen_bool(0.5) {
                    placements.push(kind);
                }
            }
            ensure!(
                placements.len() <= sites.len(),
                "Undead Lair seed {seed}: room {number} cannot hold its group"
            );
            for kind in placements {
                map.cells[sites.pop().unwrap()].object = Some(kind);
            }
        }
    }
    for corridor in edges {
        for y in corridor.y..corridor.y + corridor.h {
            for x in corridor.x..corridor.x + corridor.w {
                let cell = &mut map.cells[(y * width + x) as usize];
                cell.ground = 5;
                cell.object = None;
            }
        }
    }
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let i = (y * width + x) as usize;
            if map.cells[i].ground == 0xfe
                && (-1..=1).any(|dy| {
                    (-1..=1)
                        .any(|dx| map.cells[((y + dy) * width + x + dx) as usize].ground != 0xfe)
                })
            {
                map.cells[i].object = Some(if rng.gen_ratio(1, 20) { 0x1eb } else { 0x120 });
            }
        }
    }
    let (bx, by) = rooms[0].center();
    map.cells[(by * width + bx) as usize].object = Some(0xd90);
    let (sx, sy) = rooms[entrance].center();
    let cell = &mut map.cells[(sy * width + sx) as usize];
    cell.ground = 0x65;
    cell.object = Some(0x703);
    cell.region = 1;
    map.spawns.push((sx as f32 + 0.5, sy as f32 + 0.5));
    // The 2012 footage shows dark endpoint motifs and eight boss candles: https://www.youtube.com/watch?v=SXTEcrN4bII&t=237s (tile raster reconstructed, not an original template).
    for (endpoint, x, y) in [("entrance", sx, sy), ("boss", bx, by)] {
        let decorations: &[(i32, i32, u16)] = if endpoint == "boss" {
            &[
                (-4, 0, 0x1802),
                (4, 0, 0x1802),
                (0, -4, 0x1802),
                (0, 4, 0x1802),
                (-3, -3, 0x1802),
                (-3, 3, 0x1802),
                (3, -3, 0x1802),
                (3, 3, 0x1802),
            ]
        } else {
            &[
                (-3, -3, 0x17b),
                (3, -3, 0x17b),
                (-3, 3, 0x17b),
                (3, 3, 0x17b),
                (-4, -3, 0x1801),
                (4, -3, 0x1801),
                (-4, 3, 0x1801),
                (4, 3, 0x1801),
                (-3, -4, 0x1802),
                (3, -4, 0x1802),
                (-3, 4, 0x1802),
                (3, 4, 0x1802),
                (-4, -4, 0x1801),
                (4, -4, 0x1801),
                (-4, 4, 0x1801),
                (4, 4, 0x1801),
            ]
        };
        for &(dx, dy, kind) in decorations {
            let (x, y) = (x + dx, y + dy);
            let cell = &mut map.cells[(y * width + x) as usize];
            ensure!(
                matches!(cell.ground, 5 | 0x65 | 0xd4) && cell.object.is_none(),
                "Undead Lair seed {seed}: {endpoint} decoration requires empty floor at ({x}, {y}); ground={:#x}, object={:?}, region={}",
                cell.ground,
                cell.object,
                cell.region
            );
            cell.object = Some(kind);
        }
    }
    for cell in &map.cells {
        ensure!(
            content.grounds.contains_key(&cell.ground),
            "unknown Undead Lair ground"
        );
        if let Some(kind) = cell.object {
            content.get(kind)?;
        }
    }
    tracing::info!(
        seed,
        rooms = rooms.len(),
        width,
        height,
        entrance_x = sx,
        entrance_y = sy,
        entrance_width = rooms[entrance].w,
        entrance_height = rooms[entrance].h,
        entrance_round = rooms[entrance].round,
        "generated reconstructed Undead Lair"
    );
    Ok(map)
}
