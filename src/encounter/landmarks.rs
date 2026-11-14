use super::{
    Motion, Profile,
    attacks::{Attack, Schedule},
    nr_speed,
    tomb::xml_speed,
};

/// Grand Sphinx 0xd54 and Horrid Reaper 0xd55 states, in the order of data/reference/release-7.0/xml/encounters.xml.
pub(crate) mod sphinx {
    pub(crate) const START: u64 = 0;
    pub(crate) const WARNING0: u64 = 1;
    pub(crate) const FLAME_ON: u64 = 2;
    pub(crate) const WARNING: u64 = 3;
    pub(crate) const DEAD_ZED: u64 = 4;
    pub(crate) const WARNING2: u64 = 5;
    pub(crate) const BURN: u64 = 6;
    pub(crate) const NO_MORE_REAPER: u64 = 7;
    pub(crate) const REAPER_BREAK: u64 = 0;
    pub(crate) const REAPER_SLOW_FOLLOW: u64 = 1;
    pub(crate) const REAPER_FAST_FOLLOW: u64 = 2;
    pub(crate) const REAPER_BREAK2: u64 = 3;
    pub(crate) const REAPER_SPLASH: u64 = 4;
    pub(crate) const REAPER_DIE: u64 = 5;
    /// dead_zed1-5: the default angles of each 1 s sub-state's two Zedshot fans.
    pub(crate) const ZED_ANGLES: [(f32, f32); 5] = [
        (40., 220.),
        (80., 260.),
        (120., 320.),
        (160., 360.),
        (200., 40.),
    ];
    /// `afterTime` exit of each timed Sphinx state: (ms, successor). One cycle is 30.6 s.
    pub(crate) fn timeline(stage: u64) -> Option<(u64, u64)> {
        Some(match stage {
            WARNING0 => (2000, FLAME_ON),
            FLAME_ON => (7000, WARNING),
            WARNING => (3000, DEAD_ZED),
            DEAD_ZED => (8000, WARNING2),
            WARNING2 => (3000, BURN),
            BURN => (7600, WARNING0),
            NO_MORE_REAPER => (3000, FLAME_ON),
            _ => return None,
        })
    }
    /// The Sphinx states that carry `ConditionEffect Invulnerable`.
    pub(crate) fn invulnerable(stage: u64) -> bool {
        matches!(
            stage,
            START | WARNING0 | WARNING | WARNING2 | NO_MORE_REAPER
        )
    }
    /// The Reaper's fixed 2 / 4.5 / 3 / 3.5 / 6.5 s cycle; splash_damage loops back to slow_follow.
    pub(crate) fn reaper_timeline(stage: u64) -> Option<(u64, u64)> {
        Some(match stage {
            REAPER_BREAK => (2000, REAPER_SLOW_FOLLOW),
            REAPER_SLOW_FOLLOW => (4500, REAPER_FAST_FOLLOW),
            REAPER_FAST_FOLLOW => (3000, REAPER_BREAK2),
            REAPER_BREAK2 => (3500, REAPER_SPLASH),
            REAPER_SPLASH => (6500, REAPER_SLOW_FOLLOW),
            _ => return None,
        })
    }
}

/// A reference `type="auto"` volley ignores players: its first shot leaves at `default - angle * (count / 2)`.
fn auto(projectile: u8, count: usize, angle: f32, default: f32, interval: u64) -> Attack {
    let first = default - angle * (count / 2) as f32;
    let centre = first + angle * (count - 1) as f32 / 2.;
    Attack::fan(projectile, count, angle, interval, 0.).fixed(centre.to_radians())
}

