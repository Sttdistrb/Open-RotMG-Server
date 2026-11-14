//! Oryx the Mad God 1 in his chamber: the brain (`endgame::oryx1`) drives taunts, summons, the rage heal and his movement here.
use super::*;
use crate::{condition, endgame as finale};
use finale::oryx1::{self, AssassinMode, Event, Phase};

/// Summon stage after AllIn's Order (FinalShowdown); `reaction_until` holds the order time.
pub(super) const FINAL_STAGE: u64 = 9;

impl World {
    pub(super) fn oryx_step(&mut self, id: i32) -> Result<()> {
        let (hp, now, pos) = (self.entities[&id].hp, self.now, self.entities[&id].pos);
        let near = self.players.values().any(|p| {
            p.character.alive && !p.death_pending && p.pos.distance(pos) <= oryx1::ARRIVAL_RANGE
        });
        let mut brain = self
            .finale
            .oryx
            .remove(&id)
            .unwrap_or_else(|| oryx1::Brain::new(now));
        let events = brain.update(hp, now, near, &mut self.rng);
        let (phase, invulnerable, healing) =
            (brain.phase(), brain.invulnerable(now), brain.healing());
        self.finale.oryx.insert(id, brain);
        let e = self.entities.get_mut(&id).unwrap();
        e.condition &= !condition::bit(condition::INVULNERABLE);
        if invulnerable {
            e.condition |= condition::bit(condition::INVULNERABLE);
        }
        // Armored from the rage to the end (Japanese wiki; old-wiki guide "given extra armor").
        if phase == Phase::Rage && !healing {
            e.condition |= condition::bit(condition::ARMORED);
        }
        for event in events {
            match event {
                Event::Say(text) => self.oryx_say(id, &text),
                Event::Begin(next) => {
                    let e = self.entities.get_mut(&id).unwrap();
                    e.next_shot = now;
                    e.next_aux = now
                        + match next {
                            Phase::Dance => oryx1::DANCE_SETUP_MS,
                            _ => 0,
                        };
                    tracing::info!(entity = id, phase = ?next, hp, "Oryx phase committed");
                    if next == Phase::Opening {
                        // MakeMinions: 5 Minions of Oryx burst out on him.
                        self.oryx_summon(id, 0x1749, oryx1::OPENING_MINIONS)?;
                    }
                }
                Event::Toss(phase, wave) => self.oryx_toss(id, phase, wave)?,
                // ChanceToFlee: ShowEffect Flash 00FF00, period 0.2 s, 20 repeats.
                Event::Green => self.npc_flash(id, 0xff00ff00, 0.2, 4.),
                Event::Red => {
                    self.npc_flash(id, 0xffff0000, 0.3, oryx1::RAGE_HEAL_MS as f32 / 1000.)
                }
                Event::Heal(amount) => {
                    self.heal_enemy(id, id, amount)?;
                    let e = self.entities.get_mut(&id).unwrap();
                    e.size = (e.size + oryx1::GROWTH).min(oryx1::RAGE_SIZE);
                }
                Event::Unleash => {
                    let e = self.entities.get_mut(&id).unwrap();
                    e.size = oryx1::RAGE_SIZE;
                }
                Event::Final => self.oryx_final(id),
            }
        }
        let entities = &self.entities;
        self.finale
            .assassins
            .retain(|assassin, _| entities.contains_key(assassin));
        let landed: Vec<_> = self
            .finale
            .tosses
            .extract_if(.., |toss| toss.parent == id && now >= toss.at)
            .collect();
        for toss in landed {
            self.oryx_place(id, toss.kind, vec![toss.pos], oryx1::lifetime(toss.kind))?;
        }
        if now < self.entities[&id].next_aux {
            return Ok(());
        }
        let age = self.finale.oryx[&id].age(now);
        let centre = self.entities[&id].pos;
        match phase {
            // Three red bombs every ≈1.3 s from ≈4.5 s to the phase end, landing 3.4-5.4 tiles out on open floor in a Y, not at players
            // (M3Of4Q7Ag7Q t=449.5-467.6; "3 at once in a symmetrical triangle", old-wiki guide).
            Phase::Silence if (4_500..21_000).contains(&age) => {
                self.entities.get_mut(&id).unwrap().next_aux = now + oryx1::BOMB_MS;
                let turn = self.rng.gen_range(0. ..std::f32::consts::TAU);
                for k in 0..3 {
                    let angle = turn + k as f32 * std::f32::consts::TAU / 3.;
                    let reach = self.rng.gen_range(3.4..=5.4);
                    let at = Pos {
                        x: centre.x + reach * angle.cos(),
                        y: centre.y + reach * angle.sin(),
                    };
                    self.throw_grenade(id, at, oryx1::BOMB_RADIUS, oryx1::BOMB_DAMAGE)?;
                }
            }
            // BulletDance: one bomb per 0.7 s state, 4.5 tiles out at 60°, 240°, 0°, 180°, 300°, 120° (Release 7.0 server data, early
            // 2013, oryxChamber.xml grenade1b-grenade6b).
            Phase::Dance if (oryx1::DANCE_SETUP_MS..21_000).contains(&age) => {
                self.entities.get_mut(&id).unwrap().next_aux = now + oryx1::DANCE_BOMB_MS;
                let step =
                    (age - oryx1::DANCE_SETUP_MS + oryx1::DANCE_BOMB_MS / 2) / oryx1::DANCE_BOMB_MS;
                let angle = oryx1::DANCE_BOMB_ANGLES[step as usize % 6].to_radians();
                let at = Pos {
                    x: centre.x + oryx1::DANCE_BOMB_RANGE * angle.cos(),
                    y: centre.y + oryx1::DANCE_BOMB_RANGE * angle.sin(),
                };
                if self.walkable(at) {
                    self.throw_grenade(id, at, oryx1::DANCE_BOMB_RADIUS, oryx1::BOMB_DAMAGE)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// Speech bubble and chat line, like every 2012 taunt.
    fn oryx_say(&self, id: i32, text: &str) {
        tracing::info!(entity = id, %text, "Oryx taunt");
        let packet = chat::text_packet("#Oryx the Mad God", id, 5, text);
        for p in self.players.values() {
            send(p, packet.id, packet.body.clone());
        }
    }
    /// Throw wave `wave` of the phase's summons to their slots around Oryx (ObjectToss, Release 7.0 server data, early 2013,
    /// oryxChamber.xml); each lands oryx1::TOSS_MS later. Angles are world degrees, 0 east and 90 south.
    fn oryx_toss(&mut self, id: i32, phase: Phase, wave: u8) -> Result<()> {
        use std::f32::consts::TAU;
        let centre = self.entities[&id].pos;
        let at = |kind: u16, degrees: f32, radius: f32| -> (u16, Pos) {
            let angle = degrees.to_radians();
            (
                kind,
                Pos {
                    x: centre.x + radius * angle.cos(),
                    y: centre.y + radius * angle.sin(),
                },
            )
        };
        let ring = |kind: u16, count: usize, offset: f32, radius: f32| -> Vec<(u16, Pos)> {
            (0..count)
                .map(|i| at(kind, offset + i as f32 * 360. / count as f32, radius))
                .collect()
        };
        let slots: Vec<(u16, Pos)> = match (phase, wave) {
            // 15 Ring Elements 24° apart at 8.8 tiles, standing still (tg7tAkfKGUE t=166-175.5, 337 detections; the angle between
            // instances is unmeasured), 4 Anti-Spectators onto their 12-tile orbit, and 5 Minions of Oryx 20 tiles out.
            (Phase::Silence, _) => {
                let turn = self.rng.gen_range(0. ..TAU).to_degrees();
                [
                    ring(0x1748, 15, turn, oryx1::RING_RADIUS),
                    ring(0x1747, 4, turn, oryx1::orbit(0x1747).unwrap().0),
                    ring(0x1749, 5, 0., 20.),
                ]
                .concat()
            }
            // BulletDance: Ring Elements at 8.0 tiles from 0°, and the Anti-Spectators.
            (Phase::Dance, _) => [
                ring(0x1748, 15, 0., oryx1::DANCE_RING_RADIUS),
                ring(0x1747, 4, 0., oryx1::orbit(0x1747).unwrap().0),
            ]
            .concat(),
            // Guardian Elements 1-4 at 0°, 90°, 180°, 270° on their 1.9-tile orbit and three Outer Guardian Elements at 120°, 240°, 360°.
            (Phase::Artifacts, _) => {
                let near = oryx1::orbit(0x174a).unwrap().0;
                (0..4u16)
                    .map(|i| at(0x174a + i, f32::from(i) * 90., near))
                    .chain(ring(0x174e, 3, 120., oryx1::orbit(0x174e).unwrap().0))
                    .collect()
            }
            // Four White Planets at 45°, 135°, 225°, 315° (radius ≈8.5 measured; no White Moons were seen).
            (Phase::Planets, _) => ring(0x1743, 4, 45., oryx1::orbit(0x1743).unwrap().0),
            // Eight Black Planets every 45° at 9.5 tiles; each makes its own Black Moon when it lands.
            (Phase::Cosmic, _) => ring(0x1746, 8, 0., oryx1::orbit(0x1746).unwrap().0),
            // The chase grid on the never-rotated minimap is axis-aligned, neighbours ≈8 tiles apart on the axes and ≈11.3 on the diagonals
            // (ZdjeB9t-n5w 2012-06-28 t=347-349): one element on Oryx, 4 on the axes at 8 and 16 tiles and 4 on the diagonals at 11 and 22.
            (Phase::Grid, _) => std::iter::once(at(0x1744, 0., 0.))
                .chain(ring(0x1744, 4, 0., 8.))
                .chain(ring(0x1744, 4, 45., 11.))
                .chain(ring(0x1744, 4, 0., 16.))
                .chain(ring(0x1744, 4, 45., 22.))
                .collect(),
            // minion_toss1-4: two Minions and one Assassin per wave, further out each time.
            (Phase::Minions, 0) => vec![
                at(0x1749, 30., 3.),
                at(0x1749, 180., 3.),
                at(0x1741, 330., 3.),
            ],
            (Phase::Minions, 1) => vec![
                at(0x1749, 120., 4.),
                at(0x1749, 260., 4.),
                at(0x1741, 40., 4.),
            ],
            (Phase::Minions, 2) => vec![
                at(0x1749, 210., 6.),
                at(0x1749, 300., 6.),
                at(0x1741, 120., 6.),
            ],
            (Phase::Minions, _) => vec![
                at(0x1749, 0., 11.),
                at(0x1749, 120., 11.),
                at(0x1741, 240., 11.),
            ],
            // AllIn/Summon: three Assassins 4.3 tiles out; AllIn/Chase Toss1 and Toss2: two Minions each, 3 tiles out.
            (Phase::Rage, 0) => vec![
                at(0x1741, 270., 4.3),
                at(0x1741, 150., 4.3),
                at(0x1741, 30., 4.3),
            ],
            (Phase::Rage, 1) => vec![at(0x1749, 45., 3.), at(0x1749, 225., 3.)],
            (Phase::Rage, 2) => vec![at(0x1749, 135., 3.), at(0x1749, 315., 3.)],
            // AllIn/Chase MakeMinions: one Assassin on Oryx while fewer than 5 live.
            (Phase::Rage, _) => {
                if self.summoned_children(id, 0x1741).count() < oryx1::RAGE_ASSASSINS {
                    self.oryx_summon(id, 0x1741, self.summoned_children(id, 0x1741).count() + 1)?;
                }
                vec![]
            }
            _ => vec![],
        };
        let at = self.now + oryx1::TOSS_MS;
        for (kind, pos) in slots {
            if !self.walkable(pos) {
                continue;
            }
            self.telegraph_throw(id, pos, 0xffffff00);
            self.finale.tosses.push(super::endgame_ai::Toss {
                at,
                parent: id,
                kind,
                pos,
            });
        }
        Ok(())
    }
    /// Minions and Assassins made on Oryx (MakeMinions), topped up to `count`.
    fn oryx_summon(&mut self, id: i32, kind: u16, count: usize) -> Result<()> {
        self.finale_wave(
            id,
            finale::Wave {
                kind,
                count,
                radius: 2.,
                lifetime: oryx1::lifetime(kind),
            },
        )
    }
    fn oryx_place(&mut self, id: i32, kind: u16, points: Vec<Pos>, lifetime: u64) -> Result<()> {
        crate::encounter::validate(&self.content, kind)?;
        crate::loot::validate(&self.content, kind)?;
        for pos in points {
            if !self.walkable(pos) {
                continue;
            }
            let child = self.spawn_entity(kind, pos, vec![])?;
            let now = self.now;
            let e = self.entities.get_mut(&child).unwrap();
            e.parent.set(Some(id), child, &mut self.timed_ids);
            e.expires
                .set(Some(now + lifetime), child, &mut self.timed_ids);
            e.activated = Some(now);
            if let Some((radius, speed, direction)) = oryx1::orbit(kind) {
                e.orbit = Some(realm_events::Orbit {
                    speed: finale::tiles_per_s(speed),
                    radius,
                    direction,
                });
            }
            if oryx1::shielded_summon(kind) {
                e.condition |= condition::bit(condition::INVULNERABLE);
            }
            // Each Black Planet makes one Black Moon (MakeMinions, startWithMinions), which circles that planet.
            if kind == 0x1746 {
                let (radius, ..) = oryx1::orbit(0x1745).unwrap();
                let moon = Pos {
                    x: pos.x + radius,
                    y: pos.y,
                };
                if self.walkable(moon) {
                    self.oryx_place(child, 0x1745, vec![moon], oryx1::lifetime(0x1745))?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn oryx_orbit(&mut self, id: i32) -> (crate::encounter::Motion, f32) {
        let now = self.now;
        let e = self.entities.get_mut(&id).unwrap();
        let age = now - e.activated.unwrap_or(now);
        let (radius, speed) = (
            oryx1::orbit_radius(e.kind, age),
            oryx1::orbit_speed(e.kind, age),
        );
        let orbit = e
            .orbit
            .as_mut()
            .expect("orbiting Oryx summon without an orbit");
        if let Some(radius) = radius {
            orbit.radius = radius;
        }
        if let Some(speed) = speed {
            orbit.speed = finale::tiles_per_s(speed);
        }
        (
            crate::encounter::Motion::Orbit {
                anchor: crate::encounter::Anchor::Parent,
                radius: orbit.radius,
            },
            orbit.speed,
        )
    }
    pub(super) fn oryx_motion(&self, id: i32) -> Result<(crate::encounter::Motion, f32)> {
        use crate::encounter::{Anchor, Motion};
        let e = &self.entities[&id];
        let brain = self
            .finale
            .oryx
            .get(&id)
            .context("moving Oryx brain missing")?;
        let speed = finale::tiles_per_s(oryx1::SPEED);
        Ok(match brain.phase() {
            Phase::Asleep | Phase::Alone => (Motion::Stationary, 0.),
            Phase::Rage if brain.healing() => (Motion::Stationary, 0.),
            // ChanceToFlee: wander within 5 tiles of spawn at 2 tiles/s; no movement after a Gaze.
            Phase::Break if brain.ended() != Phase::Gaze => (
                Motion::WanderHome {
                    radius: oryx1::BREAK_RADIUS,
                },
                finale::tiles_per_s(oryx1::BREAK_SPEED),
            ),
            Phase::Break => (Motion::Stationary, 0.),
            // He moves toward the players in minion phases (ZdjeB9t-n5w t=140-144) and chases the nearest one in the grid and the rage.
            Phase::Opening | Phase::Minions => (
                Motion::Follow {
                    sight: 12.,
                    stop: 4.,
                    idle: 0.,
                    duration: 0,
                    cooldown: 0,
                },
                speed,
            ),
            Phase::Grid if brain.age(self.now) >= oryx1::GRID_MS => (
                Motion::Chase {
                    sight: 15.,
                    stop: 1.,
                },
                speed,
            ),
            Phase::Rage => (
                Motion::Chase {
                    sight: 20.,
                    stop: 1.,
                },
                speed,
            ),
            Phase::Grid => (Motion::Stationary, 0.),
            // Every other phase is meant to run at the room centre ("If he does not manage to get to the center of the chamber before
            // spawning planets…", 2012 wiki; "returns to the middle of the room" after the chase, Japanese wiki).
            _ => (
                Motion::Protect {
                    anchor: Anchor::Point {
                        x: e.home.x,
                        y: e.home.y,
                    },
                    distance: 0.2,
                },
                speed,
            ),
        })
    }
    /// Minion of Oryx (oryxChamber.xml): Attacking1 wanders at 3 tiles/s for 3 s, Attacking2 circles a player within 8 tiles at 3.5 tiles,
    /// 4 tiles/s, for 4 s.
    pub(super) fn oryx_minion_motion(&self, id: i32) -> (crate::encounter::Motion, f32) {
        use crate::encounter::{Anchor, Motion};
        let e = &self.entities[&id];
        let age = self.now - e.activated.unwrap_or(self.now);
        if age % 7_000 < 3_000 {
            return (Motion::Wander, finale::tiles_per_s(3.));
        }
        let close = self
            .players
            .values()
            .any(|p| p.character.alive && p.pos.distance(e.pos) <= 8.);
        if close {
            (
                Motion::Orbit {
                    anchor: Anchor::Player,
                    radius: 3.5,
                },
                finale::tiles_per_s(4.),
            )
        } else {
            (Motion::Wander, finale::tiles_per_s(4.))
        }
    }
    /// Assassin of Oryx (oryxChamber.xml): Charge at 8 tiles/s, orbit Oryx at 12 tiles and 7 tiles/s (13 and 9 in FinalShowdown), or
    /// circle the player at 3 tiles and 7 tiles/s (5 in FinalShowdown).
    pub(super) fn oryx_assassin_motion(&self, id: i32) -> (crate::encounter::Motion, f32) {
        use crate::encounter::{Anchor, Motion};
        let Some(state) = self.finale.assassins.get(&id) else {
            return (Motion::Stationary, 0.);
        };
        match (state.mode, state.last) {
            (AssassinMode::Charge, _) => (
                Motion::Charge {
                    sight: 20.,
                    cooldown: 2_400,
                    delay: 0,
                    stop: 0.5,
                    idle: 0.,
                },
                finale::tiles_per_s(8.),
            ),
            (AssassinMode::Orbit, last) => (
                Motion::Orbit {
                    anchor: Anchor::Parent,
                    radius: if last {
                        oryx1::ASSASSIN_LAST_ORBIT_RADIUS
                    } else {
                        oryx1::ASSASSIN_ORBIT_RADIUS
                    },
                },
                finale::tiles_per_s(if last { 9. } else { 7. }),
            ),
            (AssassinMode::Chase, last) => (
                Motion::Orbit {
                    anchor: Anchor::Player,
                    radius: 3.,
                },
                finale::tiles_per_s(if last { 5. } else { 7. }),
            ),
        }
    }
    /// AllIn's Order: White Planets, Black Planets and Chase Elements burst 0.2 s later and are gone, Ring Elements and Black Moons
    /// vanish, Assassins switch to FinalShowdown, and nothing still in the air lands.
    fn oryx_final(&mut self, id: i32) {
        let now = self.now;
        self.finale.tosses.retain(|toss| toss.parent != id);
        let children: Vec<i32> = self
            .timed_ids
            .iter()
            .filter(|child| self.entities[child].parent == Some(id))
            .copied()
            .collect();
        let moons: Vec<i32> = self
            .timed_ids
            .iter()
            .filter(|moon| {
                self.entities[moon].kind == 0x1745
                    && self.entities[moon]
                        .parent
                        .is_some_and(|planet| children.contains(&planet))
            })
            .copied()
            .collect();
        for child in children.into_iter().chain(moons) {
            let e = self.entities.get_mut(&child).unwrap();
            let expires = match e.kind {
                0x1743 | 0x1744 | 0x1746 => {
                    e.stage = Some(FINAL_STAGE);
                    e.reaction_until = now;
                    now + 250
                }
                0x1745 => now + 200,
                0x1748 => now,
                _ => continue,
            };
            e.expires.set(Some(expires), child, &mut self.timed_ids);
        }
    }
    #[cfg(test)]
    fn oryx_count(&self, id: i32, kinds: std::ops::RangeInclusive<u16>) -> usize {
        self.actors()
            .filter(|e| e.parent == Some(id) && kinds.contains(&e.kind))
            .count()
    }
    /// Every Minion, Assassin and element is gone within 0.5 s of his death (exMHglbJ98E).
    pub(super) fn oryx_defeated(&mut self, id: i32) {
        self.finale.oryx.remove(&id);
        self.finale.tosses.retain(|toss| toss.parent != id);
        let children: Vec<i32> = self
            .timed_ids
            .iter()
            .filter(|child| self.entities[child].parent == Some(id))
            .copied()
            .collect();
        let grandchildren: Vec<i32> = self
            .timed_ids
            .iter()
            .filter(|child| {
                self.entities[child]
                    .parent
                    .is_some_and(|parent| children.contains(&parent))
            })
            .copied()
            .collect();
        for child in children.into_iter().chain(grandchildren) {
            let now = self.now;
            self.entities.get_mut(&child).unwrap().expires.set(
                Some(now),
                child,
                &mut self.timed_ids,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn run(world: &mut World, ms: u64) {
        for _ in 0..ms / 50 {
            world.step();
        }
    }
    fn chamber() -> (World, i32, i32) {
        let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
        let map =
            Arc::new(Map::load(std::path::Path::new("data/oryx-chamber.wmap"), &content).unwrap());
        let mut world = World::new(content.clone(), map.clone()).unwrap();
        world.name = "Oryx's Chamber".into();
        world.encounter = true;
        world.prepare_endgame().unwrap();
        let mut character = Character::fresh(content.get(0x307).unwrap()).unwrap();
        character.account = 1;
        character.id = 1;
        let player = world.enter(character, None).unwrap();
        world
            .apply_condition(player, condition::INVINCIBLE, 3_600_000)
            .unwrap();
        let oryx = world
            .entities
            .values()
            .find(|e| e.kind == finale::ORYX)
            .unwrap()
            .id;
        let home = world.entities[&oryx].home;
        world.players.get_mut(&player).unwrap().pos = Pos {
            x: home.x,
            y: home.y + 6.,
        };
        (world, oryx, player)
    }
    fn invulnerable(world: &World, id: i32) -> bool {
        world.entities[&id].conditions(world.now) & condition::bit(condition::INVULNERABLE) != 0
    }

    #[test]
    fn oryx_wakes_on_damage_tosses_each_phase_and_rages() {
        let (mut world, oryx, player) = chamber();
        // Invulnerable until a player is within 12 tiles.
        let home = world.entities[&oryx].home;
        world.players.get_mut(&player).unwrap().pos = Pos {
            x: home.x,
            y: home.y + 13.,
        };
        run(&mut world, 1000);
        assert_eq!(world.finale.oryx[&oryx].phase(), Phase::Asleep);
        assert!(invulnerable(&world, oryx));
        world.players.get_mut(&player).unwrap().pos = Pos {
            x: home.x,
            y: home.y + 6.,
        };
        // Alone until he has lost ≈3 %, then the wake burst of Minions, gone once their 15 s run out.
        run(&mut world, 2000);
        assert_eq!(world.finale.oryx[&oryx].phase(), Phase::Alone);
        assert!(!invulnerable(&world, oryx));
        assert_eq!(world.oryx_count(oryx, 0x1741..=0x174e), 0);
        world.entities.get_mut(&oryx).unwrap().hp = 82_000;
        run(&mut world, 1000);
        assert_eq!(world.finale.oryx[&oryx].phase(), Phase::Opening);
        assert_eq!(
            world.oryx_count(oryx, 0x1749..=0x1749),
            oryx1::OPENING_MINIONS
        );
        assert!(invulnerable(&world, oryx));
        run(&mut world, 5_500);
        assert!(
            !invulnerable(&world, oryx),
            "vulnerable 6-7.5 s into the wake"
        );
        run(&mut world, 10_000);
        assert_eq!(world.finale.oryx[&oryx].phase(), Phase::Break);
        assert!(invulnerable(&world, oryx));
        assert_eq!(world.oryx_count(oryx, 0x1749..=0x1749), 0);
        // Random phase draws cannot guarantee summon coverage in a finite run.
        let (mut checked, mut low) = (BTreeSet::new(), BTreeSet::new());
        for (phase, hp, landing_ms) in [
            (Phase::Silence, 82_000, 2_000),
            (Phase::Artifacts, 82_000, 2_000),
            (Phase::Planets, 82_000, 3_000),
            (Phase::Minions, 82_000, 5_000),
            (Phase::Dance, 30_000, 2_000),
            (Phase::Cosmic, 30_000, 2_000),
            (Phase::Grid, 30_000, 3_700),
        ] {
            let (mut world, oryx, _) = chamber();
            world.entities.get_mut(&oryx).unwrap().hp = hp;
            let (brain, duration) = oryx1::Brain::for_phase_fixture(phase, false);
            world.finale.oryx.insert(oryx, brain);
            world.step();
            assert_eq!(world.finale.oryx[&oryx].phase(), phase);
            assert_eq!(world.finale.oryx[&oryx].age(world.now), 0);
            run(&mut world, landing_ms);
            let age = world.finale.oryx[&oryx].age(world.now);
            assert_eq!(age, landing_ms);
            let count = |kinds| world.oryx_count(oryx, kinds);
            let moons = world
                .actors()
                .filter(|e| {
                    e.kind == 0x1745
                        && e.parent
                            .is_some_and(|planet| world.entities[&planet].kind == 0x1746)
                })
                .count();
            let landed = match phase {
                Phase::Silence => {
                    count(0x1748..=0x1748) == 15
                        && count(0x1747..=0x1747) == 4
                        && count(0x1749..=0x1749) >= 1
                }
                Phase::Dance => count(0x1748..=0x1748) == 15 && count(0x1747..=0x1747) == 4,
                Phase::Artifacts => count(0x174a..=0x174d) == 4 && count(0x174e..=0x174e) == 3,
                Phase::Planets => count(0x1743..=0x1743) == 4,
                Phase::Cosmic => count(0x1746..=0x1746) == 8 && moons == 8,
                Phase::Grid => count(0x1744..=0x1744) == 17,
                Phase::Minions => count(0x1749..=0x1749) == 8 && count(0x1741..=0x1741) == 4,
                _ => panic!("{phase:?} landing checkpoint missing at {age} ms"),
            };
            assert!(landed, "{phase:?} summons missing at {age} ms");
            checked.insert(phase);
            world.entities.get_mut(&oryx).unwrap().hp = 30_000;
            run(&mut world, duration - landing_ms + 9_000);
            let next = world.finale.oryx[&oryx].phase();
            assert_ne!(next, phase, "a phase followed itself");
            low.insert(next);
        }
        assert_eq!(checked.len(), 7);
        assert!(!low.contains(&Phase::Silence) && !low.contains(&Phase::Artifacts));
        // Below 6 %: AllIn. Every element bursts or vanishes on the order; he heals 7 × 2500 while invulnerable, grows, then is Armored
        // with Assassins and Minions.
        let (mut world, oryx, _) = chamber();
        let (brain, _) = oryx1::Brain::for_phase_fixture(Phase::Planets, false);
        world.finale.oryx.insert(oryx, brain);
        run(&mut world, 3_000);
        assert_eq!(world.oryx_count(oryx, 0x1743..=0x1743), 4);
        world.entities.get_mut(&oryx).unwrap().hp = 5_000;
        run(&mut world, 100);
        assert_eq!(world.finale.oryx[&oryx].phase(), Phase::Rage);
        assert!(invulnerable(&world, oryx));
        let planets: Vec<i32> = world
            .actors()
            .filter(|e| e.kind == 0x1743)
            .map(|e| e.id)
            .collect();
        run(&mut world, 400);
        assert!(planets.iter().all(|p| !world.entities.contains_key(p)));
        assert!(
            world
                .bullets
                .iter()
                .filter(|b| planets.contains(&b.owner))
                .count()
                >= 6
        );
        run(&mut world, 6_000);
        let e = &world.entities[&oryx];
        assert_eq!(e.hp, 5_000 + 7 * oryx1::HEAL);
        assert_eq!(e.size, oryx1::RAGE_SIZE);
        assert_ne!(
            e.conditions(world.now) & condition::bit(condition::ARMORED),
            0
        );
        assert!(!invulnerable(&world, oryx));
        assert!(world.oryx_count(oryx, 0x1741..=0x1741) >= 3);
        assert!(world.oryx_count(oryx, 0x1749..=0x1749) >= 2);
        assert!(world.finale.assassins.values().all(|a| a.last));
    }

    #[test]
    fn summons_fire_the_release_seven_patterns() {
        use crate::encounter::attacks::{oryx1_schedule, oryx1_summon_schedule};
        let angles = |shots: Vec<(u8, f32)>| -> Vec<i32> {
            let mut out: Vec<i32> = shots
                .iter()
                .map(|s| s.1.to_degrees().rem_euclid(360.).round() as i32 % 360)
                .collect();
            out.sort();
            out
        };
        // Guardian Element 2 fires south (90°) while attacking, south-west (135°) in Attacking2, and 5-rings while shielding.
        let at = |kind, age| oryx1_summon_schedule(kind, age).snapshot(0.);
        assert_eq!(angles(at(0x174b, 2_000)), vec![90]);
        assert_eq!(angles(at(0x174b, 13_000)), vec![135]);
        assert_eq!(angles(at(0x174b, 8_000)), vec![18, 90, 162, 234, 306]);
        assert!(at(0x174b, 1_000).is_empty());
        // Anti-Spectators: rings at 0° from 1.5 s and at 18° from 1.85 s.
        assert_eq!(
            angles(at(0x1747, 1_500)),
            (0..10).map(|k| k * 36).collect::<Vec<_>>()
        );
        assert_eq!(
            angles(at(0x1747, 1_850)),
            (0..10).map(|k| 18 + k * 36).collect::<Vec<_>>()
        );
        // Chase Elements: 4 bullets along the axes every 2.4 s.
        let chase: Vec<_> = at(0x1744, 2_400).into_iter().filter(|s| s.0 == 1).collect();
        assert_eq!(angles(chase), vec![0, 90, 180, 270]);
        // Planets: torus at 1.8 s, the 0° Superblasts at 2.8 s, the 18° ones with the next torus at 3.8 s.
        let planets = |age| oryx1_schedule(Phase::Planets, 1, age, false).snapshot(0.);
        assert!(planets(1_800).iter().all(|s| s.0 == 6) && planets(1_800).len() == 24);
        assert_eq!(
            angles(planets(2_800).into_iter().filter(|s| s.0 == 16).collect()),
            (0..10).map(|k| k * 36).collect::<Vec<_>>()
        );
        assert_eq!(
            angles(planets(3_800).into_iter().filter(|s| s.0 == 16).collect()),
            (0..10).map(|k| 18 + k * 36).collect::<Vec<_>>()
        );
        // The spiral steps 12° per 0.2 s with four arms.
        assert_eq!(angles(planets(6_000)), vec![12, 102, 192, 282]);
        // BE SILENT: 15 White Bullets with one spoke due south, every 0.6 s from 4.8 s.
        let silence = oryx1_schedule(Phase::Silence, 1, 4_800, false).snapshot(0.);
        assert!(silence.len() == 15 && silence.iter().all(|s| s.0 == 0));
        assert!(angles(silence).contains(&90));
        // Artifacts: the Silver Shield is a 300° arc from −60° to 210°.
        let shield: Vec<_> = oryx1_schedule(Phase::Artifacts, 1, 1_500, false)
            .snapshot(0.)
            .into_iter()
            .filter(|s| s.0 == 7)
            .collect();
        assert_eq!(
            angles(shield),
            vec![0, 30, 60, 90, 120, 150, 180, 210, 300, 330]
        );
        // Dance: the first cross at 2.2 s is at 0°.
        assert_eq!(
            angles(oryx1_schedule(Phase::Dance, 1, 2_200, false).snapshot(0.)),
            vec![0, 90, 180, 270]
        );
        // Cosmic: Weak White Ball Blast rings at 4 s and 4.6 s.
        assert_eq!(
            oryx1_schedule(Phase::Cosmic, 1, 4_000, false)
                .snapshot(0.)
                .iter()
                .filter(|s| s.0 == 19)
                .count(),
            10
        );
        // The break fires nothing.
        assert!(
            oryx1_schedule(Phase::Break, 1, 3_000, false)
                .snapshot(0.)
                .is_empty()
        );
    }
}
