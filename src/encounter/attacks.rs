#[derive(Clone, Copy, Debug)]
pub(crate) enum Aim {
    Target,
    Fixed(f32),
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Prediction {
    None,
    Lead(f32),
    Chance(f64),
    /// Release 7.0 `predictive` (Release 7.0 server data (early 2013), behavior.cc `ShootBehavior::Shoot`): with this chance a volley aims at the player's position plus 4
    /// server ticks (0.8 s) of his motion.
    Ahead(f64),
}
/// The lead of Release 7.0 `predictive` aim and `Follow`: 4 ticks of 200 ms.
pub(crate) const AHEAD_S: f32 = 0.8;
#[derive(Clone, Copy, Debug)]
pub(crate) struct Alternative {
    pub projectile: u8,
    pub count: usize,
    pub gap: f32,
    pub offset: f32,
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Shoot {
        projectile: u8,
        choice: Option<Alternative>,
    },
    Grenade {
        radius: f32,
        damage: i32,
    },
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Attack {
    pub action: Action,
    pub aim: Aim,
    pub count: usize,
    pub gap: f32,
    pub offset: f32,
    pub interval: Option<u64>,
    pub delay: u64,
    pub range: f32,
    pub predict: Prediction,
    pub enabled: bool,
    /// Aimed only along a clear line to the target (Release 7.0 targeted shots and tosses in dungeons).
    pub sight: bool,
}
impl Attack {
    pub(super) fn fan(projectile: u8, count: usize, gap: f32, interval: u64, range: f32) -> Self {
        Self {
            action: Action::Shoot {
                projectile,
                choice: None,
            },
            aim: Aim::Target,
            count,
            gap: gap.to_radians(),
            offset: 0.,
            interval: Some(interval),
            delay: 0,
            range,
            predict: Prediction::None,
            enabled: true,
            sight: false,
        }
    }
    pub(super) fn ring(projectile: u8, count: usize, interval: u64, range: f32) -> Self {
        Self::fan(projectile, count, 360. / count as f32, interval, range)
            .offset(180. - 180. / count as f32)
    }
    /// A Release 7.0 `type="auto"` Shoot: `count` shots `gap` degrees apart starting at `default_angle − gap·(count/2)` (integer division),
    /// so even counts are not centred on `default_angle`.
    pub(super) fn auto(
        projectile: u8,
        count: usize,
        gap: f32,
        default_angle: f32,
        interval: u64,
    ) -> Self {
        let centre = (count - 1) as f32 / 2. - (count / 2) as f32;
        Self::fan(projectile, count, gap, interval, 0.)
            .fixed(default_angle.to_radians())
            .offset(centre * gap)
    }
    pub(super) fn grenade(radius: f32, damage: i32, interval: u64, range: f32) -> Self {
        Self {
            action: Action::Grenade { radius, damage },
            ..Self::fan(0, 1, 0., interval, range)
        }
    }
    pub(super) fn offset(mut self, degrees: f32) -> Self {
        self.offset += degrees.to_radians();
        self
    }
    pub(super) fn delay(mut self, ms: u64) -> Self {
        self.delay = ms;
        self
    }
    pub(super) fn predict(mut self, factor: f32) -> Self {
        self.predict = Prediction::Lead(factor);
        self
    }
    pub(super) fn chance(mut self, chance: f64) -> Self {
        self.predict = Prediction::Chance(chance);
        self
    }
    pub(super) fn ahead(mut self, chance: f64) -> Self {
        self.predict = Prediction::Ahead(chance);
        self
    }
    pub(super) fn sight(mut self) -> Self {
        self.sight = true;
        self
    }
    pub(super) fn fixed(mut self, angle: f32) -> Self {
        self.aim = Aim::Fixed(angle);
        self
    }
    pub(super) fn once(mut self) -> Self {
        self.interval = None;
        self
    }
    pub(super) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    fn choice(mut self, index: u8) -> Self {
        let Action::Shoot { choice, .. } = &mut self.action else {
            unreachable!()
        };
        *choice = Some(Alternative {
            projectile: index,
            count: self.count,
            gap: self.gap,
            offset: self.offset,
        });
        self
    }
    pub(super) fn alternate(mut self, projectile: u8, count: usize, gap: f32, offset: f32) -> Self {
        let Action::Shoot { choice, .. } = &mut self.action else {
            panic!("grenade cannot have an alternate volley")
        };
        *choice = Some(Alternative {
            projectile,
            count,
            gap: gap.to_radians(),
            offset: offset.to_radians(),
        });
        self
    }
    pub fn shots(self, projectile: u8, heading: f32) -> Vec<(u8, f32)> {
        let heading = match self.aim {
            Aim::Target => heading,
            Aim::Fixed(angle) => angle,
        };
        (0..self.count)
            .map(|i| {
                (
                    projectile,
                    heading + self.offset + (i as f32 - (self.count - 1) as f32 / 2.) * self.gap,
                )
            })
            .collect()
    }
}
#[derive(Debug)]
pub(crate) struct Schedule {
    pub state: u64,
    pub age: u64,
    pub attacks: Vec<Attack>,
}
impl Schedule {
    pub fn snapshot(&self, heading: f32) -> Vec<(u8, f32)> {
        self.attacks
            .iter()
            .filter(|a| {
                a.enabled
                    && self.age >= a.delay
                    && match a.interval {
                        Some(ms) => (self.age - a.delay).is_multiple_of(ms),
                        None => self.age == a.delay,
                    }
            })
            .flat_map(|a| match a.action {
                Action::Shoot { projectile, .. } => a.shots(projectile, heading),
                Action::Grenade { .. } => vec![],
            })
            .collect()
    }
}
pub(crate) fn abyss_schedule(kind: u16, elapsed: u64) -> Schedule {
    use crate::dungeon::abyss::{self, IDOL, MALPHAS};
    let fan = Attack::fan;
    let mut state = 0;
    let mut age = elapsed;
    let attacks = match kind {
        0x66d => vec![fan(0, 5, 9., 1000, 20.)],
        0x66e => vec![fan(0, 3, 7.2, 1000, 15.)],
        0x66f | 0x670 => vec![fan(0, 3, 9., 1000, 15.)],
        0x671 | 0x672 => vec![fan(0, 3, 6., 500, 4.8)],
        0x908 => vec![fan(0, 3, 5., 1200, 5.).chance(0.45)],
        0x909 => vec![fan(0, 8, 45., 1, 0.).fixed(0.).delay(600).once()],
        0x90b => vec![
            fan(0, 1, 0., 200, 4.),
            fan(0, 8, 45., 1, 0.).fixed(0.).once().enabled(false),
        ],
        0x651 => vec![fan(0, 3, 15., 500, 10.)],
        MALPHAS => {
            let phase = abyss::phase(elapsed);
            state = elapsed / 50200 * 7 + phase;
            age = elapsed % 50200 - [0, 9000, 11500, 23500, 36500, 39000, 47000][phase as usize];
            let large = phase == 3;
            let rotation = age.saturating_sub(1800) / 1400 % 3;
            // Rotation must not rearm the other weapons, including the continuously firing radial slot.
            vec![
                fan(
                    if large { 3 } else { 0 },
                    1,
                    0.,
                    if phase == 5 { 2100 } else { 900 },
                    8.,
                )
                .offset(match phase {
                    0 => 1.,
                    2 => 0.6,
                    _ => 0.,
                })
                .chance(match phase {
                    0 | 2 => 0.15,
                    3 => 0.2,
                    5 => 0.25,
                    _ => 0.,
                })
                .delay(if large { 1800 } else { 0 })
                .enabled(matches!(phase, 0 | 2 | 3 | 5)),
                fan(2, 6, 60., 1200, 0.).fixed(0.).enabled(phase == 2),
                fan(4, 3, 120., 700, 0.)
                    .fixed((rotation as f32 * 40.).to_radians())
                    .offset(0.7)
                    .delay(1800)
                    .enabled(large),
                fan(3, 1, 0., 2000, 8.)
                    .chance(0.25)
                    .delay(3200)
                    .enabled(large && age >= 3200 && rotation == 1),
            ]
        }
        IDOL => vec![
            fan(0, 6, 60., 400, 0.).fixed(age as f32 / 1500.),
            fan(2, 4, 90., 1200, 0.).fixed(0.),
            fan(3, 3, 10., 1400, 20.),
            fan(3, 3, 10., 1400, 20.).delay(400),
        ],
        _ => unreachable!("unregistered Abyss schedule {kind:#x}"),
    };
    Schedule {
        state,
        age,
        attacks,
    }
}
/// The Manor's attacks in `stage` (Lord Ruthven's state, the Armor Guard's attack loop; 0 for the rest), `age` ms into it. Unless a
/// comment says otherwise, counts, spacing, cadence, range and lead follow Release 7.0 server data (early 2013),
/// manorOfTheImmortals.xml, which shares every projectile with the 123.5.1 client; aimed shots need a clear line, as there.
pub(crate) fn manor_schedule(kind: u16, stage: u64, age: u64) -> Schedule {
    use crate::dungeon::manor::*;
    let mut state = stage;
    let mut age = age;
    let fan = Attack::fan;
    let attacks = match kind {
        BOSS => match stage {
            // Volleys ≈0.45 s apart in 2012 (YJQPDEw20f4 t=208.67-210.77, 229.67-230.10, 248.43-248.87), within 8 tiles, always led by
            // 0.8 s of the player's motion: a player walking at him at 2.7 tiles gets them behind his back, which is why 2012 volleys
            // flew 90-180° off the player (YJQPDEw20f4 t=208.67-210.77). Release 7.0 state Regular, embed daggers.
            ruthven::DAGGERS..ruthven::RINGS => {
                let (count, gap) = daggers(stage - ruthven::DAGGERS);
                vec![fan(0, count, gap, 450, 8.).ahead(1.).sight()]
            }
            // ThrowOff: Ruthven Shot rings fixed to the world axes, one shot due east or 8° south of it (`rings`).
            ruthven::RINGS..ruthven::THROW => rings((stage - ruthven::RINGS) as usize)
                .iter()
                .map(|&(at, shots, turn)| {
                    Attack::ring(1, shots, 1, 0.)
                        .fixed(turn.to_radians())
                        .delay(at)
                        .once()
                })
                .collect(),
            _ => vec![],
        },
        BAT | ESCORT | CHASER => vec![fan(0, 1, 0., 900, 1.)],
        SWARMER => vec![fan(0, 1, 0., 100, 1.)],
        // One Coffin Bullet per server tick within 9 tiles while the lid is open (`CREATURE_*`), from 0.2 s into each opening.
        CREATURE => {
            state = age / CREATURE_CYCLE_MS;
            age %= CREATURE_CYCLE_MS;
            let open = (CREATURE_OPEN_MS..CREATURE_OPEN_MS + CREATURE_FIRE_MS).contains(&age);
            vec![
                fan(0, 1, 0., 200, 9.)
                    .sight()
                    .delay(CREATURE_OPEN_MS + 200)
                    .enabled(open),
            ]
        }
        FERATU => vec![fan(0, 5, 15., 1000, 10.).ahead(0.75).sight()],
        // Bone Swipe 3 × 25° every 2 s (two 2012 videos), first after 1 s; Vampire Magic 5 × 4° every 3 s (5 shots and a 4-6° gap seen,
        // wRCpJLqPxLw 2012-07-25).
        0x1728 => vec![
            fan(0, 3, 25., 2000, 10.).delay(1000).ahead(0.75).sight(),
            fan(1, 5, 4., 3000, 10.).ahead(0.75).sight(),
        ],
        // Barrage: 5 aimed pairs of Rockbomb Spikes 0.2 s apart every 2 s. SlowShot: world-fixed pairs of ArmorGuard Attacks back to
        // back at 0°, 45°, 90°, 135°, 0.6 s apart (one 2012 pair flew across the line to the player, wRCpJLqPxLw t=35.3-35.6). BombToss:
        // single spikes at 0°, 90°, 180°, 270° 0.6 s apart every 2.4 s; the rocks are thrown by `World::manor_mechanics`.
        0x1729 => match stage {
            guard::BARRAGE => (0..5)
                .map(|k| fan(1, 2, 10., 2000, 10.).delay(200 * k).ahead(1.).sight())
                .collect(),
            guard::SLOW_SHOT => (0..4)
                .map(|k| {
                    fan(0, 2, 180., 4000, 0.)
                        .fixed((45. * k as f32).to_radians())
                        .offset(90.)
                        .delay(600 * k)
                })
                .collect(),
            _ => (0..4)
                .map(|k| {
                    fan(1, 1, 0., 2400, 0.)
                        .fixed((90. * k as f32).to_radians())
                        .delay(600 * k)
                })
                .collect(),
        },
        // 8 Rockbomb Spikes 45° apart from due east as the rock explodes (ZMEoPxGD8IQ 2012-07-27 t=183.90; Explode numShots 8).
        ROCK => vec![
            Attack::ring(0, 8, 1, 0.)
                .fixed(0.)
                .delay(ROCK_FUSE_MS)
                .once(),
        ],
        // Fans ≈10.5° apart (wRCpJLqPxLw 2012-07-25 t=8.43-8.50); 5 shots every 1 s within 8 tiles, led by 0.8 s.
        0x172b => vec![fan(0, 5, 10.5, 1000, 8.).ahead(1.).sight()],
        // 3 shots 5° apart (2012 footage: 3 shots, 5-8°), every 1 s within 10 tiles.
        0x172c => vec![fan(0, 3, 5., 1000, 10.).ahead(0.75).sight()],
        COFFIN | SWARM | DECOY | KAGE | MINE | GRAVE => vec![],
        _ => unreachable!("unregistered Manor attack"),
    };
    Schedule {
        state,
        age,
        attacks,
    }
}
pub(crate) fn manor_entry_schedule(kind: u16, stage: u64, elapsed: u64) -> Schedule {
    use crate::dungeon::manor::{KAGE, MINE};
    let mut state = stage << 32;
    let mut age = elapsed;
    let attacks = match (kind, stage) {
        // Bursts of 4 volleys, each 2 Specter Shots back to back along 0°, 45°, 90° and 135° from due east, 0, 0.2, 0.4 and 0.8 s into the
        // burst; a burst every ≈2.45 s (tH9A8yA4XQI 2012-04-03 and jhp6TWhv_44 2012-08-29, both checked at 1.0×; jhp6 volleys at
        // t=4.02/4.22/4.43/4.82; Release 7.0 server data (early 2013), monsters.xml "Kage Kami" state Normal). No aimed pair was ever seen.
        (KAGE, 2) => {
            let t = elapsed % 2450;
            state += elapsed / 2450;
            age = t;
            [0, 200, 400, 800]
                .into_iter()
                .enumerate()
                .map(|(k, at)| {
                    Attack::fan(1, 2, 180., 2450, 0.)
                        .fixed((45. * k as f32).to_radians())
                        .offset(90.)
                        .delay(at)
                        .once()
                })
                .collect()
        }
        // Two Specter Spinners 20° apart every 0.4 s within 10 tiles, led by 0.8 s of the player's motion (Release 7.0 server data (early
        // 2013), monsters.xml "Kage Kami" state Flying).
        (KAGE, 3) => vec![Attack::fan(0, 2, 20., 400, 10.).ahead(1.)],
        // A mine bursts into 4 Specter Spikes 90° apart, one of them at the nearest player.
        (MINE, 1) => vec![Attack::fan(0, 4, 90., 50, 60.).offset(45.).once()],
        (KAGE, 0 | 1 | 4 | 5) | (MINE, 0) => vec![],
        _ => unreachable!("invalid Manor entrance phase"),
    };
    Schedule {
        state,
        age,
        attacks,
    }
}

pub(crate) fn schedule(kind: u16, hp: i32, elapsed: u64) -> Option<Schedule> {
    if kind == 0x646 {
        return Some(super::minotaur::schedule(elapsed));
    }
    if super::tutorial::ROSTER.contains(&kind) {
        let (stage, age) = if kind != super::tutorial::CHEF {
            (0, elapsed)
        } else if hp < 90 {
            (3, 0)
        } else if elapsed % 9700 < 4500 {
            (1 + elapsed / 9700 * 4, elapsed % 9700)
        } else {
            (2 + elapsed / 9700 * 4, elapsed % 9700 - 4500)
        };
        return Some(super::tutorial::schedule(kind, stage, age));
    }
    if crate::dungeon::abyss::ROSTER.contains(&kind) {
        return Some(abyss_schedule(kind, elapsed));
    }
    if crate::dungeon::manor::ROSTER.contains(&kind) {
        // Without a running state machine Ruthven is in his dagger phase.
        let stage = if kind == crate::dungeon::manor::BOSS {
            crate::dungeon::manor::ruthven::DAGGERS + crate::dungeon::manor::band(hp)
        } else {
            0
        };
        return Some(manor_schedule(kind, stage, elapsed));
    }
    if crate::dungeon::davy::profile(kind).is_some() {
        return Some(davy_schedule(kind, 1, elapsed));
    }
    if super::landmarks::ROSTER.contains(&kind) {
        return Some(super::landmarks::schedule(kind, hp, 0, 0, elapsed));
    }
    if super::fauna::ROSTER.contains(&kind) {
        return Some(super::fauna::schedule(kind, hp, elapsed));
    }
    let fan = Attack::fan;
    let ring = Attack::ring;
    let grenade = Attack::grenade;
    let mut state = 0;
    let mut age = elapsed;
    let attacks = match kind {
        // Prefer the compiled primary cycle over Trapped's earlier one-second alternation: https://github.com/Zolmex/kithio-as3-source/blob/d15f321edcce0ef890001890c6991c25a1b0f718/Server%20Source/wServer/logic/db/BehaviorDb.Midland.cs#L682-L699
        0x6c6 => {
            let phase = elapsed % 5300;
            let (projectile, count, interval, entry) = if phase < 3100 {
                (0, 3, 500, 0)
            } else {
                (1, 1, 700, 3100)
            };
            state = elapsed / 5300 * 2 + u64::from(projectile);
            age = phase - entry;
            vec![fan(projectile, count, 11., interval, 10.).delay(interval)]
        }
        0x21b => vec![],
        // Straight at the target, no lead: 16 of 17 adult shots at a running player went at him (e.g. 8Uv7XGMabZI 2012-05-27 t=142.0).
        // Hatchlings every ≈0.9-1 s within 9 tiles. The adults' Shoot cooldown .5 (Release 7.0 server data (early 2013), objects.xml)
        // fires 0.4 and 0.6 s apart in turn on the 200 ms server tick: Red Spotted intervals 0.35-0.45 and 0.58-0.63 s, six of each,
        // mean 0.498 s (8Uv7XGMabZI t=4.5-6.1 and t=99.42-101.8, oMP3hUIl3qI 2012-11-13 t=152.75-154.75). The Black Den Spider fires
        // only within 3 tiles; Brown 3 shots 9° apart (24 pairs, 9.17 ± 0.70°).
        0x21c => vec![fan(0, 1, 0., 1000, 9.)],
        0x21d..=0x220 => {
            let (count, gap, range) = match kind {
                0x21d => (1, 0., 3.),
                0x220 => (3, 9., 9.),
                _ => (1, 0., 9.),
            };
            let shot = fan(0, count, gap, 1000, range);
            vec![shot, shot.delay(400)]
        }
        // From ≈3.0 s after the toss, one `attack` bucket in this order (Release 7.0 server data (early 2013), testingObjects.xml Arachna
        // `eat_flies`; World::spider_mechanics steps it on the 200 ms server tick): Green Magic at the nearest player every 0.95 s
        // (predictive .15, range 15), a Green Blob (Weak) every 1.5 s, the first 1.1 s in (range 15), and a ring of 12 Green Magic 30°
        // apart from 270° (defaultAngle 90 − 30 × 6, so one due east) every 2.6 s. In 2012, with both players beside her, rings came
        // 3.54 and 3.80 s apart, blobs 1.70-2.18 s (mean 1.95 s), the first blob 1.24 s after the first ring, never two together
        // (oMP3hUIl3qI t=169.2-178.8).
        0x936 => vec![
            fan(0, 1, 0., 950, 15.).ahead(0.15),
            fan(1, 1, 0., 1500, 15.).delay(1100),
            fan(0, 12, 30., 2600, 0.)
                .fixed(270f32.to_radians())
                .offset(165.),
        ],
        // Each outer spoke at 240°, 0° and 120° draws both rim chords and its radial, the other three only the radial, and each inner
        // spoke the two inner-hexagon edges at its radial ± 60° (Release 7.0 server data (early 2013), testingObjects.xml Arachna Web
        // Spoke 1-9): 18 threads per volley. One fan per spoke keeps its threads in one native volley/ACK.
        0x937..=0x93f => {
            let (degrees, _) = crate::dungeon::spider::tuning::SPOKES[usize::from(kind - 0x937)];
            let (count, gap) = match kind {
                0x937..=0x939 => (3, 60.),
                0x93a..=0x93c => (1, 0.),
                _ => (2, 120.),
            };
            vec![
                fan(0, count, gap, crate::dungeon::spider::WEB_INTERVAL, 0.)
                    .fixed((degrees + 180.).to_radians()),
            ]
        }
        0x954 => vec![fan(0, 1, 0., 2000, 8.).choice(1)],
        0x60c => vec![fan(0, 1, 0., 5000, 10.), fan(1, 1, 0., 400, 5.)],
        0x953 => vec![fan(0, 1, 0., 1000, 8.), grenade(2., 12, 2500, 5.)],
        0x614 => {
            state = u64::from(hp < 182);
            let prediction = if state == 1 { 0.25 } else { 0.35 };
            vec![
                fan(0, 1, 0., 1050, 8.).predict(prediction),
                fan(1, 1, 0., if state == 1 { 1050 } else { 1350 }, 8.).predict(prediction),
            ]
        }
        0x609 => {
            state = elapsed / 2000;
            age = elapsed % 2000;
            match state % 3 {
                0 => vec![fan(0, 3, 14., 1000, 10.).chance(0.3)],
                1 => vec![fan(0, 3, 10., 1000, 10.).chance(0.5)],
                _ => vec![],
            }
        }
        0x617 | 0x61a => {
            let mut attacks = (0..3)
                .map(|i| {
                    ring(i, 15, 1200, 25.)
                        .fixed(i as f32 * 8f32.to_radians())
                        .delay(i as u64 * 400)
                })
                .collect::<Vec<_>>();
            if kind == 0x61a {
                attacks.push(fan(3, 1, 0., 1000, 10.));
            }
            attacks
        }
        0x632 => vec![
            fan(0, 3, 15., 2000, 10.),
            fan(1, 1, 0., 2000, 10.).delay(1000),
        ],
        0x633 => {
            state = elapsed / 5000;
            age = elapsed % 5000;
            vec![fan(
                (state % 2) as u8,
                1,
                0.,
                if state.is_multiple_of(2) { 250 } else { 500 },
                10.,
            )]
        }
        0x640 => vec![
            fan(0, 3, 7., 1000, 10.),
            fan(1, 1, 0., 1000, 10.).delay(500).predict(1.),
        ],
        0x645 => vec![
            fan(0, 1, 0., 1000, 10.),
            grenade(2., 55, 1000, 5.).delay(500),
        ],
        0x649 => vec![
            fan(0, 1, 0., 2000, 10.).predict(0.5),
            fan(1, 1, 0., 2000, 10.).delay(1000).predict(1.),
        ],
        // Dungeon Quiet also predicts; its purple fan does not: https://github.com/moistosaurus/realm-src/blob/1855c017eab870d13f0b61b1cf0b9e66a01922ff/wServer/logic/db/BehaviorDb.SpriteWorld.cs#L65-L70
        0xd05 => vec![
            fan(0, 4, 10., 1000, 12.),
            fan(1, 1, 0., 1000, 12.).predict(1.),
        ],
        // Only Quiet leads movement: https://steamcommunity.com/sharedfiles/filedetails/?id=181796604
        0x652 => vec![
            fan(0, 4, 10., 1000, 12.),
            fan(1, 1, 0., 1000, 10.).predict(1.),
        ],
        0x656 => vec![
            ring(0, 5, 750, 12.).predict(0.5),
            fan(1, 1, 0., 1000, 10.).predict(1.),
        ],
        0x658 => vec![
            fan(0, 5, 10., 1000, 12.).predict(1.),
            fan(1, 1, 0., 650, 10.).predict(1.),
        ],
        0x91a if hp >= 400 => {
            let phase = elapsed % 3750;
            state = elapsed / 3750 * 3
                + if phase < 2500 {
                    0
                } else if phase > 3500 {
                    2
                } else {
                    1
                };
            if phase < 2500 {
                age = phase;
                vec![]
            } else {
                age = phase - 2500;
                let step = (age.saturating_sub(200) / 200).min(4) as f32;
                if age > 1000 {
                    vec![]
                } else {
                    vec![
                        ring(0, 4, 200, 10.)
                            .fixed((step * 10.).to_radians())
                            .delay(200),
                        ring(0, 4, 200, 10.)
                            .fixed((90. - step * 10.).to_radians())
                            .delay(200),
                    ]
                }
            }
        }
        0x6d8 => {
            state = elapsed / 1500;
            age = elapsed % 1500;
            match state % 3 {
                0 => (0..3)
                    .map(|i| fan(0, 3, 10., 300, 15.).offset(i as f32 * 120.))
                    .collect(),
                1 => (0..3)
                    .map(|i| fan(0, 4, 10., 300, 15.).offset(60. + i as f32 * 120.))
                    .collect(),
                // Blue pairs are not a faster phase in the older table: https://github.com/trapped/rotmg_svr/blob/593e490803fe0ad168ead408cacd5287d778acfe/wServer/logic/db/BehaviorDb.Mountain.cs#L320-L343
                _ => vec![fan(1, 2, 15., 300, 15.).predict(1.)],
            }
        }
        0x906 | 0x907 if hp < 400 => vec![ring(0, 8, 50, 0.).fixed(0.)],
        crate::dungeon::snake::GUARD => {
            state = u64::from(hp < crate::dungeon::snake::GUARD_RAGE_HP);
            vec![
                fan(0, 3, 25., 1000, 25.),
                fan(1, 6, 60., 1000, 10.),
                fan(2, 3, 120., 2000, 15.).enabled(state == 1),
            ]
        }
        crate::dungeon::snake::DART => vec![fan(0, 1, 0., 2000, 25.)],
        crate::dungeon::snake::BUTTON | crate::dungeon::snake::SPAWNER => vec![],
        0x917 => {
            (state, age) = crate::dungeon::snake::phase(elapsed);
            match state % 3 {
                0 => vec![
                    fan(0, 2, 10., 1000, 10.).offset(45.),
                    fan(0, 1, 0., 1000, 10.).offset(135.),
                    fan(0, 1, 0., 1000, 10.).offset(225.),
                    fan(0, 2, 10., 1000, 10.).offset(315.),
                ],
                1 => vec![
                    fan(0, 1, 0., 1000, 10.).enabled(age < 16000),
                    fan(0, 1, 0., 1000, 10.).offset(90.).enabled(age < 16000),
                    fan(0, 1, 0., 1000, 10.).offset(270.).enabled(age < 16000),
                ],
                _ => vec![ring(1, 6, 500, 10.), Attack::grenade(2.5, 100, 1000, 10.)],
            }
        }
        0xd06 => {
            let t = elapsed % 43300;
            let cycle = elapsed / 43300 * 6;
            match t {
                0..2000 => {
                    state = cycle;
                    age = t;
                    vec![]
                }
                2000..2300 => {
                    state = cycle + 1;
                    age = t - 2000;
                    vec![]
                }
                2300..12300 => {
                    state = cycle + 2;
                    age = t - 2300;
                    vec![
                        fan(0, 2, 10., 400, 8.).offset(0.7).chance(0.4),
                        fan(0, 2, 180., 400, 8.).offset(0.7).chance(0.4),
                        fan(0, 18, 20., 1500, 8.)
                            .offset(0.4)
                            .chance(0.4)
                            .enabled(false),
                    ]
                }
                12300..32300 => {
                    let local = (t - 12300) % 5000;
                    if local < 1500 {
                        state = cycle + 3;
                        age = local;
                        vec![
                            fan(0, 1, 0., 1000, 8.).chance(0.1),
                            fan(0, 3, 120., 500, 8.).offset(0.3).chance(0.1),
                        ]
                    } else {
                        state = cycle + 4;
                        age = local - 1500;
                        vec![fan(0, 3, 120., 800, 8.).offset(0.3).chance(0.2)]
                    }
                }
                _ => {
                    state = cycle + 5;
                    age = t - 32300;
                    vec![fan(0, 3, 15., 1300, 8.)]
                }
            }
        }
        0xd07..=0xd0a => {
            let corner: f32 = match kind {
                0xd07 => 90.,
                0xd08 => 0.,
                0xd09 => 270.,
                0xd0a => 180.,
                _ => unreachable!(),
            };
            if elapsed < 2000 {
                vec![]
            } else {
                state = if elapsed < 8000 {
                    1
                } else if elapsed < 14000 {
                    2
                } else {
                    3
                };
                age = elapsed - [0, 2000, 8000, 14000][state as usize];
                let mut attacks = vec![
                    fan(0, 1, 0., 300, 0.).fixed(corner.to_radians()),
                    fan(0, 1, 0., 300, 0.).fixed((corner + 90.).to_radians()),
                ];
                if state == 2 {
                    attacks.push(fan(0, 1, 0., 300, 0.).fixed((corner + 45.).to_radians()));
                }
                attacks
            }
        }
        0xd90 => {
            let phase = elapsed / 13000;
            let local = elapsed % 13000;
            state = phase * 2 + u64::from(local >= 3000);
            if local < 3000 {
                age = local;
                vec![]
            } else {
                age = local - 3000;
                match phase % 4 {
                    0 => (0..5)
                        .map(|i| {
                            fan(0, 3, 120., 1000, 0.)
                                .fixed((i as f32 * 24.).to_radians())
                                .delay(i * 200)
                        })
                        .collect(),
                    1 => vec![fan(4, 12, 30., 2000, 10.)],
                    2 => vec![
                        fan(1, 8, 45., 1000, 10.),
                        fan(1, 8, 45., 1000, 10.).offset(22.5).delay(500),
                        fan(2, 3, 20., 2000, 8.),
                    ],
                    _ => vec![fan(1, 3, 10., 1000, 8.)],
                }
            }
        }
        0xd99 => vec![fan(0, 3, 20., 1000, 10.), fan(1, 1, 0., 1000, 10.)],
        0xd9a => vec![
            fan(0, 3, 20., 1000, 10.),
            fan(1, 3, 20., 2000, 10.).delay(100),
        ],
        0xda5 | 0xda6 => vec![fan(0, 1, 0., 500, 10.), fan(0, 1, 0., 1000, 3.)],
        _ => return None,
    };
    Some(Schedule {
        state,
        age,
        attacks,
    })
}

pub(crate) fn davy_schedule(kind: u16, stage: u64, age: u64) -> Schedule {
    use crate::dungeon::davy::{BOSS, LIT};
    let fan = Attack::fan;
    let attacks = match kind {
        BOSS if stage == 1 => vec![fan(0, 5, 10., 2000, 10.), fan(1, 1, 0., 4000, 10.)],
        LIT if stage == 2 => vec![fan(0, 6, 60., 1000, 10.).once().delay(100)],
        0xe31 => vec![fan(0, 1, 0., 2000, 10.)],
        0xe50 => vec![fan(0, 3, 10., 2000, 10.)],
        0xe3a => vec![fan(0, 3, 10., 1750, 10.)],
        0xe44 => vec![fan(0, 6, 60., 4000, 10.)],
        0xe2f => vec![fan(0, 1, 0., 1750, 10.)],
        0xe42 => vec![fan(0, 3, 10., 2500, 10.)],
        0xe43 => vec![fan(0, 2, 10., 2000, 10.)],
        0xe45 => vec![
            fan(0, 1, 0., 1100, 13.),
            fan(0, 1, 0., 1100, 13.).delay(50),
            fan(0, 1, 0., 1100, 13.).delay(100),
            fan(1, 5, 10., 2000, 7.),
        ],
        0xe48 if stage == 2 => vec![fan(0, 6, 60., 1000, 10.).once()],
        _ => vec![],
    };
    Schedule {
        state: stage,
        age,
        attacks,
    }
}

/// Mad Lab shooters by state, Release 7.0 server data (early 2013), madLab.xml (`Shoot` and `Explode` per state;
/// `auto` volleys start at `defaultAngle` less half the fan, `Explode` at 0°). Projectiles are the 123.5.1 client's.
pub(crate) fn lab_schedule(kind: u16, stage: u64, hp: i32, max: i32, age: u64) -> Option<Schedule> {
    use crate::dungeon::lab::{CREATION, hc};
    let fan = Attack::fan;
    let ring = |projectile, count, degrees: f32| {
        Attack::ring(projectile, count, 1, 0.)
            .fixed(degrees.to_radians())
            .once()
    };
    let below = |tenths: i64| i64::from(hp) * 10 < i64::from(max) * tenths;
    let attacks = match kind {
        0x979 | 0x1e25 => vec![fan(0, 2, 30., 1500, 6.)],
        0x12aa => vec![fan(0, 2, 60., 1000, 8.)],
        // Ini holds fire; the engaged Experiment's movement sub-states share one clock.
        0x981 | 0x1e23 if stage > 0 => {
            return Some(Schedule {
                state: 1,
                age,
                attacks: vec![fan(0, 1, 0., 500, 7.)],
            });
        }
        0x980 | 0x1e24 => match stage {
            1 => vec![fan(0, 1, 0., 750, 4.5)],
            2 => vec![fan(1, 1, 0., 900, 5.)],
            3 => vec![ring(2, 8, 0.).delay(1000)],
            _ => vec![],
        },
        0x982 if stage == 1 => vec![fan(1, 2, 60., 5000, 5.), fan(1, 2, 15., 5000, 5.)],
        0x982 => vec![fan(0, 3, 30., 1500, 8.5)],
        0x983 if stage > 0 => vec![fan(
            stage as u8 - 1,
            3,
            30.,
            [1000, 1200, 1100, 1000][stage as usize - 1],
            9.,
        )],
        CREATION => match stage {
            hc::FIRST | hc::NORMAL => vec![fan(1, 3, 25., 650, 6.)],
            // ShootBlast's Shoot sub-state runs from 3.2 s (GetCentered 1.2 s, ChargeUp 2 s) to its Taunt at 9.2 s.
            hc::BLAST => vec![
                fan(6, 1, 0., 400, 13.)
                    .delay(3200)
                    .enabled((3200..9200).contains(&age)),
            ],
            hc::CLOSE => vec![Attack::ring(5, 8, 1000, 0.).fixed(0.)],
            hc::SLOW => vec![Attack::ring(5, 8, 800, 0.).fixed(0.)],
            // Charge Up1 Explode: Seccond 0.4 s in below 70 %, Third 0.4 s later below 40 %.
            hc::UP1X => vec![
                ring(4, 8, 22.5),
                ring(4, 8, 0.).delay(400).enabled(below(7)),
                ring(4, 10, 18.).delay(800).enabled(below(4)),
            ],
            // Charge Up2 Explode: First, Seccond or Third, chosen on entry by HP; the Blast ring follows 0.6 s later.
            hc::UP2X => vec![ring(4, 8, 0.)],
            hc::UP2X_70 => vec![ring(4, 8, 22.5), ring(6, 8, 0.).delay(600)],
            hc::UP2X_40 => vec![ring(4, 10, 18.), ring(6, 10, 0.).delay(600)],
            _ => vec![],
        },
        kind if crate::dungeon::lab::scheduled(kind) => vec![],
        _ => return None,
    };
    Some(Schedule {
        state: stage,
        age,
        attacks,
    })
}

pub(crate) fn armor_schedule(stage: u64, age: u64) -> Schedule {
    let attacks = match stage {
        0 => vec![],
        // Awake: 2 Armor Sword Attacks 17° apart at a player within 4 tiles every 0.75 s (Release 7.0 server data, early 2013,
        // oryxCastle.xml AttackOne; Japanese wiki "otherwise x2").
        1 => vec![Attack::fan(0, 2, 17., 750, 4.)],
        // Regen: one 6-shot ring on entry and one ≈1.3 s later (bBQRbAoRP_g 2012-04-01 t=168.0-172.4).
        2 => vec![
            Attack::fan(0, 6, 60., 1, 0.).fixed(0.).once(),
            Attack::fan(0, 6, 60., 1, 0.).fixed(0.).delay(1300).once(),
        ],
        // "Afterwards its Armor Sword Attack fires faster" (Japanese wiki): AttackOne every 0.4 s in part3.
        3 => vec![Attack::fan(0, 2, 17., 400, 4.)],
        _ => panic!("invalid Suit of Armor phase"),
    };
    Schedule {
        state: stage,
        age,
        attacks,
    }
}
/// One Stone Guardian block. Angles are world radians (y grows south, so a clockwise screen turn adds); `age` counts from the block start.
pub(crate) fn guardian_schedule(
    block: crate::endgame::GuardianBlock,
    serial: u64,
    right: bool,
    age: u64,
) -> Schedule {
    use crate::endgame::{
        GUARDIAN_RUN_MS, GUARDIAN_SPIN_FIRST_MS, GUARDIAN_SPLIT_MS, GuardianBlock,
    };
    let fan = Attack::fan;
    // A volley fires on the tick its delay passes; re-entering a block (the survivor greys mid-block) must not replay earlier volleys.
    let at = |attack: Attack, delay: u64| attack.delay(delay).once().enabled(age <= delay + 100);
    let attacks = match block {
        // 10 Small White Blasts 36° apart at fixed angles, one due east, every ≈2.0 s from 0.2 s into the walk (HLraOCBJO94 t=637.77-657.6, bBQRbAoRP_g t=341.5-375.5).
        GuardianBlock::Ring => vec![fan(2, 10, 36., 2000, 20.).fixed(0.).offset(18.).delay(200)],
        // 5 Blasts ≈10° apart at the player every ≈0.5-0.6 s while charging (5ZRsiTUcKts 2012-04-04 t=131.1-132.8).
        GuardianBlock::Fan => vec![fan(0, 5, 10., 550, 20.)],
        // 2 Blasts 180° apart, first at 0°/180°, turning 40° clockwise every 0.20 s on a world 20° grid; both guardians at the same angles (HL t=642.17-647.14, fzg t=252.04-256.7).
        GuardianBlock::Spin => (0..27u64)
            .map(|k| {
                at(
                    fan(0, 2, 180., 1, 20.).fixed((40. * k as f32 + 90.).to_radians()),
                    GUARDIAN_SPIN_FIRST_MS + k * 200,
                )
            })
            .collect(),
        // 4 fixed directions × 2 Blasts ≈10° apart every 1.0 s, the Right ≈0.2 s first (bBQRbAoRP_g t=344.3-349.0, fzg t=232.75-234.78).
        GuardianBlock::Quad => (0..5u64)
            .flat_map(|k| {
                (0..4).map(move |d| {
                    at(
                        fan(0, 2, 10., 1, 20.).fixed((-(90. * d as f32 + 5.)).to_radians()),
                        GUARDIAN_SPLIT_MS + k * 1000 + if right { 0 } else { 200 },
                    )
                })
            })
            .collect(),
        // Each 1.0 s cycle: Right fan A (7 × P1, 26° apart, centred east) at 0, Right fan B (8 × P1, 22° apart from -88° to +66°, the uncentred
        // auto spread of Release 7.0 oryxCastle.xml superBlast) and Left fan A' (centred west) at 0.20 s, Left fan B' (B rotated 180°) at 0.38 s;
        // every pass is simultaneous (5ZRsiTUcKts t=144.55-148.56, HL t=659.30-663.34).
        GuardianBlock::Centre => (0..5u64)
            .flat_map(|cycle| {
                let t = GUARDIAN_RUN_MS + cycle * 1000;
                let (a, b, base): (u64, u64, f32) = if right {
                    (0, 200, 0.)
                } else {
                    (200, 380, 180.)
                };
                [
                    at(fan(1, 7, 26., 1, 20.).fixed(base.to_radians()), t + a),
                    at(
                        fan(1, 8, 22., 1, 20.).fixed((base - 11.).to_radians()),
                        t + b,
                    ),
                ]
            })
            .collect(),
        // From its side wall, 2 Blasts mirrored about the inward normal, starting ±120° and closing 10° every 0.20 s to 0° (13 volleys, world-fixed;
        // 5ZRsiTUcKts t=114.4-117.1, 136.15-138.9; fzg t=226.5-228.9). Only the Left's west wall was filmed; the Right mirrors it.
        GuardianBlock::Side => {
            let inward: f32 = if right { 180. } else { 0. };
            (0..13u64)
                .map(|k| {
                    let spread = 2. * (120. - 10. * k as f32);
                    at(
                        fan(0, 2, spread, 1, 20.).fixed(inward.to_radians()),
                        GUARDIAN_RUN_MS + k * 200,
                    )
                })
                .collect()
        }
    };
    Schedule {
        state: serial * 2 + 1,
        age,
        attacks,
    }
}
/// Insect Minion: a 6-shot Sting ring 60° apart centred on a player within 1.8 tiles every 1.2 s; under its Commander's attack order it is
/// red and adds Sting Status rings every 0.5 s (Release 7.0 server data, early 2013, oryxCastle.xml). 6-rings and red Sting Status rings
/// in footage: bBQRbAoRP_g 2012-04-01 t=285.75, 294.9, 299.3-299.6.
pub(crate) fn insect_schedule(red: bool, age: u64) -> Schedule {
    let fan = Attack::fan;
    let mut attacks = vec![fan(0, 6, 60., 1200, 1.8)];
    if red {
        attacks.push(fan(1, 6, 60., 500, 1.8));
    }
    Schedule {
        state: u64::from(red),
        age,
        attacks,
    }
}
/// Insect Commander: no shot of its own; an 80-damage grenade (radius 3) at a player within 5 tiles every 1.2 s (Release 7.0 server data,
/// early 2013, oryxCastle.xml).
pub(crate) fn commander_attacks() -> Vec<Attack> {
    vec![Attack::grenade(3., 80, 1200, 5.)]
}
/// Eye Warrior, while buzzing (5 s from a player coming within 2 tiles): 8 Swipes 45° apart every 2 s within 1 tile and an aimed Knight
/// Blast Sm every 0.25 s within 5 tiles (Release 7.0 server data, early 2013, oryxCastle.xml AttackOne). 8-shot rings in footage:
/// bBQRbAoRP_g 2012-04-01 t=51.6, 120.6.
pub(crate) fn eye_warrior_schedule(buzzing: bool, age: u64) -> Schedule {
    let fan = Attack::fan;
    Schedule {
        state: 0,
        age,
        attacks: vec![
            fan(0, 8, 45., 2000, 1.).enabled(buzzing),
            fan(1, 1, 0., 250, 5.).enabled(buzzing),
        ],
    }
}
/// Oryx Knight by mode. Attack1, Hold and Far keep the 2012 bursts; Atk3 fires 4 Knight Lines 10° apart within 4 tiles every 0.4 s; Attack2
/// a Bubble every 0.15 s (the next 0.2 s tick) within 10 tiles and 4-way Knight Blast Sm crosses at 0° and 45° (0.5 s later) every 1 s
/// (Release 7.0 server data, early 2013, oryxCastle.xml AttackThree and AttackTwo).
pub(crate) fn knight_schedule(mode: crate::endgame::KnightMode, serial: u64, age: u64) -> Schedule {
    use crate::endgame::KnightMode;
    let (fan, auto) = (Attack::fan, Attack::auto);
    let attacks = match mode {
        KnightMode::Atk3 => vec![fan(3, 4, 10., 400, 4.)],
        KnightMode::Attack2 => vec![
            fan(1, 1, 0., 200, 10.),
            auto(2, 4, 90., 0., 1000),
            auto(2, 4, 90., 45., 1000).delay(500),
        ],
        KnightMode::Hold | KnightMode::Attack1 | KnightMode::Far => knight_bursts(),
    };
    Schedule {
        state: serial,
        age,
        attacks,
    }
}
// Swipe Spin (Slowed) bursts: 3 aimed shots, then 2 at the same outer angles 0.14-0.21 s later; spacing 8.5-18.7° (fzgFSFVN8nY, bBQRbAoRP_g).
// The burst period is unresolved (3.0 s and 0.45 s readings, both LOW). Bubble, Line and Knight Blast Sm crosses were never seen in ≈38 s of
// 2012 Knight footage, which never kept a player within 5 tiles for the 5 s before Atk3.
fn knight_bursts() -> Vec<Attack> {
    vec![
        Attack::fan(0, 3, 15., 3000, 10.),
        Attack::fan(0, 2, 30., 3000, 10.).delay(170),
    ]
}
/// One Living Floor ring of 18 Mute Spells 20° apart: aimed (predictive 1) or the fixed auto ring from 90° (Release 7.0 server data, early
/// 2013, oryxCastle.xml CloseTarget Attack1 / Attack2). A new `serial` per ring.
pub(crate) fn floor_schedule(aimed: bool, serial: u64, age: u64) -> Schedule {
    let range = crate::endgame::FLOOR_RING_RANGE;
    Schedule {
        state: serial,
        age,
        attacks: vec![if aimed {
            Attack::fan(0, 18, 20., 1, range).predict(1.).once()
        } else {
            Attack::auto(0, 18, 20., 90., 1).once()
        }],
    }
}
/// The Oryx Brute alternates RING and CHARGE states of random length (bBQRbAoRP_g 2012-04-01 t=37-102); below 35 % it only charges (Part2).
pub(crate) fn brute_schedule(charge: bool, part2: bool, serial: u64, age: u64) -> Schedule {
    use crate::endgame::{BRUTE_PART2_CHARGE_MS, BRUTE_PART2_CYCLE_MS};
    let (fan, auto) = (Attack::fan, Attack::auto);
    // Rush: one shot at the player and two at ±30° (40° × 1 plus 60° × 2); Part2 three at 0/±40° plus the ±30° pair (Release 7.0 server
    // data, early 2013, oryxCastle.xml AttackOne sh1/sh2).
    let rush = |at: u64| {
        [
            fan(0, if part2 { 3 } else { 1 }, 40., 1, 20.)
                .delay(at)
                .once(),
            fan(0, 2, 60., 1, 20.).delay(at).once(),
        ]
    };
    let attacks = if part2 {
        // AttackOne p1 (3 s) then p2 (1 s): Rush from 0.25 s every 0.15 s, which fires on every 0.2 s tick.
        return Schedule {
            state: serial * 2 + 1 + (age / BRUTE_PART2_CYCLE_MS) * 1_000_000,
            age: age % BRUTE_PART2_CYCLE_MS,
            attacks: (400..BRUTE_PART2_CHARGE_MS)
                .step_by(200)
                .flat_map(rush)
                .collect(),
        };
    } else if charge {
        // Each 2.5 s dash: 0.45 s after it starts, Rush volleys at the player every ≈0.2 s for ≈1.6 s (fzgFSFVN8nY 2012-08-10; second dash 2.45 s after the first).
        (0..2u64)
            .flat_map(|dash| (0..8u64).flat_map(move |k| rush(dash * 2500 + 450 + k * 200)))
            .collect()
    } else {
        // 12 Knight Blast Sm 30° apart, then 12 Brute Lines 0.39-0.45 s later, every ≈2.2 s (4 bursts); a 1.3 s RING had none, so the first comes later.
        // Both are fixed rings, the Lines turned 15° from the Blasts (Release 7.0 server data, early 2013, oryxCastle.xml AttackTwo).
        vec![
            auto(2, 12, 30., 0., 2200).delay(1500),
            auto(1, 12, 30., 15., 2200).delay(1920),
        ]
    };
    Schedule {
        state: serial * 2 + u64::from(charge),
        age,
        attacks,
    }
}
pub(crate) fn endgame_schedule(kind: u16, hp: i32, max_hp: i32, elapsed: u64) -> Option<Schedule> {
    let fan = Attack::fan;
    let ring = Attack::ring;
    let mut state = 0;
    let age = elapsed;
    let attacks = match kind {
        0x668 => vec![
            fan(0, 5, 5., 1000, 10.).predict(1.),
            fan(1, 1, 0., 500, 10.),
        ],
        0x66a | 0x66b => vec![fan(0, 3, 5., 1000, 10.).predict(0.5)],
        0xd7e => {
            return Some(armor_schedule(
                if hp == max_hp {
                    0
                } else if hp < max_hp / 5 {
                    2
                } else {
                    1
                },
                elapsed,
            ));
        }
        // Five 72°-spaced Lightning Spirals at two fixed sets 36° apart: set A, set B 0.6 s later, then 1.4 s quiet; nothing aims or turns (5ZRsiTUcKts, HLraOCBJO94, bBQRbAoRP_g).
        // Below half health it bursts 8 Lightning Spirals 45° apart and is removed (exMHglbJ98E 2012-08-15 HP overlay; 5ZRsiTUcKts t=197.9-198.1).
        0xd7c if hp * 2 < max_hp => {
            state = 1;
            vec![fan(0, 8, 45., 1, 0.).fixed(0.).offset(22.5).once()]
        }
        0xd7c => vec![
            fan(0, 5, 72., 2000, 0.).fixed(36f32.to_radians()),
            fan(0, 5, 72., 2000, 0.).fixed(0.).delay(600),
        ],
        // Knights, Eye Warriors and Living Floors run World state (knight_schedule, eye_warrior_schedule, floor_schedule); these are the
        // stateless defaults.
        0xd83 => knight_bursts(),
        0xd81 => return Some(eye_warrior_schedule(true, elapsed)),
        0xd87 => vec![Attack::auto(0, 18, 20., 90., 900)],
        0xd7f => commander_attacks(),
        0x1741..=0x174e => return Some(oryx1_summon_schedule(kind, elapsed)),
        // Each Goo fires its selected speed-0, 6000 ms MultiHit projectile once: the puddle is the hazard.
        0xdf0 => vec![fan(0, 1, 0., 1, 0.).fixed(0.).once()],
        // A landed Quiet Bomb rests 0.8 s, then fires one circle of 18 Mute Spells (7 instances, e.g. bBQRbAoRP_g 2012-04-01 t=256.4; HLraOCBJO94 t=616.2-617.0).
        0xd86 => vec![ring(0, 18, 1, 0.).fixed(0.).delay(800).once()],
        0x944 => vec![
            fan(0, 1, 0., 1500, 8.).chance(1.),
            fan(1, 3, 20., 1500, 8.).delay(500),
        ],
        _ => return None,
    };
    Some(Schedule {
        state,
        age,
        attacks,
    })
}
pub(crate) fn oryx2_schedule(phase: crate::endgame::OryxPhase, age: u64) -> Schedule {
    use crate::endgame::OryxPhase;
    let fan = Attack::fan;
    if phase == OryxPhase::PrepareRage {
        return Schedule {
            state: 1,
            age,
            attacks: vec![
                fan(13, 1, 0., 4000, 0.).fixed(0.).delay(4000),
                fan(14, 1, 0., 4000, 0.)
                    .fixed(30f32.to_radians())
                    .delay(4000),
            ],
        };
    }
    assert!(
        matches!(phase, OryxPhase::Opening | OryxPhase::Rage),
        "invalid Oryx2 attack phase"
    );
    let mut attacks = vec![Attack::ring(0, 8, 1500, 25.)];
    attacks.extend(
        [(1, 3), (2, 3), (3, 2), (4, 3), (5, 2), (6, 3)]
            .into_iter()
            .map(|(index, n)| fan(index, n, 10., 1000, 25.)),
    );
    if phase == OryxPhase::Rage {
        attacks.push(fan(13, 1, 0., 50, 25.).delay(8000).once());
        attacks.push(fan(14, 1, 0., 50, 25.).delay(8500).once());
    }
    Schedule {
        state: if phase == OryxPhase::Rage { 2 } else { 0 },
        age,
        attacks,
    }
}

#[derive(Clone, Copy, Debug)]
enum Deadline {
    Unarmed,
    At(u64),
    Finished,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Clocks {
    state: Option<u64>,
    deadlines: Vec<Deadline>,
}
impl Clocks {
    pub fn due(&mut self, schedule: &Schedule, now: u64) -> Vec<usize> {
        if self.state != Some(schedule.state) {
            self.state = Some(schedule.state);
            self.deadlines = vec![Deadline::Unarmed; schedule.attacks.len()];
        }
        assert_eq!(
            self.deadlines.len(),
            schedule.attacks.len(),
            "attack channels changed without a phase transition"
        );
        self.deadlines
            .iter_mut()
            .enumerate()
            .filter_map(|(i, deadline)| {
                let attack = schedule.attacks[i];
                if !attack.enabled {
                    *deadline = Deadline::Unarmed;
                    return None;
                }
                if matches!(deadline, Deadline::Unarmed) {
                    *deadline = Deadline::At(
                        now.checked_sub(schedule.age)
                            .expect("attack phase age exceeds world time")
                            + attack.delay,
                    );
                }
                let Deadline::At(at) = *deadline else {
                    return None;
                };
                if now < at {
                    return None;
                }
                *deadline = match attack.interval {
                    Some(ms) => Deadline::At(now + ms),
                    None => Deadline::Finished,
                };
                Some(i)
            })
            .collect()
    }
    pub fn suspend(&mut self, delta: u64) {
        for clock in &mut self.deadlines {
            if let Deadline::At(at) = clock {
                *at += delta;
            }
        }
    }
}

/// Oryx the Mad God 1 by phase (endgame::oryx1). `age` runs from the phase's first tick, `serial` restarts every clock per phase
/// instance, and nothing fires asleep or in a break. Release 7.0 server data (early 2013), dungeons/oryxChamber.xml, unless a line cites
/// footage. Fixed angles are world degrees with y south, so clockwise on screen raises the angle.
pub(crate) fn oryx1_schedule(
    phase: crate::endgame::oryx1::Phase,
    serial: u64,
    age: u64,
    long: bool,
) -> Schedule {
    use crate::endgame::oryx1::{
        DANCE_SETUP_MS, GRID_MS, Phase::*, RAGE_CHASE_MS, RAGE_CYCLE_MS, RAGE_HEAL_MS,
    };
    let (fan, auto) = (Attack::fan, Attack::auto);
    let once = |attack: Attack, at: u64| attack.delay(at).once().enabled(age <= at + 100);
    let window = |attack: Attack, delay: u64, from: u64, to: u64| {
        attack.delay(delay).enabled((from..to).contains(&age))
    };
    let attacks = match phase {
        Asleep | Break => vec![],
        // just_like_old_times: 9 Fire Bolts (default 9° spread, predictive 0.5) and one Green Star every 0.8 s within 12 tiles, from 1 s.
        Alone => vec![
            fan(3, 9, 9., 800, 12.).chance(0.5).delay(1_000),
            fan(4, 1, 0., 800, 12.).delay(1_000),
        ],
        // MakeMinions: 4 Green Stars every 0.8 s, range 22.
        Opening => vec![fan(4, 4, 9., 800, 22.)],
        // MinionToss: 4 Green Stars every 2.4 s; armour-piercing White Bolts at the player and at ±90° every 1 s, range 8.5, predictive 0.5.
        Minions => vec![
            fan(4, 4, 9., 2_400, 22.),
            fan(2, 2, 180., 1_000, 8.5).chance(0.5),
            fan(2, 1, 0., 1_000, 8.5).chance(0.5),
        ],
        // WhitePlanet: Attack (1.8 s) and Attack3 (13.8 s) fire a 24-ball White Ball torus every 2 s, 10 White Superblasts at 0° 1 s after
        // each torus and 10 more turned 18° with the next torus, and 36 Quiet spinners once 0.6 s in; Attack2 (5.8-13.8 s) turns a 4-arm
        // White Blue Bubble spiral 12° per 0.2 s. A Superblast set without a torus leaves Oryx ≈1 s after each torus (tg7tAkfKGUE
        // 2012-09-12 t=128-131 at 1.78×).
        Planets => {
            let mut attacks = vec![];
            for (from, to) in [(1_800, 5_800), (13_800, 20_000)] {
                attacks.push(window(auto(6, 24, 15., 0., 2_000), from, from, to));
                attacks.push(once(auto(13, 36, 10., 0., 1), from + 600));
                attacks.push(window(auto(16, 10, 36., 0., 2_000), from + 1_000, from, to));
                attacks.push(window(
                    auto(16, 10, 36., 18., 2_000),
                    from + 2_000,
                    from,
                    to,
                ));
            }
            attacks.extend(
                (0..40u64)
                    .map(|k| once(auto(5, 4, 90., 12. * (k % 15) as f32, 1), 5_800 + k * 200)),
            );
            attacks
        }
        // CircleCombat, from 4 s in 7 s cycles: a Quiet spinner ring, a Weak one 0.6 s later, and 15 White Bullets every 0.6 s from 0.8 s.
        // The bombs are thrown by World::oryx_step.
        Silence => {
            let mut attacks = vec![];
            for cycle in [4_000u64, 11_000, 18_000] {
                attacks.push(once(auto(13, 36, 10., 0., 1), cycle));
                attacks.push(once(auto(14, 36, 10., 5., 1), cycle + 600));
                attacks.extend(
                    (0..11u64)
                        .map(|k| cycle + 800 + 600 * k)
                        .filter(|at| *at < 21_000)
                        .map(|at| once(auto(0, 15, 24., 90., 1), at)),
                );
            }
            attacks
        }
        // ArtifactDance: a 300° Silver Shield arc every 0.5 s from 1.5 s; three 400-damage White Bullets 120° apart at a player every 0.9 s
        // (Attacking1/2/3) alternating with 6 Blind bullets 45° apart every 1.5 s (Being_defended1/2).
        Artifacts => vec![
            auto(7, 10, 30., 90., 500).delay(1_500),
            window(fan(9, 3, 120., 900, 8.), 1_500, 0, 6_000),
            window(fan(8, 6, 45., 1_500, 8.), 6_000, 6_000, 11_000),
            window(fan(9, 3, 120., 900, 8.), 12_500, 11_000, 17_000),
            window(fan(8, 6, 45., 1_500, 8.), 17_000, 17_000, 22_000),
            window(fan(9, 3, 120., 900, 8.), 23_500, 22_000, u64::MAX),
        ],
        // Hadouken: two White Flames 10° apart at a player every 0.5 s (range 10, predictive 0.6). Below 55 % ("Big") also one White Blue
        // Bubble every ≈0.2 s through 8 fixed directions 45° apart in a fixed scrambled order (absent at ≥55.6 % and 63 %; ZdjeB9t-n5w
        // t=124.5-137.0).
        Gaze => {
            const ORDER: [f32; 8] = [90., 270., 315., 135., 0., 180., 45., 225.];
            vec![
                fan(1, 2, 10., 500, 10.).chance(0.6),
                fan(5, 1, 0., 200, 0.)
                    .fixed(ORDER[(age / 200 % 8) as usize].to_radians())
                    .enabled(long),
            ]
        }
        // BulletDance, from 2 s in 4.2 s cycles of six 0.7 s states: 4-way P12 crosses stepping 7.5° (each state's shooters at their
        // offsets, 0.35 s cooldowns firing on the next 0.2 s tick), and in every other cycle a Quiet spinner ring then a Weak one 0.5 s
        // later. The bombs are thrown by World::oryx_step.
        Dance => {
            const VOLLEYS: [(u64, f32, &[u64]); 15] = [
                (0, 0., &[200, 600]),
                (0, 45., &[600]),
                (1, 7.5, &[600]),
                (1, 52.5, &[200, 600]),
                (1, 75., &[0, 400]),
                (2, 15., &[200, 600]),
                (2, 60., &[600]),
                (3, 22.5, &[600]),
                (3, 67.5, &[200, 600]),
                (3, 90., &[0, 400]),
                (4, 30., &[200, 600]),
                (4, 75., &[600]),
                (5, 37.5, &[600]),
                (5, 82.5, &[200, 600]),
                (5, 105., &[0, 400]),
            ];
            let mut attacks = vec![];
            for (k, cycle) in (DANCE_SETUP_MS..21_000).step_by(4_200).enumerate() {
                if k % 2 == 0 {
                    attacks.push(once(auto(13, 36, 10., 0., 1), cycle + 700));
                    attacks.push(once(auto(14, 36, 10., 5., 1), cycle + 1_200));
                }
                for (state, angle, offsets) in VOLLEYS {
                    for offset in offsets {
                        let at = cycle + 700 * state + offset;
                        if at < 21_000 {
                            attacks.push(once(auto(12, 4, 90., angle, 1), at));
                        }
                    }
                }
            }
            attacks
        }
        // Orbitals: 3 Parametric White Balls every 1 s; 3 White Superblasts 120° apart at a player every 1 s; Weak White Ball Blast rings of
        // 10 at 0° and at 18° every 5.2 s.
        Cosmic => vec![
            auto(15, 3, 120., 0., 1_000).delay(400),
            fan(16, 3, 120., 1_000, 8.).delay(1_200),
            auto(19, 10, 36., 0., 5_200).delay(4_000),
            auto(19, 10, 36., 18., 5_200).delay(4_600),
        ],
        // ChaseCourse/Chase after ≈3.5 s standing (ZdjeB9t-n5w t=350.5-353.2): 5 Dazing White Star Stunners 25° apart every 2 s (predictive
        // 1); 2 White Ball Blasts 30° apart and 3 at 20°, each every 1.2 s, 0.6 s apart.
        Grid => vec![
            fan(18, 5, 25., 2_000, 8.).predict(1.).delay(GRID_MS + 200),
            fan(17, 2, 30., 1_200, 8.).delay(GRID_MS + 600),
            fan(17, 3, 20., 1_200, 8.).delay(GRID_MS + 1_200),
        ],
        // After the heal a ring of 12 White Star Stunners 30° apart (ZdjeB9t-n5w t=413.6). AllIn/Chase, re-entered every 20 s: two White
        // Flames 16° apart every 1.2 s (range 14, predictive 0.75), 6 stars 25° apart every 3.4 s from 3 s (predictive 1) and 4 White Ball
        // Blasts 90° apart every 2 s from 1 s (predictive 0.6).
        Rage if age < RAGE_CHASE_MS => vec![once(fan(18, 12, 30., 1, 0.).fixed(0.), RAGE_HEAL_MS)],
        Rage => {
            let chase = age - RAGE_CHASE_MS;
            return Schedule {
                state: (1 << 40) | (serial << 16) | (chase / RAGE_CYCLE_MS),
                age: chase % RAGE_CYCLE_MS,
                attacks: vec![
                    fan(1, 2, 16., 1_200, 14.).chance(0.75),
                    fan(18, 6, 25., 3_400, 8.).predict(1.).delay(3_000),
                    fan(17, 4, 90., 2_000, 8.).chance(0.6).delay(1_000),
                ],
            };
        }
    };
    Schedule {
        state: serial * 2 + 1,
        age,
        attacks,
    }
}
/// Oryx's summons (endgame::oryx1). `elapsed` runs from landing. Release 7.0 server data (early 2013), dungeons/oryxChamber.xml, unless
/// a line cites footage.
pub(crate) fn oryx1_summon_schedule(kind: u16, elapsed: u64) -> Schedule {
    use crate::endgame::oryx1::{GUARDIAN_KAMIKAZE_MS, GUARDIAN_SHIELDING, lifetime};
    let (fan, auto) = (Attack::fan, Attack::auto);
    let end = lifetime(kind).saturating_sub(100);
    // Explode: a full ring starting at 0°.
    let burst = |projectile: u8, count: usize| {
        Attack::ring(projectile, count, 1, 0.)
            .fixed(0.)
            .delay(end)
            .once()
            .enabled(elapsed <= end + 100)
    };
    let window = |attack: Attack, from: u64, to: u64| {
        attack.delay(from).enabled((from..to).contains(&elapsed))
    };
    let attacks = match kind {
        // Assassin of Oryx ChaseAttack (World::assassin_schedule runs the full state machine).
        0x1741 => assassin_schedule(crate::endgame::oryx1::AssassinMode::Chase, false),
        // Minion of Oryx: 3 Fire Bolts 12° apart every 0.8 s; one aimed Green Star every 1.2 s (−32 / −31 on DEF 43-44 = P1's 75; Japanese
        // wiki, ≤2012-10-19).
        0x1749 => vec![fan(0, 3, 12., 800, 8.), fan(1, 1, 0., 1_200, 9.6)],
        // Ring Elements pulse together every 0.84 s (22 intervals), each a ring reaching ≈1.9 tiles; 12 per ring per the Japanese wiki.
        0x1748 => vec![fan(0, 12, 30., 840, 0.).fixed(0.)],
        // Anti-Spectator: 10 Violet Missiles at 0° from 1.5 s and 10 at 18° from 1.85 s, each every 0.7 s.
        0x1747 => vec![
            auto(0, 10, 36., 0., 700).delay(1_500),
            auto(0, 10, 36., 18., 700).delay(1_850),
        ],
        // Guardian Element n: after a 2 s Setup one White Flame every 0.6 s at its own compass direction (0°/90°/180°/270°, turned 45° in
        // Attacking2), 5-flame rings 72° apart every 1.2 s while shielding, and 8 wavy White Bullets when it explodes.
        0x174a..=0x174d => {
            let base = f32::from(kind - 0x174a) * 90.;
            let [(s1, e1), (s2, e2)] = GUARDIAN_SHIELDING;
            vec![
                window(auto(0, 1, 0., base, 600), 2_000, s1),
                window(auto(0, 5, 72., 90., 1_200), s1, e1),
                window(auto(0, 1, 0., base + 45., 600), e1, s2),
                window(auto(0, 5, 72., 90., 1_200), s2, e2),
                window(auto(0, 1, 0., base, 600), e2, GUARDIAN_KAMIKAZE_MS),
                burst(1, 8),
            ]
        }
        // Outer Guardian Element: 3 White Flames at a player within 3 tiles every 1.2 s (default 9° spread, predictive 0.45).
        0x174e => vec![fan(0, 3, 9., 1_200, 3.).chance(0.45)],
        // White Planet Blast rings of 10 every 1 s (10-16 seen), then 8 White Orbs at 19 s.
        0x1743 => vec![auto(0, 10, 36., 0., 1_000), burst(1, 8)],
        // Black Planets: Planet Shot rings of 10 every 0.8 s from 1.85 s (10 seen at ZdjeB9t-n5w t=230.3); 8 White Orbs at 21 s.
        0x1746 => vec![auto(0, 10, 36., 0., 800).delay(1_850), burst(1, 8)],
        // Black Moons: three Dazing Moon Shots at the player (Japanese wiki; Dazed labels in footage).
        0x1745 => vec![fan(0, 3, 12., 1_000, 4.5)],
        // Chase Elements: a Quiet disc every ≈0.73 s (10 per the Japanese wiki) and 4 Quiet White Bullets along the axes every 2.4 s.
        0x1744 => vec![
            fan(0, 10, 36., 750, 0.).fixed(0.),
            auto(1, 4, 90., 0., 2_400),
        ],
        _ => vec![],
    };
    Schedule {
        state: 0,
        age: elapsed,
        attacks,
    }
}
/// FinalShowdown on AllIn's Order: White Planets explode into 6 White Orbs, Black Planets into 8, Chase Elements into 4 White Bullets,
/// 0.2 s after the order. `age` runs from the order.
pub(crate) fn oryx1_final_schedule(kind: u16, age: u64) -> Schedule {
    let count = match kind {
        0x1743 => 6,
        0x1746 => 8,
        0x1744 => 4,
        _ => 0,
    };
    Schedule {
        state: 1,
        age,
        attacks: if count == 0 {
            vec![]
        } else {
            vec![Attack::ring(1, count, 1, 0.).fixed(0.).delay(200).once()]
        },
    }
}
/// Assassin of Oryx by mode: OrbitOryx fires 4 Assassin Slashes 90° apart (a cross around the aim, range 9) every 1 s; ChaseAttack 3
/// Assassin Swipes 20° apart (range 6, predictive 0.75) every 1 s and the cross every 3.2 s from 0.4 s; in FinalShowdown the swipes reach
/// 7 and the orbit adds swipes every 3.2 s.
pub(crate) fn assassin_schedule(
    mode: crate::endgame::oryx1::AssassinMode,
    last: bool,
) -> Vec<Attack> {
    use crate::endgame::oryx1::AssassinMode;
    let fan = Attack::fan;
    let swipe = if last { 7. } else { 6. };
    match mode {
        AssassinMode::Charge => vec![],
        AssassinMode::Orbit if last => vec![
            fan(1, 4, 90., 1_000, 9.),
            fan(0, 3, 20., 3_200, 7.).chance(0.75),
        ],
        AssassinMode::Orbit => vec![fan(1, 4, 90., 1_000, 9.)],
        AssassinMode::Chase => vec![
            fan(0, 3, 20., 1_000, swipe).chance(0.75),
            fan(1, 4, 90., 3_200, 9.).delay(400),
        ],
    }
}
