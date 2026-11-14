//! Oryx the Mad God 1 as he fought in Builds 123.3-123.5.1 (Jun-Sep 2012). Build 123 (2012-04-22) replaced the fixed cycle with
//! "New randomized set of attacks in Oryx's Chamber"; five whole 2012-06-28 .. 09-13 fights give the phase pools, lengths, rage and
//! taunts below (M3Of4Q7Ag7Q + ZdjeB9t-n5w 06-28, fzgFSFVN8nY 08-10, exMHglbJ98E 08-15,
//! tg7tAkfKGUE 09-12, w5koziG9P1M 09-13).
//! The state machine follows Release 7.0 server data (early 2013), dungeons/oryxChamber.xml: each phase runs its own length, then a
//! break (noRepeats, AttackChooser, AttackSwitcher/ChanceToFlee) picks the next one; the footage lengths, measured taunt to taunt,
//! include that break.
use rand::{Rng, seq::SliceRandom};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// start_the_fun: invulnerable until a player comes within 12 tiles.
    Asleep,
    /// just_like_old_times: awake but alone, before the wake burst.
    Alone,
    /// MakeMinions: the wake burst of Minions of Oryx.
    Opening,
    /// WhitePlanet, "I control your fate!": White Planets.
    Planets,
    /// CircleCombat, "BE SILENT!!!"
    Silence,
    /// ArtifactDance, "My artifacts will protect me!"
    Artifacts,
    /// Hadouken, "All who look upon my face shall die."
    Gaze,
    /// MinionToss: Assassins and Minions of Oryx.
    Minions,
    /// BulletDance, "Time for more dancing! Hahahaha!!"
    Dance,
    /// Orbitals, "Tremble before my cosmic might!!!": Black Planets and Moons.
    Cosmic,
    /// ChaseCourse: the chase grid.
    Grid,
    /// AllIn.
    Rage,
    /// Between two phases: the tag shuffle, AttackChooser and AttackSwitcher (ChanceToFlee unless a Gaze just ran).
    Break,
}
use Phase::*;
pub const PHASES: [Phase; 13] = [
    Asleep, Alone, Opening, Planets, Silence, Artifacts, Gaze, Minions, Dance, Cosmic, Grid, Rage,
    Break,
];

