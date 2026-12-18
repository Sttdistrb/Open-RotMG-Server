// Nut (Tomb Support), Geb (Tomb Attacker) and Bes (Tomb Defender) follow the Release 7.0 server XML
// (data/reference/release-7.0/xml/dungeons/tombOfTheAncients.xml). Their 2012 lines and wake order are in chat in
// Igu8lFDRHg0 (2012-08-29) t=961-1634: https://archive.org/details/youtube-Igu8lFDRHg0
use super::super::attacks::{Attack, Schedule};
use super::{
    ARTIFACTS, ARTIFACTS_TWO, IMPUDENCE, IN_BETWEEN, NEXT_PHASE, ORDER_ONE, ORDER_TWO, RAGE,
    TEAMWORK, WAITING, auto,
};
use crate::condition::{ARMOR_BROKEN, ARMORED, INVULNERABLE, STASIS_IMMUNE};
use crate::dungeon::tomb::{BES, BOSSES, GEB, NUT};
use anyhow::{Result, bail};

pub const SCARAB: u16 = 0xd1b;
/// Volleys of a looping child-state table: (time in the cycle, angle).
type Table = Vec<(u64, f32)>;
/// Order states loop a `Remind` child every 6 s.
pub const REMIND_MS: u64 = 6000;

/// `hitpointsLessThan` fractions, per mille of max HP, of the seven HP transitions.
pub fn thresholds(kind: u16) -> Result<[i64; 7]> {
    Ok(match kind {
        NUT => [989, 979, 900, 700, 500, 300, 60],
        GEB => [989, 979, 720, 600, 400, 200, 60],
        BES => [989, 979, 700, 550, 400, 250, 60],
        _ => bail!("not a Tomb boss: {kind:#x}"),
    })
}

/// The first transition of the current state that holds this tick, in XML order.
pub fn transition(kind: u16, phase: u64, age: u64, hp: i32, max: i32) -> Result<Option<u64>> {
    let limits = thresholds(kind)?;
    let below = |step: usize| i64::from(hp) * 1000 < i64::from(max) * limits[step];
    let after = |ms: u64, to: u64| (age >= ms).then_some(to);
    Ok(match phase {
        WAITING => below(0).then_some(IMPUDENCE),
        IMPUDENCE if below(1) => Some(TEAMWORK),
        IMPUDENCE => after(12000, WAITING),
        TEAMWORK if below(2) => Some(ORDER_ONE),
        TEAMWORK => after(if kind == NUT { 30000 } else { 60000 }, WAITING),
        ORDER_ONE => after(20000, IN_BETWEEN).or(below(3).then_some(ORDER_TWO)),
        ORDER_TWO => after(if kind == BES { 30000 } else { 20000 }, IN_BETWEEN)
            .or(below(4).then_some(ARTIFACTS)),
        ARTIFACTS => below(5).then_some(ARTIFACTS_TWO),
        ARTIFACTS_TWO => below(6).then_some(RAGE),
        IN_BETWEEN => after(10000, NEXT_PHASE).or(below(6).then_some(RAGE)),
        NEXT_PHASE => {
            // Geb's and Bes's lists name an earlier state for the lower bands; the HP transitions then chain onwards.
            let routes = if kind == NUT {
                [
                    (6, RAGE),
                    (5, ARTIFACTS_TWO),
                    (4, ARTIFACTS),
                    (3, ORDER_TWO),
                ]
            } else {
                [(6, RAGE), (5, ORDER_TWO), (4, ORDER_ONE), (3, ORDER_TWO)]
            };
            routes
                .into_iter()
                .find(|(step, _)| below(*step))
                .map(|(_, to)| to)
                .or(after(2000, IN_BETWEEN))
        }
        RAGE => None,
        _ => bail!("invalid Tomb boss phase {phase}"),
    })
}

