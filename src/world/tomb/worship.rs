// Objective sarcophagi, their worshippers and the treasure sarcophagus follow the Release 7.0 server XML
// (data/reference/release-7.0/xml/dungeons/tombOfTheAncients.xml). The worshippers' lines from that file are in chat in
// Igu8lFDRHg0 (2012-08-29) t=160-202: https://archive.org/details/youtube-Igu8lFDRHg0
use super::*;
use crate::encounter::tomb::{
    WORSHIP_ATTACK as ATTACK, WORSHIP_EXPLODE as EXPLODE, WORSHIP_FLASH as FLASH,
    WORSHIP_FOCUS_ATTACK as FOCUS_ATTACK, WORSHIP_INTRUDERS as INTRUDERS,
    WORSHIP_PRE_FOCUS as PRE_FOCUS, WORSHIP_WOUNDED as WOUNDED, xml_speed,
};

const PRIEST: u16 = 0xd2a;
const PRIESTESS: u16 = 0xd2b;
/// `ConditionEffect` + `Explode`: an exploding worshipper leaves its sarcophagus Armor Broken.
const EXPLODE_ARMOR_BREAK_MS: u64 = 4000;
const TREASURE_TAUNT: &str = "Those who damage me may find great treasure, {PLAYER}, but the gods will not forget this insult!";

fn speaker(kind: u16) -> &'static str {
    match kind {
        PRIEST => "Worshiping Priest",
        PRIESTESS => "Worshiping Priestess",
        d::TREASURE => "Treasure Sarcophagus",
        _ => "Sarcophagus",
    }
}

/// One-time `Say` roll on entering a worshipper state.
fn worshipper_line(kind: u16, stage: u64) -> Option<(f64, &'static str)> {
    let priest = kind == PRIEST;
    Some(match stage {
        INTRUDERS if priest => (
            0.2,
            "Beware - The tomb gives power to those who protect it.",
        ),
        INTRUDERS => (0.2, "Who dares interrupt our sacred ceremony?"),
        3 if priest => (0.2, "Haha, yes, we feed the artifact power!"),
        3 => (
            0.2,
            "Haha, yes, this tomb's power gives us strength as well!",
        ),
        4 if !priest => (0.2, "It flows through us like the great Nile itself!"),
        ATTACK if priest => (0.14, "It flows through us like the great Nile itself!"),
        ATTACK => (
            0.14,
            "Interrupt our ceremony and we'll interrupt your life!",
        ),
        WOUNDED if priest => (0.29, "The tomb... shall tend to my wounds..."),
        WOUNDED => (0.29, "The tomb's power... shall tend to my wounds..."),
        PRE_FOCUS => (0.4, "The ancients have chosen me! The power is immense!"),
        EXPLODE => (
            if priest { 0.29 } else { 0.33 },
            "The power... it's too much!",
        ),
        _ => return None,
    })
}

/// Orbit radius and speed around the sarcophagus; the reference varies them by ±50 % and ±20 % per behaviour.
fn worshipper_orbit(kind: u16, stage: u64) -> Option<(f32, f32)> {
    let priest = kind == PRIEST;
    let radius = if stage == FOCUS_ATTACK || !priest {
        7.5
    } else {
        6.
    };
    let speed = match (priest, stage) {
        (_, FOCUS_ATTACK) => 1.2,
        (true, 0 | 1) => 0.4,
        (true, 2) => 0.45,
        (true, 3) => 0.5,
        (true, 4) => 0.55,
        (true, ATTACK) => 0.6,
        (false, 0 | 1) => 0.6,
        (false, 2) => 0.65,
        (false, 3) => 0.7,
        (false, 4) => 0.75,
        (false, ATTACK) => 0.8,
        _ => return None,
    };
    Some((radius, speed))
}

/// Healing the sarcophagus: 200 HP every 0.4 s before the fight, 100 when attacking, 20 when focused.
pub(in crate::world) fn worshipper_heal(stage: u64) -> i32 {
    match stage {
        0..=4 => 200,
        ATTACK => 100,
        FOCUS_ATTACK => 20,
        _ => 0,
    }
}