pub(crate) const ROSTER: &[u16] = &[
    0x678, 0x679, 0x67a, 0x67b, 0x67c, 0x925, 0x65a, 0x65b, 0x65c, 0x65d, 0x65e, 0x935, 0x941,
    0x942, 0x943, 0xd50, 0xd51, 0xd52, 0xd53, 0xd54, 0xd55, 0xe37, 0xe38, 0xe39, 0xe3b, 0xe3c,
    0xe3d, 0xe4f,
];
pub(crate) const ROOTS: &[u16] = &[0x678, 0x925, 0x935, 0x941, 0xd50, 0xd54, 0xe37];
pub(crate) fn owner(kind: u16) -> u16 {
    match kind {
        0x678..=0x67c => 0x678,
        0x925 | 0x65a..=0x65e => 0x925,
        0x935 => 0x935,
        0x941..=0x943 => 0x941,
        0xd50..=0xd53 => 0xd50,
        0xd54..=0xd55 => 0xd54,
        0xe37 | 0xe38 | 0xe39 | 0xe3b | 0xe3c | 0xe3d | 0xe4f => 0xe37,
        _ => panic!("unselected landmark identity {kind:#x}"),
    }
}
pub(crate) fn profile(kind: u16) -> Profile {
    let (motion, speed, interval, range) = match kind {
        0x678 => (Motion::WanderHome { radius: 2. }, nr_speed(0.4), 1000, 10.),
        0x679..=0x67c => (
            Motion::Wander,
            5.,
            if kind == 0x67b { 400 } else { 1000 },
            10.,
        ),
        0x925 => (Motion::Wander, nr_speed(0.4), 50, 10.),
        0x65a..=0x65d => (
            Motion::Follow {
                sight: 10.,
                stop: if kind == 0x65d { 7. } else { 1. },
                idle: nr_speed(0.4),
                duration: 0,
                cooldown: 0,
            },
            nr_speed(1.),
            1050,
            if kind == 0x65d { 10. } else { 3. },
        ),
        0x65e => (
            Motion::Chase {
                sight: 10.,
                stop: 2.,
            },
            8.,
            1000,
            10.,
        ),
        0x935 => (Motion::Stationary, 0., 50, 0.),
        0x941 => (Motion::WanderHome { radius: 7. }, nr_speed(0.3), 50, 10.),
        0x942 => (Motion::WanderHome { radius: 5. }, nr_speed(0.85), 1400, 10.),
        0x943 => (Motion::WanderHome { radius: 12. }, nr_speed(1.), 50, 10.),
        // Movement is per state in World::sphinx_movement.
        0xd54 => (Motion::Wander, xml_speed(0.55), 50, 10.),
        0xd55 => (Motion::Wander, xml_speed(3.), 50, 8.),
        0xd50 => (Motion::Stationary, 0., 50, 20.),
        0xd51 => (
            Motion::Orbit {
                anchor: super::Anchor::QuestMember(0xd50),
                radius: 4.,
            },
            nr_speed(0.3),
            500,
            8.,
        ),
        0xd52 => (
            Motion::Follow {
                sight: 20.,
                stop: 4.,
                idle: nr_speed(0.3),
                duration: 0,
                cooldown: 0,
            },
            nr_speed(1.),
            700,
            13.,
        ),
        0xd53 => (
            Motion::Follow {
                sight: 20.,
                stop: 6.,
                idle: nr_speed(0.2),
                duration: 0,
                cooldown: 0,
            },
            nr_speed(0.6),
            50,
            10.,
        ),
        0xe37 => (Motion::Stationary, 0., 50, 20.),
        0xe38 | 0xe3c => (Motion::Stationary, 0., 0, 0.),
        0xe39 => (
            Motion::Charge {
                sight: 8.,
                cooldown: 2000,
                delay: 0,
                stop: 0.05,
                idle: nr_speed(0.1),
            },
            nr_speed(3.),
            1000,
            5.,
        ),
        0xe3b => (
            Motion::Orbit {
                anchor: super::Anchor::QuestMember(0xe37),
                radius: 8.,
            },
            nr_speed(0.4),
            50,
            0.,
        ),
        0xe3d => (Motion::Wander, nr_speed(0.1), 1300, 5.),
        0xe4f => (
            Motion::Follow {
                sight: 10.,
                stop: 0.,
                idle: 0.,
                duration: 0,
                cooldown: 0,
            },
            nr_speed(0.2),
            50,
            0.,
        ),
        _ => panic!("unselected landmark profile {kind:#x}"),
    };
    Profile {
        motion,
        speed,
        interval,
        range,
    }
}
pub(crate) fn schedule(kind: u16, _hp: i32, stage: u64, choice: u8, age: u64) -> Schedule {
    let fan = Attack::fan;
    let mut state = 0;
    let mut at = age;
    let attacks = match kind {
        // Prediction is not angleOffset: https://github.com/Zolmex/kithio-as3-source/blob/d15f321edcce0ef890001890c6991c25a1b0f718/Server%20Source/wServer/logic/behaviors/Shoot.cs
        0x678 => vec![fan(0, 4, 7., 1000, 10.).predict(1.)],
        0x679..=0x67c => {
            let mut a = fan(0, 1, 0., if kind == 0x67b { 400 } else { 1000 }, 10.);
            if matches!(kind, 0x67a | 0x67c) {
                a = a.predict(0.5);
            }
            vec![a]
        }
        0x925 => {
            state = u64::from(matches!(stage, 2 | 3));
            vec![fan(0, 3, 15., 1050, 10.).predict(1.).enabled(state == 1)]
        }
        0x65a..=0x65c => vec![fan(0, 1, 0., 1050, 3.)],
        0x65d => vec![fan(0, 1, 0., 1050, 10.)],
        0x65e => vec![fan(0, 1, 0., 1000, 10.)],
        0x935 => {
            state = stage;
            match stage {
                0..=4 => vec![],
                5 | 6 => vec![fan(0, 16, 22.5, 100000, 0.).fixed(0.).once()],
                _ => panic!("invalid crystal stage"),
            }
        }
        0x941 => {
            state = stage;
            match stage {
                0 | 2 | 4 | 7 => vec![],
                1 => {
                    state = 100 + age / 200;
                    at = age % 200;
                    let step = age / 200 % 8;
                    vec![
                        fan(0, 4, 90., 300, 0.).fixed((step as f32 * 15.).to_radians()),
                        fan(5, 1, 0., 1000, 10.).enabled(matches!(step, 3 | 7)),
                    ]
                }
                3 => vec![fan(0, 1, 0., 1000, 10.)],
                5 => vec![
                    fan(5, 3, 120., 900, 10.),
                    fan(3, 3, 15., 1600, 0.).fixed(40f32.to_radians()),
                    fan(3, 3, 15., 1600, 0.).fixed(220f32.to_radians()),
                    fan(3, 3, 15., 1600, 0.)
                        .fixed(130f32.to_radians())
                        .delay(800),
                    fan(3, 3, 15., 1600, 0.)
                        .fixed(310f32.to_radians())
                        .delay(800),
                ],
                6 => [(40f32, 400), (60., 800), (50., 1200), (70., 1600)]
                    .into_iter()
                    .map(|(angle, delay)| {
                        fan(2, 9, 40., 2000, 0.)
                            .fixed(angle.to_radians())
                            .delay(delay)
                    })
                    .collect(),
                _ => panic!("invalid prisoner stage"),
            }
        }
        0x942 => vec![fan(0, 1, 0., 1400, 10.)],
        0x943 => {
            state = u64::from(age >= 800);
            at = age.saturating_sub(800);
            vec![fan(0, 1, 0., 500, 10.).chance(0.3).enabled(age >= 800)]
        }
        // Shoot behaviours of data/reference/release-7.0/xml/encounters.xml: `offset` delays the first volley after state entry,
        // targeted range defaults to 8 tiles, `predictive` is a per-volley chance, and auto volleys ignore players.
        0xd54 => {
            state = stage;
            match stage {
                sphinx::FLAME_ON => vec![
                    fan(0, 3, 30., 600, 8.).chance(0.4),
                    fan(0, 3, 120., 600, 8.).delay(300).chance(0.4),
                ],
                sphinx::DEAD_ZED => {
                    // Each 1 s sub-state fires its two 1.6 s-cooldown fans once, on entry.
                    let step = (age / 1000).min(7);
                    state = 100 + step;
                    at = age - step * 1000;
                    let (a, b) = sphinx::ZED_ANGLES[(step % 5) as usize];
                    vec![auto(1, 11, 7., a, 1600), auto(1, 11, 7., b, 1600)]
                }
                sphinx::BURN => vec![
                    fan(2, 2, 6., 2000, 10.),
                    fan(2, 2, 6., 2000, 10.).delay(500),
                    auto(2, 9, 40., 20., 2000).delay(1000),
                    fan(2, 2, 6., 2000, 10.).delay(1500),
                    fan(2, 2, 6., 2000, 10.).delay(2000),
                    fan(2, 8, 6., 2000, 10.).delay(2500),
                ],
                sphinx::START..=sphinx::NO_MORE_REAPER => vec![],
                _ => panic!("invalid Sphinx phase"),
            }
        }
        0xd55 => {
            state = stage;
            match stage {
                sphinx::REAPER_SLOW_FOLLOW => vec![fan(1, 1, 0., 400, 8.).delay(600).chance(0.4)],
                sphinx::REAPER_FAST_FOLLOW => vec![fan(0, 1, 0., 200, 8.).delay(400).chance(0.4)],
                sphinx::REAPER_SPLASH => vec![auto(0, 6, 60., 90., 600)],
                sphinx::REAPER_BREAK..=sphinx::REAPER_DIE => vec![],
                _ => panic!("invalid Reaper phase"),
            }
        }
        0xd50 => {
            state = stage;
            match stage {
                0 | 2 | 5 | 7..=9 => vec![],
                1 => vec![
                    fan(0, 7, 10., 2000, 0.).fixed(0.),
                    fan(0, 7, 10., 2000, 0.).fixed(std::f32::consts::PI),
                ],
                3 => {
                    state = 100 + u64::from(choice);
                    if choice == 0 {
                        vec![fan(0, 7, 10., 2000, 12.), fan(0, 7, 190., 2000, 12.)]
                    } else {
                        vec![
                            fan(0, 7, 10., 3000, 0.).fixed(0.),
                            fan(0, 7, 10., 3000, 0.).fixed(std::f32::consts::PI),
                        ]
                    }
                }
                4 => vec![fan(0, 7, 10., 1300, 20.)],
                6 => {
                    state = 1000 + age / 1500;
                    at = age % 1500;
                    vec![
                        fan(1, 4, 90., 2000, 0.).fixed(if (age / 1500).is_multiple_of(2) {
                            std::f32::consts::FRAC_PI_2
                        } else {
                            std::f32::consts::FRAC_PI_4
                        }),
                    ]
                }
                10 => vec![
                    fan(1, 8, 45., 50, 0.)
                        .fixed(std::f32::consts::FRAC_PI_4)
                        .once(),
                ],
                _ => panic!("invalid lost-lands stage"),
            }
        }
        0xd51 => vec![fan(0, 4, 7., 500, 8.)],
        0xd52 => vec![fan(0, 1, 0., 700, 13.)],
        0xd53 => vec![
            fan(1, 8, 45., 3000, 0.).fixed(std::f32::consts::FRAC_PI_4),
            fan(0, 5, 10., 1500, 10.),
        ],
        0xe37 => {
            state = stage;
            match stage {
                0..=2 | 4 | 8 | 10 => vec![],
                3 => vec![fan(0, 3, 6., 2000, 10.), fan(0, 1, 0., 800, 10.)],
                5 => {
                    let t = age % 9500;
                    let starts = [0, 1000, 2000, 3000, 4500, 5500, 6500];
                    let phase = starts.iter().rposition(|start| t >= *start).unwrap();
                    state = 100 + age / 9500 * 7 + phase as u64;
                    at = t - starts[phase];
                    match phase {
                        0 | 2 => [90f32, 270.]
                            .into_iter()
                            .map(|a| fan(0, 3, 20., 3000, 0.).fixed(a.to_radians()))
                            .collect(),
                        1 => [0f32, 180.]
                            .into_iter()
                            .map(|a| fan(0, 3, 20., 3000, 0.).fixed(a.to_radians()))
                            .collect(),
                        3 => vec![fan(0, 12, 30., 3000, 0.).fixed(30f32.to_radians())],
                        4 | 6 => [0f32, 90., 180., 270.]
                            .into_iter()
                            .map(|a| {
                                fan(1, 1, 0., if phase == 6 { 5000 } else { 3000 }, 0.)
                                    .fixed(a.to_radians())
                            })
                            .collect(),
                        5 => [45f32, 135., 225., 315.]
                            .into_iter()
                            .map(|a| fan(1, 1, 0., 3000, 0.).fixed(a.to_radians()))
                            .collect(),
                        _ => unreachable!(),
                    }
                }
                6 | 9 => vec![
                    fan(0, 4, 90., 1000, 0.).fixed((90. + 35. * (age / 1000) as f32).to_radians()),
                    fan(1, 1, 0., 1400, 10.).chance(1.),
                ],
                7 | 11 => vec![
                    fan(0, 2, 8., 800, 20.),
                    fan(0, 3, 8., 1300, 20.),
                    fan(1, 2, 8., 2000, 20.),
                ],
                _ => panic!("invalid ship stage"),
            }
        }
        0xe38 | 0xe3c => vec![],
        0xe39 => vec![fan(0, 3, 8., 1000, 5.)],
        0xe3b => {
            state = stage;
            vec![
                fan(0, 10, 36., 700, 0.)
                    .fixed(36f32.to_radians())
                    .enabled(stage == 1),
            ]
        }
        0xe3d => {
            state = stage;
            vec![fan(0, 3, 12., 1300, 5.).enabled(stage == 0)]
        }
        0xe4f => {
            state = stage;
            vec![
                fan(0, 10, 36., 50, 0.)
                    .fixed(36f32.to_radians())
                    .once()
                    .enabled(stage == 1),
            ]
        }
        _ => panic!("unselected landmark attack {kind:#x}"),
    };
    Schedule {
        state,
        age: at,
        attacks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::attacks::Prediction;

    #[test]
    fn oasis_prediction_is_not_an_angular_offset() {
        for (kind, factor) in [
            (0x678, 1.),
            (0x679, 0.),
            (0x67a, 0.5),
            (0x67b, 0.),
            (0x67c, 0.5),
        ] {
            let schedule = schedule(kind, 650, 0, 0, 0);
            let attack = schedule.attacks[0];
            assert_eq!(attack.offset, 0., "{kind:#x}");
            assert!(
                match attack.predict {
                    Prediction::None => factor == 0.,
                    Prediction::Lead(actual) => actual == factor,
                    Prediction::Chance(_) | Prediction::Ahead(_) => false,
                },
                "{kind:#x}"
            );
        }
    }
}