/// `ConditionEffect`s applied once on entering a state: (effect, ms); 0 ms lasts the whole state.
pub fn conditions(kind: u16, phase: u64) -> &'static [(u8, u64)] {
    let bes = kind == BES;
    match phase {
        WAITING => &[(ARMORED, 0), (STASIS_IMMUNE, 0)],
        IMPUDENCE => &[(INVULNERABLE, 2000), (STASIS_IMMUNE, 0), (ARMORED, 12000)],
        TEAMWORK if bes => &[(ARMORED, 12000)],
        ORDER_ONE | ARTIFACTS if bes => &[
            (INVULNERABLE, 6000),
            (STASIS_IMMUNE, 6000),
            (ARMORED, 10000),
        ],
        ORDER_TWO if bes => &[
            (INVULNERABLE, 4000),
            (STASIS_IMMUNE, 6000),
            (ARMORED, 10000),
        ],
        ARTIFACTS_TWO if bes => &[
            (INVULNERABLE, 6000),
            (STASIS_IMMUNE, 6000),
            (ARMOR_BROKEN, 4000),
        ],
        ORDER_ONE | ORDER_TWO | ARTIFACTS | ARTIFACTS_TWO => {
            &[(INVULNERABLE, 6000), (STASIS_IMMUNE, 6000)]
        }
        RAGE if bes => &[(ARMORED, 3400), (INVULNERABLE, 2000), (STASIS_IMMUNE, 5000)],
        RAGE => &[(INVULNERABLE, 2000), (STASIS_IMMUNE, 5000)],
        IN_BETWEEN => &[(ARMOR_BROKEN, 3000), (STASIS_IMMUNE, 0)],
        _ => &[],
    }
}

/// The root `Say`, broadcast once when the boss appears.
pub fn wake_line(kind: u16) -> &'static str {
    match kind {
        NUT => "ENOUGH OF YOUR VANDALISM!",
        GEB => "YOU HAVE AWAKENED US!",
        _ => "THIS WILL NOW BE YOUR TOMB!",
    }
}

/// State `Say`s, each rolled once on entry: (probability, text).
pub fn lines(kind: u16, phase: u64) -> &'static [(f64, &'static str)] {
    const IMPUDENT: &str = "Impudence! I am an immortal, I needn't take you seriously.";
    match (kind, phase) {
        (NUT, WAITING) => &[
            (0.2, "We have ancient powers you have never seen before!"),
            (
                0.2,
                "Geb's scarab venom is quite nasty, I use it on my finest arrows!",
            ),
        ],
        (GEB, WAITING) => &[
            (
                0.2,
                "Imbeciles, don't think your attacks are special, we have mastered them long ago!",
            ),
            (
                0.2,
                "My ancient powers shall make even the most skilled tremble with fear!",
            ),
        ],
        (BES, WAITING) => &[
            (0.2, "You shall awe at my wonderous defense!"),
            (
                0.2,
                "The others use tricks, but I shall stun you with brute strength!",
            ),
        ],
        (NUT | GEB, IMPUDENCE) => &[(0.5, IMPUDENT)],
        (BES, IMPUDENCE) => &[(
            0.5,
            "Impudence! I am an immortal, I needn't waste time on you.",
        )],
        (BES, ORDER_ONE) => &[(1., "Nut, disable our foes!")],
        (BES, ORDER_TWO) => &[(1., "Geb, eradicate these cretins from our tomb!")],
        (NUT, ARTIFACTS) => &[(
            1.,
            "My artifacts shall make your lethargic lives end much more swiftly!",
        )],
        (GEB, ARTIFACTS) => &[(
            1.,
            "My artifacts shall destroy you from your soul to your flesh!",
        )],
        (BES, ARTIFACTS) => &[(1., "Nut, let them wish they were dead!")],
        (BES, ARTIFACTS_TWO) => &[(
            1.,
            "My artifacts shall prove my wall of defense is impenetrable!",
        )],
        (NUT, RAGE) => &[(1., "This cannot be! You shall not succeed!")],
        (GEB, RAGE) => &[(1., "Argh! You shall pay for your crimes!")],
        (BES, RAGE) => &[(0.5, "The end of your path is here!")],
        _ => &[],
    }
}