impl World {
    fn tomb_line(&self, id: i32, text: &str) {
        let e = &self.entities[&id];
        tracing::info!(entity = id, kind = e.kind, %text, "Tomb taunt");
        let packet = chat::text_packet(&format!("#{}", speaker(e.kind)), id, 10, text);
        for p in self.players.values().filter(|p| p.known.contains(&id)) {
            send(p, packet.id, packet.body.clone());
        }
    }
    pub(in crate::world) fn enter_worship(&mut self, id: i32, stage: u64) -> Result<()> {
        let kind = self.entities[&id].kind;
        let priest = kind == PRIEST;
        let orbit = worshipper_orbit(kind, stage).map(|(radius, speed)| realm_events::Orbit {
            speed: xml_speed(speed * self.rng.gen_range(0.8..=1.2)),
            radius: radius * self.rng.gen_range(0.5..=1.5),
            direction: 1.,
        });
        let e = self.entities.get_mut(&id).unwrap();
        e.stage = Some(stage);
        e.activated = Some(self.now);
        e.next_shot = self.now;
        if orbit.is_some() {
            e.orbit = orbit;
        }
        // ChangeSize grows the worshipper to 110/120/130/140 % as the ceremony is interrupted.
        let size = match stage {
            2 => 110,
            3 => 120,
            4 | ATTACK => 130,
            PRE_FOCUS => 140,
            _ => e.size,
        };
        e.size = e.size.max(size);
        if stage == FLASH {
            e.condition |= condition::bit(condition::INVULNERABLE);
        }
        match stage {
            ATTACK if priest => self.flash_inland(id, 0xffffff00, 0.1, 40.),
            ATTACK => self.flash_inland(id, 0xffffff00, 10., 10.),
            WOUNDED => self.flash_inland(id, 0xff000000, 1., 100.),
            PRE_FOCUS => self.flash_inland(id, 0xffff0000, 0.1, 60.),
            FOCUS_ATTACK if !priest => self.flash_inland(id, 0xffff0000, 0.1, 60.),
            FLASH => self.flash_inland(id, 0xffff0000, 0.3, 3.),
            _ => {}
        }
        if let Some((chance, text)) = worshipper_line(kind, stage)
            && self.rng.gen_bool(chance)
        {
            self.tomb_line(id, text);
        }
        Ok(())
    }
    /// The original Beam Priest/Priestess state machine. Returns true once the worshipper has exploded.
    pub(in crate::world) fn worshipper_step(&mut self, id: i32) -> Result<bool> {
        let e = &self.entities[&id];
        let kind = e.kind;
        let priest = kind == PRIEST;
        let stage = e.stage.context("worshipper phase missing")?;
        let age = self.now - e.activated.context("worshipper clock missing")?;
        let max = self.content.objects[&kind].hp;
        let below = |percent: i32| e.hp * 100 < max * percent;
        let anchor = e
            .tomb
            .as_ref()
            .context("worshipper state missing")?
            .anchor
            .context("worshipper sarcophagus identity missing")?;
        if stage == EXPLODE {
            if age < 50 {
                return Ok(false);
            }
            if self.entities.contains_key(&anchor) {
                self.apply_condition(anchor, condition::ARMOR_BROKEN, EXPLODE_ARMOR_BREAK_MS)?;
            }
            self.finish_timed_defeat(id)?;
            return Ok(true);
        }
        let pos = e.pos;
        let intruder = self
            .players
            .values()
            .any(|p| p.active() && !p.paused && p.pos.distance(pos) < 6.);
        let attack_below = if priest && stage < 4 { 85 } else { 75 };
        let next = match stage {
            0 if intruder => Some(INTRUDERS),
            INTRUDERS if age >= if priest { 6000 } else { 8000 } => Some(2),
            2 if age >= if priest { 4000 } else { 6000 } => Some(3),
            3 if age >= 4000 => Some(4),
            0..=4 if below(attack_below) => Some(ATTACK),
            ATTACK if age >= 30000 => Some(PRE_FOCUS),
            ATTACK if below(33) => Some(WOUNDED),
            WOUNDED | PRE_FOCUS | FOCUS_ATTACK if below(10) => Some(FLASH),
            WOUNDED | PRE_FOCUS if age >= 4000 => Some(stage + 1),
            FLASH if age >= 1000 => Some(EXPLODE),
            _ => None,
        };
        if let Some(next) = next {
            self.enter_worship(id, next)?;
        }
        let stage = self.entities[&id].stage.unwrap();
        let heal = worshipper_heal(stage);
        if heal > 0
            && self.now >= self.entities[&id].tomb.as_ref().unwrap().next_heal
            && let Some(target) = self.entities.get(&anchor)
        {
            // Heal retries after 1 s when its target is out of range or unhurt.
            let needed = target.hp < self.content.objects[&target.kind].hp
                && target.pos.distance(self.entities[&id].pos) < 10.;
            if needed {
                self.tomb_heal(anchor, heal)?;
            }
            self.entities
                .get_mut(&id)
                .unwrap()
                .tomb
                .as_mut()
                .unwrap()
                .next_heal = self.now + if needed { 400 } else { 1000 };
        }
        Ok(false)
    }
    pub(in crate::world) fn worshipper_movement(
        &mut self,
        id: i32,
        target: Option<Pos>,
    ) -> Result<(Motion, f32)> {
        let e = &self.entities[&id];
        let priest = e.kind == PRIEST;
        // Before its first mechanics tick a worshipper is still praying (FocusHealing).
        let stage = e.stage.unwrap_or(0);
        let anchor = e
            .tomb
            .as_ref()
            .unwrap()
            .anchor
            .context("worshipper sarcophagus identity missing")?;
        let alive = self.entities.contains_key(&anchor);
        let (follow_range, follow_speed) = if priest { (1.6, 1.) } else { (1.9, 1.2) };
        let follow = if target.is_some_and(|p| p.distance(e.pos) < 10.) {
            (
                Motion::Chase {
                    sight: 10.,
                    stop: follow_range,
                },
                xml_speed(follow_speed),
            )
        } else {
            (Motion::Stationary, 0.)
        };
        Ok(match stage {
            WOUNDED | PRE_FOCUS if alive => match (priest, stage) {
                (true, PRE_FOCUS) => (Motion::Stationary, 0.),
                _ => (
                    Motion::Protect {
                        anchor: Anchor::BoundEntity(anchor),
                        distance: 0.4,
                    },
                    xml_speed(match (priest, stage) {
                        (true, _) => 0.3,
                        (false, WOUNDED) => 0.4,
                        _ => 0.7,
                    }),
                ),
            },
            FLASH | EXPLODE => follow,
            _ if alive => match e.orbit {
                Some(orbit) => (
                    Motion::Orbit {
                        anchor: Anchor::BoundEntity(anchor),
                        radius: orbit.radius,
                    },
                    orbit.speed,
                ),
                // The orbit is rolled on the first mechanics tick.
                None => (Motion::Stationary, 0.),
            },
            WOUNDED | PRE_FOCUS => (Motion::Stationary, 0.),
            _ => follow,
        })
    }
    /// Stun volleys every 18 s below 80 % HP; worshippers resting on the sarcophagus regain 160 HP every 0.3 s.
    pub(in crate::world) fn sarcophagus_step(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let stage = e.stage.context("sarcophagus phase missing")?;
        let age = self.now - e.activated.context("sarcophagus clock missing")?;
        // Even stages wait; odd stages are one 18 s Stun cycle, so each re-entry restarts its volleys.
        let stunning = stage % 2 == 1;
        let next = (if stunning {
            age >= 18000
        } else {
            e.hp * 5 < self.content.objects[&e.kind].hp * 4
        })
        .then_some(stage + 1);
        if let Some(next) = next {
            let e = self.entities.get_mut(&id).unwrap();
            e.stage = Some(next);
            e.activated = Some(self.now);
            e.next_shot = self.now;
        }
        if self.now >= self.entities[&id].tomb.as_ref().unwrap().next_heal {
            let pos = self.entities[&id].pos;
            let patient = self
                .actors()
                .filter(|e| {
                    matches!(e.kind, PRIEST | PRIESTESS)
                        && e.hp < self.content.objects[&e.kind].hp
                        && e.pos.distance(pos) < 1.4
                })
                .map(|e| e.id)
                .min();
            if let Some(patient) = patient {
                self.tomb_heal(patient, 160)?;
            }
            self.entities
                .get_mut(&id)
                .unwrap()
                .tomb
                .as_mut()
                .unwrap()
                .next_heal = self.now + if patient.is_some() { 300 } else { 1000 };
        }
        Ok(())
    }
    /// The treasure sarcophagus taunts, shields itself for 5 s, then tosses a Canopic Jar at each eighth of its HP.
    pub(in crate::world) fn treasure_step(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let stage = e.stage.context("treasure phase missing")?;
        let max = self.content.objects[&e.kind].hp;
        let hp = e.hp;
        let origin = e.pos;
        // Toss n (stage n + 1) begins below 95 %, then below 87.5 %, 75 % ... 12.5 %.
        let gate = |stage: u64| -> i32 {
            if stage == 2 {
                max * 95 / 100
            } else {
                max - max * (stage as i32 - 2) / 8
            }
        };
        let next = match stage {
            0 if hp * 1000 < max * 999 => Some(1),
            1..=8 if hp < gate(stage + 1) => Some(stage + 1),
            _ => None,
        };
        if let Some(next) = next {
            let e = self.entities.get_mut(&id).unwrap();
            e.stage = Some(next);
            e.activated = Some(self.now);
            e.next_aux = self.now;
            if next == 1 {
                self.apply_condition(id, condition::INVULNERABLE, 5000)?;
            } else {
                let toss = u16::try_from(next - 2)?;
                let angle = (f32::from(toss) * 45.).to_radians();
                let distance = 7. - 0.5 * f32::from(toss);
                let pos = Pos {
                    x: origin.x + distance * angle.cos(),
                    y: origin.y + distance * angle.sin(),
                };
                self.tomb_spawn(Some(id), pos, 0xd2d + toss % 4, 1, 0., None)?;
            }
        }
        let e = &self.entities[&id];
        if e.stage == Some(1) && self.now >= e.next_aux {
            // Taunt: every 20 s while it shields, naming the closest player.
            let name = self
                .players
                .values()
                .filter(|p| p.active())
                .min_by(|a, b| a.pos.distance(origin).total_cmp(&b.pos.distance(origin)))
                .map(|p| p.character.name.clone());
            if let Some(name) = name {
                self.tomb_line(id, &TREASURE_TAUNT.replace("{PLAYER}", &name));
            }
            self.entities.get_mut(&id).unwrap().next_aux = self.now + 20000;
        }
        Ok(())
    }
}
