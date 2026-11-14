use super::attacks::{Attack, Schedule};

pub(crate) mod bosses;
pub(crate) mod minions;

// Boss states in the Release 7.0 server XML (data/reference/release-7.0/xml/dungeons/tombOfTheAncients.xml).
pub const WAITING: u64 = 0;
pub const IMPUDENCE: u64 = 1;
pub const TEAMWORK: u64 = 2;
/// Nut and Geb OrderProtection, Bes OrderSupport.
pub const ORDER_ONE: u64 = 3;
/// Nut OrderPain, Geb OrderSupport, Bes OrderPain.
pub const ORDER_TWO: u64 = 4;
pub const ARTIFACTS: u64 = 5;
pub const ARTIFACTS_TWO: u64 = 6;
/// GoInsane.
pub const RAGE: u64 = 7;
pub const IN_BETWEEN: u64 = 8;
pub const NEXT_PHASE: u64 = 9;
// Beam Priest/Priestess states in the Release 7.0 server XML: FocusHealing 0, Intruders 1, Intruders1-3 2-4, Attack,
// Wounded, PreFocusAttack, FocusAttack, FlashBeforeExplode and Explode.
pub const WORSHIP_INTRUDERS: u64 = 1;
pub const WORSHIP_ATTACK: u64 = 5;
pub const WORSHIP_WOUNDED: u64 = 6;
pub const WORSHIP_PRE_FOCUS: u64 = 7;
pub const WORSHIP_FOCUS_ATTACK: u64 = 8;
pub const WORSHIP_FLASH: u64 = 9;
pub const WORSHIP_EXPLODE: u64 = 10;

/// Reference behaviours move `speed * 5` tiles per second; the shared mover divides by 1.5.
pub(crate) fn xml_speed(speed: f32) -> f32 {
    speed * 5. * 1.5
}

/// A reference `type="auto"` volley ignores the target: its first shot leaves at `default - angle * (count / 2)`.
fn auto(projectile: u8, count: usize, angle: f32, default: f32, interval: u64) -> Attack {
    let first = default - angle * (count / 2) as f32;
    let centre = first + angle * (count - 1) as f32 / 2.;
    Attack::fan(projectile, count, angle, interval, 0.).fixed(centre.to_radians())
}

pub fn schedule(kind: u16, phase: u64, age: u64, guarding: bool) -> Schedule {
    if let Some(schedule) = minions::schedule(kind, phase, age) {
        return schedule;
    }
    let fan = Attack::fan;
    let attacks = match kind {
        0xd1c..=0xd24 => bosses::artifact_attacks(kind),
        // Stun state: three silver-shield rings 1 s apart, repeated each 18 s cycle below 80 % HP.
        0xd29 if phase % 2 == 1 => vec![
            auto(0, 12, 30., 90., 20000),
            auto(0, 16, 22., 90., 20000).delay(1000),
            auto(0, 20, 18., 90., 20000).delay(2000),
        ],
        0xd2a | 0xd2b if phase == WORSHIP_EXPLODE => {
            vec![fan(0, 12, 30., 1, 0.).fixed(0.).offset(165.).once()]
        }
        0xd2a | 0xd2b if matches!(phase, 2..=WORSHIP_ATTACK | WORSHIP_FOCUS_ATTACK) => {
            let priest = kind == 0xd2a;
            // (proj-0 count, gap, cooldown), (proj-1 count, gap, cooldown); the reference's default gap is 9°.
            let ((count, gap, first), (pair, spread, second)) = match (priest, phase) {
                (true, 2) => ((1, 0., 1200), (2, 20., 1500)),
                (true, 3) => ((1, 0., 1000), (2, 18., 1400)),
                (true, 4) => ((1, 0., 800), (2, 17., 1300)),
                (true, WORSHIP_ATTACK) => ((1, 0., 600), (3, 15., 1200)),
                (true, _) => ((2, 9., 1800), (4, 15., 800)),
                (false, 2) => ((1, 0., 2000), (2, 9., 1400)),
                (false, 3) => ((1, 0., 1800), (2, 9., 1200)),
                (false, 4) => ((1, 0., 1700), (2, 9., 1000)),
                (false, WORSHIP_ATTACK) => ((1, 0., 1600), (3, 9., 800)),
                (false, _) => ((2, 9., 1800), (4, 9., 800)),
            };
            vec![
                auto(0, 6, 60., 90., 8000),
                fan(0, count, gap, first, 12.),
                fan(1, pair, spread, second, 12.),
            ]
        }
        0xd2a | 0xd2b if phase == WORSHIP_FLASH => vec![auto(0, 6, 60., 90., 8000)],
        0xd2a | 0xd2b => vec![],
        _ => vec![],
    };
    Schedule {
        state: phase + if guarding { 100 } else { 0 },
        age,
        attacks,
    }
}