/// start_the_fun: `playerWithin="12"`.
pub const ARRIVAL_RANGE: f32 = 12.;
/// Every fight's first HP line reads 81.5-82.3k, so the wake burst fires once he has lost ≈2.6k (≥ 82345 observed at the switch).
pub const WAKE_HP: i32 = 82_400;
/// AttackChooser `hitpointsLessThan="0.55"` (0.55 × 85,000), which also lengthens the Gaze (Hadouken "Big"). Silence and Artifacts never
/// run after the first Dance/Cosmic/Grid in footage, which falls at ≈47-50k by interpolated HP lines.
pub const LOW_HP: i32 = 46_750;
/// `hitpointsLessThan="0.060"` (0.06 × 85,000) in every phase and GoToAttack. HP lines at 5237 and 5397 came without rage; rage struck at
/// 3305 (exMHglbJ98E HP overlay 5311 → 3305).
pub const RAGE_HP: i32 = 5_100;
/// Stacked "+2500" floaters; the overlay read 3305 → 20805, seven steps (the Japanese wiki says eight), over ≈2.6-3.6 s of red flashing.
pub const HEAL: i32 = 2_500;
const HEAL_STEPS: u64 = 7;
const HEAL_FIRST_MS: u64 = 400;
const HEAL_STEP_MS: u64 = 450;
pub const RAGE_HEAL_MS: u64 = HEAL_FIRST_MS + HEAL_STEPS * HEAL_STEP_MS;
/// AllIn/Summon: one more invulnerable second after the heal, then Chase. Chase re-enters itself every 20 s.
pub const RAGE_CHASE_MS: u64 = RAGE_HEAL_MS + 1_000;
pub const RAGE_CYCLE_MS: u64 = 20_000;
/// ≈1.5-1.6× (exMHglbJ98E t=311 / 318) and 1.46× (ZdjeB9t-n5w 2012-06-28 sprite widths 1.83 → 2.67 tiles); he grows while he heals.
pub const RAGE_SIZE: i32 = 150;
pub const GROWTH: i32 = 8;
/// Net chase speed ≈1.8-2 tiles/s in the chase grid and in rage (ZdjeB9t-n5w t=350.5-357.5, 425.5-430.5; LOW, floor registration).
pub const SPEED: f32 = 2.;
/// ChanceToFlee: StayCloseToSpawn range 5 and Wander at speed 0.4 (2 tiles/s).
pub const BREAK_SPEED: f32 = 2.;
pub const BREAK_RADIUS: f32 = 5.;
/// Opening: ≈5 Minions at once on Oryx (MakeMinions maxChildren 5, cooldown 0.3).
pub const OPENING_MINIONS: usize = 5;
/// AllIn/Chase: MakeMinions Assassin of Oryx, maxChildren 5, cooldown 5.
pub const RAGE_ASSASSINS: usize = 5;
/// Three red bombs every ≈1.3 s, radius ≈3 (10 nova spokes; the client draws 4 + 2 × radius); damage per the Japanese wiki (texts 200-250).
pub const BOMB_MS: u64 = 1_300;
pub const BOMB_RADIUS: f32 = 3.;
pub const BOMB_DAMAGE: i32 = 220;
/// BulletDance grenade1b..grenade6b: one GrenadeToss per 0.7 s state, 4.5 tiles out at these angles, radius 2.5, 220 damage.
pub const DANCE_BOMB_MS: u64 = 700;
pub const DANCE_BOMB_ANGLES: [f32; 6] = [60., 240., 0., 180., 300., 120.];
pub const DANCE_BOMB_RANGE: f32 = 4.5;
pub const DANCE_BOMB_RADIUS: f32 = 2.5;
pub const DANCE_SETUP_MS: u64 = 2_000;
/// Ring Elements stand 8.8 tiles out in BE SILENT (median of 337 detections, tg7tAkfKGUE t=166-175.5; 8.84 in M3Of4Q7Ag7Q); BulletDance
/// tosses them to 8.0.
pub const RING_RADIUS: f32 = 8.8;
pub const DANCE_RING_RADIUS: f32 = 8.;
/// Every summon is tossed from Oryx (yellow trails, the client's fixed 1.5 s throw) and lands at its slot: Ring Elements ≈1.9 s after
/// "BE SILENT!!!" (M3Of4Q7Ag7Q 2012-06-28 t=445.1 → 447.0), White Planets by the first pulse ≈2.8 s in, the grid ≈3.5 s in
/// (ZdjeB9t-n5w t=347.0 → 350.5). The artifacts and Black Planets are tossed on entry, 6 s after their taunt in the break.
pub const TOSS_MS: u64 = 1_500;
fn toss_at(phase: Phase) -> &'static [u64] {
    match phase {
        Silence | Dance | Artifacts | Cosmic => &[0],
        Planets => &[1_300],
        Grid => &[GRID_MS - TOSS_MS],
        // minion_toss1..4.
        Minions => &[2_000, 2_400, 2_800, 3_200],
        _ => &[],
    }
}
/// Oryx stands while the grid lands, then chases.
pub const GRID_MS: u64 = 3_500;
/// How long a summon lasts after it lands (Decay, or an Explode that removes it).
pub fn lifetime(kind: u16) -> u64 {
    match kind {
        // White Planet: Explode 8 White Orbs at 19 s.
        0x1743 => 19_000,
        // Chase Element: Decay 19.6.
        0x1744 => 19_600,
        // Black Moon: Decay 20; Black Planet: Explode 8 White Orbs at 21 s.
        0x1745 => 20_000,
        0x1746 => 21_000,
        // Anti-Spectator: Decay 18.
        0x1747 => 18_000,
        // Ring Elements ≈19.5 s (t=447.0-466.4).
        0x1748 => 19_500,
        // Minion of Oryx: Decay 15, so leftovers vanish around the minion-end line.
        0x1749 => 15_000,
        // Assassin of Oryx: Decay 20.
        0x1741 => 20_000,
        // The artifacts ≈33 s; the near ones burst at the end.
        0x174a..=0x174e => 32_000,
        _ => 20_000,
    }
}
/// Phase lengths, Release 7.0 server data (early 2013), oryxChamber.xml `afterTime` to AttackDone. The Gaze runs 13.5 s below 55 %.
fn length(phase: Phase, long: bool) -> u64 {
    match phase {
        Opening => 12_000,
        Planets => 20_000,
        Silence => 21_000,
        Artifacts => 32_000,
        Gaze if long => 13_500,
        Gaze => 7_500,
        Minions => 15_000,
        Dance => 21_000,
        Cosmic => 23_000,
        Grid => 25_000,
        Asleep | Alone | Rage | Break => u64::MAX,
    }
}
/// The break, one 200 ms server tick per state hop: the noRepeats tag shuffle (seven hops, still vulnerable), then AttackChooser draws
/// until it hits a phase outside the last three (two hops per draw), then AttackSwitcher. Footage: wake → minion-end line 14.0-14.8 s
/// (A, B, D) for MakeMinions' 12 s; BE SILENT → "My artifacts will protect me!" ≈22.5 s for CircleCombat's 21 s (M3Of4Q7Ag7Q t=445-468).
pub const SHUFFLE_MS: u64 = 1_400;
const DRAW_MS: u64 = 400;
const SWITCH_MS: u64 = 200;
/// ChanceToFlee: 5 s, flashing green, wandering near spawn, no attacks; skipped after a Gaze (noChanceToFlee).
pub const FLEE_MS: u64 = 5_000;
/// Ready, GoToAttack and the phase's first tick: the minion-end line comes 6.0 s before the next phase taunt (A, B, D).
const READY_MS: u64 = 1_000;
/// Planets: the second taunt comes 12-14 s in.
const PLANETS_MID_MS: u64 = 13_000;
const HIGH: [Phase; 5] = [Silence, Artifacts, Gaze, Minions, Planets];
const LOW: [Phase; 6] = [Gaze, Minions, Dance, Cosmic, Grid, Planets];

