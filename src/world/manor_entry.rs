// Phase comparator: LoE bc11dff7, Kage Kami Setpiece; selected XML overrides its stats.
// The March2012 build122.2.1 notes establish the hidden grave.
use super::*;
use crate::{
    condition,
    dungeon::manor::{KAGE, MINE, xml_speed},
    encounter::Motion,
};

/// The Kage Kami's phases (`stage`), after Release 7.0 server data (early 2013), monsters.xml "Kage Kami": 0 the hidden grave, 1 Start
/// (the reveal), 2 Normal (A), 3 Flying (B), 4 TransToFlying and 5 TransToNormal (0.2 s each).
pub(super) mod kage {
    /// Start: Hide 0.4 s (invisible), then Show (his A sprite growing back at 75 size units/s), the line at 3.6 s and Normal at 3.8 s.
    /// 2012 footage agrees: the first hits at tH9A8yA4XQI (2012-04-03) t=100.4, the sprite at 101.0, the line at 104.2.
    pub const HIDE_MS: u64 = 400;
    pub const SAY_MS: u64 = 3600;
    pub const START_MS: u64 = 3800;
    /// Normal and Flying last 3.4 s, then end with chance 5 % per 200 ms server tick (mean ≈7.4 s; 2012: A 5.7-10 s, B 6.4-8.1 s).
    pub const PHASE_MS: u64 = 3400;
    pub const END_CHANCE: f64 = 0.05;
    pub const TURN_MS: u64 = 200;
    /// Flying moves: Charge (follow), Circle (4 tiles) or Retreat (back off 5.5 tiles, circle at 6.5); after 1 s in one, 2.5 % per
    /// server tick for each of the other two.
    pub const MOVE_MS: u64 = 1000;
    pub const MOVE_CHANCE: f64 = 0.025;
    /// A mine nobody triggers decays after 10 s without bursting.
    pub const MINE_LIFE_MS: u64 = 10000;
}

impl World {
    pub(super) fn populate_manor_entry(&mut self) -> Result<()> {
        for kind in [KAGE, MINE, crate::dungeon::manor::GRAVE] {
            crate::encounter::validate(&self.content, kind)?;
            crate::loot::validate(&self.content, kind)?;
        }
        // The pinned SetPieces.cs uses Random.Next(2,3), whose upper bound is exclusive.
        for _ in 0..2 {
            let pos = self.place_named_setpiece(KAGE, &[4, 3])?;
            let id = self.spawn_entity(KAGE, pos, vec![])?;
            self.entities.get_mut(&id).unwrap().stage = Some(0);
            tracing::info!(entity = id, ?pos, "hidden Kage Kami graveyard placed");
        }
        Ok(())
    }

    fn kage_say(&self, id: i32, line: &str) {
        let packet = chat::text_packet("#Kage Kami", id, 5, line);
        for p in self
            .players
            .values()
            .filter(|p| p.pos.distance(self.entities[&id].pos) < 20.)
        {
            send(p, packet.id, packet.body.clone());
        }
    }

    pub(super) fn manor_entry_phase(&mut self, id: i32, stage: u64) {
        let now = self.now;
        let size = self.content.objects[&KAGE].size;
        let e = self.entities.get_mut(&id).unwrap();
        e.stage = Some(stage);
        e.activated = Some(now);
        e.next_aux = now;
        e.home = e.pos;
        e.goal = None;
        e.size = if stage == 1 { 0 } else { size };
        e.condition &= !condition::bit(condition::INVINCIBLE);
        if matches!(stage, 1 | 3) {
            e.condition |= condition::bit(condition::INVINCIBLE);
        }
        e.extra_stats = vec![(61, if stage == 3 { 2 } else { 1 })];
        let clockwise = e.manor.as_ref().and_then(|b| b.clockwise);
        e.manor = Some(manor::Brain {
            tick: now,
            sub_since: now,
            clockwise,
            ..Default::default()
        });
        tracing::info!(entity = id, stage, "Kage Kami phase entered");
        // TransToFlying says one of these with chance 35 % (2012: a second line about 12 s after the first, wUuCu2Kj5ww 2012-03-17).
        if stage == 4 && self.rng.gen_bool(0.35) {
            let line = *[
                "Fear me!!!",
                "You brought this upon yourself!",
                "Fear the shadows!",
                "You dare to desecrate this sacred ground?",
                "You shall pay!!!",
                "Kyoufu no kage!",
            ]
            .choose(&mut self.rng)
            .unwrap();
            self.kage_say(id, line);
        }
    }

