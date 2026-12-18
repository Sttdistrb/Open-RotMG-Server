// Weapons of the Tomb's minions, turrets and gang follow the Release 7.0 server XML
// (data/reference/release-7.0/xml/dungeons/tombOfTheAncients.xml). Each XML state is its own schedule state, so
// re-entering one fires its volleys again, as the reference's Shoot does after Clear.
use super::super::attacks::{Attack, Schedule};
use super::auto;

// Swarm masters: Wait, Swarm below 60 % and OrderKamakaze below 15 %.
pub(crate) const SWARM: u64 = 1;
pub(crate) const KAMIKAZE: u64 = 2;
/// A swarm minion (or a Bloated Mummy) that has met its `Explode` range: one volley, then it is gone.
pub(crate) const EXPLODING: u64 = 1;
// Jackal Lord: Wait, PromoteRank1 below 65 % and PromoteRank2 below 35 %.
pub(crate) const RANK1: u64 = 1;
pub(crate) const RANK2: u64 = 2;
/// A Warrior or Veteran obeying its Lord's promotion order; it metamorphoses 0.2 s later.
pub(crate) const PROMOTING: u64 = 1;
// Bloated Mummy: Simmer, TurnOnStove, Heating_Up, HalfPoint, Boiling, BoilingOver, Explode.
pub(crate) const STOVE: u64 = 1;
pub(crate) const HEATING: u64 = 2;
pub(crate) const HALF: u64 = 3;
pub(crate) const BOILING: u64 = 4;
pub(crate) const BOILING_OVER: u64 = 5;
pub(crate) const EXPLODE: u64 = 6;
pub(crate) const MUMMY_EXPLODING: u64 = 7;
// Tomb Bomb Trap Switch: WaitAgain, Wait, Tick1-3 and Done.
pub(crate) const WAIT: u64 = 1;
pub(crate) const TICK1: u64 = 2;
pub(crate) const TICK3: u64 = 4;
pub(crate) const DONE: u64 = 5;
/// Tomb Gang stages are the member's own state plus `ORDER` times the order it is obeying.
pub(crate) const ORDER: u64 = 10;

/// The turret states that fire (and show alternate texture 1).
pub(crate) fn turret_attacking(kind: u16, stage: u64) -> bool {
    match kind {
        0xd31 => stage == 1,
        0xd34 => stage != 0,
        _ => stage == 0,
    }
}

fn ring6(projectile: u8, interval: u64) -> Attack {
    auto(projectile, 6, 60., 90., interval)
}

/// `Explode`: the first shot leaves 180° from the target, then one every 360°/12.
fn explode(projectile: u8) -> Attack {
    Attack::fan(projectile, 12, 30., 1, 30.).offset(15.).once()
}

pub(crate) fn schedule(kind: u16, phase: u64, age: u64) -> Option<Schedule> {
    let fan = Attack::fan;
    let (state, attacks) = match kind {
        0xd10 | 0xd12 | 0xd14 if phase == EXPLODING => (phase, vec![explode(0)]),
        0xd10 => (0, vec![fan(0, 2, 10., 800, 8.)]),
        0xd12 => (0, vec![fan(0, 1, 0., 1200, 8.)]),
        0xd14 => (0, vec![fan(0, 1, 0., 800, 9.)]),
        0xd11 | 0xd13 | 0xd15 => (phase, master(kind, phase)),
        0xd16 => (0, vec![fan(0, 2, 5., 1000, 8.)]),
        0xd17 => (0, vec![fan(0, 1, 0., 900, 8.)]),
        0xd18 => (0, vec![fan(0, 2, 9., 800, 8.)]),
        // The Lord's weapons are top-level behaviours: its promotions do not restart them.
        0xd19 => (0, vec![ring6(0, 4000), fan(0, 2, 10., 1000, 8.)]),
        0xd1a => (phase, mummy(phase)),
        0xd1b => (
            0,
            vec![
                ring6(1, 4000),
                fan(0, 2, 9., 800, 1.).delay(1200),
                fan(1, 1, 0., 2400, 1.),
            ],
        ),
        0xd31..=0xd36 => (phase, turret(kind, phase)),
        0xd37 | 0xd38 => (0, vec![]),
        // Orders only switch their own volleys on and off; the member's state alone restarts the clocks.
        0xd3a..=0xd3c => (phase % ORDER, gang(kind, phase % ORDER, phase / ORDER)),
        _ => return None,
    };
    Some(Schedule {
        state,
        age,
        attacks,
    })
}

