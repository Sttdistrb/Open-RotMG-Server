use crate::{
    content::{Cell, Content, Map},
    encounter::{Anchor, Motion, Profile},
};
use anyhow::{Context, Result, ensure};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use std::{collections::BTreeMap, sync::LazyLock};

const MAX_ROOMS: usize = 30;
// Skipped bat rooms retain their broods; leave headroom for Ruthven's overlapping cohorts.
pub const SUMMON_LIMIT: usize = (MAX_ROOMS + 2) * 4 * 20;

pub const BOSS: u16 = 0x1720;
/// Lord Ruthven's own bats, which escort him in both bat forms (Release 7.0 server data (early 2013), manorOfTheImmortals.xml
/// "Vampire Bat").
pub const BAT: u16 = 0x1721;
pub const CREATURE: u16 = 0x1722;
/// Bat Swarm 1 and 2: the invisible leaders of his second and third bat groups, each with 10 swarmers (ESCORT, CHASER).
pub const SWARM: u16 = 0x1723;
pub const ESCORT: u16 = 0x1724;
pub const DECOY: u16 = 0x1725;
pub const CHASER: u16 = 0x1726;
/// The room and treasure-coffin bat, the one that gives experience.
pub const SWARMER: u16 = 0x1727;
pub const COFFIN: u16 = 0x1737;
pub const FERATU: u16 = 0x1738;
pub const BOOKCASE: u16 = 0x181a;
pub const ROCK: u16 = 0x172a;
pub const KAGE: u16 = 0x6db;
pub const MINE: u16 = 0x6da;
pub const GRAVE: u16 = 0x181f;
pub const ROSTER: [u16; 18] = [
    BOSS, BAT, CREATURE, SWARM, ESCORT, DECOY, CHASER, 0x1727, 0x1728, 0x1729, ROCK, 0x172b,
    0x172c, COFFIN, FERATU, KAGE, MINE, GRAVE,
];

