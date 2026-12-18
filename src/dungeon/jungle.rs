use crate::content::{Cell, Content, Map};
use anyhow::{Result, ensure};
use rand::{Rng, SeedableRng, seq::SliceRandom};

pub const COIL: u16 = 0xdc2;
pub const EGG: u16 = 0xdc1;
pub const SNAKE: u16 = 0xdc0;
pub const BOSS: u16 = 0xdc3;
pub const BOSS_TOTEM: u16 = 0xdc4;
pub const SPIRIT: u16 = 0xdcc;
pub const TOTEM: u16 = 0xdcd;
pub const BABY: u16 = 0xdce;
pub const BASILISK: u16 = 0xdcf;
pub const SHAMAN: u16 = 0xdd0;
pub const WARRIOR: u16 = 0xdd1;
pub const HUNTER: u16 = 0xdd2;
pub const FIRE: u16 = 0xdd3;
pub const SPEAR: u16 = 0xdc5;
pub const BRAZIER: u16 = 0xdc6;
/// A performance guard, not 2012 behaviour: one temple's live snakes plus two slots per egg.
/// 2012 coils had no limit and filled their temples with hundreds of snakes: 2JIKdRI0GpY (2012-02-20),
/// OuENUr1AOiE (2012-04-06), uz-FuRirW-w (2012-06-13); Release 7.0 server data (early 2013) has no cap either.
pub const COIL_GUARD: usize = 200;
pub const ROSTER: [u16; 14] = [
    BOSS, BOSS_TOTEM, SPIRIT, TOTEM, BABY, BASILISK, SHAMAN, WARRIOR, HUNTER, FIRE, 0xdd8, COIL,
    EGG, SNAKE,
];

pub fn foliage(kind: u16) -> bool {
    matches!(kind, 0xdc8..=0xdcb | 0xdd8..=0xdda)
}

fn ring_cell(rng: &mut impl Rng, radius: std::ops::Range<f32>) -> (i32, i32) {
    let a = rng.gen_range(0.0..std::f32::consts::TAU);
    let r = rng.gen_range(radius);
    ((r * a.cos()).round() as i32, (r * a.sin()).round() as i32)
}

pub fn initial_condition(kind: u16) -> i32 {
    if kind == BOSS_TOTEM {
        crate::condition::bit(crate::condition::INVINCIBLE)
    } else {
        0
    }
}