fn master(kind: u16, phase: u64) -> Vec<Attack> {
    let fan = Attack::fan;
    match (kind, phase) {
        (0xd15, KAMIKAZE) => vec![fan(2, 4, 25., 800, 11.), fan(3, 1, 0., 800, 11.)],
        (_, KAMIKAZE) => vec![
            ring6(0, 4000),
            fan(2, 4, 25., 800, 11.),
            fan(3, 1, 0., 800, 11.),
        ],
        (0xd11, _) => vec![
            ring6(0, 4000),
            fan(0, 4, 25., 800, 11.),
            fan(1, 1, 0., 800, 11.),
        ],
        (0xd13, _) => vec![
            ring6(0, 4000),
            fan(0, 2, 9., 1200, 11.),
            fan(1, 1, 0., 600, 11.),
        ],
        _ => vec![
            ring6(0, 4000),
            fan(0, 8, 45., 800, 14.),
            fan(1, 1, 0., 800, 14.),
        ],
    }
}

fn mummy(phase: u64) -> Vec<Attack> {
    let (single, (count, volley)) = match phase {
        STOVE => (1800, (6, 2400)),
        HEATING => (1400, (6, 2400)),
        HALF => (1000, (6, 2000)),
        BOILING => (600, (6, 1600)),
        BOILING_OVER => (400, (8, 1200)),
        MUMMY_EXPLODING => return vec![explode(0)],
        _ => return vec![ring6(0, 4000)],
    };
    vec![
        ring6(0, 4000),
        Attack::fan(0, 1, 0., single, 10.),
        Attack::fan(1, count, 34., volley, 10.),
    ]
}

fn turret(kind: u16, phase: u64) -> Vec<Attack> {
    if !turret_attacking(kind, phase) {
        return vec![];
    }
    match kind {
        0xd31 => vec![Attack::fan(0, 1, 0., 200, 8.)],
        // Spiral1-12: one 2-shot volley per 0.2 s substate, turning 15° each time.
        0xd32 => (0..12)
            .map(|n| auto(0, 2, 180., 15. * n as f32, 300).delay(200 * n).once())
            .collect(),
        0xd33 => vec![Attack::fan(0, 1, 0., 200, 7.)],
        0xd34 => {
            let base = if phase == 2 { 60. } else { 0. };
            [0., 120., 240.]
                .map(|angle| auto(0, 3, 10., base + angle, 400))
                .to_vec()
        }
        // Four aimed shots 90° apart leave the target itself between them.
        0xd35 => vec![Attack::fan(0, 4, 90., 800, 20.)],
        _ => vec![
            Attack::fan(0, 4, 80., 200, 6.),
            Attack::fan(0, 1, 0., 200, 6.),
        ],
    }
}

fn gang(kind: u16, own: u64, order: u64) -> Vec<Attack> {
    let fan = Attack::fan;
    match kind {
        // Eagle Sentry; the Jackal Priest's OrderSentry and OrderSentry2 lend it projectile 1.
        0xd3a => vec![
            match own {
                0 | 2 => auto(2, 5, 72., 90., 5000),
                4 => auto(2, 7, 51., 90., 6000),
                _ => auto(2, 6, 60., 90., 6000),
            },
            fan(2, 2, 1., 1200, 10.).delay(1000),
            fan(0, 3, 20., 1200, 10.).delay(if own == 4 { 1000 } else { 3000 }),
            fan(1, 2, 1., 1200, 6.).enabled(order == 1),
            fan(1, 2, 1., 1000, 6.).enabled(order == 2),
        ],
        0xd3b => vec![
            ring6(0, if own >= 3 { 4000 } else { 6000 }),
            fan(
                u8::from(own >= 3),
                1,
                0.,
                if own == 2 || own == 4 { 1000 } else { 1200 },
                14.,
            ),
        ],
        // Lion Archer; orders 1 and 2 come from the Jackal Priest, 3 from the Eagle Sentry.
        _ => {
            let mut attacks = vec![
                if own == 4 {
                    auto(3, 6, 60., 90., 6000)
                } else {
                    auto(3, 5, 72., 90., 6000)
                },
                if own == 3 {
                    fan(0, 2, 1., 1200, 6.)
                } else {
                    fan(0, 3, 9., 1100, 9.)
                },
            ];
            match own {
                1 => attacks.push(Attack::grenade(2.4, 80, 3000, 5.)),
                2 => attacks.push(Attack::grenade(4., 100, 3000, 5.)),
                4 => attacks.push(Attack::grenade(1.8, 70, 800, 6.5)),
                _ => {}
            }
            for (n, (arrow, volley, slow, paralyze)) in [
                (1, 1100, 2800, 3600),
                (1, 900, 3000, 4000),
                (0, 1100, 3000, 4000),
            ]
            .into_iter()
            .enumerate()
            {
                let on = order == n as u64 + 1;
                attacks.push(fan(arrow, 3, 9., volley, 9.).enabled(on));
                attacks.push(fan(2, 1, 0., slow, 15.).enabled(on));
                attacks.push(fan(3, 1, 0., paralyze, 15.).enabled(on));
            }
            attacks
        }
    }
}