// Lord Ruthven runs the state machine of Release 7.0 server data (early 2013), manorOfTheImmortals.xml "Lord Ruthven", wherever 2012
// footage did not measure something else (OvCgRMN_JAw 2012-05-23, Dn8ki2prSr0 2012-07-15, YJQPDEw20f4 2012-10-03, I0XgIrF-BTQ 2012-12-22):
// - Ini: he wakes when a player comes within 9 tiles or he has lost 0.5 % of his HP.
// - Regular (daggers, the only state he can be hurt in): the first time his HP drops below 65 %, 35 % and 8 % he goes to ThrowOff at
//   once. Otherwise, after 3 s he throws his coffins if no Coffin Creature lives; while one lives the daggers go on to 7 s and he turns
//   into bats with no throw. In Dn8ki2prSr0 the coffins thrown at t=47.0-47.8 land by 48.5 and time out at 20 s, and the next throw
//   without rings comes at t=69.8-70.3, 8 s into the dagger phase that began at t=61.5-62.0. A solo fight of about 7 cycles,
//   ZMEoPxGD8IQ 2012-07-27, shows 3 ring events only (t=377.63 two rings 0.85 s apart, 0° then 8°; t=419.15; t=465.93 five rings of 24
//   and 12 shots), throws without rings after walking back to his spawn (t=359.7-360.97, 398.05) and none while creatures lived.
// - ThrowOff (the sprite change and the rings), 2 s at 65 % and 35 %, 3 s at 8 %; then ThrowCoffins: back to his spawn for 1 s, four
//   coffins, and 0.2 s later his bats. The 2012 timings fit: ring 1 to the throw ≤3.07 s at 65 % (YJQPDEw20f4 t=211.93-215.0) and
//   3.7 s at 8 % (Dn8ki2prSr0 t=87.92-91.6).
// - TurnIntoBats above 80 % HP (68 % after a throw): invisible, he charges with 15 bats for 10 s. DualSwarms below: 1.6 s back to his
//   spawn, then three groups of 10 bats part west, east and north and charge for 10 s, and all regroup at his spawn. Then TurnBack: 1 s
//   invincible while he reappears.
pub const WAKE: f32 = 9.;
/// The ThrowOff gates, in tenths of a percent of his maximum HP.
pub const GATES: [i32; 3] = [650, 350, 80];
pub const DAGGERS_MS: u64 = 3000;
pub const DAGGERS_MAX_MS: u64 = 7000;
/// ThrowOff lasts 2 s at the first two gates and 3 s at the last.
pub const RINGS_MS: [u64; 3] = [2000, 2000, 3000];
/// ThrowCoffins: he returns to his spawn for 1 s, throws, and turns into bats 0.2 s later.
pub const POSITION_MS: u64 = 1000;
pub const THROW_MS: u64 = 1200;
/// The coffins land 8.5 tiles out and fly ≈1.0-1.4 s (2012 footage, 5 throws).
pub const THROW_RANGE: f32 = 8.5;
pub const COFFIN_FLIGHT_MS: u64 = 1200;
pub const BATS_MS: u64 = 10000;
pub const BAT_ESCORT: usize = 15;
/// DualSwarms: Position 1.6 s, Split 0.6 s, Part 1 s, Attack 10 s, Regroup 1 s, then TurnBack.
pub const SWARMS_MS: [u64; 5] = [1600, 2200, 3200, 13200, 14200];
pub const SWARM_SIZE: usize = 10;
pub const REFORM_MS: u64 = 1000;
/// Lord Ruthven's states (`stage`); each dagger band and each gate is its own state, so a state fixes his weapons.
pub mod ruthven {
    pub const DAGGERS: u64 = 1;
    pub const RINGS: u64 = 4;
    pub const THROW: u64 = 7;
    pub const BATS: u64 = 8;
    pub const SWARMS: u64 = 9;
    pub const REFORM: u64 = 10;
}
/// Dagger volleys grow 3 → 5 → 18 over the fight; the count is chosen once, when the dagger phase starts (Release 7.0 state Choose),
/// and 2012 footage saw it change only between cycles. The 2012 bands sit at about two thirds and one third of his HP (YJQPDEw20f4,
/// one fight), and the 18-ring already flew at about a third (YJQPDEw20f4 t=248.43), so the XML's 9-dagger band below 50 % is not used.
pub fn band(hp: i32) -> u64 {
    if hp * 3 > 15000 * 2 {
        0
    } else if hp * 3 > 15000 {
        1
    } else {
        2
    }
}
/// Count and spacing per band: 12° (XML Daggers1; 10-12° in YJQPDEw20f4 t=209.13), 15° and exactly 20° (a full ring of 18).
pub fn daggers(band: u64) -> (usize, f32) {
    [(3, 12.), (5, 15.), (18, 20.)][band as usize]
}
/// The rings of each ThrowOff gate: (delay after the sprite change in ms, shots, rotation in degrees). Release 7.0 fires P1's rings
/// 0.8 s apart, P2's 0.4 s apart (its fourth never fires before the 2 s exit) and five at 8 %, alternating 24 × 15° and 12 × 30°,
/// every other ring turned 8°. 2012 footage puts ring 1 0.13-0.25 s after the sprite change (YJQPDEw20f4 t=249.57-249.80, ring 2
/// ≈+8°), where the XML waits 1.0 s (0.6 s at 8 %), so each set starts at 0.2 s.
pub fn rings(gate: usize) -> &'static [(u64, usize, f32)] {
    const RINGS: [&[(u64, usize, f32)]; 3] = [
        &[(200, 24, 0.), (1000, 24, 8.)],
        &[(200, 24, 0.), (600, 24, 8.), (1000, 24, 0.)],
        &[
            (200, 24, 0.),
            (600, 12, 8.),
            (1000, 24, 0.),
            (1400, 12, 8.),
            (1800, 24, 0.),
        ],
    ];
    RINGS[gate]
}
/// A Release 7.0 speed `s` moves 5·s tiles/s (Release 7.0 server data (early 2013), behavior.cc `speed_ * dt * 5`); the engine divides
/// NPC speeds by 1.5.
pub const fn xml_speed(s: f32) -> f32 {
    s * 7.5
}
/// A measured speed in tiles/s, as the engine's NPC speed.
pub const fn tiles_per_s(measured: f32) -> f32 {
    measured * 1.5
}
/// Hall enemies' Release 7.0 attack loops.
pub mod guard {
    /// Armor Guard states: Barrage 3.8 s, SlowShot 3.8 s, BombToss 6.2 s; each picks one of the other two at random.
    pub const BARRAGE: u64 = 0;
    pub const SLOW_SHOT: u64 = 1;
    pub const BOMB_TOSS: u64 = 2;
    pub const MS: [u64; 3] = [3800, 3800, 6200];
    /// RockBomb: thrown at a player within 8 tiles every 3 s in BombToss; it lands 1.5 s later and bursts into 8 spikes.
    pub const TOSS_RANGE: f32 = 8.;
    pub const TOSS_MS: u64 = 3000;
}
/// RockBomb: in 2012 a rock that nobody killed was gone 0.48 s (wRCpJLqPxLw 2012-07-25 t=38.77-39.24) and 0.70 s (ZMEoPxGD8IQ
/// 2012-07-27 t=183.17-183.87, with a ring of 8 lavender spikes ≈45° apart on the world axes) after it appeared, where Release 7.0
/// server data (early 2013), manorOfTheImmortals.xml "RockBomb" waits 1.8 s (Explode initialDelay); 0.6 s is within a 200 ms server tick
/// of both. The red burst as it appears is the toss placeholder's red Nova (Release 7.0 server data (early 2013), behavior.cc
/// `ObjectTossBehavior::Toss`: a placeholder that decays in a red Nova after 1.5 s), not the spikes.
pub const ROCK_FUSE_MS: u64 = 600;
/// Coffin Creature: Shut 0.4 s, Opening 0.6 s, Shoot 3 s (one shot per server tick from 0.2 s), Closing 0.6 s, again and again; the
/// 123.5.1 client animates the lid on the same 4.6 s loop.
pub const CREATURE_OPEN_MS: u64 = 1000;
pub const CREATURE_FIRE_MS: u64 = 3000;
pub const CREATURE_CYCLE_MS: u64 = 4600;
pub const CREATURE_LIFE_MS: u64 = 20000;
/// The independent Lil Feratu rolls of a Coffin Creature's death (MetamorphoseAtDeath × 4).
pub const FERATU_ROLLS: [f64; 4] = [0.5, 0.5, 0.4, 0.3];
/// A treasure coffin wakes below 65 % HP: half the time a Coffin Creature, else a 2 s wave of 1 Nosferatu and up to 4 × 8 Vampire Bat
/// Swarmers (2012: it reacted between the read-outs 15319 and 12993 HP, uOYS8_HhIZ4 2012-08-29 t=136.6-137.0; 15-25 bats seen).
pub const COFFIN_WAKE: i32 = 650;
pub const COFFIN_WAVE_MS: u64 = 2000;
pub fn initial_condition(kind: u16) -> i32 {
    use crate::condition::{ARMORED, INVINCIBLE, bit};
    match kind {
        0x1729 => bit(ARMORED),
        // Size-zero anchors must not absorb native shots or show protection icons.
        SWARM | DECOY => bit(INVINCIBLE),
        _ => 0,
    }
}
pub fn profile(kind: u16) -> Profile {
    use Motion::*;
    let (motion, speed, range) = match kind {
        BOSS => (WanderHome { radius: 1. }, 1., 30.),
        // Bat speeds are straight flights in YJQPDEw20f4 (2012-10-03), which plays at 1.0× (its SPD-57 warrior tops out at
        // 8.3 tiles/s), scaled by 2.25 like the Hellhounds below. Room Swarmers fly ≈6.5 tiles/s (24 flights t=88-106, IQR
        // 6.3-6.7); Ruthven's bats ≈6.0 (9 flights t=220-229, IQR 5.7-6.5; others hover in the cloud). His three groups were
        // never told apart on screen, so all of them take that speed. Release 7.0 server data (early 2013), manorOfTheImmortals.xml:
        // his bats Protect their leader (back once more than 2 tiles off, until within 0.75) and wander between; Swarmers Charge
        // within 10 tiles, cooldown 0.6 s, and wander 6.25 tiles/s between.
        BAT | ESCORT | CHASER => (
            Protect {
                anchor: Anchor::Parent,
                distance: 0.75,
            },
            6. * 2.25,
            1.,
        ),
        SWARMER => (
            Charge {
                sight: 10.,
                cooldown: 600,
                delay: 0,
                stop: 0.1,
                idle: tiles_per_s(6.25),
            },
            6.5 * 2.25,
            1.,
        ),
        // Bat Swarm 1 and 2 are invisible: they part 4 tiles at 10 tiles/s, then Charge at 10 tiles/s within 12 tiles (Release 7.0
        // server data (early 2013), manorOfTheImmortals.xml "Bat Swarm 1" states Part and Attack).
        SWARM | DECOY => (
            Charge {
                sight: 12.,
                cooldown: 0,
                delay: 0,
                stop: 0.1,
                idle: 0.,
            },
            10. * 2.25,
            0.,
        ),
        CREATURE | COFFIN | ROCK => (Stationary, 0., 10.),
        KAGE | MINE | GRAVE => (Stationary, 0., 20.),
        0x1728 => (
            Chase {
                sight: 10.,
                stop: 1.,
            },
            2.,
            10.,
        ),
        // The Armor Guard only wanders, at 1.25 tiles/s (Release 7.0 server data (early 2013), manorOfTheImmortals.xml "Armor Guard").
        0x1729 => (Wander, 1.25 * 2.25, 10.),
        // Hellhounds dash at ≈9.5 tiles/s and stop ≈1.5 tiles short (two hounds, wRCpJLqPxLw 2012-07-25 at 1.00×); `speed` here is
        // divided by 1.5 below and again by the engine, so the measured speed is scaled by 2.25. Release 7.0 server data (early 2013),
        // manorOfTheImmortals.xml "Hellhound": a dash locks on within 16 tiles, 2.6 s apart, and it wanders 3.5 tiles/s between.
        0x172b => (
            Charge {
                sight: 16.,
                cooldown: 2600,
                delay: 0,
                stop: 1.5,
                idle: tiles_per_s(3.5),
            },
            9.5 * 2.25,
            10.,
        ),
        // Hit and run (Release 7.0 server data (early 2013), manorOfTheImmortals.xml "Lesser Bald Vampire" and "Lil Feratu"): follow
        // at 4 tiles/s for 2 s, rest 2.6 s, back off, charge, wander. `World::manor_movement` runs the whole bucket.
        0x172c | FERATU => (
            Follow {
                sight: 10.,
                stop: 2.,
                idle: tiles_per_s(if kind == FERATU { 4. } else { 2.5 }),
                duration: 2000,
                cooldown: 2600,
            },
            4. * 2.25,
            10.,
        ),
        _ => unreachable!("unregistered Manor actor {kind:#x}"),
    };
    Profile {
        motion,
        // Phoenix integrates legacy speed/1.5; these are not NR-Core movement rates.
        speed: speed / 1.5,
        range,
        interval: 100,
    }
}