    pub(super) fn manor_entry_mechanics(
        &mut self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> Result<()> {
        use kage::*;
        self.entities.get_mut(&id).unwrap().stage.get_or_insert(0);
        let e = &self.entities[&id];
        let stage = e.stage.expect("initialized Manor entrance phase");
        if e.kind == MINE {
            // One mine burst with a player within ≈3 tiles about 0.5 s after landing (tH9A8yA4XQI 2012-04-03 t=106.0-106.56); one
            // nobody comes near decays after 10 s without bursting.
            if stage == 0 && elapsed >= 500 && target.is_some_and(|p| p.distance(e.pos) < 3.) {
                let e = self.entities.get_mut(&id).unwrap();
                e.stage = Some(1);
                e.activated = Some(self.now);
                e.expires.set(Some(self.now + 50), id, &mut self.timed_ids);
            }
            return Ok(());
        }
        // A server tick: the random ends of Normal and Flying, and the Flying moves, roll once per 200 ms.
        let tick = stage >= 2 && self.now >= e.manor.as_ref().map_or(0, |b| b.tick);
        if tick {
            let brain = self
                .entities
                .get_mut(&id)
                .unwrap()
                .manor
                .get_or_insert_default();
            brain.tick = self.now + 200;
        }
        let e = &self.entities[&id];
        // He shows himself at the first hits (≈150 damage within 0.6 s, tH9A8yA4XQI 2012-04-03).
        let next = match stage {
            0 if e.hp < self.content.objects[&KAGE].hp => Some(1),
            1 if elapsed >= START_MS => Some(2),
            2 | 3 if tick && elapsed >= PHASE_MS && self.rng.gen_bool(END_CHANCE) => {
                Some(if stage == 2 { 4 } else { 5 })
            }
            4 if elapsed >= TURN_MS => Some(3),
            5 if elapsed >= TURN_MS => Some(2),
            0..=5 => None,
            _ => unreachable!("invalid Kage phase"),
        };
        if let Some(next) = next {
            self.manor_entry_phase(id, next);
            return Ok(());
        }
        match stage {
            // Show: he grows back from nothing; then one line, a different one in every 2012 fight (tH9A8yA4XQI t=104.2,
            // -JoNbNKdfGc 2012-04-13 t=233, …; Release 7.0 says one with chance 75 % from a list that lacks the 2012 lines).
            1 => {
                let size = self.content.objects[&KAGE].size;
                let e = self.entities.get_mut(&id).unwrap();
                e.size = (elapsed.saturating_sub(HIDE_MS) * 75 / 1000).min(size as u64) as i32;
                if elapsed >= SAY_MS && !e.manor.get_or_insert_default().done {
                    e.manor.get_or_insert_default().done = true;
                    let line = *[
                        "Kyoufu no kage!",
                        "Fear me!!!",
                        "You shall pay!!!",
                        "You shall pay for sullying this hallowed earth!",
                        "You dare to desecrate this sacred ground?",
                        "You brought this upon yourself!",
                    ]
                    .choose(&mut self.rng)
                    .unwrap();
                    self.kage_say(id, line);
                }
            }
            // Normal throws a Specter Mine at a player within 10 tiles once a second; the throw is short.
            2 => {
                let e = &self.entities[&id];
                if self.now >= e.next_aux
                    && e.conditions(self.now) & condition::bit(condition::STUNNED) == 0
                    && let Some(position) = target.filter(|p| p.distance(e.pos) < 10.)
                {
                    self.manor_toss_in(id, MINE, position, MINE_LIFE_MS, 250)?;
                    self.entities.get_mut(&id).unwrap().next_aux = self.now + 1000;
                }
            }
            // Flying: after 1 s in a move, 2.5 % per tick for each of the other two, in the XML's order.
            3 if tick => {
                let now = self.now;
                let first = self.rng.gen_bool(MOVE_CHANCE);
                let second = self.rng.gen_bool(MOVE_CHANCE);
                let brain = self
                    .entities
                    .get_mut(&id)
                    .unwrap()
                    .manor
                    .get_or_insert_default();
                if now >= brain.sub_since + MOVE_MS && (first || second) {
                    let others = match brain.sub {
                        0 => [1, 2],
                        1 => [0, 2],
                        _ => [0, 1],
                    };
                    let tick = brain.tick;
                    let clockwise = brain.clockwise;
                    *brain = manor::Brain {
                        sub: if first { others[0] } else { others[1] },
                        sub_since: now,
                        tick,
                        clockwise,
                        ..Default::default()
                    };
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn kage_movement(&mut self, id: i32, target: Option<Pos>) -> (Motion, f32) {
        // Flying chases at ≈5 tiles/s (4.9-5.3, tH9A8yA4XQI t=110.0-110.8), the XML's Follow and Circle speed 1.
        let flying = crate::encounter::nr_speed(0.8);
        let toward = |p: Pos| {
            (
                Motion::Protect {
                    anchor: crate::encounter::Anchor::Point { x: p.x, y: p.y },
                    distance: 0.,
                },
                flying,
            )
        };
        let e = &self.entities[&id];
        match e.stage.expect("Kage movement phase") {
            // Normal: Follow at 1 tile/s for 1.6 s, resting 0.4 s, 2 tiles short, led by 0.8 s (2012: he drifted after the players
            // across the beach, jhp6TWhv_44 2012-08-29).
            2 => self
                .manor_follow(id, target, 10., 2., 1600, 400, true)
                .map_or((Motion::Stationary, 0.), |p| (toward(p).0, xml_speed(0.2))),
            3 => match e.manor.as_ref().map_or(0, |b| b.sub) {
                0 => self
                    .manor_follow(id, target, 10., 2., 3000, 0, true)
                    .map_or((Motion::Stationary, 0.), toward),
                // Circle 4 tiles out (2012: he held 3-4 tiles from a fleeing rogue, tH9A8yA4XQI t=110-116); wander at 3 tiles/s.
                1 => match self.manor_circle(id, target, 10., 4., flying / 1.5) {
                    Some(p) => toward(p),
                    None => (Motion::Wander, xml_speed(0.6)),
                },
                _ => {
                    if let Some(p) = self.manor_stay_back(id, target, 5.5) {
                        (toward(p).0, xml_speed(1.8))
                    } else if let Some(p) = self.manor_circle(id, target, 10., 6.5, flying / 1.5) {
                        toward(p)
                    } else {
                        (Motion::Wander, xml_speed(0.6))
                    }
                }
            },
            0 | 1 | 4 | 5 => (Motion::Stationary, 0.),
            _ => unreachable!("invalid Kage movement phase"),
        }
    }
}
