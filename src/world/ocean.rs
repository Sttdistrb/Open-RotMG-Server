// GPL-3.0 reference: realm-src@1855c017eab870d13f0b61b1cf0b9e66a01922ff, BehaviorDb.Hermit.cs; data/REALM-SRC-LICENSE.
// Ocean Trench kinds live in `trench_ai`.
use super::realm_events::Orbit;
use super::*;
use crate::{
    condition,
    dungeon::trench,
    encounter::{Anchor, Motion, nr_speed as speed},
};
use std::f32::consts::TAU;

fn due(time: u64, interval: u64) -> bool {
    time % interval < 50
}
fn fan(out: &mut Vec<(u8, f32)>, index: u8, heading: f32, count: usize, angle: f32) {
    for n in 0..count {
        out.push((
            index,
            heading + (n as f32 - (count - 1) as f32 / 2.) * angle.to_radians(),
        ));
    }
}
fn ring(out: &mut Vec<(u8, f32)>, index: u8, count: usize, offset: f32) {
    for n in 0..count {
        out.push((index, offset + n as f32 * TAU / count as f32));
    }
}
impl World {
    pub(super) fn ocean_stage(&mut self, id: i32, stage: u64) {
        let e = self.entities.get_mut(&id).unwrap();
        e.stage = Some(stage);
        e.activated = Some(self.now);
        e.next_shot = self.now;
        tracing::debug!(
            entity = id,
            kind = e.kind,
            stage,
            "ocean encounter phase entered"
        );
    }
    pub(super) fn ocean_children(&self, id: i32, kind: u16) -> Vec<i32> {
        // Hermit and Thessal poll this every tick; scanning every Realm actor cost ~11% of world CPU.
        self.summoned_children(id, kind)
            .filter(|e| self.actor_ids.contains(&e.id))
            .map(|e| e.id)
            .collect()
    }
    fn ocean_spawn(&mut self, parent: i32, kind: u16, pos: Pos) -> Result<i32> {
        crate::encounter::validate(&self.content, kind)?;
        crate::loot::validate(&self.content, kind)?;
        ensure!(
            self.summon_count() + self.named_births.len() + self.abyss_pending_count()
                < self.summon_limit(),
            SummonBudget("ocean summon budget exhausted".into())
        );
        ensure!(
            self.ocean_walkable(kind, pos),
            "ocean summon site is blocked: {kind:#x} at {},{}",
            pos.x,
            pos.y
        );
        let id = self.insert_entity(kind, pos, vec![])?;
        let quest = self.entities[&parent].quest;
        let e = self.entities.get_mut(&id).unwrap();
        e.parent.set(Some(parent), id, &mut self.timed_ids);
        e.quest.set(*quest, id, &mut self.quest_ids);
        Ok(id)
    }
    pub(super) fn ocean_reward_position(&self, e: &Entity) -> Result<Pos> {
        // Floating enemies must leave collectible rewards on reachable shallows, not deep water.
        if e.kind == trench::HERMIT {
            let site = Pos {
                x: e.home.x,
                y: e.home.y + 5.,
            };
            ensure!(self.walkable(site), "Hermit has no reachable reward site");
            return Ok(site);
        }
        if e.kind == 0xd62 && !self.walkable(e.pos) {
            ensure!(
                self.walkable(e.home),
                "floating Hermit minion has no reachable reward site"
            );
            return Ok(e.home);
        }
        Ok(e.pos)
    }
    pub(super) fn ocean_bag_position(&mut self, e: &Entity) -> Result<Pos> {
        if e.kind != trench::HERMIT {
            return self.ocean_reward_position(e);
        }
        // Release 7.0 server data rolls Hermit loot at eight drop locations: https://www.realmeye.com/forum/t/guide-to-loot-and-drop-rates/60740
        let (x, y) = *super::ocean_setpiece::HERMIT_SPAWNERS
            .choose(&mut self.rng)
            .expect("eight Hermit drop sites");
        let site = Pos {
            x: e.home.x + x as f32 - 15.5,
            y: e.home.y + y as f32 - 13.,
        };
        ensure!(
            self.walkable(site),
            "Hermit drop site {},{} is not collectible",
            site.x,
            site.y
        );
        Ok(site)
    }
    fn ocean_wave(&mut self, id: i32, kind: u16) -> Result<()> {
        let positions: Vec<_> = self
            .ocean_children(id, 0xd65)
            .into_iter()
            .map(|s| self.entities[&s].pos)
            .collect();
        ensure!(
            positions.len() == 8,
            "Hermit requires its eight owned tentacle spawners"
        );
        ensure!(
            self.summon_count()
                + self.named_births.len()
                + self.abyss_pending_count()
                + positions.len()
                <= self.summon_limit(),
            SummonBudget("Hermit wave exceeds summon budget".into())
        );
        ensure!(
            positions.iter().all(|p| self.ocean_walkable(kind, *p)),
            "Hermit wave has a blocked spawner"
        );
        for position in positions {
            self.ocean_spawn(id, kind, position)?;
        }
        Ok(())
    }
    pub(super) fn ocean_walkable(&self, kind: u16, pos: Pos) -> bool {
        (kind != trench::HERMIT && self.walkable(pos))
            || ((0xd61..=0xd64).contains(&kind)
                && self
                    .map
                    .cell(pos.x, pos.y)
                    .is_some_and(|c| c.ground == 0xbc)
                && self
                    .entities_at(pos)
                    .all(|e| !self.content.objects[&e.kind].blocks))
    }
    pub(super) fn ocean_mechanics(
        &mut self,
        id: i32,
        target: impl Into<Option<Pos>>,
        elapsed: u64,
    ) -> Result<()> {
        let kind = self.entities[&id].kind;
        if !(0xd61..=0xd65).contains(&kind) {
            return self.trench_mechanics(id, target.into(), elapsed);
        }
        if matches!(kind, 0xd62..=0xd64) && self.entities[&id].orbit.is_none() {
            let (value, radius) = if kind == 0xd63 {
                (0.3, 6.)
            } else {
                (
                    self.rng.gen_range(0.4..0.8),
                    if kind == 0xd62 {
                        self.rng.gen_range(8.5..11.5)
                    } else {
                        self.rng.gen_range(5.5..6.5)
                    },
                )
            };
            self.entities.get_mut(&id).unwrap().orbit = Some(Orbit {
                speed: speed(value),
                radius,
                direction: -1.,
            });
        }
        let e = &self.entities[&id];
        let stage = e.stage;
        if kind == trench::HERMIT {
            match stage {
                Some(0) => {
                    let minions = self.ocean_children(id, 0xd62).len();
                    let missing = 20usize.saturating_sub(minions).min(8);
                    ensure!(
                        self.summon_occupancy() + 8 + missing <= self.summon_limit(),
                        SummonBudget("Hermit initial wave and minions exceed summon budget".into())
                    );
                    // The mandatory wave cannot commit before its companion minions can be admitted.
                    ensure!(
                        (0..32)
                            .filter(|n| {
                                let a = *n as f32 * TAU / 32.;
                                self.walkable(Pos {
                                    x: e.pos.x + 10. * a.cos(),
                                    y: e.pos.y + 10. * a.sin(),
                                })
                            })
                            .count()
                            >= missing,
                        "Hermit initial minions have insufficient walkable summon positions"
                    );
                    self.ocean_wave(id, 0xd64)?;
                    self.spawn_children(id, 0xd62, (minions + 8).min(20), 10.)?;
                    self.ocean_stage(id, 1);
                    let e = self.entities.get_mut(&id).unwrap();
                    e.condition |= condition::bit(condition::INVINCIBLE);
                    e.extra_stats = vec![(61, 2)];
                }
                Some(1) if elapsed >= 1000 => {
                    let maximum = (self.ocean_children(id, 0xd62).len() + 8).min(20);
                    self.spawn_children(id, 0xd62, maximum, 10.)?;
                    self.ocean_stage(id, 2);
                    self.entities.get_mut(&id).unwrap().extra_stats = vec![(61, 3)];
                }
                Some(2) if self.ocean_children(id, 0xd64).is_empty() => {
                    let maximum = (self.ocean_children(id, 0xd62).len() + 8).min(28);
                    self.spawn_children(id, 0xd62, maximum, 10.)?;
                    self.ocean_stage(id, 3);
                    self.entities.get_mut(&id).unwrap().extra_stats = vec![(61, 2)];
                }
                Some(3) if elapsed >= 100 => {
                    self.ocean_wave(id, 0xd63)?;
                    self.ocean_stage(id, 4);
                    let e = self.entities.get_mut(&id).unwrap();
                    e.condition &= !condition::bit(condition::INVINCIBLE);
                    e.extra_stats = vec![(61, 0)];
                }
                Some(4) if elapsed >= 6000 => {
                    for child in self.ocean_children(id, 0xd63) {
                        self.ocean_stage(child, 2);
                        self.entities.get_mut(&child).unwrap().expires.set(
                            Some(self.now + 50),
                            child,
                            &mut self.timed_ids,
                        );
                    }
                    self.ocean_stage(id, 5);
                }
                Some(5) if elapsed >= 6000 => {
                    self.ocean_stage(id, 0);
                    self.entities.get_mut(&id).unwrap().condition |=
                        condition::bit(condition::INVINCIBLE);
                }
                _ => {}
            }
        }
        Ok(())
    }
    pub(super) fn ocean_movement(
        &self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> (Motion, f32) {
        if !(0xd61..=0xd65).contains(&self.entities[&id].kind) {
            return self.trench_movement(id, target, elapsed);
        }
        let e = &self.entities[&id];
        if e.kind == 0xd64
            && let Some(parent) = e.parent.and_then(|id| self.entities.get(&id))
        {
            let orbit = e.orbit.expect("activated Hermit tentacle orbit");
            // Bound chasing by the parent's acquisition range so the last tentacle stays reachable: https://github.com/moistosaurus/realm-src/blob/1855c017eab870d13f0b61b1cf0b9e66a01922ff/wServer/logic/db/BehaviorDb.Hermit.cs#L102-L110
            let chasing = e.pos.distance(parent.pos) < 15.
                && target.is_some_and(|target| e.pos.distance(target) < 4.);
            return (
                if chasing {
                    Motion::Chase {
                        sight: 4.,
                        stop: 1.,
                    }
                } else {
                    Motion::Orbit {
                        anchor: Anchor::Parent,
                        radius: orbit.radius,
                    }
                },
                if chasing { speed(0.6) } else { orbit.speed },
            );
        }
        let Some(target) = target else {
            return (Motion::Stationary, 0.);
        };
        let distance = e.pos.distance(target);
        let chase = |sight, stop| Motion::Chase { sight, stop };
        let home = |distance| Motion::Protect {
            anchor: Anchor::Home,
            distance,
        };
        match e.kind {
            trench::HERMIT if matches!(e.stage, Some(4 | 5)) => (
                // Prefer the period home range over the later fork's five-tile leash: https://web.archive.org/web/20120429072116id_/http://forums.wildshadow.com/wiki/realm-mad-god/hermit-god
                if e.pos.distance(e.home) > 3. {
                    home(0.)
                } else {
                    Motion::Wander
                },
                speed(0.3),
            ),
            0xd62 | 0xd64 => {
                let orbit = e.orbit.expect("activated Hermit follower orbit");
                let radius = orbit.radius;
                (
                    if distance < 4. {
                        chase(4., 1.)
                    } else if e.parent.is_some_and(|id| self.entities.contains_key(&id)) {
                        Motion::Orbit {
                            anchor: Anchor::Parent,
                            radius,
                        }
                    } else {
                        Motion::Wander
                    },
                    if distance < 4. {
                        speed(0.6)
                    } else {
                        orbit.speed
                    },
                )
            }
            0xd63
                if e.stage != Some(2)
                    && e.parent.is_some_and(|id| self.entities.contains_key(&id)) =>
            {
                (
                    Motion::Orbit {
                        anchor: Anchor::Parent,
                        radius: 6.,
                    },
                    speed(0.3),
                )
            }
            _ => (Motion::Stationary, 0.),
        }
    }
    pub(super) fn ocean_shots(&self, id: i32, target: Pos) -> Result<Vec<(u8, f32)>> {
        let e = &self.entities[&id];
        if !(0xd61..=0xd65).contains(&e.kind) {
            return self.trench_shots(id, target);
        }
        let t = self.now - e.activated.expect("active ocean encounter");
        let d = e.pos.distance(target);
        let heading = (target.y - e.pos.y).atan2(target.x - e.pos.x);
        let mut out = Vec::new();
        match e.kind {
            trench::HERMIT if e.stage == Some(4) && d < 20. && due(t, 300) => {
                fan(&mut out, 0, heading, 3, 5.)
            }
            trench::HERMIT if e.stage == Some(5) && due(t, 1000) => {
                ring(&mut out, 1, 2, (t / 1000) as f32 * TAU / 8.)
            }
            0xd62 if d < 6. => {
                if due(t, 1000) {
                    fan(&mut out, 0, heading, 3, 10.);
                }
                if due(t, 2600) {
                    fan(&mut out, 1, heading, 2, 20.);
                }
            }
            0xd63 => {
                if e.stage == Some(2) {
                    ring(&mut out, 0, 8, TAU / 8.);
                } else if due(t, 400) {
                    out.push((0, (t / 400) as f32 * TAU / 12.));
                }
            }
            0xd64 if d < 3. && due(t, 500) => ring(&mut out, 0, 8, heading),
            _ => {}
        }
        if e.kind == 0xd62 && out.iter().any(|(index, _)| *index == 1) {
            self.predict_enemy_shots(
                id,
                target,
                &mut out,
                |index| if index == 1 { 0.8 } else { 0. },
            )?;
        }
        Ok(out)
    }
    pub(super) fn ocean_death(&mut self, e: &Entity) -> Result<()> {
        if e.kind == trench::HERMIT {
            for id in self
                .ocean_children(e.id, 0xd65)
                .into_iter()
                .chain(self.ocean_children(e.id, 0xd63))
            {
                self.remove_entity(id);
            }
        } else {
            self.trench_death(e)?;
        }
        Ok(())
    }
    pub(super) fn ocean_response(&mut self, speaker: i32, text: &str) -> Result<()> {
        self.trench_response(speaker, text)
    }
    pub(super) fn ocean_step(&mut self) {
        self.trench_breath_step();
    }
}