/// Every layout tunable. TKR = the live-instance capture behind data/manor-templates.json (data/README.md); "maps" =
/// TKR plus six independent full-map minimap screenshots (2013-2023), checked against 154 period runs on video.
pub mod tuning {
    use std::ops::RangeInclusive;
    /// Rooms strictly between start and boss: always 9 (JP wiki; all 7 maps, plus the runner hall in the boss).
    pub const PATH_ROOMS: usize = 9;
    /// Side branches off the start or path rooms (maps: 2-4) sharing 14-18 ordinary rooms (maps: 14-18).
    pub const BRANCHES: RangeInclusive<usize> = 2..=4;
    pub const BRANCH_ROOMS: RangeInclusive<usize> = 14..=18;
    /// Rooms in one branch: maps 1-11.
    pub const BRANCH_MAX: usize = 11;
    /// Chance a branch room hangs off an earlier room of its branch, not the last (maps: about 8 of 113 rooms).
    pub const FORK: f64 = 0.07;
    /// Corridor tiles between two joined sockets: 1-9, near uniform in the five tile-exact maps (124 corridors).
    pub const CORRIDOR: RangeInclusive<i32> = 1..=9;
    /// Least empty tiles between templates that are not joined: TKR minimum 1.
    pub const CLEARANCE: i32 = 1;
    /// Template (weight, most copies per run): instance counts in the five tile-exact layouts (TKR capture,
    /// 2014/2015/2017/2023 minimaps) and the most copies in any one of them. `l_room_b` is `l_room` turned 180
    /// degrees; templates below `cell_block` are shape-exact minimap cuts.
    pub const ROOM_WEIGHTS: [(&str, f64, usize); 30] = [
        ("l_room", 4.0, 3),
        ("l_room_b", 3.0, 2),
        ("pillared", 10.0, 3),
        ("portrait", 3.0, 2),
        ("gallery", 6.0, 2),
        ("gallery_plain", 5.0, 1),
        ("library_ring", 3.0, 1),
        ("cross_library", 3.0, 1),
        ("alcove", 4.0, 2),
        ("colonnade", 9.0, 3),
        ("big_rug", 3.0, 1),
        ("long_hall", 5.0, 2),
        ("t_room", 5.0, 1),
        ("brick_hall", 4.0, 2),
        ("closet_hall", 4.0, 2),
        ("cell_block", 3.0, 2),
        ("chamber", 3.0, 2),
        ("cross_small", 3.0, 2),
        ("gallery_16x13", 2.0, 2),
        ("gallery_long", 2.0, 1),
        ("hall_12x20", 6.0, 2),
        ("hall_16x17", 3.0, 2),
        ("hall_16x22", 5.0, 4),
        ("notched", 5.0, 3),
        ("octagon", 1.0, 1),
        ("pillared_wide", 6.0, 5),
        ("purple_20x20", 3.0, 1),
        ("rug_16x16", 6.0, 3),
        ("rug_16x16b", 2.0, 2),
        ("rug_18x14", 5.0, 3),
    ];
    /// Octagon ("bottle") vs moat start: 23 vs 9 of the Apr-Dec 2012 runs on video.
    pub const START_WEIGHTS: [(&str, f64); 2] = [("start", 23.0), ("start_moat", 9.0)];
    /// Hidden rooms behind a bookshelf door on an unused socket: 1-2 per map (TKR: one unopened door). The 12x10 and
    /// 13x14 shapes each appear in 4 of 6 maps.
    pub const VAULTS: RangeInclusive<usize> = 1..=2;
    pub const VAULT_WEIGHTS: [(&str, f64, usize); 2] = [("vault", 1.0, 1), ("vault_b", 1.0, 1)];
    /// Where a room enemy stands: the room centre (each next one on the nearest free floor), within `SALT` tiles of it, or anywhere.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Place {
        Center,
        CenterPlusSalt,
        Anywhere,
    }
    pub const SALT: f32 = 1.5;
    /// Room enemies: (kind, chance, fewest, most, place); every entry rolls on its own. A branch-end room (the last room of a side
    /// branch) uses `BRANCH_END`; any other room one of `ROOM_SETS` (Release 7.0 server data (early 2013), dungeons.xml "Manor of the
    /// Immortals" rooms branchEnd and default).
    pub type Set = &'static [(u16, f64, usize, usize, Place)];
    pub const BRANCH_END: Set = &[
        (0x172b, 0.3, 2, 4, Place::Center),
        (0x1729, 0.3, 2, 3, Place::Anywhere),
        (0x1728, 0.3, 2, 3, Place::CenterPlusSalt),
        (super::COFFIN, 0.1, 1, 2, Place::CenterPlusSalt),
    ];
    pub const ROOM_SETS: [Set; 4] = [
        &[
            (0x172b, 0.2, 2, 4, Place::Center),
            (super::SWARMER, 0.2, 10, 20, Place::Anywhere),
            (0x1729, 0.2, 2, 3, Place::Anywhere),
            (0x1728, 0.2, 1, 2, Place::CenterPlusSalt),
            (0x172c, 0.2, 4, 7, Place::Center),
        ],
        &[
            (0x172b, 0.2, 1, 2, Place::Center),
            (super::SWARMER, 0.2, 8, 15, Place::Anywhere),
            (0x172c, 0.2, 2, 4, Place::Center),
            (0x1729, 0.2, 1, 2, Place::Anywhere),
        ],
        &[
            (0x172b, 0.2, 1, 2, Place::Center),
            (super::SWARMER, 0.2, 5, 10, Place::Anywhere),
            (0x172c, 0.2, 2, 5, Place::Center),
            (0x1729, 0.2, 1, 2, Place::Anywhere),
            (0x1728, 0.2, 1, 2, Place::CenterPlusSalt),
        ],
        &[(super::SWARMER, 0.5, 5, 12, Place::Anywhere)],
    ];
    /// Largest layout: the five tile-exact maps span 161-237 x 168-238 tiles; larger plans are redrawn.
    pub const MAX_EXTENT: i32 = 240;
    /// The layout's bounding box is centred in this square world.
    pub const WORLD: i32 = 256;
}