// The period guide establishes branching circular clearings; no original server generator is preserved.
// https://web.archive.org/web/20120420071116/http://forums.wildshadow.com/wiki/realm-mad-god/forbidden-jungle
pub fn generate(content: &Content, seed: u64) -> Result<Map> {
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let size = 120;
    let mut map = Map {
        width: size,
        height: size,
        cells: vec![
            Cell {
                ground: 0xff,
                object: None,
                config: String::new(),
                terrain: 0,
                region: 0
            };
            (size * size) as usize
        ],
        spawns: vec![(60.5, 100.5)],
    };
    let mut rooms = vec![(2i32, 4i32, 0usize, 0usize)];
    let count = rng.gen_range(13..=17);
    while rooms.len() < count {
        let mut frontier = vec![];
        for (i, &(x, y, _, depth)) in rooms.iter().enumerate() {
            for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                let (x, y) = (x + dx, y + dy);
                if (0..5).contains(&x)
                    && (0..5).contains(&y)
                    && !rooms.iter().any(|r| r.0 == x && r.1 == y)
                {
                    frontier.push((x, y, i, depth + 1));
                }
            }
        }
        rooms.push(*frontier.choose(&mut rng).expect("bounded Jungle frontier"));
    }
    let boss = rooms.iter().enumerate().max_by_key(|(_, r)| r.3).unwrap().0;
    let center = |r: &(i32, i32, usize, usize)| (20 + r.0 * 20, 20 + r.1 * 20);
    let mut clear = |x: i32, y: i32, region: u8, rng: &mut rand::rngs::StdRng| {
        let c = &mut map.cells[(y * size + x) as usize];
        c.ground = if rng.gen_ratio(1, 5) { 0x56 } else { 0x1c };
        c.region = region;
    };
    for (i, r) in rooms.iter().enumerate() {
        let (cx, cy) = center(r);
        let radius = if i == boss { 11 } else { rng.gen_range(6..=8) };
        for y in cy - radius..=cy + radius {
            for x in cx - radius..=cx + radius {
                if (x - cx).pow(2) + (y - cy).pow(2) <= radius * radius {
                    clear(x, y, (i + 2) as u8, &mut rng);
                }
            }
        }
        if i > 0 {
            let (px, py) = center(&rooms[r.2]);
            for y in cy.min(py) - 1..=cy.max(py) + 1 {
                for x in cx.min(px) - 1..=cx.max(px) + 1 {
                    clear(x, y, 0, &mut rng);
                }
            }
        }
    }
    let floors: Vec<_> = map.cells.iter().map(|c| c.ground != 0xff).collect();
    for y in 1..size - 1 {
        for x in 1..size - 1 {
            let i = (y * size + x) as usize;
            if !floors[i]
                && (-3..=3).any(|dy| {
                    (-3..=3).any(|dx| {
                        let (nx, ny) = (x + dx, y + dy);
                        (0..size).contains(&nx)
                            && (0..size).contains(&ny)
                            && floors[(ny * size + nx) as usize]
                    })
                })
            {
                map.cells[i].ground = 0x56;
                map.cells[i].object = Some(
                    *[0xdc9, 0xdcb, 0xdda, 0xdda, 0xdd9, 0xdd8]
                        .choose(&mut rng)
                        .unwrap(),
                );
            } else if floors[i] && rng.gen_ratio(1, 35) {
                map.cells[i].object = Some(rng.gen_range(0xdd4..=0xdd7));
            }
        }
    }
    for (i, r) in rooms
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 0 && *i != boss)
    {
        let (cx, cy) = center(r);
        let placements = match i % 3 {
            0 => vec![
                (0, 0, FIRE),
                (-3, 0, SHAMAN),
                (3, 0, HUNTER),
                (0, -3, WARRIOR),
                (0, 3, WARRIOR),
                (-2, 2, SHAMAN),
            ],
            // Four braziers stand around each totem, with skull spears scattered nearby: Ds8-XYtJ2W8 (2012-04-08),
            // rWHgjbJ0HTk (2012-02-22), hXBv1mpzosw (2012-05-03); the offsets are estimates from those views.
            1 => {
                let mut v = vec![(0, 0, TOTEM)];
                v.extend([(-3, -3), (3, -3), (-3, 3), (3, 3)].map(|(dx, dy)| (dx, dy, BRAZIER)));
                for _ in 0..rng.gen_range(4..=6) {
                    let (dx, dy) = ring_cell(&mut rng, 4.0..5.0);
                    if dx.abs() != 3 || dy.abs() != 3 {
                        v.push((dx, dy, SPEAR));
                    }
                }
                v
            }
            _ => vec![(0, 0, BASILISK), (-2, 0, BABY), (2, 0, BABY)],
        };
        for (dx, dy, k) in placements {
            map.cells[((cy + dy) * size + cx + dx) as usize].object = Some(k);
        }
    }
    let (cx, cy) = center(&rooms[boss]);
    // A rounded Dark Cobblestone patch about nine tiles across, with dirt holes: vNg3VKzwq-Q (2012-08-16),
    // N1PAbAGaZXI (2012-08-07) and the minimap of BrSPxHZtefU (2012-03-16). The one-in-ten hole share is an estimate.
    for dy in -5i32..=5 {
        for dx in -5i32..=5 {
            if dx * dx + dy * dy <= 20 {
                let c = &mut map.cells[((cy + dy) * size + cx + dx) as usize];
                c.object = None;
                if (dx, dy) == (0, 0) || !rng.gen_ratio(1, 10) {
                    c.ground = 0x01;
                }
            }
        }
    }
    // The totems stand on the diagonals about six tiles out (BrSPxHZtefU minimap, t=56); an estimate, +/-1 tile.
    for (dx, dy) in [(-6, -6), (6, -6), (-6, 6), (6, 6)] {
        map.cells[((cy + dy) * size + cx + dx) as usize].object = Some(BOSS_TOTEM);
    }
    // A band of skull spears rings the cobble (about 11 in one 15-tile view, uz0RDf-IYUM 2012-02-18 and
    // vNg3VKzwq-Q), and braziers burn at the clearing's edge (23ab18pdL3k 2012-02-16 t=124-134).
    // Twenty spears and eight braziers are estimates from those views.
    for k in 0..20 {
        let a = (k as f32 * 18. + rng.gen_range(-6.0..6.0)).to_radians();
        let r = rng.gen_range(6.0..8.0);
        let (dx, dy) = ((r * a.cos()).round() as i32, (r * a.sin()).round() as i32);
        let c = &mut map.cells[((cy + dy) * size + cx + dx) as usize];
        if c.object != Some(BOSS_TOTEM) {
            c.object = Some(SPEAR);
        }
    }
    for k in 0..8 {
        let a = (22.5 + k as f32 * 45.).to_radians();
        let (dx, dy) = (
            (10. * a.cos()).round() as i32,
            (10. * a.sin()).round() as i32,
        );
        map.cells[((cy + dy) * size + cx + dx) as usize].object = Some(BRAZIER);
    }
    map.cells[(cy * size + cx) as usize].object = Some(BOSS);
    let c = &mut map.cells[(100 * size + 60) as usize];
    c.object = Some(0x703);
    c.region = 1;
    for c in &map.cells {
        ensure!(
            content.grounds.contains_key(&c.ground),
            "unknown Jungle ground"
        );
        if let Some(k) = c.object {
            content.get(k)?;
        }
    }
    tracing::info!(
        seed,
        rooms = rooms.len(),
        boss_room = boss,
        layout = ?rooms,
        "generated branching Forbidden Jungle"
    );
    Ok(map)
}