/// Whether the state loops a `Remind` child every 6 s.
pub fn reminds(kind: u16, phase: u64) -> bool {
    matches!(phase, TEAMWORK | ORDER_ONE) || phase == ORDER_TWO && kind != BES
}

/// The `Say` of a `Remind` child, rolled at 0.2 on each 6 s entry.
pub fn remind_line(kind: u16, phase: u64) -> Option<&'static str> {
    Some(match (kind, phase) {
        (NUT | GEB, ORDER_ONE) => "Bes, protect me at once!",
        (NUT, ORDER_TWO) => "Geb, eradicate these cretins from our tomb!",
        (GEB, ORDER_TWO) => "Nut, disable our foes!",
        _ => return None,
    })
}

/// Shots an `Order` adds to the follower's own, from the follower's projectiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Volley {
    /// TeamWork: 6×P0 auto every 5 s.
    Bolts,
    /// Geb's OrderProtection to Bes: 12×P2 auto every 0.8 s.
    Shields,
    /// Bes's OrderSupport to Nut: 1×P6 aimed every 5 s.
    Arrow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    /// Issued by a `Remind` child, so it starts again every 6 s.
    pub remind: bool,
    /// Invulnerable 2 s and Stasis Immune 2 s.
    pub shield: bool,
    /// `Orbit` around the orderer at radius 1: (XML speed, acquireRange).
    pub orbit: Option<(f32, f32)>,
    /// Black `Flash`, 0.1 s × 60.
    pub flash: bool,
    pub volley: Option<Volley>,
}

/// The `Order` the orderer's state gives `follower`, if any.
pub fn order(orderer: u16, phase: u64, follower: u16) -> Option<Order> {
    let guard = |speed| Order {
        remind: true,
        shield: true,
        orbit: Some((speed, 20.)),
        flash: true,
        volley: None,
    };
    Some(match (orderer, phase, follower) {
        (_, TEAMWORK, _) if follower != orderer && BOSSES.contains(&follower) => Order {
            remind: true,
            shield: true,
            orbit: None,
            flash: false,
            volley: Some(Volley::Bolts),
        },
        (NUT, ORDER_ONE, BES) => guard(1.6),
        (GEB, ORDER_ONE, BES) => Order {
            volley: Some(Volley::Shields),
            ..guard(1.6)
        },
        (NUT, ORDER_TWO, GEB) | (GEB, ORDER_TWO, NUT) => guard(1.7),
        (BES, ORDER_ONE, NUT) => Order {
            volley: Some(Volley::Arrow),
            ..guard(1.7)
        },
        (BES, ORDER_TWO, GEB) => Order {
            remind: false,
            ..guard(1.7)
        },
        (BES, ARTIFACTS, NUT) => Order {
            remind: false,
            shield: false,
            orbit: Some((1.8, 12.)),
            flash: true,
            volley: None,
        },
        _ => return None,
    })
}

/// `FollowOrders listenIds`: the bosses whose orders this boss obeys.
pub fn listens(kind: u16) -> [u16; 2] {
    match kind {
        NUT => [GEB, BES],
        GEB => [NUT, BES],
        _ => [NUT, GEB],
    }
}

/// Anchor `Orbit` per state: (radius, XML speed); GoInsane leaves it.
pub fn orbit(kind: u16, phase: u64) -> Option<(f32, f32)> {
    let table: [(f32, f32); 10] = match kind {
        NUT => [
            (4.8, 0.6),
            (4.8, 0.6),
            (4.8, 0.8),
            (4.2, 0.8),
            (4.2, 0.9),
            (4.2, 1.),
            (4.2, 0.9),
            (0., 0.),
            (6., 0.8),
            (4.2, 1.),
        ],
        GEB => [
            (5.8, 0.6),
            (5.8, 0.6),
            (5.8, 0.8),
            (5.8, 0.8),
            (5., 0.9),
            (5., 1.),
            (5., 1.1),
            (0., 0.),
            (7.2, 0.9),
            (7.2, 1.),
        ],
        _ => [
            (4., 0.6),
            (4., 0.6),
            (4., 0.6),
            (4., 0.65),
            (4., 0.7),
            (6., 0.75),
            (6., 0.8),
            (0., 0.),
            (8., 0.8),
            (4., 1.),
        ],
    };
    (phase != RAGE)
        .then(|| table.get(phase as usize).copied())
        .flatten()
}