const WAKE: &str = "Go forth minions! Crush these weaklings!!!";
const HP_LINES: [&str; 5] = [
    "Puny mortals! My {} hitpoints are more than enough!",
    "Insignificant peons! I have {} hitpoints!",
    "Fools! I still have {} hitpoints!",
    "You cosmic peasants! My {} hitpoints make me mightier than you!",
    "I have {} hitpoints and I shall destroy you!",
];
const MINIONS_END: [&str; 5] = [
    "I will finish you off myself!",
    "Bah! I need no minions to destroy you!!",
    "These minions will only get in my way!!!",
    "Leave me my minions... I wish to crush them PERSONALLY!",
    "Fools! I will deal with you PERSONALLY!",
];
const PLANETS_START: [&str; 3] = [
    "I am the master of this existence!!!",
    "I control your fate!",
    "The universe bends to my will alone!!!",
];
const PLANETS_MID: [&str; 4] = [
    "You have spoken your last!",
    "Speak no more, fools!",
    "SILENCE!",
    "You have uttered your last pathetic whimper!",
];
pub const ARTIFACTS: &str = "My artifacts will protect me!";
pub const GAZE_LEAD: &str = "Insufferable fools! If I see you, I will kill you!";
pub const GAZE: &str = "All who look upon my face shall die.";
pub const COSMIC: &str = "Tremble before my cosmic might!!!";
const GRID: [&str; 4] = [
    "You WILL fear me!!!",
    "Yes, run for your worthless lives!!!",
    "You shall never see the light of day!",
    "FOOL! Flee while you can!!!",
];
/// AllIn/Ini Say.
const RAGE: [&str; 4] = [
    "THIS SHALL BE YOUR GRAVE!!!",
    "I HAVE HAD ENOUGH OF YOU!!!",
    "DIE!!!",
    "ENOUGH!!!",
];
/// AllIn/Chase, re-entered every 20 s: Minions of Oryx tossed in pairs (Toss1, Toss2 2.2 s later, then Wait 12 s) and one Assassin from
/// MakeMinions on entry and every 5 s. (ms into the cycle, toss wave).
const RAGE_TOSSES: [(u64, u8); 8] = [
    (0, 1),
    (0, 3),
    (2_200, 2),
    (5_000, 3),
    (10_000, 3),
    (15_000, 3),
    (16_400, 1),
    (18_600, 2),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Say(String),
    /// A new phase (or the break) began: restart its attack clock and summon what spawns on Oryx.
    Begin(Phase),
    /// Throw the phase's summons (wave k); they land TOSS_MS later.
    Toss(Phase, u8),
    /// ChanceToFlee's 4 s green flash (w5koziG9P1M t=162.4-165.4; M3Of4Q7Ag7Q t=467-470 alternates green and dark).
    Green,
    /// Red flashing while he heals at the rage.
    Red,
    Heal(i32),
    /// The heal is done: grow, armour up and toss the three Assassins.
    Unleash,
    /// AllIn's Order: every summon listening to Oryx switches to FinalShowdown.
    Final,
}

