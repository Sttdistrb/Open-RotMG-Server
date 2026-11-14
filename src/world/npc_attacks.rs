use super::*;
use crate::{
    condition,
    encounter::attacks::{Action, Aim, Prediction, Schedule},
};

impl World {
    pub(super) fn npc_flash(&self, id: i32, color: u32, period: f32, duration: f32) {
        let mut out = Writer::new();
        out.u8(15)
            .i32(id)
            .f32(period)
            .f32((duration / period).round())
            .f32(0.)
            .f32(0.)
            .u32(color);
        for p in self.players.values().filter(|p| p.known.contains(&id)) {
            send(p, wire::SHOW_EFFECT, out.0.clone());
        }
    }
    pub(super) fn suspend_npc(&mut self, id: i32, delta: u64) {
        let e = self.entities.get_mut(&id).expect("suspended NPC missing");
        if let Some(activated) = &mut e.activated {
            *activated += delta;
        }
        if e.next_shot >= self.now.saturating_sub(delta) {
            e.next_shot += delta;
        }
        if e.next_aux >= self.now.saturating_sub(delta) {
            e.next_aux += delta;
        }
        if let Some(since) = &mut e.blocked_since {
            *since += delta;
        }
        if e.reaction_until > self.now.saturating_sub(delta) {
            e.reaction_until += delta;
        }
        e.attacks.suspend(delta);
        if let Some(runtime) = &mut e.abyss {
            runtime.suspend(delta);
        }
        if let Some(charge) = &mut e.charge {
            charge.suspend(delta);
        }
        if let Some(tomb) = &mut e.tomb {
            tomb.suspend(delta);
        }
    }
    pub(super) fn npc_attack_schedule(&self, id: i32, elapsed: u64) -> Result<Option<Schedule>> {
        use crate::{
            encounter::attacks,
            endgame::{ORYX, ORYX2, OryxPhase},
        };
        let e = &self.entities[&id];
        if crate::encounter::tutorial::ROSTER.contains(&e.kind) {
            return Ok(Some(crate::encounter::tutorial::schedule(
                e.kind,
                if e.kind == crate::encounter::tutorial::CHEF {
                    e.stage.context("Kitchen attack phase missing")?
                } else {
                    0
                },
                self.now - e.activated.context("Tutorial attack clock missing")?,
            )));
        }
        if e.kind == crate::dungeon::snake::DART {
            let active = if let Some(owner) = *e.parent {
                ensure!(
                    self.entities
                        .get(&owner)
                        .is_some_and(|e| e.kind == crate::dungeon::snake::SPAWNER),
                    "Snake Pit dart {id} has a missing or invalid room owner {owner}"
                );
                self.actors()
                    .any(|e| e.kind == crate::dungeon::snake::GUARD && e.parent == Some(owner))
            } else {
                false
            };
            let mut schedule = attacks::schedule(e.kind, e.hp, elapsed)
                .context("Snake Pit dart schedule missing")?;
            schedule.state = u64::from(active);
            schedule.attacks[0].enabled = active;
            let neighbor = self
                .map
                .cell(e.home.x + 1., e.home.y)
                .context("Snake Pit dart has no adjacent map cell")?;
            schedule.attacks[0].aim = Aim::Fixed(if neighbor.object.is_some() {
                std::f32::consts::PI
            } else {
                0.
            });
            return Ok(Some(schedule));
        }
        if crate::dungeon::abyss::ROSTER.contains(&e.kind)
            || e.kind == 0x651 && self.name == "Abyss of Demons"
        {
            use crate::dungeon::abyss::{self, IDOL, MALPHAS};
            let elapsed = if e.kind == MALPHAS {
                let Some(super::abyss::Runtime::Boss(b)) = &e.abyss else {
                    bail!("Abyss Malphas {id} attack runtime missing")
                };
                ensure!(
                    b.identity == elapsed / 50200 * 7 + abyss::phase(elapsed),
                    "Abyss Malphas {id} attack/phase identity mismatch"
                );
                b.identity / 7 * 50200
                    + [0, 9000, 11500, 23500, 36500, 39000, 47000][(b.identity % 7) as usize]
                    + self
                        .now
                        .checked_sub(b.entered)
                        .context("Abyss phase entry is in the future")?
            } else {
                elapsed
            };
            let mut schedule = attacks::abyss_schedule(e.kind, elapsed);
            if e.kind == 0x90b
                && let Some(super::abyss::Runtime::Flamer {
                    terminal: Some(deadline),
                    emitted,
                    ..
                }) = e.abyss
            {
                schedule.state = 1;
                schedule.age = self.now.saturating_sub(deadline);
                schedule.attacks[0].enabled = false;
                schedule.attacks[1].enabled = !emitted && self.now >= deadline;
            }
            if matches!(e.kind, MALPHAS | IDOL) {
                ensure!(
                    e.stage
                        == Some(if e.kind == MALPHAS {
                            abyss::phase(elapsed)
                        } else {
                            0
                        }),
                    "Abyss attack phase missing or inconsistent: entity={id} kind={:#x} stage={:?} elapsed={elapsed}",
                    e.kind,
                    e.stage
                );
            }
            if e.kind == 0x909 {
                match e.stage {
                    None => schedule.attacks[0].enabled = false,
                    Some(1) => {
                        schedule.state = 1;
                        let armed = e
                            .next_aux
                            .checked_sub(600)
                            .context("Abyss missile arm deadline missing")?;
                        schedule.age = self
                            .now
                            .checked_sub(armed)
                            .context("Abyss missile armed in the future")?;
                    }
                    Some(stage) => bail!("invalid Abyss missile attack stage {stage}"),
                }
            }
            return Ok(Some(schedule));
        }
        if crate::dungeon::lab::ROSTER.contains(&e.kind) {
            return Ok(attacks::lab_schedule(
                e.kind,
                e.stage.unwrap_or(0),
                e.hp,
                self.content.objects[&e.kind].hp,
                elapsed,
            ));
        }
        if e.kind == 0x651 {
            return Ok(Some(crate::encounter::white_demon_schedule(elapsed)));
        }
        if e.kind == crate::dungeon::spider::BOSS {
            return self.arachna_schedule(id, elapsed).map(Some);
        }
        if matches!(
            e.kind,
            crate::dungeon::manor::KAGE | crate::dungeon::manor::MINE
        ) {
            // Entry resets rotation, but the caller's age predates mechanics: https://github.com/UniverseRealms/vanilla-7.0/blob/ba1fa22c58c24b4a2403860116656492d0133748/realm-server-master/Game/Logic/Behaviors/Shoot.cs#L55-L59
            let age = self
                .now
                .checked_sub(e.activated.context("Manor entrance phase clock missing")?)
                .context("Manor entrance phase clock starts in the future")?;
            return Ok(Some(attacks::manor_entry_schedule(
                e.kind,
                e.stage.context("Manor entrance phase missing")?,
                age,
            )));
        }
        if crate::dungeon::manor::ROSTER.contains(&e.kind) {
            // Ruthven and the Armor Guard keep their state in `stage`, entered at `activated`.
            return Ok(Some(attacks::manor_schedule(
                e.kind,
                e.stage.unwrap_or(0),
                elapsed,
            )));
        }
        if crate::dungeon::jungle::ROSTER.contains(&e.kind) {
            return Ok(Some(self.jungle_schedule(id)?));
        }
        if crate::dungeon::davy::profile(e.kind).is_some() {
            let mut schedule = attacks::davy_schedule(e.kind, e.stage.unwrap_or(0), elapsed);
            if e.kind == 0xe50 {
                let owner = e
                    .parent
                    .and_then(|id| self.entities.get(&id))
                    .context("senior ghost lacks its captain")?;
                schedule.attacks[0].count = if owner.hp < self.content.objects[&owner.kind].hp / 2 {
                    3
                } else {
                    2
                };
            }
            return Ok(Some(schedule));
        }
        if crate::dungeon::tomb::BOSSES.contains(&e.kind) {
            return Ok(Some(self.tomb_boss_schedule(id, elapsed)?));
        }
        if crate::dungeon::tomb::contains(e.kind) {
            return Ok(Some(crate::encounter::tomb::schedule(
                e.kind,
                e.stage.context("Tomb attack phase missing")?,
                elapsed,
                self.tomb_guard(id).is_some(),
            )));
        }
        if crate::encounter::landmarks::ROSTER.contains(&e.kind) {
            let state = e.stage.context("landmark attack phase missing")?;
            let script = e
                .script
                .as_ref()
                .context("landmark attack script missing")?;
            return Ok(Some(crate::encounter::landmarks::schedule(
                e.kind,
                e.hp,
                state,
                script.choice,
                if matches!(e.kind, 0xd54 | 0xd55) {
                    self.now - e.activated.context("Sphinx phase clock missing")?
                } else {
                    elapsed
                },
            )));
        }
        if e.kind == ORYX2 {
            let brain = self
                .finale
                .bosses
                .get(&id)
                .context("activated Oryx2 brain missing")?;
            let phase = brain.phase().context("activated Oryx2 phase missing")?;
            let age = match phase {
                OryxPhase::Opening => elapsed,
                OryxPhase::PrepareRage => brain
                    .rage_elapsed(elapsed)
                    .context("rage preparation clock missing")?,
                OryxPhase::Rage => brain
                    .rage_elapsed(elapsed)
                    .context("rage clock missing")?
                    .checked_sub(10000)
                    .context("rage began before protected preparation completed")?,
            };
            return Ok(Some(attacks::oryx2_schedule(phase, age)));
        }
        if e.kind == 0xd7e {
            let stage = match e.stage.unwrap_or(0) {
                crate::endgame::ARMOR_INERT => 0,
                stage => stage,
            };
            let age = if stage == 2 {
                self.now
                    - e.reaction_until
                        .checked_sub(crate::endgame::ARMOR_REGEN_MS)
                        .context("Suit of Armor regen clock missing")?
            } else {
                elapsed
            };
            let mut schedule = attacks::armor_schedule(stage, age);
            // Its swords are only in "close" (part1/part3).
            if self.finale.armor_far.contains(&id) {
                for attack in &mut schedule.attacks {
                    attack.enabled = false;
                }
            }
            return Ok(Some(schedule));
        }
        if crate::endgame::GUARDIANS.contains(&e.kind) {
            return Ok(Some(match self.finale.guardian_clock(id) {
                Some(clock) if e.stage == Some(1) => attacks::guardian_schedule(
                    clock.block,
                    clock.serial,
                    e.kind == crate::endgame::GUARDIANS[0],
                    self.now - clock.start,
                ),
                // Statues, stone and the grey throw fire nothing.
                _ => Schedule {
                    state: 0,
                    age: 0,
                    attacks: vec![],
                },
            }));
        }
        if e.kind == 0xd80 {
            return Ok(Some(attacks::insect_schedule(e.stage == Some(1), elapsed)));
        }
        if e.kind == 0xd82 {
            let brute = self
                .finale
                .brute(id)
                .context("activated Oryx Brute state missing")?;
            return Ok(Some(attacks::brute_schedule(
                brute.charge,
                brute.part2,
                brute.serial,
                self.now - brute.since,
            )));
        }
        if e.kind == 0xd83
            && let Some(knight) = self.finale.knights.get(&id)
        {
            return Ok(Some(attacks::knight_schedule(
                knight.mode,
                knight.serial,
                self.now - knight.since,
            )));
        }
        if e.kind == 0xd81 {
            return Ok(Some(attacks::eye_warrior_schedule(
                self.now < e.reaction_until,
                elapsed,
            )));
        }
        if e.kind == 0xd87 {
            return Ok(Some(match self.finale.floor(id) {
                Some(ring) => {
                    attacks::floor_schedule(ring.aimed, ring.serial, self.now - ring.since)
                }
                None => Schedule {
                    state: 0,
                    age: 0,
                    attacks: vec![],
                },
            }));
        }
        if e.kind == ORYX {
            let brain = self
                .finale
                .oryx
                .get(&id)
                .context("activated Oryx brain missing")?;
            return Ok(Some(attacks::oryx1_schedule(
                brain.phase(),
                brain.serial(),
                brain.age(self.now),
                brain.long(),
            )));
        }
        if e.kind == 0x1741 {
            return Ok(Some(match self.finale.assassins.get(&id) {
                Some(state) => Schedule {
                    state: state.serial,
                    age: self.now - state.since,
                    attacks: attacks::assassin_schedule(state.mode, state.last),
                },
                None => Schedule {
                    state: u64::MAX,
                    age: 0,
                    attacks: vec![],
                },
            }));
        }
        if matches!(e.kind, 0x1743 | 0x1744 | 0x1746) && e.stage == Some(super::oryx1::FINAL_STAGE)
        {
            return Ok(Some(attacks::oryx1_final_schedule(
                e.kind,
                self.now - e.reaction_until,
            )));
        }
        let mut schedule = match attacks::schedule(e.kind, e.hp, elapsed) {
            Some(schedule) => Some(schedule),
            None => {
                attacks::endgame_schedule(e.kind, e.hp, self.content.objects[&e.kind].hp, elapsed)
            }
        };
        if matches!(e.kind, 0x903 | 0x904) {
            let stage = e.stage.context("Flamer attack phase missing")?;
            let s = schedule.as_mut().context("Flamer schedule missing")?;
            s.state = stage;
            s.attacks[0].enabled = stage == 1;
            s.attacks[1].enabled = stage == 3;
        }
        if e.kind == 0x7f00 && !matches!(e.stage, Some(2 | 3)) {
            for attack in &mut schedule
                .as_mut()
                .context("Sumo Master schedule missing")?
                .attacks
            {
                attack.enabled = false;
            }
        }
        if e.kind == 0x20d {
            schedule
                .as_mut()
                .context("Gray Blob schedule missing")?
                .attacks[0]
                .enabled = e.stage == Some(1);
        }
        if e.kind == 0xd06 && e.reaction_until > self.now {
            schedule
                .as_mut()
                .context("Limon attack schedule missing")?
                .attacks[2]
                .enabled = true;
        }
        Ok(schedule)
    }
    pub(super) fn legacy_enemy_shots(
        &self,
        id: i32,
        target: Pos,
        elapsed: u64,
    ) -> Result<Vec<(u8, f32)>> {
        let e = &self.entities[&id];
        let kind = e.kind;
        ensure!(
            !(crate::dungeon::abyss::ROSTER.contains(&kind)
                || kind == 0x651 && self.name == "Abyss of Demons"),
            "scheduled Abyss attacker reached legacy dispatch: entity={id} kind={kind:#x}"
        );
        let heading = (target.y - e.pos.y).atan2(target.x - e.pos.x);
        if crate::dungeon::lab::ROSTER.contains(&kind) {
            Ok(self.lab_shots(id))
        } else if crate::dungeon::trench::ROSTER.contains(&kind) {
            self.ocean_shots(id, target)
        } else if e.quest.is_some() && !crate::endgame::HEROES.contains(&kind) {
            self.quest_shots(id, target, elapsed)
        } else if crate::endgame::ROSTER.contains(&kind) {
            self.finale_shots(id, heading, elapsed)
        } else if matches!(kind, 0x900..=0x902) {
            self.shield_shots(id, heading)
        } else if gods::GODS.contains(&kind)
            || gods::CONSTRUCTS.contains(&kind)
            || midlands::AIMED.contains(&kind)
        {
            self.god_shots(id, target, heading, elapsed)
        } else {
            Ok(crate::encounter::phased_attacks(
                kind, e.hp, heading, elapsed,
            ))
        }
    }
    pub(super) fn scheduled_attacks(
        &mut self,
        id: i32,
        target: Option<Pos>,
        schedule: &Schedule,
    ) -> Result<Vec<(u8, f32)>> {
        let due = self
            .entities
            .get_mut(&id)
            .context("scheduled attacker missing")?
            .attacks
            .due(schedule, self.now);
        let pos = self.entities[&id].pos;
        let mut shots = vec![];
        for slot in due {
            let mut attack = schedule.attacks[slot];
            let heading = match attack.aim {
                Aim::Fixed(angle) => angle,
                Aim::Target => {
                    let Some(target) = target.filter(|p| {
                        let distance = pos.distance(*p);
                        (if self.entities[&id].kind == 0x646
                            || self.entities[&id].kind == 0x651 && self.name != "Abyss of Demons"
                        {
                            distance < attack.range
                        } else {
                            distance <= attack.range
                        }) && (!attack.sight || self.clear_line(pos, *p))
                    }) else {
                        continue;
                    };
                    let aim = match attack.predict {
                        Prediction::Ahead(chance) if self.rng.gen_bool(chance) => {
                            self.lead_point(target)
                        }
                        _ => target,
                    };
                    (aim.y - pos.y).atan2(aim.x - pos.x)
                }
            };
            match attack.action {
                // An `auto` GrenadeToss lands `range` tiles away along its angle, and only while someone is near.
                Action::Grenade { radius, damage } if matches!(attack.aim, Aim::Fixed(_)) => {
                    let landing = Pos {
                        x: pos.x + attack.range * heading.cos(),
                        y: pos.y + attack.range * heading.sin(),
                    };
                    if target.is_some() && self.walkable(landing) {
                        self.throw_grenade(id, landing, radius, damage)?;
                    }
                }
                Action::Grenade { radius, damage } => {
                    self.throw_grenade(
                        id,
                        target.context("targeted grenade has no target")?,
                        radius,
                        damage,
                    )?;
                }
                Action::Shoot { projectile, choice } => {
                    let projectile = match choice {
                        Some(other) if self.rng.gen_bool(0.5) => {
                            attack.count = other.count;
                            attack.gap = other.gap;
                            attack.offset = other.offset;
                            other.projectile
                        }
                        _ => projectile,
                    };
                    let mut volley = attack.shots(projectile, heading);
                    let factor = match attack.predict {
                        Prediction::None | Prediction::Ahead(_) => 0.,
                        Prediction::Lead(factor) => factor,
                        Prediction::Chance(chance) => {
                            if self.rng.gen_bool(chance) {
                                1.
                            } else {
                                0.
                            }
                        }
                    };
                    if factor > 0. {
                        self.predict_enemy_shots(
                            id,
                            target.context("predictive attack has no target")?,
                            &mut volley,
                            |_| factor,
                        )?;
                    }
                    if !(self.entities[&id].kind == 0x90b
                        && Self::abyss_flamer_armed(&self.entities[&id]))
                        && self.entities[&id].conditions(self.now)
                            & condition::bit(condition::DAZED)
                            != 0
                    {
                        volley = enemy_shots::dazed(volley);
                    }
                    shots.extend(volley);
                }
            }
            tracing::trace!(
                entity = id,
                slot,
                phase = schedule.state,
                phase_age = schedule.age,
                now = self.now,
                interval = ?attack.interval,
                delay = attack.delay,
                range = attack.range,
                "NPC weapon deadline fired"
            );
        }
        Ok(shots)
    }
    /// Where Release 7.0 `predictive` aims: the player's position plus 4 server ticks (0.8 s) of his last motion. A decoy, or a
    /// player who has not moved for 200 ms, is not led.
    pub(super) fn lead_point(&self, target: Pos) -> Pos {
        let velocity = self
            .players
            .values()
            .find(|p| p.pos.x == target.x && p.pos.y == target.y)
            .filter(|p| self.now.saturating_sub(p.motion.at) <= 200)
            .map_or(Pos { x: 0., y: 0. }, |p| p.motion.velocity);
        Pos {
            x: target.x + velocity.x * crate::encounter::attacks::AHEAD_S,
            y: target.y + velocity.y * crate::encounter::attacks::AHEAD_S,
        }
    }
    /// Release 7.0 dungeon Shoots and tosses need `CanSee(host->ipos(), target->ipos())` (Release 7.0 server data (early 2013),
    /// behavior.cc ShootBehavior::Update): no void tile or sight-blocking object (wall, pillar, shelf) on the line between the two
    /// tiles' centres, sampled every 0.25 tiles; the two end tiles themselves do not block.
    pub(super) fn clear_line(&self, a: Pos, b: Pos) -> bool {
        let centre = |p: Pos| Pos {
            x: p.x.floor() + 0.5,
            y: p.y.floor() + 0.5,
        };
        let (a, b) = (centre(a), centre(b));
        let steps = (a.distance(b) / 0.25).ceil().max(1.) as usize;
        let (from, to) = (
            (a.x.floor() as i32, a.y.floor() as i32),
            (b.x.floor() as i32, b.y.floor() as i32),
        );
        (0..=steps).all(|i| {
            let t = i as f32 / steps as f32;
            let p = Pos {
                x: a.x + (b.x - a.x) * t,
                y: a.y + (b.y - a.y) * t,
            };
            let cell = (p.x.floor() as i32, p.y.floor() as i32);
            cell == from
                || cell == to
                || self.map.cell(p.x, p.y).is_some_and(|c| c.ground != 0xff)
                    && !self
                        .entities_at(p)
                        .any(|e| self.content.objects[&e.kind].blocks_sight)
        })
    }
}