#[derive(serde::Deserialize)]
struct Library {
    legend: BTreeMap<char, (String, String)>,
    templates: BTreeMap<String, Template>,
}
#[derive(serde::Deserialize)]
struct Template {
    ports: Vec<(char, i32)>,
    rows: Vec<String>,
}
impl Template {
    fn size(&self) -> (i32, i32) {
        let w = self.rows.iter().map(|r| r.len()).max().unwrap_or(0);
        (w as i32, self.rows.len() as i32)
    }
}
static LIBRARY: LazyLock<Library> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../data/manor-templates.json"))
        .expect("data/manor-templates.json is a valid template library")
});

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}
impl Rect {
    /// The cell `along` this rect's `side` edge, `out` cells outside it.
    fn at(self, side: char, along: i32, out: i32) -> (i32, i32) {
        match side {
            'N' => (self.x + along, self.y - out),
            'S' => (self.x + along, self.y + self.h - 1 + out),
            'W' => (self.x - out, self.y + along),
            _ => (self.x + self.w - 1 + out, self.y + along),
        }
    }
    fn span(a: (i32, i32), b: (i32, i32)) -> Rect {
        Rect {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs() + 1,
            h: (a.1 - b.1).abs() + 1,
        }
    }
    fn grow(self, g: i32) -> Rect {
        Rect {
            x: self.x - g,
            y: self.y - g,
            w: self.w + 2 * g,
            h: self.h + 2 * g,
        }
    }
    fn overlaps(self, o: Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }
}
fn opposite(side: char) -> char {
    match side {
        'N' => 'S',
        'S' => 'N',
        'W' => 'E',
        _ => 'W',
    }
}