/// GoInsane `StayCloseToSpawn`: (range, XML speed, check cooldown ms).
pub fn leash(kind: u16) -> (f32, f32, u64) {
    match kind {
        NUT => (10., 1.6, 3000),
        GEB => (7., 4., 10000),
        _ => (7., 1.6, 0),
    }
}

pub struct Heal {
    pub targets: &'static [u16],
    pub cooldown: u64,
    pub range: f32,
    pub max: usize,
    pub amount: i32,
}

/// Nut's `Heal`s per state; targets are tried in `targetIds` order.
pub fn heals(kind: u16, phase: u64) -> &'static [Heal] {
    const BOTH: &[u16] = &[BES, GEB];
    const fn heal(
        targets: &'static [u16],
        cooldown: u64,
        range: f32,
        max: usize,
        amount: i32,
    ) -> Heal {
        Heal {
            targets,
            cooldown,
            range,
            max,
            amount,
        }
    }
    const WAITING_HEALS: &[Heal] = &[heal(BOTH, 1600, 10., 1, 100), heal(BOTH, 2400, 4., 2, 100)];
    const IMPUDENT_HEALS: &[Heal] = &[heal(BOTH, 1600, 10., 1, 100), heal(BOTH, 2400, 6., 2, 100)];
    const TEAM_HEALS: &[Heal] = &[
        heal(&[BES], 500, 10., usize::MAX, 40),
        heal(BOTH, 1200, 10., 1, 100),
        heal(BOTH, 2000, 6., 2, 100),
    ];
    const PROTECT_HEALS: &[Heal] = &[heal(&[GEB], 500, 10., 2, 100)];
    const ARTIFACT_HEALS: &[Heal] = &[heal(&[GEB], 500, 10., 1, 40)];
    const BETWEEN_HEALS: &[Heal] = &[heal(&[BES], 500, 10., usize::MAX, 40)];
    if kind != NUT {
        return &[];
    }
    match phase {
        WAITING => WAITING_HEALS,
        IMPUDENCE => IMPUDENT_HEALS,
        TEAMWORK => TEAM_HEALS,
        ORDER_ONE => PROTECT_HEALS,
        ARTIFACTS => ARTIFACT_HEALS,
        IN_BETWEEN => BETWEEN_HEALS,
        _ => &[],
    }
}

/// `MakeMinions` per state: (child, cooldown ms, maxChildren), each counting only its own children.
pub fn makers(kind: u16, phase: u64) -> Vec<(u16, u64, usize)> {
    let artifacts = |base: u16, cooldown, caps: [usize; 3]| {
        (0..3).map(move |n| (base + n as u16, cooldown, caps[n]))
    };
    let scarabs = |cooldowns: [u64; 3]| cooldowns.into_iter().map(|c| (SCARAB, c, 4));
    match (kind, phase) {
        (NUT, ARTIFACTS) => artifacts(0xd1c, 28000, [3; 3]).collect(),
        (NUT, ARTIFACTS_TWO) => artifacts(0xd1c, 24000, [3; 3]).collect(),
        (NUT, RAGE) => artifacts(0xd1c, 16000, [3; 3]).collect(),
        (GEB, ORDER_ONE) => scarabs([10000; 3]).collect(),
        (GEB, ORDER_TWO) => scarabs([9000; 3]).collect(),
        (GEB, IN_BETWEEN) => scarabs([4000, 6000, 8000]).collect(),
        (GEB, ARTIFACTS) => scarabs([8000; 3])
            .chain(artifacts(0xd1f, 24000, [2; 3]))
            .collect(),
        (GEB, ARTIFACTS_TWO) => scarabs([7000; 3])
            .chain(artifacts(0xd1f, 20000, [2; 3]))
            .collect(),
        (GEB, RAGE) => scarabs([6500; 3])
            .chain(artifacts(0xd1f, 12000, [2; 3]))
            .collect(),
        (BES, ARTIFACTS) => artifacts(0xd22, 30000, [3, 2, 2]).collect(),
        (BES, ARTIFACTS_TWO) => artifacts(0xd22, 24000, [3, 2, 2]).collect(),
        (BES, RAGE) => artifacts(0xd22, 20000, [3, 2, 2]).collect(),
        _ => vec![],
    }
}