#[derive(Clone, Debug)]
pub struct Brain {
    phase: Phase,
    serial: u64,
    start: u64,
    /// The XML's 1:/2:/3: tags: the last three phases, newest first. The opening seeds 1:minionToss and 2:hadouken.
    history: [Option<Phase>; 3],
    /// In a break: the phase that just ended, the next one and when it is drawn.
    ended: Phase,
    next: Option<Phase>,
    chosen_at: u64,
    long: bool,
    said: u8,
    tossed: usize,
    healed: u64,
    rage_tosses: u64,
    #[cfg(test)]
    pending_fixture_phase: Option<(Phase, bool)>,
}
impl Brain {
    pub fn new(now: u64) -> Self {
        Self {
            phase: Asleep,
            serial: 0,
            start: now,
            history: [Some(Minions), Some(Gaze), None],
            ended: Opening,
            next: None,
            chosen_at: 0,
            long: false,
            said: 0,
            tossed: 0,
            healed: 0,
            rage_tosses: 0,
            #[cfg(test)]
            pending_fixture_phase: None,
        }
    }
    #[cfg(test)]
    pub(crate) fn for_phase_fixture(phase: Phase, long: bool) -> (Self, u64) {
        let mut brain = Self::new(0);
        brain.pending_fixture_phase = Some((phase, long));
        (brain, length(phase, long))
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    /// Distinct per phase instance, for the attack clock.
    pub fn serial(&self) -> u64 {
        self.serial
    }
    /// Milliseconds since the phase (or break) began.
    pub fn age(&self, now: u64) -> u64 {
        now.saturating_sub(self.start)
    }
    /// The Gaze below 55 % ("Big"): 13.5 s with the bubble wheel.
    pub fn long(&self) -> bool {
        self.long
    }
    /// The phase the current break follows.
    pub fn ended(&self) -> Phase {
        self.ended
    }
    pub fn healing(&self) -> bool {
        self.phase == Rage && self.healed < HEAL_STEPS
    }
    /// The `Invulnerable` ConditionEffects of oryxChamber.xml by phase and age.
    pub fn invulnerable(&self, now: u64) -> bool {
        shielded(self.phase, self.age(now), self.long)
    }
    pub fn update(&mut self, hp: i32, now: u64, near: bool, rng: &mut impl Rng) -> Vec<Event> {
        #[cfg(test)]
        if let Some((phase, long)) = self.pending_fixture_phase.take() {
            self.enter(phase, now);
            self.long = long;
            return vec![Event::Begin(phase)];
        }
        let mut events = vec![];
        let age = self.age(now);
        if !matches!(self.phase, Asleep | Alone | Rage | Break) && hp < RAGE_HP {
            self.rage(now, rng, &mut events);
            return events;
        }
        match self.phase {
            Asleep => {
                if near {
                    self.enter(Alone, now);
                    events.push(Event::Begin(Alone));
                }
                return events;
            }
            Alone => {
                if hp < WAKE_HP {
                    self.enter(Opening, now);
                    events.push(Event::Say(WAKE.into()));
                    events.push(Event::Say(hp_line(hp, rng)));
                    events.push(Event::Begin(Opening));
                }
                return events;
            }
            Rage => {
                while self.healed < HEAL_STEPS && age >= HEAL_FIRST_MS + self.healed * HEAL_STEP_MS
                {
                    self.healed += 1;
                    events.push(Event::Heal(HEAL));
                    if self.healed == HEAL_STEPS {
                        events.push(Event::Unleash);
                        events.push(Event::Toss(Rage, 0));
                    }
                }
                while let Some(chase) = age.checked_sub(RAGE_CHASE_MS) {
                    let (cycle, slot) = (
                        self.rage_tosses / RAGE_TOSSES.len() as u64,
                        self.rage_tosses as usize % RAGE_TOSSES.len(),
                    );
                    let (at, wave) = RAGE_TOSSES[slot];
                    if chase < cycle * RAGE_CYCLE_MS + at {
                        break;
                    }
                    self.rage_tosses += 1;
                    events.push(Event::Toss(Rage, wave));
                }
                return events;
            }
            Break => {
                self.step_break(hp, now, rng, &mut events);
                return events;
            }
            Planets if self.said == 0 && age >= PLANETS_MID_MS => {
                self.said = 1;
                events.push(Event::Say(PLANETS_MID.choose(rng).unwrap().to_string()));
            }
            _ => {}
        }
        let times = toss_at(self.phase);
        while self.tossed < times.len() && age >= times[self.tossed] {
            events.push(Event::Toss(self.phase, self.tossed as u8));
            self.tossed += 1;
        }
        if age >= length(self.phase, self.long) {
            // AttackDone: the noRepeats shuffle pushes this phase onto the tags (the opening counts as minionToss).
            let ended = self.phase;
            self.history = [
                Some(if ended == Opening { Minions } else { ended }),
                self.history[0],
                self.history[1],
            ];
            self.enter(Break, now);
            self.ended = ended;
            events.push(Event::Begin(Break));
        }
        events
    }
    fn step_break(&mut self, hp: i32, now: u64, rng: &mut impl Rng, events: &mut Vec<Event>) {
        let age = self.age(now);
        if self.next.is_none() {
            if age < SHUFFLE_MS {
                return;
            }
            // AttackChooser/Start: a uniform draw from the HP pool; a phase tagged 1:, 2: or 3: sends it back to Start.
            let pool: &[Phase] = if hp < LOW_HP { &LOW } else { &HIGH };
            let mut draws = 0;
            let next = loop {
                draws += 1;
                let pick = *pool.choose(rng).expect("empty Oryx phase pool");
                if !self.history.contains(&Some(pick)) {
                    break pick;
                }
            };
            self.next = Some(next);
            self.chosen_at = SHUFFLE_MS + draws * DRAW_MS + SWITCH_MS;
        }
        let next = self.next.expect("drawn Oryx phase");
        let flee = self.ended != Gaze;
        if flee && self.said == 0 && age >= self.chosen_at {
            // ChanceToFlee/attackSwitchTaunts: after a minion phase the end line replaces the next phase's announcement.
            self.said = 1;
            events.push(Event::Green);
            let line = match (self.ended, next) {
                (Opening | Minions, _) => Some(MINIONS_END.choose(rng).unwrap().to_string()),
                (_, Artifacts) => Some(ARTIFACTS.into()),
                (_, Gaze) => Some(GAZE_LEAD.into()),
                (_, Cosmic) => Some(COSMIC.into()),
                _ => None,
            };
            events.extend(line.map(Event::Say));
        }
        if age < self.chosen_at + if flee { FLEE_MS } else { 0 } + READY_MS {
            return;
        }
        // GoToAttack.
        if hp < RAGE_HP {
            self.rage(now, rng, events);
            return;
        }
        self.enter(next, now);
        self.long = next == Gaze && hp < LOW_HP;
        match next {
            Planets => events.push(Event::Say(PLANETS_START.choose(rng).unwrap().to_string())),
            Silence => events.push(Event::Say("BE SILENT!!!".into())),
            Gaze => events.push(Event::Say(GAZE.into())),
            Minions => events.push(Event::Say(hp_line(hp, rng))),
            Dance => events.push(Event::Say("Time for more dancing! Hahahaha!!".into())),
            Grid => events.push(Event::Say(GRID.choose(rng).unwrap().to_string())),
            _ => {}
        }
        events.push(Event::Begin(next));
    }
    fn rage(&mut self, now: u64, rng: &mut impl Rng, events: &mut Vec<Event>) {
        // Rage cuts into whatever phase runs (29 s into Cosmic, 4 s after "All who look…"); no phase or taunt follows it.
        self.enter(Rage, now);
        events.push(Event::Say(RAGE.choose(rng).unwrap().to_string()));
        events.push(Event::Begin(Rage));
        events.push(Event::Red);
        events.push(Event::Final);
    }
    fn enter(&mut self, phase: Phase, now: u64) {
        self.phase = phase;
        self.serial += 1;
        self.start = now;
        self.next = None;
        self.long = false;
        self.said = 0;
        self.tossed = 0;
        self.healed = 0;
        self.rage_tosses = 0;
    }
}
fn hp_line(hp: i32, rng: &mut impl Rng) -> String {
    HP_LINES.choose(rng).unwrap().replace("{}", &hp.to_string())
}
/// `inv` ms invulnerable, then `vul` ms vulnerable, repeating from `t` = 0.
fn cycle(t: u64, inv: u64, vul: u64) -> bool {
    t % (inv + vul) < inv
}
/// Whether Oryx is Invulnerable `age` ms into `phase` (Release 7.0 server data, oryxChamber.xml shieldCycle, shieldCycle2, shieldCycle3
/// and the per-phase states). Damage numbers in BE SILENT appear only 5.0-7.4 s and 12.0-14.4 s after "BE SILENT!!!" and in the
/// following tag shuffle, never in the first 4 s while players fire on him (M3Of4Q7Ag7Q 2012-06-28 t=445-470); in the planets they
/// appear 3.6-4 s after the torus (tg7tAkfKGUE 2012-09-12 t=130-131).
pub fn shielded(phase: Phase, age: u64, long: bool) -> bool {
    match phase {
        Asleep => true,
        Alone => false,
        Opening => !(6_000..7_500).contains(&age),
        // Ini + ThrowStuff, then Attack (shieldCycle), Attack2 (shieldCycle2), Attack3 (shieldCycle3).
        Planets => match age {
            0..1_800 => true,
            1_800..5_800 => cycle(age - 1_800, 3_600, 1_000),
            5_800..13_800 => !((1_400..2_800).contains(&((age - 5_800) % 5_000))),
            _ => !((1_600..2_400).contains(&((age - 13_800) % 4_000))),
        },
        // set_up_the_ring, then grenade0 (invulnerable), grenade1-2, grenade3-5 (invulnerable).
        Silence => age < 4_000 || !(1_000..3_400).contains(&((age - 4_000) % 7_000)),
        // Attacking1, Being_defended1, Attacking2, Being_defended2: shielded 2.5 s / unshielded 1 s each; Attacking3 shielded.
        Artifacts => {
            let start = match age {
                0..6_000 => 0,
                6_000..11_000 => 6_000,
                11_000..17_000 => 11_000,
                17_000..22_000 => 17_000,
                _ => return true,
            };
            cycle(age - start, 2_500, 1_000)
        }
        Gaze if long => cycle(age, 3_500, 1_000),
        Gaze => !(3_500..4_500).contains(&age),
        // minion_toss0-3, then minion_toss4 (4 s, vulnerable), then watch_the_kids_play.
        Minions => !(3_200..7_200).contains(&age),
        // set_up_the_ring, then grenade1b-2b vulnerable and grenade3b-6b invulnerable per 4.2 s.
        Dance => age < DANCE_SETUP_MS || (age - DANCE_SETUP_MS) % 4_200 >= 1_400,
        Cosmic => cycle(age, 3_600, 1_000),
        // Ini, ThrowStuff and Tag, then Chase with shieldCycle.
        Grid => age < 3_800 || cycle(age - 3_800, 3_600, 1_000),
        // AllIn/Ini heals and Summon: invulnerable until Chase.
        Rage => age < RAGE_CHASE_MS,
        // The tag shuffle runs unshielded; AttackChooser and AttackSwitcher are Invulnerable.
        Break => age >= SHUFFLE_MS,
    }
}

/// Every element Oryx places is invulnerable (oryxChamber.xml, and the Japanese wiki element pages, 2012-06-26); Minions and Assassins
/// are not.
pub fn shielded_summon(kind: u16) -> bool {
    matches!(kind, 0x1742..=0x1748 | 0x174a..=0x174e)
}
/// (radius, tiles/s along the circle, direction) for summons that circle Oryx (a Black Moon circles its planet); direction -1 is
/// counter-clockwise on screen.
pub fn orbit(kind: u16) -> Option<(f32, f32, f32)> {
    match kind {
        // Anti-Spectator: Orbit radius 12, speed 4 (20 tiles/s); counter-clockwise at 19-20 tiles/s in ZdjeB9t-n5w t=101.0-105.9.
        0x1747 => Some((12., 20., -1.)),
        // The four near artifacts at 1.9 tiles, counter-clockwise ≈220°/s (Zdje t=7.64-9.04 at 30 fps); the far ones ≈8 tiles, ≈110°/s.
        0x174a..=0x174d => Some((1.9, 7.3, -1.)),
        0x174e => Some((8., 15.4, -1.)),
        // Four White Planets 90° apart, counter-clockwise at ≈25-31°/s ≈ 4 tiles/s, radius ≈8.5 (tg7tAkfKGUE t=133-136, 204-210 ×1.78).
        0x1743 => Some((8.5, 4., -1.)),
        // Black Planet: Orbit radius 9.5, speed 0.2 (1 tile/s).
        0x1746 => Some((9.5, 1., -1.)),
        // Black Moon: Orbit its Black Planet at radius 3.5, speed 1.5 (7.5 tiles/s).
        0x1745 => Some((3.5, 7.5, -1.)),
        _ => None,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssassinMode {
    /// Ini / FinalShowdown Move: Charge (8 tiles/s, range 20) for 0.8 s.
    Charge,
    /// OrbitOryx: orbit Oryx at 12 tiles (13 in FinalShowdown).
    Orbit,
    /// ChaseAttack: Charge, else circle the player at 3 tiles.
    Chase,
}
/// Assassin of Oryx (oryxChamber.xml): Ini 0.8 s, then OrbitOryx or ChaseAttack at random, alternating 2.2 s / 7 s (5 s / 5 s in
/// FinalShowdown, entered through Move on AllIn's "final" tag).
#[derive(Clone, Copy, Debug)]
pub struct Assassin {
    pub mode: AssassinMode,
    pub last: bool,
    pub serial: u64,
    pub since: u64,
    until: u64,
}
pub const ASSASSIN_ORBIT_RADIUS: f32 = 12.;
pub const ASSASSIN_LAST_ORBIT_RADIUS: f32 = 13.;
impl Assassin {
    pub fn new(now: u64) -> Self {
        Self {
            mode: AssassinMode::Charge,
            last: false,
            serial: 0,
            since: now,
            until: now + 800,
        }
    }
    fn enter(&mut self, mode: AssassinMode, now: u64) {
        self.mode = mode;
        self.serial += 1;
        self.since = now;
        self.until = now
            + match (mode, self.last) {
                (AssassinMode::Charge, _) => 800,
                (_, true) => 5_000,
                (AssassinMode::Orbit, false) => 2_200,
                (AssassinMode::Chase, false) => 7_000,
            };
    }
    /// `last`: Oryx has raged (the "final" tag).
    pub fn update(&mut self, now: u64, last: bool, rng: &mut impl Rng) {
        if last && !self.last {
            self.last = true;
            self.enter(AssassinMode::Charge, now);
            return;
        }
        if now < self.until {
            return;
        }
        let next = match self.mode {
            AssassinMode::Charge if rng.gen_bool(0.5) => AssassinMode::Orbit,
            AssassinMode::Charge | AssassinMode::Orbit => AssassinMode::Chase,
            AssassinMode::Chase => AssassinMode::Orbit,
        };
        self.enter(next, now);
    }
}
/// The White Planets come in to ≈2.8 tiles in the second half of the spiral and go back out ≈4 s later, then in again (≈9.5 s and ≈19.5 s
/// into the phase; tg7tAkfKGUE t=134.8-135.6, 203.6-210.3 ×1.78; the second cycle is seen once). A Guardian Element's Kamikazee orbit
/// widens to 4 tiles at 30 s.
pub fn orbit_radius(kind: u16, age: u64) -> Option<f32> {
    let (radius, ..) = orbit(kind)?;
    // `age` runs from landing, ≈2.8 s into the phase.
    Some(
        if kind == 0x1743 && ((6_700..10_500).contains(&age) || (16_700..20_500).contains(&age)) {
            2.8
        } else if matches!(kind, 0x174a..=0x174d) && age >= GUARDIAN_KAMIKAZE_MS {
            4.
        } else {
            radius
        },
    )
}
/// Guardian Element states from landing (oryxChamber.xml Guardian Element 1-4): Setup 2 s, Attacking1 6 s, Shielding1 5 s, Attacking2
/// 6 s, Shielding2 5 s, Attacking3 6 s, then Kamikazee.
pub const GUARDIAN_SHIELDING: [(u64, u64); 2] = [(8_000, 13_000), (19_000, 24_000)];
pub const GUARDIAN_KAMIKAZE_MS: u64 = 30_000;
/// Orbit speed in tiles/s by age: 7.3 measured while attacking (speed 1.5 in the XML), 25 while shielding (speed 5), 4 in Kamikazee
/// (speed 0.8).
pub fn orbit_speed(kind: u16, age: u64) -> Option<f32> {
    let (_, speed, _) = orbit(kind)?;
    Some(if matches!(kind, 0x174a..=0x174d) {
        if age >= GUARDIAN_KAMIKAZE_MS {
            4.
        } else if GUARDIAN_SHIELDING
            .iter()
            .any(|(from, to)| (*from..*to).contains(&age))
        {
            25.
        } else {
            speed
        }
    } else {
        speed
    })
}
/// ChangeSize rate ±11 (55 per second) between 130 and 230 while shielding.
pub fn guardian_size(age: u64) -> i32 {
    let mut size = 130.;
    for (from, to) in GUARDIAN_SHIELDING {
        if age >= from {
            let grown = (130. + 55. * (age.min(to) - from) as f32 / 1000.).min(230.);
            size = if age < to {
                grown
            } else {
                (grown - 55. * (age - to) as f32 / 1000.).max(130.)
            };
        }
    }
    size.round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{SeedableRng, rngs::StdRng};

    #[test]
    fn oryx_runs_random_pools_and_rages_below_six_percent() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut brain = Brain::new(0);
        let (mut now, mut hp, mut seen) = (0, 85_000, vec![]);
        assert!(brain.update(hp, now, false, &mut rng).is_empty());
        assert!(brain.invulnerable(now));
        assert_eq!(brain.update(hp, now, true, &mut rng), [Event::Begin(Alone)]);
        assert!(!brain.invulnerable(now));
        hp = 82_000;
        let wake = brain.update(hp, now, true, &mut rng);
        assert_eq!(wake[0], Event::Say(WAKE.into()));
        assert!(matches!(&wake[1], Event::Say(s) if s.contains("82000")));
        while seen.last().is_none_or(|s: &(Phase, i32)| s.0 != Rage) {
            now += 100;
            hp -= 7;
            for event in brain.update(hp, now, true, &mut rng) {
                if let Event::Begin(p) = event
                    && p != Break
                {
                    seen.push((p, hp));
                }
            }
        }
        assert!(brain.invulnerable(now));
        // AttackChooser never repeats any of the last three phases (the opening counts as a minion phase and seeds the Gaze).
        let mut last = vec![Minions, Gaze];
        for (phase, hp) in &seen[..seen.len() - 1] {
            assert!(!last.contains(phase), "{phase:?} repeated within three");
            last.insert(0, *phase);
            last.truncate(3);
            match phase {
                Silence | Artifacts => assert!(*hp >= LOW_HP),
                Dance | Cosmic | Grid => assert!(*hp < LOW_HP),
                _ => {}
            }
        }
        assert_eq!(seen.last().unwrap().0, Rage);
        assert!(seen.last().unwrap().1 < RAGE_HP && seen[seen.len() - 2].1 >= RAGE_HP);
        assert!(seen.iter().filter(|s| s.0 == Rage).count() == 1);
        // Seven +2500 steps, then the unleash with the Assassin toss, then the 20 s chase tosses.
        let rage = now;
        let (mut heal, mut unleashed, mut tosses) = (0, false, vec![]);
        while now + 50 < rage + RAGE_CHASE_MS + 2 * RAGE_CYCLE_MS {
            now += 50;
            for event in brain.update(hp, now, true, &mut rng) {
                match event {
                    Event::Heal(n) => heal += n,
                    Event::Unleash => unleashed = true,
                    Event::Toss(Rage, wave) => tosses.push((now - rage, wave)),
                    Event::Begin(_) => panic!("a phase followed the rage"),
                    _ => {}
                }
            }
        }
        assert_eq!(heal, 17_500);
        assert!(unleashed && !brain.invulnerable(now));
        assert_eq!(
            tosses[0],
            (HEAL_FIRST_MS + (HEAL_STEPS - 1) * HEAL_STEP_MS, 0)
        );
        let chase: Vec<_> = tosses[1..9]
            .iter()
            .map(|(at, wave)| (at - RAGE_CHASE_MS, *wave))
            .collect();
        assert_eq!(chase, RAGE_TOSSES);
        assert_eq!(tosses.len(), 1 + 2 * RAGE_TOSSES.len());
    }

    /// Drives one phase into the break and returns (ms, event) pairs from the phase end to the next phase start.
    fn run_break(phase: Phase, hp: i32, seed: u64) -> (Vec<(u64, Event)>, Phase) {
        let mut rng = StdRng::seed_from_u64(seed);
        let (mut brain, duration) = Brain::for_phase_fixture(phase, false);
        brain.update(hp, 0, true, &mut rng);
        let mut now = 0;
        let mut out = vec![];
        while brain.phase() == phase || brain.phase() == Break {
            now += 50;
            for event in brain.update(hp, now, true, &mut rng) {
                if now >= duration {
                    out.push((now - duration, event));
                }
            }
        }
        (out, brain.phase())
    }

    #[test]
    fn the_break_reproduces_the_2012_taunt_timings() {
        // Wake → minion-end line 14.0-14.8 s, then 6.0 s to the next phase taunt (fights A, B, D).
        let mut ends = vec![];
        for seed in 0..40 {
            let (events, next) = run_break(Opening, 80_000, seed);
            let end = events
                .iter()
                .find(|(_, e)| matches!(e, Event::Say(s) if MINIONS_END.contains(&s.as_str())))
                .unwrap()
                .0;
            assert!(end >= 2_000 && (end - 2_000).is_multiple_of(DRAW_MS));
            ends.push(end);
            assert!(events.contains(&(end, Event::Green)));
            assert!(matches!(next, Planets | Silence | Artifacts));
            let begin = events
                .iter()
                .find(|(_, e)| *e == Event::Begin(next))
                .unwrap()
                .0;
            assert_eq!(begin - end, FLEE_MS + READY_MS);
            // No pre-announcement after a minion phase: the end line replaced it.
            assert!(!events.iter().any(
                |(_, e)| matches!(e, Event::Say(s) if [ARTIFACTS, GAZE_LEAD, COSMIC].contains(&s.as_str()))
            ));
        }
        let mean = ends.iter().sum::<u64>() / ends.len() as u64;
        assert!(
            (2_000..=2_800).contains(&mean),
            "mean end line {mean} ms after the 12 s opening"
        );
        // After BE SILENT the announcement opens the break ≈1.5-2.4 s after the phase, and the Gaze follows its lead-in 6 s later.
        let mut announced = 0;
        for seed in 0..40 {
            let (events, next) = run_break(Silence, 80_000, seed);
            let said: Vec<_> = events
                .iter()
                .filter_map(|(at, e)| match e {
                    Event::Say(s) => Some((*at, s.clone())),
                    _ => None,
                })
                .collect();
            let begin = events
                .iter()
                .find(|(_, e)| *e == Event::Begin(next))
                .unwrap()
                .0;
            match next {
                Artifacts | Gaze => {
                    announced += 1;
                    let line = if next == Gaze { GAZE_LEAD } else { ARTIFACTS };
                    assert_eq!(said[0].1, line);
                    assert!(said[0].0 >= 2_000);
                    assert_eq!(begin - said[0].0, FLEE_MS + READY_MS);
                }
                _ => assert!(said.iter().all(|(at, _)| *at == begin)),
            }
            // The break is invulnerable after the tag shuffle.
            assert!(!shielded(Break, SHUFFLE_MS - 50, false) && shielded(Break, SHUFFLE_MS, false));
        }
        assert!(announced > 10);
        // After a Gaze there is no ChanceToFlee: no green and no announcement; the next phase starts ≈3-4 s after the Gaze.
        for seed in 0..20 {
            let (events, next) = run_break(Gaze, 80_000, seed);
            assert!(!events.iter().any(|(_, e)| *e == Event::Green));
            assert!(!events.iter().any(
                |(_, e)| matches!(e, Event::Say(s) if [ARTIFACTS, GAZE_LEAD, COSMIC].contains(&s.as_str()))
            ));
            let begin = events
                .iter()
                .find(|(_, e)| *e == Event::Begin(next))
                .unwrap()
                .0;
            assert!(
                begin >= 2_000 + READY_MS && (begin - 2_000 - READY_MS).is_multiple_of(DRAW_MS)
            );
            assert!(!matches!(next, Gaze));
        }
    }

    #[test]
    fn the_gaze_runs_long_below_fifty_five_percent_and_shields_cycle() {
        assert_eq!(length(Gaze, false), 7_500);
        assert_eq!(length(Gaze, true), 13_500);
        // Regular: one vulnerable second at 3.5 s; Big: 3.5 s / 1 s cycles.
        assert!(shielded(Gaze, 3_400, false) && !shielded(Gaze, 4_000, false));
        assert!(shielded(Gaze, 5_000, false) && !shielded(Gaze, 8_600, true));
        // Planets: invulnerable through Ini and the first 3.6 s of Attack, vulnerable 5.4-5.8 s.
        assert!(shielded(Planets, 5_300, false) && !shielded(Planets, 5_500, false));
        assert!(!shielded(Planets, 7_300, false) && shielded(Planets, 8_700, false));
        assert!(!shielded(Planets, 15_500, false) && shielded(Planets, 16_300, false));
        // BE SILENT: vulnerable 5.0-7.4 s, 12.0-14.4 s, 19.0-21 s.
        let open: Vec<u64> = (0..21_000)
            .step_by(100)
            .filter(|age| !shielded(Silence, *age, false))
            .collect();
        assert_eq!(
            (open[0], *open.last().unwrap(), open.len()),
            (5_000, 20_900, 24 * 2 + 20)
        );
        // Minion phase: vulnerable only during minion_toss4.
        assert!(shielded(Minions, 3_100, false) && !shielded(Minions, 3_200, false));
        assert!(shielded(Minions, 7_200, false));
        // Artifacts: shielded from 22 s.
        assert!(!shielded(Artifacts, 2_600, false) && shielded(Artifacts, 22_000, false));
    }

    #[test]
    fn assassins_alternate_orbit_and_chase_and_obey_the_final_order() {
        let mut rng = StdRng::seed_from_u64(3);
        let mut a = Assassin::new(0);
        a.update(700, false, &mut rng);
        assert_eq!(a.mode, AssassinMode::Charge);
        a.update(800, false, &mut rng);
        let first = a.mode;
        assert_ne!(first, AssassinMode::Charge);
        let mut now = 800;
        let mut modes = vec![];
        while now < 60_000 {
            now += 100;
            let serial = a.serial;
            a.update(now, false, &mut rng);
            if a.serial != serial {
                modes.push((a.mode, now));
            }
        }
        for pair in modes.windows(2) {
            assert_ne!(pair[0].0, pair[1].0);
            let length = pair[1].1 - pair[0].1;
            assert_eq!(
                length,
                if pair[0].0 == AssassinMode::Orbit {
                    2_200
                } else {
                    7_000
                }
            );
        }
        a.update(now, true, &mut rng);
        assert!(a.last && a.mode == AssassinMode::Charge);
        a.update(now + 800, true, &mut rng);
        let since = a.since;
        a.update(since + 5_000, true, &mut rng);
        assert_eq!(a.since, since + 5_000);
    }

    #[test]
    fn guardian_elements_grow_and_spin_while_shielding() {
        assert_eq!(guardian_size(7_000), 130);
        assert_eq!(guardian_size(9_000), 185);
        assert_eq!(guardian_size(12_000), 230);
        assert_eq!(guardian_size(14_000), 175);
        assert_eq!(guardian_size(16_000), 130);
        assert_eq!(orbit_speed(0x174a, 10_000), Some(25.));
        assert_eq!(orbit_speed(0x174a, 15_000), Some(7.3));
        assert_eq!(orbit_radius(0x174a, 31_000), Some(4.));
    }
}
