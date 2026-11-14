use super::*;
use crate::{
    condition,
    dungeon::manor::{self, *},
    encounter::{Anchor, Motion},
};

pub(super) struct Toss {
    parent: i32,
    kind: u16,
    position: Pos,
    deadline: u64,
    lifetime: u64,
}

/// What a Manor actor keeps between ticks to run its behaviours as Release 7.0 server data (early 2013), behavior.cc, defines them,
/// one 50 ms world step at a time.
#[derive(Clone, Debug, Default)]
pub(super) struct Brain {
    /// Ruthven: the gates (65 %, 35 %, 8 %) whose rings he has fired.
    pub(super) rings: [bool; 3],
    /// Ruthven: this ThrowCoffins has thrown; the Kage Kami: his intro line is said.
    pub(super) done: bool,
    /// The next 200 ms server tick for minions, random transitions and tosses.
    pub(super) tick: u64,
    /// Follow: chasing, and when the chase or its rest ends.
    pub(super) following: bool,
    pub(super) follow_until: u64,
    /// Charge: the locked position and the distance left to it last step; the earliest next lock.
    pub(super) charge: Option<(Pos, f32)>,
    pub(super) charge_ready: u64,
    /// StayBack: backed off last step.
    pub(super) backing: bool,
    /// Protect: on the way back to the leader.
    pub(super) reprotect: bool,
    /// StayCloseToSpawn: walking back, or resting until.
    pub(super) homing: bool,
    pub(super) home_ready: u64,
    /// Circle: clockwise, chosen once.
    pub(super) clockwise: Option<bool>,
    /// A sub-state and its start (the Kage Kami's Flying moves).
    pub(super) sub: u8,
    pub(super) sub_since: u64,
    /// Move: where this part ends.
    pub(super) waypoint: Option<Pos>,
    /// The next toss or minion of a slower clock (RockBombs, the coffin's Nosferatu).
    pub(super) next: u64,
}

const STILL: (Motion, f32) = (Motion::Stationary, 0.);
/// One world step, in seconds.
const STEP_S: f32 = 0.05;
fn toward(p: Pos) -> Motion {
    Motion::Protect {
        anchor: Anchor::Point { x: p.x, y: p.y },
        distance: 0.,
    }
}

impl World {
    pub(super) fn manor_toss(
        &mut self,
        parent: i32,
        kind: u16,
        position: Pos,
        lifetime: u64,
    ) -> Result<()> {
        // Phoenix TossEnemy lands after its flight timer, not alongside the telegraph.
        self.manor_toss_in(parent, kind, position, lifetime, 1500)
    }
    pub(super) fn manor_toss_in(
        &mut self,
        parent: i32,
        kind: u16,
        position: Pos,
        lifetime: u64,
        flight: u64,
    ) -> Result<()> {
        crate::encounter::validate(&self.content, kind)?;
        crate::loot::validate(&self.content, kind)?;
        if self.walkable(position) {
            ensure!(
                self.summon_occupancy() < self.summon_limit(),
                SummonBudget("Manor toss exceeds summon budget".into())
            );
            self.manor_births.push(Toss {
                parent,
                kind,
                position,
                deadline: self.now + flight,
                lifetime,
            });
        } else {
            tracing::debug!(parent, kind, ?position, "Manor toss has a blocked landing");
        }
        self.telegraph_throw(parent, position, 0xffffbf00);
        Ok(())
    }

    pub(super) fn manor_birth_step(&mut self) {
        let mut i = 0;
        while i < self.manor_births.len() {
            if self.manor_births[i].deadline > self.now {
                i += 1;
                continue;
            }
            let toss = self.manor_births.remove(i);
            if toss.kind == CREATURE && !self.entities.contains_key(&toss.parent) {
                tracing::debug!(
                    parent = toss.parent,
                    "Ruthven's death canceled his pending coffin"
                );
                continue;
            }
            if let Err(error) =
                self.manor_child(toss.parent, toss.kind, toss.position, Some(toss.lifetime))
            {
                tracing::error!(parent=toss.parent,kind=toss.kind,position=?toss.position,%error,"admitted Manor toss failed to land");
            }
        }
    }

    fn manor_child(
        &mut self,
        parent: i32,
        kind: u16,
        pos: Pos,
        lifetime: Option<u64>,
    ) -> Result<i32> {
        ensure!(
            self.summon_occupancy() < self.summon_limit(),
            SummonBudget("Manor summon budget exhausted".into())
        );
        ensure!(
            self.walkable(pos),
            "Manor summon {kind:#x} has blocked landing at {pos:?}"
        );
        crate::encounter::validate(&self.content, kind)?;
        crate::loot::validate(&self.content, kind)?;
        let child = self.spawn_entity(kind, pos, vec![])?;
        let e = self.entities.get_mut(&child).unwrap();
        e.activated = Some(self.now);
        e.parent.set(Some(parent), child, &mut self.timed_ids);
        e.expires
            .set(lifetime.map(|ms| self.now + ms), child, &mut self.timed_ids);
        Ok(child)
    }
    fn manor_clear_swarms(&mut self, boss: i32) {
        let roots: BTreeSet<_> = self
            .actors()
            .filter(|e| e.parent == Some(boss) && matches!(e.kind, SWARM | DECOY))
            .map(|e| e.id)
            .collect();
        let children: Vec<_> = self
            .actors()
            .filter(|e| {
                roots.contains(&e.id)
                    || e.parent.is_some_and(|p| roots.contains(&p))
                    || e.kind == BAT && e.parent == Some(boss)
            })
            .map(|e| e.id)
            .collect();
        for id in children {
            self.remove_entity(id);
        }
    }
    fn manor_brain(&mut self, id: i32) -> &mut Brain {
        self.entities
            .get_mut(&id)
            .expect("Manor actor missing")
            .manor
            .get_or_insert_with(Brain::default)
    }
    /// Enter `stage`: its clock restarts and every movement behaviour forgets the last state's lock.
    fn manor_enter(&mut self, id: i32, stage: u64) {
        let now = self.now;
        let e = self.entities.get_mut(&id).unwrap();
        e.stage = Some(stage);
        e.activated = Some(now);
        e.goal = None;
        let brain = e.manor.get_or_insert_with(Brain::default);
        *brain = Brain {
            rings: brain.rings,
            tick: now,
            next: now,
            clockwise: brain.clockwise,
            ..Brain::default()
        };
    }
    /// Release 7.0 MakeMinions with cooldown 0: one more `kind` child per 200 ms server tick while fewer than `most` live.
    fn manor_make(&mut self, parent: i32, kind: u16, most: usize, radius: f32) -> Result<()> {
        let now = self.now;
        let brain = self.manor_brain(parent);
        if now < brain.tick {
            return Ok(());
        }
        brain.tick = now + 200;
        let live = self
            .summoned_children(parent, kind)
            .filter(|e| self.actor_ids.contains(&e.id))
            .count();
        self.spawn_children(parent, kind, (live + 1).min(most), radius)
    }