/// The boss an artifact orbits (`protecteeId`): artifact 1 of a set does not always orbit its maker.
pub fn artifact_boss(kind: u16) -> Option<u16> {
    Some(match kind {
        0xd1c | 0xd21 | 0xd24 => NUT,
        0xd1d | 0xd20 | 0xd22 => BES,
        0xd1e | 0xd1f | 0xd23 => GEB,
        _ => return None,
    })
}

/// Artifact `Orbit` XML speed (radius 2) and the `range` of its `Follow` fallback (acquire 20, speed 1.4).
pub fn artifact_motion(kind: u16) -> (f32, f32) {
    match kind {
        0xd1c..=0xd1e => (2.4, 3.),
        0xd1f..=0xd21 => (2.4, 4.),
        0xd22 => (2., 1.6),
        _ => (2.4, 1.6),
    }
}

pub fn artifact_attacks(kind: u16) -> Vec<Attack> {
    let fan = Attack::fan;
    match kind {
        // `angle="270"` on two targeted shots: one 135° to each side of the aim.
        0xd1c..=0xd1e => vec![fan(0, 1, 0., 2400, 16.), fan(1, 2, 270., 2400, 16.)],
        0xd1f..=0xd21 => vec![fan(0, 1, 0., 2400, 16.), auto(0, 3, 120., 90., 5000)],
        _ => vec![auto(0, 3, 120., 90., 3000)],
    }
}

/// θ of the n-th InBetween spiral child (Spiral1-26): 0° to 180° by 15°, then 360° down to 195°, then 180°.
fn spiral_angle(n: u64) -> f32 {
    match n {
        0..=12 => 15. * n as f32,
        13..=24 => 360. - 15. * (n - 13) as f32,
        _ => 180.,
    }
}

/// Spiral child-state loops: volley (time, angle) within the cycle and the cycle length.
fn in_between_spiral(kind: u16) -> (Table, u64) {
    match kind {
        GEB => ((0..13).map(|n| (800 * n, 15. * n as f32)).collect(), 10800),
        _ => (
            (0..26).map(|n| (400 * n, spiral_angle(n))).collect(),
            if kind == NUT { 11400 } else { 11800 },
        ),
    }
}

/// Nut's GoInsane loop: 3×P8 at 0 and 0.3 s into each 0.5 s child, 2×P6 at 0.2 s into odd children.
fn nut_rage_spiral() -> (Table, Table) {
    const PAIRS: [f32; 13] = [
        180., 210., 180., 270., 300., 330., 360., 165., 135., 105., 75., 45., 15.,
    ];
    let (mut stars, mut arrows, mut start) = (vec![], vec![], 0);
    for child in 1..=26u64 {
        let angle = spiral_angle(child - 1);
        let length = match child {
            18 => 200,
            26 => 1200,
            _ => 500,
        };
        stars.push((start, angle));
        if length == 500 {
            stars.push((start + 300, angle));
        }
        if child % 2 == 1 {
            arrows.push((start + 200, PAIRS[(child / 2) as usize]));
        }
        start += length;
    }
    (stars, arrows)
}

