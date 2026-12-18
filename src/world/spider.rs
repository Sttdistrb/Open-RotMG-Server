use super::*;
use crate::{
    condition,
    dungeon::spider::{ATTACK_MS, BOSS, EGG, HATCHLING, TICK_MS, xml_speed},
    encounter::{
        Anchor, Motion,
        attacks::{Aim, Attack, Prediction, Schedule},
    },
};

/// Arachna's `eat_flies` attack bucket: server ticks run so far, each Shoot's tilShot in seconds, and the latest tick's volleys as
/// (bucket entry, heading).
#[derive(Clone, Debug)]
pub(super) struct Bucket {
    ticks: u64,
    til: Vec<f64>,
    volley: Vec<(usize, f32)>,
}

impl World {
    pub(super) fn spider_mechanics(
        &mut self,
        id: i32,
        target: impl Into<Option<Pos>>,
        elapsed: u64,
    ) -> Result<()> {
        let target = target.into();
        let e = &self.entities[&id];
        if e.kind == EGG {
            // A sac burst 0.15-0.2 s after a player passed 1.9-2.05 tiles away without shooting it; the 2011 wiki says 1.5.
            if target.is_some_and(|target| e.pos.distance(target) < 2.) {
                self.finish_timed_defeat(id)?;
            }
            return Ok(());
        }
        if e.kind != BOSS {
            return Ok(());
        }
        // `start_the_fun` leaves on a player within 11 tiles or on any damage (hitpointsLessThan .9999).
        let pristine = f64::from(e.hp) >= 0.9999 * f64::from(self.content.objects[&BOSS].hp);
        if e.stage.is_none() && target.is_none() && pristine {
            self.entities.get_mut(&id).unwrap().activated = Some(self.now);
            return Ok(());
        }
        if e.stage.is_none() || e.stage == Some(0) && elapsed >= crate::dungeon::spider::SPOKE_MS {
            let tossing = e.stage.is_none();
            let home = e.pos;
            let positions: Vec<_> = (crate::dungeon::spider::tuning::SPOKES.iter().zip(0x937..))
                .map(|(&(degrees, radius), kind)| {
                    let angle = degrees.to_radians();
                    (
                        kind,
                        Pos {
                            x: home.x + radius * angle.cos(),
                            y: home.y + radius * angle.sin(),
                        },
                    )
                })
                .collect();
            ensure!(
                self.summon_count()
                    + self.named_births.len()
                    + self.abyss_pending_count()
                    + positions.len()
                    <= self.summon_limit(),
                SummonBudget("Spider Den summon budget exhausted".into())
            );
            ensure!(
                positions.iter().all(|(_, pos)| self.walkable(*pos)),
                "Arachna web formation requires a clear arena"
            );
            for (kind, _) in &positions {
                crate::encounter::validate(&self.content, *kind)?;
                crate::loot::validate(&self.content, *kind)?;
            }
            if tossing {
                for (_, pos) in positions {
                    self.telegraph_throw(id, pos, 0xffffbf00);
                }
                let e = self.entities.get_mut(&id).unwrap();
                e.stage = Some(0);
                e.next_shot = self.now + ATTACK_MS;
                tracing::info!(entity = id, spokes = 9, "Arachna web tosses telegraphed");
            } else {
                for (kind, pos) in positions {
                    let child = self.spawn_entity(kind, pos, vec![])?;
                    let e = self.entities.get_mut(&child).unwrap();
                    e.parent.set(Some(id), child, &mut self.timed_ids);
                    e.activated = Some(self.now);
                    e.expires.set(
                        Some(self.now + crate::dungeon::spider::WEB_LIFETIME_MS),
                        child,
                        &mut self.timed_ids,
                    );
                }
                self.entities.get_mut(&id).unwrap().stage = Some(1);
                tracing::info!(entity = id, spokes = 9, "Arachna web formation established");
            }
        }
        let e = self.entities.get_mut(&id).unwrap();
        if elapsed < ATTACK_MS {
            e.condition |= condition::bit(condition::INVULNERABLE);
            return Ok(());
        }
        e.condition &= !condition::bit(condition::INVULNERABLE);
        if e.stage != Some(2) {
            e.stage = Some(2);
            tracing::info!(entity = id, "Arachna attack phase entered");
        }
        // One bucket step per 200 ms server tick from `eat_flies` entry.
        let due = (elapsed - ATTACK_MS) / TICK_MS + 1;
        if e.arachna.as_ref().is_some_and(|b| b.ticks >= due) {
            return Ok(());
        }
        let attacks = crate::encounter::attacks::schedule(BOSS, e.hp, elapsed)
            .context("Arachna attack bucket missing")?
            .attacks;
        let (pos, stunned) = (
            e.pos,
            e.conditions(self.now) & condition::bit(condition::STUNNED) != 0,
        );
        let reach = target.map(|p| (pos.distance(p), self.sees(pos, p)));
        let e = self.entities.get_mut(&id).unwrap();
        let bucket = e.arachna.get_or_insert_with(|| Bucket {
            ticks: 0,
            til: attacks.iter().map(|a| a.delay as f64 / 1000.).collect(),
            volley: vec![],
        });
        let mut fired = vec![];
        while bucket.ticks < due {
            bucket.ticks += 1;
            fired.extend(crate::dungeon::spider::bucket_tick(
                &attacks,
                &mut bucket.til,
                reach,
                stunned,
            ));
        }
        let volley = fired
            .into_iter()
            .map(|slot| {
                let heading = match attacks[slot].aim {
                    Aim::Fixed(angle) => angle,
                    Aim::Target => {
                        let target = target.expect("aimed bucket entry fired without a target");
                        let aim = match attacks[slot].predict {
                            Prediction::Chance(chance) if self.rng.gen_bool(chance) => {
                                self.lead(target)
                            }
                            _ => target,
                        };
                        (aim.y - pos.y).atan2(aim.x - pos.x)
                    }
                };
                (slot, heading)
            })
            .collect();
        let bucket = self
            .entities
            .get_mut(&id)
            .unwrap()
            .arachna
            .as_mut()
            .unwrap();
        bucket.volley = volley;
        tracing::trace!(entity = id, tick = bucket.ticks, volley = ?bucket.volley, "Arachna attack bucket stepped");
        Ok(())
    }
    /// The bucket's latest server tick as once-only volleys at the headings it chose.
    pub(super) fn arachna_schedule(&self, id: i32, elapsed: u64) -> Result<Schedule> {
        let e = &self.entities[&id];
        let attacks = crate::encounter::attacks::schedule(BOSS, e.hp, elapsed)
            .context("Arachna attack bucket missing")?
            .attacks;
        let Some(bucket) = &e.arachna else {
            return Ok(Schedule {
                state: 0,
                age: 0,
                attacks: vec![],
            });
        };
        Ok(Schedule {
            state: bucket.ticks,
            age: 0,
            attacks: (bucket.volley.iter())
                .map(|&(slot, heading)| Attack {
                    aim: Aim::Fixed(heading),
                    interval: None,
                    delay: 0,
                    predict: Prediction::None,
                    ..attacks[slot]
                })
                .collect(),
        })
    }
    /// A predictive Shoot aims 4 server ticks (0.8 s) of the target's motion ahead (behavior.cc ShootBehavior::Shoot).
    fn lead(&self, target: Pos) -> Pos {
        (self.players.values())
            .find(|p| p.pos.x == target.x && p.pos.y == target.y)
            .filter(|p| self.now.saturating_sub(p.motion.at) <= TICK_MS)
            .map_or(target, |p| Pos {
                x: target.x + p.motion.velocity.x * 0.8,
                y: target.y + p.motion.velocity.y * 0.8,
            })
    }
    /// Dungeon Shoots need a clear line between the two tiles (behavior.cc ShootBehavior::Update).
    fn sees(&self, from: Pos, to: Pos) -> bool {
        let centre = |p: Pos| Pos {
            x: p.x.floor() + 0.5,
            y: p.y.floor() + 0.5,
        };
        let (from, to) = (centre(from), centre(to));
        let steps = (from.distance(to) * 4.).ceil() as i32;
        (1..steps).all(|k| {
            let t = k as f32 / steps as f32;
            let p = Pos {
                x: from.x + (to.x - from.x) * t,
                y: from.y + (to.y - from.y) * t,
            };
            self.map.cell(p.x, p.y).is_some_and(|c| c.ground != 0xff)
                && !(self.entities_at(p)).any(|e| self.content.objects[&e.kind].blocks_sight)
        })
    }
    /// Release 7.0 server data (early 2013), testingObjects.xml Arachna: still while she sets her web, then one `movement` bucket.
    pub(super) fn spider_movement(
        &mut self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> (Motion, f32) {
        if elapsed < ATTACK_MS {
            return (Motion::Stationary, 0.);
        }
        let now = self.now;
        let e = self.entities.get_mut(&id).unwrap();
        // StayCloseToSpawn (range 7, speed 1) polls every 3 s by default and walks her home until she is back inside 7 tiles.
        if now >= e.next_aux {
            if e.pos.distance(e.home) < 7. {
                e.next_aux = now + 3000;
            } else {
                let home = Motion::Protect {
                    anchor: Anchor::Home,
                    distance: 7.,
                };
                return (home, xml_speed(1.));
            }
        }
        // StayBack (distance 7, speed .9): she backs away from the nearest player within 7 tiles ("Arachna does run away from you if you
        // get too close", Wild Shadow forum 2012-08-15).
        if target.is_some_and(|p| e.pos.distance(p) <= 7.) {
            return (Motion::Retreat { distance: 7. }, xml_speed(0.9));
        }
        let p = crate::dungeon::spider::profile(BOSS);
        (p.motion, p.speed)
    }
    pub(super) fn spider_loot(&mut self, boss: &Entity) -> Result<()> {
        let shared: Vec<_> = crate::loot::rewards(&self.content, BOSS, &mut self.rng)
            .into_iter()
            .map(i32::from)
            .collect();
        self.loot_bags(boss.pos, None, &shared, boss.kind)?;
        // The comparator's 0.32 threshold compares integer damage, not a percentage of Arachna's HP.
        let owners: BTreeSet<_> = self
            .players
            .values()
            .filter(|p| {
                p.character.alive
                    && !p.death_pending
                    && !p.departing
                    && boss.damage.get(&p.character.id).is_some_and(|n| *n > 0)
            })
            .map(|p| p.character.account)
            .collect();
        let item = i32::from(
            crate::loot::participation_reward(boss.kind)
                .context("Arachna participation reward missing")?,
        );
        for account in owners {
            self.loot_bags(boss.pos, Some(account), &[item], boss.kind)?;
        }
        Ok(())
    }
    pub(super) fn hatch_spiders(&mut self, egg: &Entity) -> Result<()> {
        let count = self.rng.gen_range(2..=7);
        ensure!(
            self.actors()
                .filter(|e| self.content.objects[&e.kind].enemy)
                .count()
                + count
                <= 512,
            "Spider hatchling budget exhausted"
        );
        // One walked-past sac left 4-5 hatchlings in a cluster under a tile wide that fired within ≈0.1 s (8Uv7XGMabZI 2012-05-27).
        let positions: Vec<_> = (0..count)
            .map(|_| {
                let angle = self.rng.gen_range(0. ..std::f32::consts::TAU);
                let r = self.rng.gen_range(0f32..0.5);
                Pos {
                    x: egg.pos.x + r * angle.cos(),
                    y: egg.pos.y + r * angle.sin(),
                }
            })
            .collect();
        ensure!(
            positions.iter().all(|pos| self.walkable(*pos)),
            "Spider egg lacks clear hatch positions"
        );
        for pos in positions {
            self.spawn_entity(HATCHLING, pos, vec![])?;
        }
        tracing::debug!(entity = egg.id, count, "Spider egg hatched");
        Ok(())
    }
}