    /// Release 7.0 `Follow`: chase a player within `acquire` for `duration`, then rest `cooldown`; inside `range` it yields to the next
    /// behaviour. `predictive` aims 0.8 s ahead of the player's motion.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn manor_follow(
        &mut self,
        id: i32,
        target: Option<Pos>,
        acquire: f32,
        range: f32,
        duration: u64,
        cooldown: u64,
        predictive: bool,
    ) -> Option<Pos> {
        let pos = self.entities[&id].pos;
        let lead = target.map(|t| if predictive { self.lead_point(t) } else { t });
        let now = self.now;
        let b = self.manor_brain(id);
        if !b.following && now < b.follow_until {
            return None;
        }
        if duration > 0 && b.following && now >= b.follow_until {
            b.following = false;
            b.follow_until = now + cooldown;
            return None;
        }
        let Some(t) = target.filter(|t| pos.distance(*t) <= acquire) else {
            if b.following {
                b.following = false;
                b.follow_until = now + cooldown;
            }
            return None;
        };
        if !b.following {
            b.following = true;
            b.follow_until = now + duration;
        }
        if pos.distance(t) < range { None } else { lead }
    }
    /// Release 7.0 `Charge`: lock the position of a player within `range`, run there, stop on arrival or once no longer closing, then
    /// wait `cooldown` before the next lock.
    pub(super) fn manor_charge(
        &mut self,
        id: i32,
        target: Option<Pos>,
        range: f32,
        cooldown: u64,
    ) -> Option<Pos> {
        let pos = self.entities[&id].pos;
        let now = self.now;
        let b = self.manor_brain(id);
        if let Some((goal, last)) = b.charge {
            let left = pos.distance(goal);
            if left >= 0.1 && left < last {
                b.charge = Some((goal, left));
                return Some(goal);
            }
            b.charge = None;
            b.charge_ready = now + cooldown;
            return None;
        }
        if now < b.charge_ready {
            return None;
        }
        b.charge_ready = now + cooldown;
        let goal = target.filter(|t| pos.distance(*t) <= range)?;
        b.charge = Some((goal, f32::INFINITY));
        Some(goal)
    }
    /// Release 7.0 `StayBack`: walk straight away from a player within `distance`. A wall that stopped the last step hands this step
    /// to the next behaviour.
    pub(super) fn manor_stay_back(
        &mut self,
        id: i32,
        target: Option<Pos>,
        distance: f32,
    ) -> Option<Pos> {
        let e = &self.entities[&id];
        let (pos, stuck) = (e.pos, e.last_step.x.hypot(e.last_step.y) < 1e-3);
        let b = self.manor_brain(id);
        let Some(t) = target.filter(|t| pos.distance(*t) <= distance) else {
            b.backing = false;
            return None;
        };
        if b.backing && stuck {
            b.backing = false;
            return None;
        }
        b.backing = true;
        Some(Pos {
            x: 2. * pos.x - t.x,
            y: 2. * pos.y - t.y,
        })
    }
    /// Release 7.0 `Circle`: keep `distance` from a player within `acquire`, moving round him at `speed` tiles/s.
    pub(super) fn manor_circle(
        &mut self,
        id: i32,
        target: Option<Pos>,
        acquire: f32,
        distance: f32,
        speed: f32,
    ) -> Option<Pos> {
        let pos = self.entities[&id].pos;
        let t = target.filter(|t| pos.distance(*t) <= acquire)?;
        let coin = self.rng.gen_bool(0.5);
        let clockwise = *self.manor_brain(id).clockwise.get_or_insert(coin);
        let angle = (pos.y - t.y).atan2(pos.x - t.x)
            + if clockwise { 1. } else { -1. } * speed * STEP_S / distance;
        Some(Pos {
            x: t.x + distance * angle.cos(),
            y: t.y + distance * angle.sin(),
        })
    }
    /// Release 7.0 `StayCloseToSpawn`: walk back to `home` once `range` or farther away; checked again 3 s after being near.
    fn manor_stay_close(&mut self, id: i32, home: Pos, range: f32) -> Option<Pos> {
        let pos = self.entities[&id].pos;
        let now = self.now;
        let b = self.manor_brain(id);
        if !b.homing && now < b.home_ready {
            return None;
        }
        if pos.distance(home) < range {
            b.homing = false;
            b.home_ready = now + 3000;
            return None;
        }
        b.homing = true;
        Some(home)
    }
    /// Release 7.0 `Protect`: back to `leader` once more than `range` off, until within `reprotect`.
    fn manor_protect(&mut self, id: i32, leader: Pos, range: f32, reprotect: f32) -> Option<Pos> {
        let distance = self.entities[&id].pos.distance(leader);
        let b = self.manor_brain(id);
        if distance > range {
            b.reprotect = true;
        }
        if !b.reprotect || distance < reprotect {
            b.reprotect = false;
            return None;
        }
        Some(leader)
    }
    /// Release 7.0 `Move`: `distance` tiles at `angle` from where the part starts.
    fn manor_move(&mut self, id: i32, angle: f32, distance: f32) -> Pos {
        let pos = self.entities[&id].pos;
        *self.manor_brain(id).waypoint.get_or_insert(Pos {
            x: pos.x + distance * angle.cos(),
            y: pos.y + distance * angle.sin(),
        })
    }

    pub(super) fn manor_mechanics(
        &mut self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, hp, stage) = (e.kind, e.hp, e.stage);
        let max = self.content.objects[&kind].hp;
        if matches!(kind, KAGE | MINE) {
            return self.manor_entry_mechanics(id, target, elapsed);
        }
        if kind == BOSS {
            return self.ruthven_mechanics(id, elapsed);
        }
        if kind == COFFIN && hp * 1000 < max * COFFIN_WAKE {
            match stage {
                // Release 7.0 state Ini: below 65 % a coin decides it. An impostor becomes a Coffin Creature that times out like
                // a thrown one (and was killed, not timed out, in uOYS8_HhIZ4 2012-08-29); `stage` Some(0) marks a coffin known to be real.
                None if self.rng.gen_bool(0.5) => {
                    let new = self.transform_fauna(id, CREATURE)?;
                    let e = self.entities.get_mut(&new).unwrap();
                    e.expires
                        .set(Some(self.now + CREATURE_LIFE_MS), new, &mut self.timed_ids);
                    tracing::info!(
                        entity = id,
                        replacement = new,
                        "false treasure coffin awakened without rewards"
                    );
                    return Ok(());
                }
                None | Some(0) => self.manor_enter(id, 1),
                _ => {}
            }
            // SpawnEnemies for 2 s, once (no second wave seen in 2012, RouEGVH0_eQ 2012-08-05): a Nosferatu (re-made 1 s on if
            // killed) and four makers of up to 8 Vampire Bat Swarmers each, one per maker per server tick.
            let e = &self.entities[&id];
            if e.stage == Some(1) {
                if elapsed >= COFFIN_WAVE_MS {
                    self.manor_enter(id, 2);
                    return Ok(());
                }
                if self.now >= self.manor_brain(id).next {
                    self.manor_brain(id).next = self.now + 1000;
                    self.spawn_children(id, 0x1728, 1, 2.)?;
                }
                if self.now >= self.manor_brain(id).tick {
                    self.manor_brain(id).tick = self.now + 200;
                    let live = self
                        .summoned_children(id, SWARMER)
                        .filter(|e| self.actor_ids.contains(&e.id))
                        .count();
                    self.spawn_children(id, SWARMER, (live + 4).min(32), 1.5)?;
                }
            }
        } else if kind == 0x1729 {
            self.guard_mechanics(id, target, elapsed)?;
        } else if matches!(kind, SWARM | DECOY) {
            self.manor_make(
                id,
                if kind == SWARM { ESCORT } else { CHASER },
                SWARM_SIZE,
                0.3,
            )?;
        } else if kind == ROCK && self.entities[&id].expires.is_none() {
            self.entities.get_mut(&id).unwrap().expires.set(
                Some(self.now + ROCK_FUSE_MS + 50),
                id,
                &mut self.timed_ids,
            );
        }
        Ok(())
    }

    /// The Armor Guard's Release 7.0 loop (manorOfTheImmortals.xml "Armor Guard"): Barrage, SlowShot or BombToss, each choosing one of the
    /// other two at random when it ends; it throws RockBombs only in BombToss.
    fn guard_mechanics(&mut self, id: i32, target: Option<Pos>, elapsed: u64) -> Result<()> {
        use manor::guard::*;
        let e = &self.entities[&id];
        let Some(stage) = e.stage else {
            self.manor_enter(id, BARRAGE);
            return Ok(());
        };
        if elapsed >= MS[stage as usize] {
            let coin = self.rng.gen_bool(0.5);
            let next = match (stage, coin) {
                (BARRAGE, true) | (BOMB_TOSS, true) => SLOW_SHOT,
                (BARRAGE, false) | (SLOW_SHOT, false) => BOMB_TOSS,
                _ => BARRAGE,
            };
            self.manor_enter(id, next);
            return Ok(());
        }
        let next = self.manor_brain(id).next;
        let e = &self.entities[&id];
        if stage == BOMB_TOSS
            && self.now >= next
            && e.conditions(self.now) & condition::bit(condition::STUNNED) == 0
            && let Some(site) =
                target.filter(|p| p.distance(e.pos) <= TOSS_RANGE && self.clear_line(e.pos, *p))
        {
            self.manor_toss(id, ROCK, site, ROCK_FUSE_MS + 50)?;
            self.manor_brain(id).next = self.now + TOSS_MS;
        }
        Ok(())
    }

    /// Lord Ruthven's states (`manor::ruthven`), entered at `activated`; `elapsed` is the time in the current one.
    fn ruthven_mechanics(&mut self, id: i32, elapsed: u64) -> Result<()> {
        use manor::ruthven::*;
        let max = self.content.objects[&BOSS].hp;
        let e = &self.entities[&id];
        let (hp, pos, stage) = (e.hp, e.pos, e.stage);
        let below = |gate: usize| hp * 1000 < max * GATES[gate];
        let creatures = self.actors().any(|e| e.kind == CREATURE);
        let rings = self.manor_brain(id).rings;
        let next = match stage {
            None => Some(DAGGERS + band(hp)),
            Some(s) if (DAGGERS..RINGS).contains(&s) => {
                if let Some(gate) = (0..3).find(|&g| !rings[g] && below(g)) {
                    Some(RINGS + gate as u64)
                } else if elapsed >= DAGGERS_MS && !creatures {
                    Some(THROW)
                } else if elapsed >= DAGGERS_MAX_MS {
                    Some(if hp * 10 < max * 8 { SWARMS } else { BATS })
                } else {
                    None
                }
            }
            Some(s) if (RINGS..THROW).contains(&s) => {
                let gate = (s - RINGS) as usize;
                (elapsed >= RINGS_MS[gate]).then_some(if gate == 2 || !creatures {
                    THROW
                } else {
                    SWARMS
                })
            }
            Some(THROW) => {
                (elapsed >= THROW_MS).then_some(if hp * 100 < max * 68 { SWARMS } else { BATS })
            }
            Some(BATS) => (elapsed >= BATS_MS).then_some(REFORM),
            Some(SWARMS) => (elapsed >= SWARMS_MS[4]).then_some(REFORM),
            Some(REFORM) => (elapsed >= REFORM_MS).then_some(DAGGERS + band(hp)),
            Some(other) => bail!("invalid Ruthven state {other}"),
        };
        if let Some(next) = next {
            if next == REFORM {
                // TurnBack orders every bat that follows him to Decay in a black Nova.
                self.manor_clear_swarms(id);
            }
            self.manor_enter(id, next);
            if (RINGS..THROW).contains(&next) {
                self.manor_brain(id).rings[(next - RINGS) as usize] = true;
            }
            tracing::info!(entity = id, stage = next, hp, "Ruthven state entered");
            return self.ruthven_mechanics(id, 0);
        }
        let stage = stage.expect("Ruthven state");
        // Only the dagger phase can be hurt: ThrowOff, ThrowCoffins and the walk back of DualSwarms are Invulnerable, the bat forms and
        // TurnBack Invincible. AltTexture 2 is the ritual sprite, 1 his invisible bat form.
        let swarmed = stage == SWARMS && elapsed >= SWARMS_MS[0];
        let (flag, texture) = match stage {
            RINGS..THROW => (condition::INVULNERABLE, 2),
            THROW => (condition::INVULNERABLE, 0),
            SWARMS if !swarmed => (condition::INVULNERABLE, 0),
            BATS | SWARMS => (condition::INVINCIBLE, 1),
            REFORM => (condition::INVINCIBLE, 0),
            _ => (0, 0),
        };
        let e = self.entities.get_mut(&id).unwrap();
        e.condition &=
            !(condition::bit(condition::INVULNERABLE) | condition::bit(condition::INVINCIBLE));
        if flag != 0 {
            e.condition |= condition::bit(flag);
        }
        e.extra_stats = vec![(61, texture)];
        match stage {
            THROW if elapsed >= POSITION_MS && !self.manor_brain(id).done => {
                self.manor_brain(id).done = true;
                // Four Coffin Creatures 8.5 tiles out at 0°, 90°, 180°, 270° (ObjectToss type auto). The period corridor tactic relies on
                // wall-bound throws failing, not being relocated: https://www.reddit.com/r/RotMG/comments/u6lp3/damn_those_lil_feratu/
                let sites = [0f32, 90., 180., 270.].map(|a| Pos {
                    x: pos.x + THROW_RANGE * a.to_radians().cos(),
                    y: pos.y + THROW_RANGE * a.to_radians().sin(),
                });
                let landed = sites.iter().filter(|p| self.walkable(**p)).count();
                ensure!(
                    self.summon_occupancy() + landed <= self.summon_limit(),
                    SummonBudget("Ruthven coffin formation exceeds summon budget".into())
                );
                for site in sites {
                    self.manor_toss_in(id, CREATURE, site, CREATURE_LIFE_MS, COFFIN_FLIGHT_MS)?;
                }
                tracing::info!(
                    entity = id,
                    attempted = 4,
                    landed,
                    x = pos.x,
                    y = pos.y,
                    "Ruthven coffin tosses scheduled"
                );
            }
            BATS => self.manor_make(id, BAT, BAT_ESCORT, 0.3)?,
            SWARMS if swarmed => {
                // Split: Bat Swarm 1 and 2 appear where he stands, and he makes his own group of 10.
                for anchor in [SWARM, DECOY] {
                    if !self
                        .actors()
                        .any(|e| e.kind == anchor && e.parent == Some(id))
                    {
                        self.manor_child(id, anchor, pos, None)?;
                    }
                }
                self.manor_make(id, BAT, SWARM_SIZE, 0.3)?;
                // Bat Swarm 1 tags the Coffin Creatures within 15 tiles "dontdie" from its Part until its Regroup (11 s after it appears),
                // so none of them times out meanwhile.
                let since = self.entities[&id]
                    .activated
                    .context("Ruthven state clock")?;
                let until = since + SWARMS_MS[0] + 11000;
                let leader = self
                    .actors()
                    .find(|e| e.kind == SWARM && e.parent == Some(id))
                    .map(|e| e.pos);
                if self.now < until
                    && let Some(leader) = leader
                {
                    let tagged: Vec<_> = self
                        .actors()
                        .filter(|e| {
                            e.kind == CREATURE
                                && e.pos.distance(leader) <= 15.
                                && e.expires.is_some_and(|t| t < until)
                        })
                        .map(|e| e.id)
                        .collect();
                    for creature in tagged {
                        self.entities.get_mut(&creature).unwrap().expires.set(
                            Some(until),
                            creature,
                            &mut self.timed_ids,
                        );
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn manor_movement(
        &mut self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> (Motion, f32) {
        let e = &self.entities[&id];
        let (kind, home) = (e.kind, e.home);
        match kind {
            KAGE => self.kage_movement(id, target),
            BOSS => self.ruthven_movement(id, target, elapsed),
            // His bats keep within 2 tiles of their leader and buzz about it in between.
            BAT | ESCORT | CHASER => {
                let Some(leader) = e.parent.and_then(|p| self.entities.get(&p)).map(|p| p.pos)
                else {
                    return STILL;
                };
                let speed = manor::profile(kind).speed;
                match self.manor_protect(id, leader, 2., 0.75) {
                    Some(p) => (toward(p), speed),
                    None => {
                        self.entities.get_mut(&id).unwrap().home = leader;
                        (Motion::Wander, speed)
                    }
                }
            }
            // Bat Swarm 1 parts east and Bat Swarm 2 north, 4 tiles at 10 tiles/s; both charge for 10 s and regroup where they appeared.
            SWARM | DECOY => {
                let speed = xml_speed(2.);
                if elapsed < 1000 {
                    let angle = if kind == SWARM { 0f32 } else { 270f32 };
                    (toward(self.manor_move(id, angle.to_radians(), 4.)), speed)
                } else if elapsed < 11000 {
                    self.manor_charge(id, target, 12., 0)
                        .map_or(STILL, |p| (toward(p), speed))
                } else {
                    (toward(home), speed)
                }
            }
            // Room and coffin Swarmers; the coffin wave flew ≈5.6 tiles/s (11 flights, YJQPDEw20f4 2012-10-03 t=160-171).
            SWARMER => {
                let wave = e
                    .parent
                    .and_then(|p| self.entities.get(&p))
                    .is_some_and(|p| p.kind == COFFIN);
                match self.manor_charge(id, target, 10., 600) {
                    Some(p) => (
                        toward(p),
                        if wave {
                            tiles_per_s(5.6)
                        } else {
                            manor::profile(kind).speed
                        },
                    ),
                    None => (Motion::Wander, tiles_per_s(6.25)),
                }
            }
            // Hit and run: Follow, then StayBack 8 (the Lesser Bald Vampire) or 2 (Lil Feratu), then Charge, then Wander.
            0x172c | FERATU => {
                let feratu = kind == FERATU;
                let walk = xml_speed(0.8);
                if let Some(p) = self.manor_follow(id, target, 10., 2., 2000, 2600, true) {
                    (toward(p), walk)
                } else if let Some(p) =
                    self.manor_stay_back(id, target, if feratu { 2. } else { 8. })
                {
                    (toward(p), walk)
                } else if let Some(p) = if feratu {
                    self.manor_charge(id, target, 8., 1000)
                } else {
                    self.manor_charge(id, target, 7., 1400)
                } {
                    (toward(p), xml_speed(if feratu { 1.25 } else { 0.8 }))
                } else {
                    (Motion::Wander, xml_speed(if feratu { 0.8 } else { 0.5 }))
                }
            }
            0x1728 if target.is_none() => STILL,
            _ => {
                let p = manor::profile(kind);
                (p.motion, p.speed)
            }
        }
    }
    fn ruthven_movement(&mut self, id: i32, target: Option<Pos>, elapsed: u64) -> (Motion, f32) {
        use manor::ruthven::*;
        let e = &self.entities[&id];
        let home = e.home;
        match e.stage.unwrap_or(DAGGERS) {
            // ThrowCoffins: StayCloseToSpawn at 6.5 tiles/s.
            THROW => (toward(home), xml_speed(1.3)),
            // TurnIntoBats: Charge at 9.25 tiles/s within 10 tiles, cooldown 0.
            BATS => self
                .manor_charge(id, target, 10., 0)
                .map_or(STILL, |p| (toward(p), xml_speed(1.85))),
            // DualSwarms: back to his spawn, split, part 4 tiles west, charge within 12 tiles inside a 15-tile leash, regroup.
            SWARMS => match elapsed {
                t if t < SWARMS_MS[0] => (toward(home), xml_speed(1.25)),
                t if t < SWARMS_MS[1] => STILL,
                t if t < SWARMS_MS[2] => (
                    toward(self.manor_move(id, 180f32.to_radians(), 4.)),
                    xml_speed(2.),
                ),
                t if t < SWARMS_MS[3] => {
                    if let Some(p) = self.manor_stay_close(id, home, 15.) {
                        (toward(p), xml_speed(2.4))
                    } else {
                        self.manor_charge(id, target, 12., 0)
                            .map_or(STILL, |p| (toward(p), xml_speed(2.)))
                    }
                }
                _ => (toward(home), xml_speed(2.)),
            },
            // ThrowOff and TurnBack stand still (YJQPDEw20f4 t=231.50-231.84: no motion through ring 1).
            RINGS..THROW | REFORM => STILL,
            // The daggers: within about 1 tile of one spot, ≤0.5 tiles/s (YJQPDEw20f4 2012-10-03 t=208.9-211.5, 229.5-232.0, rug-corner
            // track), where Release 7.0 wanders at 1.5 tiles/s inside 4 tiles of his spawn.
            _ => (
                Motion::WanderHome { radius: 1. },
                manor::profile(BOSS).speed,
            ),
        }
    }
    pub(super) fn manor_death(&mut self, e: &Entity) -> Result<()> {
        if e.kind == BOSS {
            // His bats go with him; his Coffin Creatures and Lil Feratus stay and keep attacking (2012 footage, 5 kills).
            self.manor_clear_swarms(e.id);
            let children: Vec<_> = self
                .actors()
                .filter(|x| x.parent == Some(e.id))
                .map(|x| (x.id, matches!(x.kind, CREATURE | FERATU)))
                .collect();
            for (child, stays) in children {
                if stays {
                    self.entities.get_mut(&child).unwrap().parent.set(
                        None,
                        child,
                        &mut self.timed_ids,
                    );
                } else {
                    self.remove_entity(child);
                }
            }
        } else if e.kind == CREATURE {
            // Four independent rolls of 50 %, 50 %, 40 % and 30 % (Release 7.0 server data (early 2013), manorOfTheImmortals.xml "Coffin
            // Creature" MetamorphoseAtDeath); an impostor's creature left at least 2 Lil Feratus (uOYS8_HhIZ4 2012-08-29).
            let count = FERATU_ROLLS
                .iter()
                .filter(|&&p| self.rng.gen_bool(p))
                .count();
            if count == 0 {
                return Ok(());
            }
            let sites: Vec<_> = (0..32)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 32.;
                    Pos {
                        x: e.pos.x + 0.2 * a.cos(),
                        y: e.pos.y + 0.2 * a.sin(),
                    }
                })
                .filter(|p| self.walkable(*p))
                .collect();
            ensure!(
                sites.len() >= count,
                "Coffin Creature brood has insufficient walkable positions"
            );
            ensure!(
                self.summon_occupancy() + count <= self.summon_limit(),
                SummonBudget("Coffin Creature brood exceeds summon budget".into())
            );
            for i in 0..count {
                let pos = sites[i * sites.len() / count];
                if let Some(parent) = *e.parent {
                    self.manor_child(parent, FERATU, pos, Some(30000))?;
                } else {
                    self.spawn_entity(FERATU, pos, vec![])?;
                }
            }
            tracing::debug!(entity = e.id, count, "Coffin Creature released Lil Feratus");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena() -> (World, i32) {
        let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
        let map = manor::generate(&content, 12351).unwrap();
        let mut world = World::new(content, Arc::new(map)).unwrap();
        world.name = "Manor of the Immortals".into();
        let boss = world.actors().find(|e| e.kind == BOSS).unwrap().id;
        (world, boss)
    }

    fn cohort(world: &World, boss: i32) -> BTreeSet<i32> {
        let roots: BTreeSet<_> = world
            .actors()
            .filter(|e| e.parent == Some(boss) && matches!(e.kind, SWARM | DECOY))
            .map(|e| e.id)
            .collect();
        world
            .actors()
            .filter(|e| roots.contains(&e.id) || e.parent.is_some_and(|id| roots.contains(&id)))
            .map(|e| e.id)
            .collect()
    }

    #[test]
    fn generated_bookshelves_protect_only_ordinary_walls() {
        let content = arena().0.content;
        let map = manor::generate(&content, 13166792894241567768).unwrap();
        let world = World::new(content, Arc::new(map)).unwrap();
        let mut counts = [0, 0];
        for e in world.actors().filter(|e| e.kind == BOOKCASE) {
            let secret = world.map.cells
                [(e.pos.y as i32 * world.map.width + e.pos.x as i32) as usize]
                .region
                == 250;
            counts[usize::from(secret)] += 1;
            assert_eq!(
                e.condition,
                if secret {
                    0
                } else {
                    condition::bit(condition::INVINCIBLE)
                }
            );
        }
        assert!(counts.iter().all(|count| *count > 0));
    }

    fn secret_bookshelf_view() -> (World, i32, i32, Pos) {
        let (mut world, _) = arena();
        let (wall, outside, inside) = world
            .actors()
            .filter(|e| {
                e.kind == BOOKCASE && world.map.cell(e.pos.x, e.pos.y).unwrap().region == 250
            })
            .find_map(|e| {
                [(0., 1.), (1., 0.)].into_iter().find_map(|(dx, dy)| {
                    let outside = Pos {
                        x: e.pos.x + dx,
                        y: e.pos.y + dy,
                    };
                    let inside = Pos {
                        x: e.pos.x - dx,
                        y: e.pos.y - dy,
                    };
                    (world.walkable(outside) && world.walkable(inside))
                        .then_some((e.id, outside, inside))
                })
            })
            .expect("generated Manor has a secret bookshelf between walkable tiles");
        assert!(world.content.objects[&BOOKCASE].blocks_sight);
        assert_eq!(world.entities[&wall].hp, 3000);
        assert_eq!(world.entities[&wall].condition, 0);
        let (fixture, player) = super::super::movement_tests::fixture(0x18, false);
        let player = world
            .enter(fixture.players[&player].character.clone(), None)
            .unwrap();
        world.players.get_mut(&player).unwrap().pos = outside;
        eprintln!(
            "Manor seed 12351: wall={:?}, outside={outside:?}, inside={inside:?}",
            world.entities[&wall].pos
        );
        (world, player, wall, inside)
    }

    #[test]
    fn manor_secret_bookshelf_hides_unexplored_tiles_and_actors_until_opened() {
        let (mut world, player, wall, inside) = secret_bookshelf_view();
        let tile = (inside.x as i16, inside.y as i16);
        let wall_pos = world.entities[&wall].pos;
        let wall_tile = (wall_pos.x as i16, wall_pos.y as i16);
        let marker = world.spawn_entity(ROCK, inside, vec![]).unwrap();
        let outside = world.players[&player].pos;
        assert!(
            !world
                .sight_from((outside.x as i32, outside.y as i32))
                .unwrap()
                .contains(&tile)
        );
        assert_ne!(world.quest_target(player), Some(marker));
        world.updates(player, true).unwrap();
        let p = &world.players[&player];
        assert!(
            p.known.contains(&wall),
            "the unopened bookshelf face must be visible"
        );
        assert!(p.tiles.contains(&wall_tile));
        assert!(
            !p.tiles.contains(&tile),
            "unopened Manor bookshelf leaked terrain behind it"
        );
        assert!(
            !p.known.contains(&marker),
            "unopened Manor bookshelf leaked an actor behind it"
        );
        world.remove_entity(wall);
        world.updates(player, false).unwrap();
        let p = &world.players[&player];
        assert_eq!((p.pos.x, p.pos.y), (outside.x, outside.y));
        assert!(
            p.tiles.contains(&tile),
            "opened bookshelf did not reveal terrain to a stationary player"
        );
        assert!(p.known.contains(&marker));
        assert!(!p.known.contains(&wall));
    }

    #[test]
    fn manor_secret_room_refuses_a_blink_until_its_bookshelf_opens() {
        use super::super::sight::tests::{blink, refused};
        const CLOAK: u16 = 0xa5a;
        let (mut world, player, wall, inside) = secret_bookshelf_view();
        refused(&mut world, player, CLOAK, inside);
        world.remove_entity(wall);
        blink(&mut world, player, CLOAK, inside).unwrap();
        let p = &world.players[&player];
        assert_eq!((p.pos.x, p.pos.y), (inside.x, inside.y));
    }

    #[test]
    fn manor_secret_bookshelf_removal_invalidates_stationary_tile_scan() {
        let (mut world, player, wall, _) = secret_bookshelf_view();
        world.updates(player, true).unwrap();
        assert!(world.players[&player].tile_scan.is_some());
        world.remove_entity(wall);
        assert_eq!(
            world.players[&player].tile_scan, None,
            "Manor bookshelf removal retained the closed-room scan"
        );
    }

    #[test]
    fn manor_admitted_staff_projectiles_defeat_original_bookshelf_and_open_sight() {
        let (fixture, _) = super::super::movement_tests::fixture(0x18, false);
        let mut map = (*fixture.map).clone();
        for y in 0..map.height {
            let cell = &mut map.cells[(y * map.width + 10) as usize];
            cell.object = Some(if y == 8 { BOOKCASE } else { 0x180a });
            cell.region = if y == 8 { 250 } else { 0 };
        }
        let mut world = World::new(fixture.content.clone(), Arc::new(map)).unwrap();
        world.name = "Manor of the Immortals".into();
        world.encounter = true;
        let outside = Pos { x: 8.5, y: 8.5 };
        let wall_pos = Pos { x: 10.5, y: 8.5 };
        let inside = (11, 8);
        let wall = world
            .actors()
            .find(|e| e.kind == BOOKCASE && e.pos.distance(wall_pos) == 0.)
            .unwrap()
            .id;
        assert_eq!(world.map.cell(wall_pos.x, wall_pos.y).unwrap().region, 250);
        assert_eq!(world.entities[&wall].hp, 3000);
        assert_eq!(world.entities[&wall].condition, 0);
        let mut character =
            Character::fresh(world.content.get(crate::content::WIZARD).unwrap()).unwrap();
        character.id = 1384;
        character.account = 1;
        character.name = "ManorStaff".into();
        character.items.fill(-1);
        character.items[0] = 0xb08;
        character
            .gain_experience(
                &world.content,
                crate::store::level_start(20).unwrap(),
                &mut rand::rngs::StdRng::seed_from_u64(1384),
            )
            .unwrap();
        let player = world
            .enter_at(
                character,
                None,
                Some(outside),
                AccountPresentation {
                    guild: None,
                    credits: 0,
                    fame: 0,
                    best_fame: BTreeMap::new(),
                },
                false,
            )
            .unwrap();
        assert_eq!(world.players[&player].character.level, 20);
        assert_eq!(world.players[&player].character.shots, 0);
        assert_eq!(world.players[&player].character.hits, 0);
        assert_eq!(world.players[&player].conditions(world.now), 0);
        world.updates(player, true).unwrap();
        assert!(world.players[&player].known.contains(&wall));
        assert!(!world.players[&player].tiles.contains(&inside));
        let start = Pos {
            x: outside.x + 0.3,
            y: outside.y,
        };
        let mut damaged = false;
        for _ in 0..40 {
            if !world.entities.contains_key(&wall) {
                break;
            }
            for _ in 0..2 {
                let bullet = world.players[&player].next_bullet;
                world
                    .shoot(player, world.now as i32, bullet, 0xb08, start, 0.)
                    .unwrap();
            }
            for _ in 0..10 {
                world.step();
                let p = &world.players[&player];
                assert!(
                    p.character.alive && p.character.hp > 0 && !p.death_pending,
                    "engine player became terminal: time={} hp={} alive={} pending={}",
                    world.now,
                    p.character.hp,
                    p.character.alive,
                    p.death_pending
                );
                if let Some(e) = world.entities.get(&wall) {
                    if e.hp < 3000 {
                        assert!(e.hp > 0);
                        assert_eq!(e.damage.get(&1384), Some(&(3000 - e.hp)));
                        assert!(p.character.hits > 0 && p.character.lifetime.projectile_hits > 0);
                        damaged = true;
                    }
                } else {
                    break;
                }
            }
        }
        assert!(
            damaged,
            "no surviving original-wall projectile damage observed"
        );
        assert!(
            !world.entities.contains_key(&wall),
            "staff did not defeat original bookshelf"
        );
        world.updates(player, false).unwrap();
        let p = &world.players[&player];
        assert_eq!((p.pos.x, p.pos.y), (outside.x, outside.y));
        assert!(p.tiles.contains(&inside));
        assert!(!p.known.contains(&wall));
        assert!(p.character.shots > 0 && p.character.lifetime.projectile_hits > 0);
        assert!(p.character.kills > 0 && p.character.lifetime.kills > 0);
        assert_eq!(p.character.manors, 0);
        eprintln!(
            "engine staff bookshelf: time={}ms shots={} hits={} projectile_hits={} kills={}",
            world.now,
            p.character.shots,
            p.character.hits,
            p.character.lifetime.projectile_hits,
            p.character.kills
        );
    }

    /// Sorted distinct shot angles in whole degrees.
    fn degrees(shots: Vec<(u8, f32)>) -> Vec<i32> {
        let mut out: Vec<i32> = shots
            .iter()
            .map(|s| s.1.to_degrees().rem_euclid(360.).round() as i32 % 360)
            .collect();
        out.sort();
        out.dedup();
        out
    }
    /// Put Ruthven at `hp` into `stage`, entered now.
    fn enter(world: &mut World, boss: i32, stage: u64, hp: i32) {
        world.entities.get_mut(&boss).unwrap().hp = hp;
        world.manor_enter(boss, stage);
    }
    /// One mechanics step `ms` into Ruthven's current state; the state he is in afterwards.
    fn after(world: &mut World, boss: i32, ms: u64) -> u64 {
        world.now = world.entities[&boss].activated.unwrap() + ms;
        world.manor_mechanics(boss, None, ms).unwrap();
        world.entities[&boss].stage.unwrap()
    }
    fn hall() -> (World, i32) {
        let (mut world, player) = crate::world::movement_tests::fixture(0x18, false);
        world.name = "Manor of the Immortals".into();
        world.encounter = true;
        (world, player)
    }
    fn same(a: Pos, b: Pos) -> bool {
        a.distance(b) < 1e-4
    }
    fn point(motion: Motion) -> Pos {
        let Motion::Protect {
            anchor: Anchor::Point { x, y },
            ..
        } = motion
        else {
            panic!("{motion:?} is not a walk to a point")
        };
        Pos { x, y }
    }

    #[test]
    fn treasure_coffins_wake_below_65_percent_into_one_wave_or_a_creature() {
        let (mut world, _) = hall();
        let site = Pos { x: 16.5, y: 16.5 };
        let coffin = world.spawn_entity(COFFIN, site, vec![]).unwrap();
        // `stage` Some(0): known to be real.
        world.entities.get_mut(&coffin).unwrap().stage = Some(0);
        world.entities.get_mut(&coffin).unwrap().hp = 13000;
        world.manor_mechanics(coffin, None, 0).unwrap();
        assert_eq!(world.entities[&coffin].stage, Some(0), "65 % exactly");
        world.entities.get_mut(&coffin).unwrap().hp = 12999;
        let children = |world: &World, kind| {
            world
                .actors()
                .filter(|e| e.parent == Some(coffin) && e.kind == kind)
                .count()
        };
        // SpawnEnemies: a Nosferatu, and four makers of up to 8 Swarmers adding one each per server tick, for 2 s.
        let mut bats = 0;
        for t in (0..=3000).step_by(50) {
            world.now = 1000 + t;
            world.manor_mechanics(coffin, None, t).unwrap();
            let now = children(&world, SWARMER);
            assert!(now - bats <= 4 && now <= 32, "{t} ms: {bats} -> {now}");
            if t == 0 {
                assert_eq!(now, 4);
            }
            bats = now;
        }
        assert_eq!((bats, children(&world, 0x1728)), (32, 1));
        assert_eq!(world.entities[&coffin].stage, Some(2));
        // No second wave: bats killed after the 2 s are not replaced.
        let some: Vec<_> = world
            .actors()
            .filter(|e| e.parent == Some(coffin) && e.kind == SWARMER)
            .map(|e| e.id)
            .take(10)
            .collect();
        for id in some {
            world.remove_entity(id);
        }
        world.manor_mechanics(coffin, None, 3050).unwrap();
        assert_eq!(children(&world, SWARMER), 22);
        // One coffin in two is an impostor: a Coffin Creature that times out after 20 s.
        let mut impostors = 0;
        for seed in 0..60 {
            world.rng = rand::rngs::StdRng::seed_from_u64(seed);
            let other = world.spawn_entity(COFFIN, site, vec![]).unwrap();
            world.entities.get_mut(&other).unwrap().hp = 12999;
            world.manor_mechanics(other, None, 0).unwrap();
            if world.entities.contains_key(&other) {
                assert_eq!(world.entities[&other].stage, Some(1));
                let brood: Vec<_> = world
                    .actors()
                    .filter(|e| e.parent == Some(other))
                    .map(|e| e.id)
                    .chain([other])
                    .collect();
                for id in brood {
                    world.remove_entity(id);
                }
            } else {
                impostors += 1;
                let creature = world
                    .actors()
                    .find(|e| e.kind == CREATURE)
                    .expect("impostor creature")
                    .id;
                assert!(world.entities[&creature].expires == Some(world.now + CREATURE_LIFE_MS));
                world.remove_entity(creature);
            }
        }
        assert!((18..=42).contains(&impostors), "{impostors} of 60");
    }

    #[test]
    fn coffin_creatures_release_up_to_four_lil_feratus() {
        let (mut world, _) = hall();
        let mut counts = [0usize; 5];
        for _ in 0..1000 {
            let creature = world
                .spawn_entity(CREATURE, Pos { x: 16.5, y: 16.5 }, vec![])
                .unwrap();
            let dead = world.remove_entity(creature);
            world.manor_death(&dead).unwrap();
            let brood: Vec<_> = world
                .actors()
                .filter(|e| e.kind == FERATU)
                .map(|e| e.id)
                .collect();
            counts[brood.len()] += 1;
            for id in brood {
                world.remove_entity(id);
            }
        }
        // Rolls of 50 %, 50 %, 40 % and 30 %: none with P 0.105, all four with P 0.03, 1.7 on average.
        let mean = counts.iter().enumerate().map(|(n, c)| n * c).sum::<usize>() as f64 / 1000.;
        assert!((1.6..1.8).contains(&mean), "{counts:?}");
        assert!(
            (60..150).contains(&counts[0]) && counts[4] > 0,
            "{counts:?}"
        );
    }

    #[test]
    fn manor_bats_move_at_their_2012_speeds() {
        // Tiles per second: `profile()` divides by 1.5 and the engine divides by 1.5 again.
        let tiles = |kind| manor::profile(kind).speed / 1.5;
        for (kind, speed) in [
            (SWARMER, 6.5),
            (BAT, 6.),
            (CHASER, 6.),
            (ESCORT, 6.),
            (SWARM, 10.),
            (DECOY, 10.),
        ] {
            assert!(
                (tiles(kind) - speed).abs() < 1e-4,
                "{kind:#x} moves {} tiles/s",
                tiles(kind)
            );
        }
        // Through the engine, one second of ticks: a room Swarmer charges a player 9 tiles off, a coffin-wave one at its slower
        // speed, and Ruthven's bats fly back to their leader 24 tiles off.
        for (kind, leader, speed) in [
            (SWARMER, None, 6.5),
            (SWARMER, Some(Pos { x: 28.5, y: 28.5 }), 5.6),
            (BAT, Some(Pos { x: 28.5, y: 16.5 }), 6.),
            (ESCORT, Some(Pos { x: 28.5, y: 16.5 }), 6.),
        ] {
            let (mut world, player) = hall();
            world.players.get_mut(&player).unwrap().pos = Pos { x: 13.5, y: 16.5 };
            let bat = world
                .spawn_entity(kind, Pos { x: 4.5, y: 16.5 }, vec![])
                .unwrap();
            if let Some(site) = leader {
                // A coffin stands still, so it serves as either kind's leader here.
                let leader = world.spawn_entity(COFFIN, site, vec![]).unwrap();
                world.entities.get_mut(&bat).unwrap().parent.set(
                    Some(leader),
                    bat,
                    &mut world.timed_ids,
                );
            }
            world.now += 50;
            world.npc_step();
            let start = world.entities[&bat].pos;
            for _ in 0..20 {
                world.now += 50;
                world.npc_step();
            }
            let moved = world.entities[&bat].pos.x - start.x;
            assert!(
                (moved - speed).abs() < 0.05 * speed,
                "{kind:#x} moved {moved} tiles in one second"
            );
        }
    }

    #[test]
    fn ruthven_wakes_at_9_tiles_or_once_hurt() {
        for (distance, hurt, wakes) in [
            (9.5, false, false),
            (8.5, false, true),
            (12., true, true),
            (12., false, false),
        ] {
            let (mut world, player) = hall();
            let pos = world.players[&player].pos;
            let boss = world
                .spawn_entity(
                    BOSS,
                    Pos {
                        x: pos.x + distance,
                        y: pos.y,
                    },
                    vec![],
                )
                .unwrap();
            if hurt {
                // 99.5 % of 15000 is 14925.
                world.entities.get_mut(&boss).unwrap().hp = 14924;
            }
            for _ in 0..4 {
                world.now += 50;
                world.npc_step();
            }
            assert_eq!(
                world.entities[&boss].activated.is_some(),
                wakes,
                "{distance} tiles, hurt {hurt}"
            );
            if wakes {
                assert_eq!(world.entities[&boss].stage, Some(manor::ruthven::DAGGERS));
            }
        }
    }

    #[test]
    fn ruthven_rings_only_the_first_time_his_hp_crosses_each_gate() {
        use manor::ruthven::*;
        let (mut world, boss) = arena();
        // He wakes into his dagger phase; at full HP, with no Coffin Creature about, he throws after 3 s.
        world.manor_mechanics(boss, None, 0).unwrap();
        assert_eq!(world.entities[&boss].stage, Some(DAGGERS));
        assert_eq!(after(&mut world, boss, 2950), DAGGERS);
        assert_eq!(after(&mut world, boss, DAGGERS_MS), THROW);
        // Below 65 % the daggers give way to 2 s of rings at once, then the throw.
        enter(&mut world, boss, DAGGERS, 9749);
        assert_eq!(after(&mut world, boss, 50), RINGS);
        assert_eq!(world.manor_brain(boss).rings, [true, false, false]);
        let e = &world.entities[&boss];
        assert_ne!(e.condition & condition::bit(condition::INVULNERABLE), 0);
        assert_eq!(e.extra_stats, vec![(61, 2)]);
        assert_eq!(after(&mut world, boss, 1950), RINGS);
        assert_eq!(after(&mut world, boss, RINGS_MS[0]), THROW);
        // That gate never rings again.
        enter(&mut world, boss, DAGGERS + 1, 9000);
        assert_eq!(after(&mut world, boss, 50), DAGGERS + 1);
        let invulnerable =
            condition::bit(condition::INVULNERABLE) | condition::bit(condition::INVINCIBLE);
        assert_eq!(world.entities[&boss].condition & invulnerable, 0);
        // A fall past two gates rings them one dagger phase at a time; the 8 % gate rings for 3 s.
        enter(&mut world, boss, DAGGERS + 2, 1000);
        assert_eq!(after(&mut world, boss, 50), RINGS + 1);
        enter(&mut world, boss, DAGGERS + 2, 1000);
        assert_eq!(after(&mut world, boss, 50), RINGS + 2);
        assert_eq!(world.manor_brain(boss).rings, [true; 3]);
        assert_eq!(after(&mut world, boss, 2950), RINGS + 2);
        assert_eq!(after(&mut world, boss, RINGS_MS[2]), THROW);
        enter(&mut world, boss, DAGGERS + 2, 1000);
        assert_eq!(after(&mut world, boss, 50), DAGGERS + 2);
    }

    #[test]
    fn ruthven_skips_his_throw_while_a_coffin_creature_lives() {
        use manor::ruthven::*;
        let (mut world, boss) = arena();
        let home = world.entities[&boss].home;
        world.spawn_entity(CREATURE, home, vec![]).unwrap();
        // The daggers run on to 7 s, then the bats: one group from 80 % HP up, three below.
        for (hp, form) in [(15000, BATS), (11999, SWARMS)] {
            enter(&mut world, boss, DAGGERS, hp);
            assert_eq!(after(&mut world, boss, DAGGERS_MS), DAGGERS);
            assert_eq!(after(&mut world, boss, DAGGERS_MAX_MS - 50), DAGGERS);
            assert_eq!(after(&mut world, boss, DAGGERS_MAX_MS), form);
        }
        // After the 65 % and 35 % rings he goes straight to his three groups; after the 8 % rings he throws anyway.
        for (gate, next) in [(0, SWARMS), (1, SWARMS), (2, THROW)] {
            enter(&mut world, boss, RINGS + gate, 1000);
            assert_eq!(after(&mut world, boss, RINGS_MS[gate as usize]), next);
        }
        // After a throw: one group from 68 % HP up, three below. Each form ends in TurnBack, then the daggers.
        for (hp, form) in [(10200, BATS), (10199, SWARMS)] {
            enter(&mut world, boss, THROW, hp);
            assert_eq!(after(&mut world, boss, THROW_MS - 50), THROW);
            assert_eq!(after(&mut world, boss, THROW_MS), form);
        }
        enter(&mut world, boss, BATS, 15000);
        assert_eq!(after(&mut world, boss, BATS_MS - 50), BATS);
        assert_eq!(after(&mut world, boss, BATS_MS), REFORM);
        enter(&mut world, boss, SWARMS, 15000);
        assert_eq!(after(&mut world, boss, SWARMS_MS[4] - 50), SWARMS);
        assert_eq!(after(&mut world, boss, SWARMS_MS[4]), REFORM);
        let e = &world.entities[&boss];
        assert_ne!(e.condition & condition::bit(condition::INVINCIBLE), 0);
        assert_eq!(e.extra_stats, vec![(61, 0)]);
        assert_eq!(after(&mut world, boss, REFORM_MS - 50), REFORM);
        // Two thirds of his HP picks the 5-dagger band; above 65 % no gate rings.
        world.entities.get_mut(&boss).unwrap().hp = 10000;
        assert_eq!(after(&mut world, boss, REFORM_MS), DAGGERS + 1);
    }

    #[test]
    fn ruthven_walks_home_then_throws_four_coffins_8_5_tiles_out() {
        use manor::ruthven::*;
        let (mut world, boss) = arena();
        let home = world.entities[&boss].home;
        enter(&mut world, boss, THROW, 15000);
        // ThrowCoffins: Invulnerable in his own sprite, back to his spawn at 6.5 tiles/s.
        let (motion, speed) = world.manor_movement(boss, None, 0);
        assert!(same(point(motion), home));
        assert!((speed / 1.5 - 6.5).abs() < 1e-4);
        assert_eq!(after(&mut world, boss, POSITION_MS - 50), THROW);
        assert!(world.manor_births.is_empty());
        let e = &world.entities[&boss];
        assert_ne!(e.condition & condition::bit(condition::INVULNERABLE), 0);
        assert_eq!(e.extra_stats, vec![(61, 0)]);
        assert_eq!(after(&mut world, boss, POSITION_MS), THROW);
        let sites: Vec<_> = [0f32, 90., 180., 270.]
            .map(|a| Pos {
                x: home.x + 8.5 * a.to_radians().cos(),
                y: home.y + 8.5 * a.to_radians().sin(),
            })
            .into_iter()
            .filter(|p| world.walkable(*p))
            .collect();
        assert!(!sites.is_empty());
        assert_eq!(world.manor_births.len(), sites.len());
        for (toss, site) in world.manor_births.iter().zip(&sites) {
            assert_eq!((toss.kind, toss.lifetime), (CREATURE, CREATURE_LIFE_MS));
            assert!(toss.position.distance(*site) < 1e-3);
        }
        // Once per ThrowCoffins.
        assert_eq!(after(&mut world, boss, POSITION_MS + 150), THROW);
        assert_eq!(world.manor_births.len(), sites.len());
    }

    #[test]
    fn ruthven_bat_forms_grow_one_bat_per_server_tick_and_turn_back_clears_them() {
        use manor::ruthven::*;
        let (mut world, boss) = arena();
        let home = world.entities[&boss].home;
        let mine = |world: &World, kind| {
            world
                .actors()
                .filter(|e| e.kind == kind && e.parent == Some(boss))
                .count()
        };
        // Another Ruthven's groups are not his.
        let other = world.spawn_entity(BOSS, home, vec![]).unwrap();
        enter(&mut world, other, SWARMS, 9000);
        after(&mut world, other, SWARMS_MS[0]);
        let foreign = cohort(&world, other);
        assert_eq!(foreign.len(), 2);
        // TurnIntoBats: Invincible and invisible, 15 Vampire Bats, one per 200 ms.
        enter(&mut world, boss, BATS, 15000);
        for t in (0..4000).step_by(50) {
            after(&mut world, boss, t);
            assert_eq!(
                mine(&world, BAT),
                (t as usize / 200 + 1).min(BAT_ESCORT),
                "{t} ms"
            );
        }
        let e = &world.entities[&boss];
        assert_ne!(e.condition & condition::bit(condition::INVINCIBLE), 0);
        assert_eq!(e.extra_stats, vec![(61, 1)]);
        // He charges a player within 10 tiles at 9.25 tiles/s, and nobody farther.
        let pos = world.entities[&boss].pos;
        let near = Pos {
            x: pos.x + 5.,
            y: pos.y,
        };
        let (motion, speed) = world.manor_movement(boss, Some(near), 0);
        assert!(same(point(motion), near));
        assert!((speed / 1.5 - 9.25).abs() < 1e-4);
        world.manor_brain(boss).charge = None;
        let far = Pos {
            x: pos.x + 11.,
            y: pos.y,
        };
        assert_eq!(
            world.manor_movement(boss, Some(far), 0).0,
            Motion::Stationary
        );
        assert_eq!(after(&mut world, boss, BATS_MS), REFORM);
        assert_eq!(mine(&world, BAT), 0);
        // DualSwarms: 1.6 s back to his spawn, Invulnerable and visible; then Bat Swarm 1 and 2 appear and three groups of 10 grow.
        enter(&mut world, boss, SWARMS, 9000);
        after(&mut world, boss, SWARMS_MS[0] - 50);
        assert_eq!(cohort(&world, boss).len() + mine(&world, BAT), 0);
        assert_ne!(
            world.entities[&boss].condition & condition::bit(condition::INVULNERABLE),
            0
        );
        assert!(same(point(world.manor_movement(boss, None, 0).0), home));
        for t in (SWARMS_MS[0]..SWARMS_MS[0] + 3000).step_by(50) {
            after(&mut world, boss, t);
            let leaders: Vec<_> = world
                .actors()
                .filter(|e| matches!(e.kind, SWARM | DECOY) && e.parent == Some(boss))
                .map(|e| e.id)
                .collect();
            for leader in leaders {
                world
                    .manor_mechanics(leader, None, t - SWARMS_MS[0])
                    .unwrap();
            }
        }
        assert_eq!(
            (mine(&world, SWARM), mine(&world, DECOY), mine(&world, BAT)),
            (1, 1, SWARM_SIZE)
        );
        assert_eq!(cohort(&world, boss).len(), 2 + 2 * SWARM_SIZE);
        let e = &world.entities[&boss];
        assert_ne!(e.condition & condition::bit(condition::INVINCIBLE), 0);
        assert_eq!(e.extra_stats, vec![(61, 1)]);
        // Bat Swarm 1 parts 4 tiles east and Bat Swarm 2 4 tiles north at 10 tiles/s; he parts 4 tiles west.
        for (kind, dx, dy) in [(SWARM, 4., 0.), (DECOY, 0., -4.)] {
            let leader = world
                .actors()
                .find(|e| e.kind == kind && e.parent == Some(boss))
                .unwrap()
                .id;
            let from = world.entities[&leader].pos;
            let (motion, speed) = world.manor_movement(leader, None, 0);
            let to = point(motion);
            assert!((to.x - from.x - dx).abs() < 1e-3 && (to.y - from.y - dy).abs() < 1e-3);
            assert!((speed / 1.5 - 10.).abs() < 1e-4);
        }
        let from = world.entities[&boss].pos;
        let to = point(world.manor_movement(boss, None, SWARMS_MS[1]).0);
        assert!((from.x - to.x - 4.).abs() < 1e-3 && (to.y - from.y).abs() < 1e-3);
        // TurnBack removes all three groups and leaves the other Ruthven's alone.
        assert_eq!(after(&mut world, boss, SWARMS_MS[4]), REFORM);
        assert!(cohort(&world, boss).is_empty() && mine(&world, BAT) == 0);
        assert_eq!(cohort(&world, other), foreign);
    }

    #[test]
    fn ruthven_dual_swarms_keep_his_coffin_creatures_until_the_regroup() {
        use manor::ruthven::*;
        let (mut world, boss) = arena();
        let home = world.entities[&boss].home;
        enter(&mut world, boss, SWARMS, 9000);
        let since = world.entities[&boss].activated.unwrap();
        let creature = world
            .manor_child(boss, CREATURE, home, Some(SWARMS_MS[0] + 3000))
            .unwrap();
        for t in (0..=SWARMS_MS[0] + 200).step_by(50) {
            after(&mut world, boss, t);
        }
        // Bat Swarm 1 appeared at 1.6 s and regroups 11 s later; the creature's 20 s ran out meanwhile.
        assert!(world.entities[&creature].expires == Some(since + SWARMS_MS[0] + 11000));
    }

    #[test]
    fn ruthven_daggers_and_rings_follow_his_state() {
        use crate::encounter::attacks::{Prediction, manor_schedule};
        use manor::ruthven::*;
        // Daggers every 0.45 s within 8 tiles, led by 0.8 s, 3 × 12°, 5 × 15° or a ring of 18.
        for (band, count, gap) in [(0, 3, 12.), (1, 5, 15.), (2, 18, 20.)] {
            let schedule = manor_schedule(BOSS, DAGGERS + band, 0);
            assert_eq!(schedule.attacks.len(), 1);
            let a = schedule.attacks[0];
            assert_eq!((a.count, a.interval, a.range), (count, Some(450), 8.));
            assert!((a.gap.to_degrees() - gap).abs() < 1e-4);
            assert!(matches!(a.predict, Prediction::Ahead(c) if c == 1.) && a.sight);
        }
        assert_eq!(
            degrees(manor_schedule(BOSS, DAGGERS + 2, 0).snapshot(0.)).len(),
            18
        );
        // 2 rings at 65 %, 3 at 35 %, 5 at 8 % (24 and 12 shots by turns), every other one 8° round, from 0.2 s.
        for (gate, expected) in [
            (0, vec![(200, 24, 0), (1000, 24, 8)]),
            (1, vec![(200, 24, 0), (600, 24, 8), (1000, 24, 0)]),
            (
                2,
                vec![
                    (200, 24, 0),
                    (600, 12, 8),
                    (1000, 24, 0),
                    (1400, 12, 8),
                    (1800, 24, 0),
                ],
            ),
        ] {
            assert_eq!(
                manor_schedule(BOSS, RINGS + gate, 0).attacks.len(),
                expected.len()
            );
            for (at, shots, turn) in expected {
                let ring = manor_schedule(BOSS, RINGS + gate, at).snapshot(0.);
                assert!(ring.iter().all(|s| s.0 == 1));
                let step = 360 / shots;
                assert_eq!(
                    degrees(ring),
                    (0..shots).map(|i| turn + i * step).collect::<Vec<_>>(),
                    "gate {gate} at {at} ms"
                );
            }
        }
        for stage in [0, THROW, BATS, SWARMS, REFORM] {
            assert!(manor_schedule(BOSS, stage, 500).attacks.is_empty());
        }
    }

    #[test]
    fn ruthven_daggers_lead_the_player_and_need_a_clear_line() {
        use crate::encounter::attacks::manor_schedule;
        use manor::ruthven::*;
        let (mut world, player) = crate::world::movement_tests::fixture(0x18, true);
        world.name = "Manor of the Immortals".into();
        world.now = 5000;
        let target = world.players[&player].pos;
        let p = world.players.get_mut(&player).unwrap();
        p.motion.velocity = Pos { x: 5., y: 0. };
        p.motion.at = 5000;
        // 5 tiles south of a player walking east at 5 tiles/s, he aims 4 tiles ahead of him.
        let boss = world
            .spawn_entity(
                BOSS,
                Pos {
                    x: target.x,
                    y: target.y + 5.,
                },
                vec![],
            )
            .unwrap();
        let schedule = manor_schedule(BOSS, DAGGERS, 0);
        let shots = world
            .scheduled_attacks(boss, Some(target), &schedule)
            .unwrap();
        assert_eq!(shots.len(), 3);
        let expected = (-5f32).atan2(4.);
        assert!((shots[1].1 - expected).abs() < 1e-4, "{}", shots[1].1);
        // Nothing beyond 8 tiles, or through the void tile at (9, 8).
        for site in [
            Pos {
                x: target.x,
                y: target.y + 8.5,
            },
            Pos {
                x: target.x + 4.,
                y: target.y,
            },
        ] {
            let boss = world.spawn_entity(BOSS, site, vec![]).unwrap();
            assert!(
                world
                    .scheduled_attacks(boss, Some(target), &schedule)
                    .unwrap()
                    .is_empty(),
                "{site:?}"
            );
        }
        assert!(!world.clear_line(Pos { x: 12.5, y: 8.5 }, target));
        assert!(world.clear_line(Pos { x: 8.5, y: 13.5 }, target));
    }

    #[test]
    fn armor_guards_loop_barrage_slow_shot_and_bomb_toss() {
        use crate::encounter::attacks::{Action, Prediction, manor_schedule};
        use manor::guard::*;
        let (mut world, player) = hall();
        let target = world.players[&player].pos;
        let site = Pos {
            x: target.x + 5.,
            y: target.y,
        };
        let guard = world.spawn_entity(0x1729, site, vec![]).unwrap();
        world.manor_mechanics(guard, Some(target), 0).unwrap();
        assert_eq!(world.entities[&guard].stage, Some(BARRAGE));
        // Barrage: 5 pairs of Rockbomb Spikes 10° apart, 0.2 s apart, every 2 s, led by 0.8 s.
        let barrage = manor_schedule(0x1729, BARRAGE, 0).attacks;
        assert_eq!(
            barrage.iter().map(|a| a.delay).collect::<Vec<_>>(),
            [0, 200, 400, 600, 800]
        );
        for a in barrage {
            assert!(matches!(a.action, Action::Shoot { projectile: 1, .. }));
            assert!(a.count == 2 && (a.gap.to_degrees() - 10.).abs() < 1e-4);
            assert_eq!((a.interval, a.range), (Some(2000), 10.));
            assert!(a.sight && matches!(a.predict, Prediction::Ahead(c) if c == 1.));
        }
        // SlowShot: ArmorGuard Attacks back to back at 0°, 45°, 90° and 135°, 0.6 s apart; BombToss: single spikes at 0°, 90°, 180°, 270°.
        for k in 0..4 {
            let pair = manor_schedule(0x1729, SLOW_SHOT, 600 * k).snapshot(1.);
            assert!(pair.iter().all(|s| s.0 == 0));
            assert_eq!(degrees(pair), vec![45 * k as i32, 45 * k as i32 + 180]);
            let spike = manor_schedule(0x1729, BOMB_TOSS, 600 * k).snapshot(1.);
            assert!(spike.iter().all(|s| s.0 == 1));
            assert_eq!(degrees(spike), vec![90 * k as i32]);
        }
        // Each state hands over to one of the other two at random when its time is up.
        let mut seen = BTreeSet::new();
        for _ in 0..200 {
            let from = world.entities[&guard].stage.unwrap();
            let since = world.entities[&guard].activated.unwrap();
            let ms = MS[from as usize];
            world.now = since + ms - 50;
            world.manor_mechanics(guard, None, ms - 50).unwrap();
            assert_eq!(world.entities[&guard].stage, Some(from));
            world.now = since + ms;
            world.manor_mechanics(guard, None, ms).unwrap();
            let to = world.entities[&guard].stage.unwrap();
            assert_ne!(to, from);
            seen.insert((from, to));
        }
        assert_eq!(seen.len(), 6);
        // RockBombs only in BombToss, at a player within 8 tiles, 3 s apart; each explodes 0.6 s after it lands.
        world.manor_enter(guard, BARRAGE);
        world.manor_mechanics(guard, Some(target), 50).unwrap();
        assert!(world.manor_births.is_empty());
        world.manor_enter(guard, BOMB_TOSS);
        world.manor_mechanics(guard, Some(target), 0).unwrap();
        assert_eq!(world.manor_births.len(), 1);
        let toss = &world.manor_births[0];
        assert_eq!((toss.kind, toss.lifetime), (ROCK, ROCK_FUSE_MS + 50));
        assert!(same(toss.position, target));
        world.now += 2950;
        world.manor_mechanics(guard, Some(target), 2950).unwrap();
        assert_eq!(world.manor_births.len(), 1);
        world.now += 50;
        world.manor_mechanics(guard, Some(target), 3000).unwrap();
        assert_eq!(world.manor_births.len(), 2);
        world.manor_enter(guard, BOMB_TOSS);
        let far = Pos {
            x: site.x - 9.,
            y: site.y,
        };
        world.manor_mechanics(guard, Some(far), 0).unwrap();
        assert_eq!(world.manor_births.len(), 2);
        // It never chases: it wanders at 1.25 tiles/s.
        let (motion, speed) = world.manor_movement(guard, Some(target), 0);
        assert_eq!(motion, Motion::Wander);
        assert!((speed / 1.5 - 1.25).abs() < 1e-4);
    }

    #[test]
    fn rockbombs_coffin_creatures_and_hall_weapons_follow_release_7() {
        use crate::encounter::attacks::{Action, Clocks, Prediction, manor_schedule};
        // RockBomb: 8 spikes 45° apart from due east, once, 0.6 s after it lands.
        assert!(
            manor_schedule(ROCK, 0, ROCK_FUSE_MS - 50)
                .snapshot(0.)
                .is_empty()
        );
        assert_eq!(
            degrees(manor_schedule(ROCK, 0, ROCK_FUSE_MS).snapshot(1.)),
            (0..8).map(|i| i * 45).collect::<Vec<_>>()
        );
        // Coffin Creature: one shot per 200 ms from 1.2 s to 3.8 s of every 4.6 s, within 9 tiles and in sight.
        let mut clocks = Clocks::default();
        let mut fired = vec![];
        for now in (0..=20_000u64).step_by(50) {
            let schedule = manor_schedule(CREATURE, 0, now);
            assert!(schedule.attacks.iter().all(|a| a.range == 9. && a.sight));
            if !clocks.due(&schedule, now).is_empty() {
                fired.push(now);
            }
        }
        let open = (0..5u64)
            .flat_map(|k| (0..14).map(move |i| k * 4600 + 1200 + 200 * i))
            .filter(|t| *t <= 20_000)
            .collect::<Vec<_>>();
        assert_eq!(fired, open);
        // Hellhound, Lesser Bald Vampire, Lil Feratu: (kind, shots, gap, cooldown, range, lead).
        for (kind, count, gap, interval, range, lead) in [
            (0x172b, 5, 10.5, 1000, 8., 1.),
            (0x172c, 3, 5., 1000, 10., 0.75),
            (FERATU, 5, 15., 1000, 10., 0.75),
        ] {
            let a = manor_schedule(kind, 0, 0).attacks[0];
            assert_eq!(
                (a.count, a.interval, a.range),
                (count, Some(interval), range)
            );
            assert!(
                (a.gap.to_degrees() - gap).abs() < 1e-4 && a.sight,
                "{kind:#x}"
            );
            assert!(
                matches!(a.predict, Prediction::Ahead(c) if c == lead),
                "{kind:#x}"
            );
        }
        // Nosferatu: Bone Swipe 3 × 25° every 2 s from 1 s, Vampire Magic 5 × 4° every 3 s, both within 10 tiles, led 75 % of the time.
        let nosferatu = manor_schedule(0x1728, 0, 0).attacks;
        for (a, (projectile, count, gap, interval, delay)) in nosferatu
            .iter()
            .zip([(0, 3, 25., 2000, 1000), (1, 5, 4., 3000, 0)])
        {
            assert!(matches!(a.action, Action::Shoot { projectile: p, .. } if p == projectile));
            assert_eq!(
                (a.count, a.interval, a.delay, a.range),
                (count, Some(interval), delay, 10.)
            );
            assert!((a.gap.to_degrees() - gap).abs() < 1e-4);
            assert!(matches!(a.predict, Prediction::Ahead(c) if c == 0.75) && a.sight);
        }
    }

    #[test]
    fn lesser_bald_vampires_and_lil_feratus_hit_and_run() {
        let (mut world, player) = hall();
        let target = world.players[&player].pos;
        for kind in [0x172c, FERATU] {
            let site = Pos {
                x: target.x + 4.,
                y: target.y,
            };
            let id = world.spawn_entity(kind, site, vec![]).unwrap();
            world.now = 10_000;
            // Follow at 4 tiles/s for 2 s.
            let (motion, speed) = world.manor_movement(id, Some(target), 0);
            assert!(same(point(motion), target));
            assert!((speed / 1.5 - 4.).abs() < 1e-4);
            // Then a 2.6 s rest: the vampire backs off a player within 8 tiles at 4 tiles/s; Lil Feratu, backing off only within 2,
            // charges one within 8 at 6.25 tiles/s.
            world.now += 2000;
            let (motion, speed) = world.manor_movement(id, Some(target), 0);
            if kind == FERATU {
                assert!(same(point(motion), target));
                assert!((speed / 1.5 - 6.25).abs() < 1e-4);
            } else {
                assert!(same(
                    point(motion),
                    Pos {
                        x: target.x + 8.,
                        y: target.y
                    }
                ));
                assert!((speed / 1.5 - 4.).abs() < 1e-4);
            }
            world.remove_entity(id);
            // Alone they wander: 2.5 and 4 tiles/s.
            let id = world.spawn_entity(kind, site, vec![]).unwrap();
            let (motion, speed) = world.manor_movement(id, None, 0);
            assert_eq!(motion, Motion::Wander);
            let wander = if kind == FERATU { 4. } else { 2.5 };
            assert!((speed / 1.5 - wander).abs() < 1e-4);
            world.remove_entity(id);
        }
    }

    #[test]
    fn kage_kami_reveals_on_the_first_hit_and_cycles_its_release_7_phases() {
        use super::super::manor_entry::kage::*;
        let (mut world, boss) = arena();
        let home = world.entities[&boss].home;
        let kage = world.spawn_entity(KAGE, home, vec![]).unwrap();
        let at = |world: &mut World, ms: u64| {
            world.now = world.entities[&kage].activated.unwrap_or(world.now) + ms;
            world.manor_mechanics(kage, None, ms).unwrap();
            world.entities[&kage].stage.unwrap()
        };
        assert_eq!(at(&mut world, 0), 0);
        world.entities.get_mut(&kage).unwrap().hp -= 1;
        assert_eq!(at(&mut world, 0), 1);
        // Start: invisible 0.4 s, then growing back at 75 size units/s, the line at 3.6 s, Normal at 3.8 s.
        let e = &world.entities[&kage];
        assert_ne!(e.condition & condition::bit(condition::INVINCIBLE), 0);
        assert_eq!(e.size, 0);
        assert_eq!(at(&mut world, HIDE_MS - 50), 1);
        assert_eq!(world.entities[&kage].size, 0);
        assert_eq!(at(&mut world, HIDE_MS + 1000), 1);
        assert_eq!(world.entities[&kage].size, 75);
        assert_eq!(at(&mut world, SAY_MS - 50), 1);
        assert!(!world.entities[&kage].manor.as_ref().unwrap().done);
        assert_eq!(at(&mut world, SAY_MS), 1);
        assert!(world.entities[&kage].manor.as_ref().unwrap().done);
        assert_eq!(at(&mut world, START_MS - 50), 1);
        assert_eq!(at(&mut world, START_MS), 2);
        assert_eq!(world.entities[&kage].size, 120);
        assert_eq!(world.entities[&kage].condition, 0);
        // Normal and Flying last 3.4 s, then end with 5 % per 200 ms tick; the 0.2 s turns in between.
        let mut lengths = [vec![], vec![]];
        while lengths[1].len() < 150 {
            let stage = world.entities[&kage].stage.unwrap();
            let mut t = 0;
            while at(&mut world, t) == stage {
                t += 50;
                assert!(t < 60_000);
            }
            match stage {
                2 | 3 => {
                    assert!(t >= PHASE_MS && t % 200 == 0, "{stage}: {t} ms");
                    lengths[(stage - 2) as usize].push(t);
                }
                _ => assert_eq!(t, TURN_MS),
            }
            let next = world.entities[&kage].stage.unwrap();
            assert_eq!(
                next,
                match stage {
                    2 => 4,
                    4 => 3,
                    3 => 5,
                    _ => 2,
                }
            );
            if next == 3 {
                let e = &world.entities[&kage];
                assert_ne!(e.condition & condition::bit(condition::INVINCIBLE), 0);
                assert_eq!(e.extra_stats, vec![(61, 2)]);
            }
        }
        // 3.4 s plus 19 failed rolls on average: 7.2 s (2012: A 5.7-10 s, B 6.4-8.1 s).
        for phase in lengths {
            let mean = phase.iter().sum::<u64>() as f64 / phase.len() as f64;
            assert!((6000.0..8500.).contains(&mean), "{mean}");
        }
    }

    #[test]
    fn kage_kami_attacks_and_moves_by_phase() {
        use super::super::manor_entry::kage::*;
        use crate::encounter::attacks::{Prediction, manor_entry_schedule};
        // Normal: volleys at 0°, 45°, 90° and 135° 0, 0.2, 0.4 and 0.8 s into each burst (jhp6TWhv_44 t=4.02/4.22/4.43/4.82).
        for (at, angle) in [(0, 0), (200, 45), (400, 90), (800, 135)] {
            let volley = manor_entry_schedule(KAGE, 2, at).snapshot(1.);
            assert_eq!(degrees(volley), vec![angle, angle + 180]);
        }
        assert!(manor_entry_schedule(KAGE, 2, 600).snapshot(1.).is_empty());
        // Flying: 2 Specter Spinners 20° apart every 0.4 s within 10 tiles, led by 0.8 s.
        let a = manor_entry_schedule(KAGE, 3, 0).attacks[0];
        assert_eq!((a.count, a.interval, a.range), (2, Some(400), 10.));
        assert!((a.gap.to_degrees() - 20.).abs() < 1e-4);
        assert!(matches!(a.predict, Prediction::Ahead(c) if c == 1.));
        for stage in [0, 1, 4, 5] {
            assert!(manor_entry_schedule(KAGE, stage, 0).attacks.is_empty());
        }
        let (mut world, player) = hall();
        let target = world.players[&player].pos;
        world.now = 10_000;
        let kage = world
            .spawn_entity(
                KAGE,
                Pos {
                    x: target.x + 4.,
                    y: target.y,
                },
                vec![],
            )
            .unwrap();
        // Normal follows at 1 tile/s and throws a mine with a 10 s life.
        world.manor_entry_phase(kage, 2);
        let (motion, speed) = world.manor_movement(kage, Some(target), 0);
        assert!(same(point(motion), target));
        assert!((speed / 1.5 - 1.).abs() < 1e-4);
        world.manor_mechanics(kage, Some(target), 0).unwrap();
        assert_eq!(world.manor_births.len(), 1);
        assert_eq!(
            (world.manor_births[0].kind, world.manor_births[0].lifetime),
            (MINE, MINE_LIFE_MS)
        );
        // An untriggered mine does not burst; a player within 3 tiles sets it off.
        let mine = world
            .spawn_entity(
                MINE,
                Pos {
                    x: target.x + 6.,
                    y: target.y,
                },
                vec![],
            )
            .unwrap();
        world.manor_mechanics(mine, Some(target), 9000).unwrap();
        assert_eq!(world.entities[&mine].stage, Some(0));
        let close = Pos {
            x: target.x + 4.,
            y: target.y,
        };
        world.manor_mechanics(mine, Some(close), 500).unwrap();
        assert_eq!(world.entities[&mine].stage, Some(1));
        // Flying: Charge (follow), Circle at 4 tiles, Retreat (back off within 5.5 at 9 tiles/s).
        world.manor_entry_phase(kage, 3);
        let flying = crate::encounter::nr_speed(0.8);
        let (motion, speed) = world.manor_movement(kage, Some(target), 0);
        assert!(same(point(motion), target) && speed == flying);
        world
            .entities
            .get_mut(&kage)
            .unwrap()
            .manor
            .as_mut()
            .unwrap()
            .sub = 1;
        let to = point(world.manor_movement(kage, Some(target), 0).0);
        assert!((to.distance(target) - 4.).abs() < 1e-3);
        world
            .entities
            .get_mut(&kage)
            .unwrap()
            .manor
            .as_mut()
            .unwrap()
            .sub = 2;
        let (motion, speed) = world.manor_movement(kage, Some(target), 0);
        assert!(same(
            point(motion),
            Pos {
                x: target.x + 8.,
                y: target.y
            }
        ));
        assert!((speed / 1.5 - 9.).abs() < 1e-4);
        // A move lasts at least 1 s before switching.
        world.manor_entry_phase(kage, 3);
        let since = world.entities[&kage].activated.unwrap();
        let mut switched = None;
        for t in (0..60_000).step_by(50) {
            world.now = since + t;
            world.entities.get_mut(&kage).unwrap().stage = Some(3);
            world.manor_mechanics(kage, None, 0).unwrap();
            if world.entities[&kage].manor.as_ref().unwrap().sub != 0 {
                switched = Some(t);
                break;
            }
        }
        let t = switched.expect("a Flying move switched");
        assert!(t >= MOVE_MS && t % 200 == 0, "{t}");
    }

    #[test]
    fn ruthven_death_clears_his_bats_keeps_his_coffins_and_cancels_only_his_pending_ones() {
        use manor::ruthven::*;
        let (mut world, boss) = arena();
        let home = world.entities[&boss].home;
        let other = world.spawn_entity(BOSS, home, vec![]).unwrap();
        enter(&mut world, boss, SWARMS, 9000);
        after(&mut world, boss, SWARMS_MS[0]);
        let bats: Vec<_> = world
            .actors()
            .filter(|e| e.parent == Some(boss) && matches!(e.kind, BAT | SWARM | DECOY))
            .map(|e| e.id)
            .collect();
        assert_eq!(bats.len(), 3);
        let mut kept = BTreeSet::new();
        for _ in 0..4 {
            let coffin = world.manor_child(boss, CREATURE, home, None).unwrap();
            let defeated = world.remove_entity(coffin);
            world.manor_death(&defeated).unwrap();
        }
        let brood: Vec<_> = world
            .actors()
            .filter(|e| e.parent == Some(boss) && e.kind == FERATU)
            .map(|e| e.id)
            .collect();
        assert!(brood.len() <= 16);
        kept.extend(brood);
        kept.insert(world.manor_child(boss, CREATURE, home, None).unwrap());
        let foreign = world.manor_child(other, CREATURE, home, None).unwrap();
        let start = world.now;
        world.manor_toss(boss, CREATURE, home, 20000).unwrap();
        world.manor_toss(other, CREATURE, home, 20000).unwrap();
        let defeated = world.remove_entity(boss);
        world.manor_death(&defeated).unwrap();
        assert!(bats.iter().all(|id| !world.entities.contains_key(id)));
        assert!(kept.iter().all(|id| world.entities[id].parent.is_none()));
        assert!(world.entities.contains_key(&foreign));
        world.now = start + 1499;
        world.manor_birth_step();
        assert_eq!(world.manor_births.len(), 2);
        world.now = start + 1500;
        world.manor_birth_step();
        assert!(world.manor_births.is_empty());
        assert!(!world.actors().any(|e| e.parent == Some(boss)));
        assert_eq!(
            world
                .actors()
                .filter(|e| e.parent == Some(other) && e.kind == CREATURE)
                .count(),
            2
        );
    }
}