/// Geb's GoInsane loop: single P5 bolts at +θ and -θ, twice per 0.8 s child.
fn geb_rage_spiral() -> (Table, Table) {
    let (mut up, mut down, mut start) = (vec![(0, 0.)], vec![], 400);
    for child in 2..=12u64 {
        let angle = 15. * (child - 1) as f32;
        for at in [start, start + 500] {
            up.push((at, angle));
            down.push((at, 360. - angle));
        }
        start += 800;
    }
    up.push((start, 180.));
    (up, down)
}

/// Bes's GoInsane loop: Spiral21 repeats 255° in the original.
fn bes_rage_angle(child: u64) -> f32 {
    match child {
        1..=20 => 15. * (child - 1) as f32,
        21 => 255.,
        22..=25 => 300. + 15. * (child - 22) as f32,
        _ => 360.,
    }
}

/// The volley a looping child-state table owes in the 50 ms tick starting at `age`.
pub fn cycle_volley(table: &[(u64, f32)], cycle: u64, age: u64) -> Option<f32> {
    let t = age % cycle;
    table
        .iter()
        .find(|(at, _)| (*at..at + 50).contains(&t))
        .map(|(_, angle)| *angle)
}

/// A spiral child's auto volley, armed only in the tick it is due.
fn spiral(projectile: u8, count: usize, step: f32, due: Option<f32>) -> Attack {
    auto(projectile, count, step, due.unwrap_or(0.), 50).enabled(due.is_some())
}