struct Link {
    parent: usize,
    port: usize,
    own: usize,
    len: i32,
    secret: bool,
}
struct Node {
    name: &'static str,
    t: &'static Template,
    rect: Rect,
    link: Option<Link>,
}
impl Node {
    /// The corridor between this node and its parent (Bricks columns included).
    fn corridor(&self, nodes: &[Node]) -> Option<Rect> {
        let l = self.link.as_ref()?;
        let p = &nodes[l.parent];
        let (side, along) = p.t.ports[l.port];
        Some(Rect::span(
            p.rect.at(side, along - 1, 1),
            p.rect.at(side, along + 4, l.len),
        ))
    }
}
/// Ports of node `p` that no link uses.
fn free(nodes: &[Node], p: usize) -> Vec<usize> {
    let used = |i: usize| {
        nodes[p].link.as_ref().is_some_and(|l| l.own == i)
            || nodes.iter().any(|n| {
                n.link
                    .as_ref()
                    .is_some_and(|l| (l.parent, l.port) == (p, i))
            })
    };
    (0..nodes[p].t.ports.len()).filter(|&i| !used(i)).collect()
}

/// Hang a template from `pool` (with at least `need` ports) off a free port of `p` facing one of `sides`, through a
/// straight 4-wide corridor, keeping `CLEARANCE` from every other template and corridor.
fn attach(
    nodes: &mut Vec<Node>,
    p: usize,
    pool: &[(&'static str, f64, usize)],
    need: usize,
    sides: &str,
    secret: bool,
    rng: &mut StdRng,
) -> Option<usize> {
    use tuning::*;
    let ports: Vec<_> = free(nodes, p)
        .into_iter()
        .map(|i| (i, nodes[p].t.ports[i]))
        .filter(|(_, (side, _))| sides.contains(*side))
        .collect();
    let fits = |t: &Template, side: char| {
        t.ports.len() >= need && t.ports.iter().any(|q| q.0 == opposite(side))
    };
    // The L-room is seen turned both ways (footage, TKR): a draw may place either orientation.
    let twin = |name: &str| match name {
        "l_room" => Some("l_room_b"),
        "l_room_b" => Some("l_room"),
        _ => None,
    };
    let fit = |name: &str| ports.iter().any(|q| fits(&LIBRARY.templates[name], q.1.0));
    // Template first, among those that fit a free port, so weights hold; then a few placements of it (or its twin).
    for _ in 0..16 {
        let usable: Vec<_> = pool
            .iter()
            .filter(|e| nodes.iter().filter(|n| n.name == e.0).count() < e.2)
            .filter(|e| fit(e.0) || twin(e.0).is_some_and(fit))
            .collect();
        let &&(picked, _, _) = usable.choose_weighted(rng, |e| e.1).ok()?;
        for name in std::iter::once(picked).chain(twin(picked)) {
            let Some(&(_, _, cap)) = pool.iter().find(|e| e.0 == name) else {
                continue;
            };
            if nodes.iter().filter(|n| n.name == name).count() >= cap {
                continue;
            }
            let t = &LIBRARY.templates[name];
            let fitting: Vec<_> = ports.iter().filter(|q| fits(t, q.1.0)).collect();
            for _ in 0..8 {
                let Some(&&(port, (side, along))) = fitting.choose(rng) else {
                    break;
                };
                let mine: Vec<_> = (0..t.ports.len())
                    .filter(|&j| t.ports[j].0 == opposite(side))
                    .collect();
                let &own = mine.choose(rng)?;
                let len = rng.gen_range(CORRIDOR);
                let (w, h) = t.size();
                let (tx, ty) = nodes[p].rect.at(side, along, len + 1);
                let (ax, ay) = Rect { x: 0, y: 0, w, h }.at(opposite(side), t.ports[own].1, 0);
                let rect = Rect {
                    x: tx - ax,
                    y: ty - ay,
                    w,
                    h,
                };
                let node = Node {
                    name,
                    t,
                    rect,
                    link: Some(Link {
                        parent: p,
                        port,
                        own,
                        len,
                        secret,
                    }),
                };
                let hall = node.corridor(nodes)?;
                let crowded = nodes.iter().any(|n| {
                    n.rect.grow(CLEARANCE).overlaps(rect)
                        || n.rect.overlaps(hall)
                        || n.corridor(nodes)
                            .is_some_and(|c| c.overlaps(hall) || c.overlaps(rect.grow(CLEARANCE)))
                });
                if !crowded {
                    nodes.push(node);
                    return Some(nodes.len() - 1);
                }
            }
        }
    }
    None
}

/// Grow the template tree: start, nine path rooms, the boss on a north port of the last, side chains, vaults.
fn plan(rng: &mut StdRng, name: &'static str) -> Option<(Vec<Node>, Vec<usize>)> {
    use tuning::*;
    const ANY: &str = "NESW";
    let t = &LIBRARY.templates[name];
    let (w, h) = t.size();
    let mut nodes = vec![Node {
        name,
        t,
        rect: Rect { x: 0, y: 0, w, h },
        link: None,
    }];
    let mut path = vec![0];
    for _ in 0..PATH_ROOMS {
        path.push(attach(
            &mut nodes,
            *path.last()?,
            &ROOM_WEIGHTS,
            2,
            ANY,
            false,
            rng,
        )?);
    }
    path.push(attach(
        &mut nodes,
        *path.last()?,
        &[("boss", 1.0, 1)],
        1,
        "N",
        false,
        rng,
    )?);
    // Split the branch rooms into chains; a chain may fork off an earlier room of its own.
    let rooms = rng.gen_range(BRANCH_ROOMS);
    let mut cuts = vec![0, rooms];
    while cuts.windows(2).any(|w| w[1] - w[0] > BRANCH_MAX) {
        cuts = (1..rooms).collect();
        cuts.shuffle(rng);
        cuts.truncate(rng.gen_range(BRANCHES) - 1);
        cuts.extend([0, rooms]);
        cuts.sort();
    }
    for len in cuts.windows(2).map(|w| w[1] - w[0]) {
        let roots: Vec<_> = path[..=PATH_ROOMS]
            .iter()
            .copied()
            .filter(|&p| !free(&nodes, p).is_empty())
            .collect();
        let mut branch = vec![*roots.choose(rng)?];
        for k in 0..len {
            let need = if k + 1 < len { 2 } else { 1 };
            let open: Vec<_> = branch[1..]
                .iter()
                .copied()
                .filter(|&b| !free(&nodes, b).is_empty())
                .collect();
            let at = match open.choose(rng) {
                Some(&b) if rng.gen_bool(FORK) => b,
                _ => *branch.last()?,
            };
            branch.push(attach(
                &mut nodes,
                at,
                &ROOM_WEIGHTS,
                need,
                ANY,
                false,
                rng,
            )?);
        }
    }
    // Hidden rooms hang north or west of a room (their doors face S or E; TKR's shelf door is on a north wall).
    for _ in 0..rng.gen_range(VAULTS) {
        (0..8).find_map(|_| {
            let hosts: Vec<_> = (1..nodes.len())
                .filter(|&i| nodes[i].name != "boss" && !nodes[i].name.starts_with("vault"))
                .filter(|&i| {
                    free(&nodes, i)
                        .iter()
                        .any(|&q| "NW".contains(nodes[i].t.ports[q].0))
                })
                .collect();
            let &host = hosts.choose(rng)?;
            attach(&mut nodes, host, &VAULT_WEIGHTS, 1, "NW", true, rng)
        })?;
    }
    let (x0, y0, x1, y1) = bounds(&nodes);
    (x1 - x0 <= MAX_EXTENT && y1 - y0 <= MAX_EXTENT).then_some((nodes, path))
}
fn bounds(nodes: &[Node]) -> (i32, i32, i32, i32) {
    let rects: Vec<_> = nodes.iter().map(|n| n.rect).collect();
    (
        rects.iter().map(|r| r.x).min().unwrap_or(0),
        rects.iter().map(|r| r.y).min().unwrap_or(0),
        rects.iter().map(|r| r.x + r.w).max().unwrap_or(0),
        rects.iter().map(|r| r.y + r.h).max().unwrap_or(0),
    )
}

/// The enemies of an ordinary room: a branch end rolls `BRANCH_END`, any other room one of `ROOM_SETS`.
fn room_pack(branch_end: bool, rng: &mut StdRng) -> Vec<(u16, tuning::Place)> {
    let set = if branch_end {
        tuning::BRANCH_END
    } else {
        *tuning::ROOM_SETS.choose(rng).unwrap()
    };
    let mut pack = vec![];
    for &(kind, chance, fewest, most, place) in set {
        if rng.gen_bool(chance) {
            pack.extend(std::iter::repeat_n(
                (kind, place),
                rng.gen_range(fewest..=most),
            ));
        }
    }
    pack
}

pub fn generate(content: &Content, seed: u64) -> Result<Map> {
    Ok(build(content, seed)?.0)
}

// Templates, sockets and corridors follow one live 2012-kit instance (TKR capture, data/README.md); the JP wiki
// gives the nine path rooms, the hidden rooms behind bookshelves and the hollow-shelf coffin/Nosferatu:
// https://wikiwiki.jp/rmd/Manor%20of%20the%20Immortals
fn build(content: &Content, seed: u64) -> Result<(Map, Vec<Node>, Vec<usize>)> {
    use tuning::*;
    const EMPTY: u8 = 0xff;
    const THRESHOLD: u8 = 0x6c;
    const CORRIDOR_FLOOR: u8 = 0xce;
    const BRICKS: u16 = 0x180a;
    const PILLAR: u16 = 0x180b;
    const SECRET: u8 = 250;
    let mut rng = StdRng::seed_from_u64(seed);
    // The start is drawn once, so redrawn plans keep the start weights.
    let &(start, _) = START_WEIGHTS.choose_weighted(&mut rng, |e| e.1)?;
    let (attempts, (mut nodes, path)) = (1..=1000)
        .find_map(|n| plan(&mut rng, start).map(|p| (n, p)))
        .context("Manor template tree did not fit in 1000 attempts")?;
    let (x0, y0, x1, y1) = bounds(&nodes);
    let (dx, dy) = ((WORLD - (x1 - x0)) / 2 - x0, (WORLD - (y1 - y0)) / 2 - y0);
    for n in &mut nodes {
        (n.rect.x, n.rect.y) = (n.rect.x + dx, n.rect.y + dy);
    }
    let ground = |name: &str| {
        content
            .ground_names
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(k, _)| *k)
            .with_context(|| format!("unknown Manor ground {name}"))
    };
    let object = |name: &str| {
        content
            .objects
            .values()
            .find(|o| o.name == name)
            .map(|o| o.kind)
            .with_context(|| format!("unknown Manor object {name}"))
    };
    let tiles = LIBRARY
        .legend
        .iter()
        .map(|(&c, (g, o))| {
            let g = if g.is_empty() { EMPTY } else { ground(g)? };
            let kind = match o.as_str() {
                "" => None,
                "spawn" => Some(0x703),
                "secret shelf" => Some(BOOKCASE),
                o => Some(object(o)?),
            };
            Ok((c, (g, kind, o == "secret shelf")))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let blank = Cell {
        ground: EMPTY,
        object: None,
        config: String::new(),
        terrain: 0,
        region: 0,
    };
    let mut map = Map {
        width: WORLD,
        height: WORLD,
        cells: vec![blank.clone(); (WORLD * WORLD) as usize],
        spawns: vec![],
    };
    let at = |(x, y): (i32, i32)| (y * WORLD + x) as usize;
    let mut floors = vec![vec![]; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for (y, row) in n.t.rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate().filter(|(_, c)| *c != ' ') {
                let p = (n.rect.x + x as i32, n.rect.y + y as i32);
                let &(ground, object, secret) = tiles
                    .get(&c)
                    .context("Manor template uses an unknown legend character")?;
                map.cells[at(p)] = Cell {
                    ground,
                    object,
                    region: if secret { SECRET } else { 0 },
                    ..blank.clone()
                };
                if object == Some(0x703) {
                    map.cells[at(p)].region = 1;
                    map.spawns.push((p.0 as f32 + 0.5, p.1 as f32 + 0.5));
                } else if object.is_none() && ground != THRESHOLD && content.grounds[&ground] > 0. {
                    floors[i].push(p);
                }
            }
        }
    }
    // Used sockets open as Pillar jambs around 4 Big Tile; corridors are 4 Slabs 2 between Bricks. A hidden room's
    // door keeps the host's jambs and stands 4 shelves on the threshold (TKR gallery north wall); its passage and
    // door are 2 Big Tile wide (2013-2023 minimaps).
    for n in &nodes {
        let Some(l) = &n.link else { continue };
        let p = &nodes[l.parent];
        let (side, along) = p.t.ports[l.port];
        for k in -1..=4 {
            let mut put = |q: (i32, i32), object: Option<u16>, ground: u8, region: u8| {
                map.cells[at(q)] = Cell {
                    ground,
                    object,
                    region,
                    ..blank.clone()
                };
            };
            let (jamb, inner) = if l.secret {
                (k == 0 || k == 3, k == 1 || k == 2)
            } else {
                (k == -1 || k == 4, (0..4).contains(&k))
            };
            let door = p.rect.at(side, along + k, 0);
            let own = n.rect.at(opposite(side), n.t.ports[l.own].1 + k, 0);
            if !l.secret {
                put(
                    door,
                    jamb.then_some(PILLAR),
                    if jamb { EMPTY } else { THRESHOLD },
                    0,
                );
            } else if (0..4).contains(&k) {
                put(door, Some(BOOKCASE), THRESHOLD, SECRET);
            }
            if jamb || inner {
                put(
                    own,
                    jamb.then_some(PILLAR),
                    if jamb { EMPTY } else { THRESHOLD },
                    0,
                );
            }
            for out in 1..=l.len {
                let q = p.rect.at(side, along + k, out);
                if inner {
                    put(
                        q,
                        None,
                        if l.secret { THRESHOLD } else { CORRIDOR_FLOOR },
                        0,
                    );
                } else if jamb || !l.secret {
                    put(q, Some(BRICKS), EMPTY, 0);
                }
            }
        }
    }
    for c in &mut map.cells {
        if c.object == Some(BOOKCASE) && c.region != SECRET {
            c.config = format!(
                "eff:{}",
                crate::condition::bit(crate::condition::INVINCIBLE)
            );
        }
    }
    // The first room past the start holds Hellhounds (Bleeding 6-8 s after entering in two 2012 runs; seven Hellhounds in TKR's first
    // room), and 2-3 Lesser Bald Vampires guarded a hidden coffin room. Other rooms mixed their enemies in 2012: an Armor Guard room
    // also held a Nosferatu and bats (RouEGVH0_eQ 2012-08-05, wRCpJLqPxLw 2012-07-25), as the generator's independent rolls below do.
    let leaf = |i: usize| {
        !path.contains(&i)
            && !nodes[i].name.starts_with("vault")
            && !nodes.iter().any(|n| {
                !n.name.starts_with("vault") && n.link.as_ref().is_some_and(|l| l.parent == i)
            })
    };
    for (i, n) in nodes.iter().enumerate() {
        if i == 0 || n.name == "boss" {
            continue;
        }
        let pack: Vec<(u16, Place)> = if n.name.starts_with("vault") {
            vec![(0x172c, Place::Anywhere); rng.gen_range(2..=3)]
        } else if i == path[1] {
            vec![(0x172b, Place::Anywhere); 4]
        } else {
            room_pack(leaf(i), &mut rng)
        };
        let center = (
            n.rect.x as f32 + n.rect.w as f32 / 2.,
            n.rect.y as f32 + n.rect.h as f32 / 2.,
        );
        let mut free = floors[i].clone();
        for (kind, place) in pack {
            let from_center =
                |p: &(i32, i32)| (p.0 as f32 + 0.5 - center.0).hypot(p.1 as f32 + 0.5 - center.1);
            let nearest = (0..free.len())
                .min_by(|&a, &b| from_center(&free[a]).total_cmp(&from_center(&free[b])));
            let near: Vec<_> = (0..free.len())
                .filter(|&k| from_center(&free[k]) <= SALT)
                .collect();
            let pick = match place {
                Place::Center => nearest,
                Place::CenterPlusSalt => near.choose(&mut rng).copied().or(nearest),
                Place::Anywhere => (!free.is_empty()).then(|| rng.gen_range(0..free.len())),
            };
            let Some(k) = pick else { break };
            map.cells[at(free.swap_remove(k))].object = Some(kind);
        }
    }
    for c in &map.cells {
        ensure!(
            content.grounds.contains_key(&c.ground),
            "unknown Manor ground {:#x}",
            c.ground
        );
        if let Some(k) = c.object {
            content.get(k)?;
        }
    }
    tracing::info!(
        seed,
        attempts,
        start = nodes[0].name,
        rooms = nodes.len(),
        vaults = nodes.iter().filter(|n| n.name.starts_with("vault")).count(),
        width = x1 - x0,
        height = y1 - y0,
        "generated Manor template tree"
    );
    Ok((map, nodes, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Cells reachable from spawn; destructible shelves count as passable.
    fn reach(content: &Content, map: &Map) -> Vec<bool> {
        let walk = |c: &Cell| {
            content.grounds[&c.ground] > 0.
                && c.object
                    .is_none_or(|k| !content.objects[&k].blocks || content.objects[&k].enemy)
        };
        let (sx, sy) = map.spawns[0];
        let mut seen = vec![false; map.cells.len()];
        let mut queue = VecDeque::from([(sy as i32 * map.width + sx as i32) as usize]);
        while let Some(i) = queue.pop_front() {
            if !seen[i] && walk(&map.cells[i]) {
                seen[i] = true;
                let w = map.width as usize;
                queue.extend([i - 1, i + 1, i - w, i + w]);
            }
        }
        seen
    }

    #[test]
    fn manor_rooms_roll_the_release_7_enemy_sets() {
        use tuning::Place;
        let mut rng = StdRng::seed_from_u64(7);
        let (mut empty, mut coffins) = (0, 0);
        for _ in 0..4000 {
            let pack = room_pack(false, &mut rng);
            let count = |kind| pack.iter().filter(|e| e.0 == kind).count();
            empty += usize::from(pack.is_empty());
            // Bat groups of 5-20 (sets of 10-20, 8-15, 5-10, 5-12), never with a coffin; at most one set's group of each kind.
            let bats = count(SWARMER);
            assert!(bats == 0 || (5..=20).contains(&bats), "{bats} bats");
            assert!(count(0x172b) <= 4 && count(0x1729) <= 3 && count(0x1728) <= 2);
            assert!(count(0x172c) <= 7 && count(COFFIN) == 0);
            for (kind, place) in &pack {
                let expected = match *kind {
                    0x172b | 0x172c => Place::Center,
                    0x1728 => Place::CenterPlusSalt,
                    _ => Place::Anywhere,
                };
                assert_eq!(*place, expected, "{kind:#x}");
            }
            let end = room_pack(true, &mut rng);
            assert!(
                end.iter()
                    .all(|e| matches!(e.0, 0x172b | 0x1729 | 0x1728 | COFFIN))
            );
            let ends = |kind| end.iter().filter(|e| e.0 == kind).count();
            assert!(ends(COFFIN) <= 2 && ends(0x172b) <= 4 && ends(0x1728) <= 3);
            coffins += usize::from(ends(COFFIN) > 0);
        }
        // An ordinary room is empty with P = (0.8^5 + 0.8^4 + 0.8^5 + 0.5) / 4 ≈ 0.39; a branch end holds coffins 10 % of the time.
        assert!((1400..1700).contains(&empty), "{empty} empty rooms");
        assert!((300..500).contains(&coffins), "{coffins} coffin rooms");
    }

    #[test]
    fn manor_rejects_a_plan_that_drops_a_requested_vault() {
        // Seed 22's first plan requests two vaults, but only one fits.
        let mut rng = StdRng::seed_from_u64(22);
        let &(start, _) = tuning::START_WEIGHTS
            .choose_weighted(&mut rng, |e| e.1)
            .unwrap();
        assert!(plan(&mut rng, start).is_none());
    }

    #[test]
    fn manor_tree_follows_the_capture_rules() {
        let content = Content::load(std::path::Path::new("data")).unwrap();
        for seed in 0..32 {
            let (map, nodes, path) = build(&content, seed).unwrap();
            assert!(
                tuning::VAULTS
                    .contains(&nodes.iter().filter(|n| n.name.starts_with("vault")).count()),
                "seed {seed}: hidden-room count"
            );
            // Nine rooms between start and boss, the boss hanging off a north-facing port (entered from the south).
            assert_eq!(path.len(), tuning::PATH_ROOMS + 2, "seed {seed}");
            let boss = *path.last().unwrap();
            let l = nodes[boss].link.as_ref().unwrap();
            assert!(nodes[boss].name == "boss" && nodes[l.parent].t.ports[l.port].0 == 'N');
            for w in path.windows(2) {
                assert_eq!(
                    nodes[w[1]].link.as_ref().unwrap().parent,
                    w[0],
                    "seed {seed}"
                );
            }
            // A tree without overlaps: every node but the start hangs off an earlier one.
            for (i, n) in nodes.iter().enumerate().skip(1) {
                assert!(n.link.as_ref().unwrap().parent < i);
                for o in &nodes[..i] {
                    assert!(!o.rect.overlaps(n.rect), "seed {seed}: overlap");
                }
            }
            // Every floor cell is reachable; the walk from spawn reaches Ruthven.
            let all = reach(&content, &map);
            let walkable = |c: &Cell| {
                content.grounds[&c.ground] > 0.
                    && c.object.is_none_or(|k| !content.objects[&k].blocks)
            };
            assert!(
                map.cells.iter().zip(&all).all(|(c, r)| *r || !walkable(c)),
                "seed {seed}: unreachable floor"
            );
            let ruthven = map
                .cells
                .iter()
                .position(|c| c.object == Some(BOSS))
                .unwrap();
            assert!(all[ruthven], "seed {seed}");
        }
    }
}