/// `order` is the active order's volley and its age since the order (re)started.
pub fn schedule(
    kind: u16,
    phase: u64,
    age: u64,
    stint: u64,
    order: Option<(Volley, u64)>,
) -> Result<Schedule> {
    let aim = Attack::fan;
    let ring = |projectile, count, angle, cooldown| auto(projectile, count, angle, 90., cooldown);
    let grenade = Attack::grenade;
    let mut attacks = match (kind, phase) {
        (_, WAITING | NEXT_PHASE) => vec![],
        (NUT, IMPUDENCE) => vec![ring(7, 20, 18., 10000), ring(7, 20, 18., 10000).delay(1000)],
        (_, IMPUDENCE) => vec![ring(3, 20, 18., 10000), ring(3, 20, 18., 10000).delay(1000)],
        (NUT, TEAMWORK) => vec![
            aim(6, 1, 0., 6000, 12.).chance(0.6),
            ring(1, 3, 120., 6000).delay(4000),
            ring(2, 4, 90., 5000).delay(6000),
            ring(3, 5, 72., 4000).delay(8000),
            ring(4, 6, 60., 8000).delay(10000),
            aim(5, 1, 0., 800, 12.),
        ],
        (NUT, ORDER_ONE) => vec![
            ring(2, 4, 90., 5000).delay(4200),
            ring(3, 5, 72., 4000).delay(3400),
            ring(4, 6, 60., 8000).delay(2800),
        ],
        (NUT, ORDER_TWO) => vec![
            aim(6, 1, 0., 5600, 12.).chance(0.6),
            ring(1, 3, 120., 5600).delay(2000),
            ring(2, 4, 90., 4700).delay(3000),
            ring(3, 5, 72., 3800).delay(4000),
            ring(4, 6, 60., 7800).delay(5000),
            aim(5, 1, 0., 800, 12.),
        ],
        (NUT, ARTIFACTS) => vec![
            aim(6, 1, 0., 5300, 12.).chance(0.6),
            ring(1, 3, 120., 5300),
            ring(2, 4, 90., 4700),
            ring(3, 5, 72., 3600),
            ring(4, 6, 60., 7200),
            aim(5, 1, 0., 700, 12.),
        ],
        (NUT, ARTIFACTS_TWO) => vec![
            aim(6, 2, 15., 5000, 12.).chance(0.6),
            ring(1, 3, 120., 5000),
            ring(2, 4, 90., 4800),
            ring(3, 5, 72., 3400),
            ring(4, 6, 60., 6400),
            aim(5, 2, 15., 600, 12.),
        ],
        (NUT, IN_BETWEEN) => {
            let (table, cycle) = in_between_spiral(kind);
            vec![
                spiral(8, 2, 9., cycle_volley(&table, cycle, age)),
                ring(1, 3, 120., 6000).delay(2000),
                ring(2, 4, 90., 5000).delay(2200),
                ring(3, 5, 72., 4000).delay(2400),
                ring(4, 6, 60., 8000).delay(2800),
                aim(5, 1, 0., 1000, 12.).delay(4000),
            ]
        }
        (NUT, RAGE) => {
            let (stars, arrows) = nut_rage_spiral();
            vec![
                spiral(8, 3, 9., cycle_volley(&stars, 13400, age)),
                spiral(6, 2, 9., cycle_volley(&arrows, 13400, age)),
                aim(6, 2, 10., 4000, 12.).chance(0.6),
                aim(0, 2, 15., 700, 12.).chance(0.6),
                ring(1, 4, 90., 5000),
                aim(2, 5, 72., 3600, 10.),
                ring(3, 6, 60., 2800),
                aim(4, 7, 51., 6000, 10.),
                aim(5, 1, 0., 600, 12.),
            ]
        }
        (GEB, TEAMWORK) => vec![
            aim(2, 2, 5., 600, 12.).chance(0.6),
            grenade(3., 120, 3500, 10.),
            grenade(4., 160, 6000, 10.),
        ],
        (GEB, ORDER_ONE) => vec![
            aim(0, 2, 40., 2000, 12.).chance(0.6),
            ring(1, 8, 45., 5000),
            aim(2, 4, 80., 1000, 12.).chance(0.6),
            aim(0, 1, 0., 1400, 12.),
            aim(2, 1, 0., 400, 12.).chance(0.6),
            grenade(3., 100, 4000, 10.),
            grenade(4., 120, 6000, 10.),
        ],
        (GEB, ORDER_TWO) => vec![
            aim(0, 2, 35., 2000, 12.).chance(0.6),
            ring(1, 10, 36., 5000),
            aim(2, 5, 60., 1200, 12.).chance(0.6),
            aim(0, 1, 0., 1200, 12.),
            aim(2, 1, 0., 600, 12.).chance(0.6),
            grenade(3., 100, 3750, 10.),
            grenade(4., 120, 5750, 10.),
        ],
        (GEB, ARTIFACTS) => vec![
            aim(0, 4, 35., 2000, 12.).chance(0.6),
            ring(1, 10, 36., 15000),
            aim(2, 5, 60., 1200, 12.).chance(0.6),
            aim(0, 1, 0., 1400, 12.),
            aim(2, 2, 15., 600, 12.).chance(0.6),
            grenade(3., 100, 3500, 10.),
            grenade(4., 120, 5500, 10.),
            // `type="auto"`: lands `range` tiles away at the default 90° (its `defaultangle` is lower-case, so unread).
            grenade(10., 40, 2000, 6.).fixed(90f32.to_radians()),
        ],
        (GEB, ARTIFACTS_TWO) => vec![
            aim(0, 4, 35., 1800, 12.).chance(0.6),
            ring(1, 10, 36., 14000),
            aim(2, 5, 60., 1000, 12.).chance(0.6),
            aim(0, 1, 0., 1200, 12.),
            aim(2, 1, 0., 600, 12.).chance(0.6),
            grenade(3., 100, 3000, 10.),
            grenade(4., 120, 5000, 10.),
        ],
        (GEB, IN_BETWEEN) => {
            let (table, cycle) = in_between_spiral(kind);
            vec![
                spiral(4, 2, 9., cycle_volley(&table, cycle, age)),
                aim(0, 2, 35., 2000, 12.).chance(0.6).delay(3000),
                aim(0, 1, 0., 1500, 12.).delay(5000),
                grenade(3., 100, 3750, 10.),
                grenade(4., 120, 5750, 10.),
            ]
        }
        (GEB, RAGE) => {
            let (up, down) = geb_rage_spiral();
            vec![
                spiral(5, 1, 0., cycle_volley(&up, 10600, age)),
                spiral(5, 1, 0., cycle_volley(&down, 10600, age)),
                aim(0, 2, 35., 1000, 12.).chance(0.6),
                ring(1, 10, 36., 4800),
                aim(2, 5, 42., 1200, 12.).chance(0.6),
                aim(0, 2, 5., 1400, 12.),
                aim(2, 1, 0., 400, 12.).chance(0.6),
                grenade(3., 120, 3500, 12.),
                grenade(4., 150, 5500, 12.),
            ]
        }
        (BES, TEAMWORK) => vec![
            ring(0, 6, 60., 5000),
            ring(2, 8, 45., 1200),
            aim(1, 3, 100., 5400, 12.).chance(0.6),
        ],
        (BES, ORDER_ONE) => vec![
            ring(0, 6, 60., 8000),
            aim(0, 1, 0., 3000, 12.).chance(0.6),
            ring(2, 9, 40., 1200),
            aim(1, 4, 60., 6000, 12.).chance(0.6),
            aim(1, 3, 10., 6000, 12.).chance(0.6),
        ],
        (BES, ORDER_TWO) => vec![
            aim(0, 2, 5., 3200, 12.).chance(0.6),
            ring(2, 9, 40., 1000),
            aim(1, 4, 30., 6000, 12.).chance(0.6),
            aim(1, 2, 10., 6000, 12.).chance(0.6),
        ],
        (BES, ARTIFACTS) => vec![
            aim(0, 2, 5., 3000, 12.).chance(0.6),
            ring(2, 10, 36., 1000),
            aim(1, 6, 24., 6000, 12.).chance(0.6),
            aim(1, 3, 10., 6000, 12.).chance(0.6),
        ],
        (BES, ARTIFACTS_TWO) => vec![
            aim(0, 3, 15., 2800, 12.).chance(0.6),
            ring(2, 10, 36., 900),
            aim(1, 7, 24., 6000, 12.).chance(0.6),
            aim(1, 3, 10., 6000, 12.).chance(0.6),
        ],
        (BES, IN_BETWEEN) => {
            let (table, cycle) = in_between_spiral(kind);
            vec![
                spiral(4, 5, 5., cycle_volley(&table, cycle, age)),
                ring(0, 6, 60., 8000),
                aim(0, 2, 5., 3200, 12.).chance(0.6).delay(3000),
                aim(1, 4, 30., 6000, 12.).chance(0.6).delay(2000),
                aim(1, 2, 10., 6000, 12.).chance(0.6).delay(2000),
            ]
        }
        (BES, RAGE) => {
            let table: Vec<_> = (1..=26)
                .map(|n| (400 * (n - 1), bes_rage_angle(n)))
                .collect();
            vec![
                spiral(4, 5, 5., cycle_volley(&table, 11800, age)),
                ring(0, 6, 60., 8000),
                aim(0, 1, 0., 1400, 20.).chance(0.6),
                aim(4, 12, 6., 800, 20.),
                aim(1, 7, 24., 5500, 20.).chance(0.6),
                aim(1, 3, 10., 5500, 20.).chance(0.6),
            ]
        }
        _ => bail!("no Tomb boss schedule for {kind:#x} in phase {phase}"),
    };
    // Order volleys stay in every layout and fire only while ordered, on the order's own clock.
    let ordered = |volley: Volley, attack: Attack, cooldown: u64| {
        let due = order.is_some_and(|(v, at)| v == volley && at % cooldown < 50);
        Attack {
            interval: Some(50),
            ..attack
        }
        .enabled(due)
    };
    attacks.push(ordered(Volley::Bolts, ring(0, 6, 60., 5000), 5000));
    match kind {
        BES => attacks.push(ordered(Volley::Shields, ring(2, 12, 30., 800), 800)),
        NUT => attacks.push(ordered(
            Volley::Arrow,
            aim(6, 1, 0., 5000, 12.).chance(0.6),
            5000,
        )),
        _ => {}
    }
    Ok(Schedule {
        // A fresh clock set per state entry; the follower's order channels keep the layout fixed within it.
        state: stint * 16 + phase,
        age,
        attacks,
    })
}
