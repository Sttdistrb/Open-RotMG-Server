// Nut, Geb and Bes, their statues, the arena anchor and the nine artifacts follow the Release 7.0 server XML
// (data/reference/release-7.0/xml/dungeons/tombOfTheAncients.xml). The three wake lines arrive Nut, Geb, Bes in
// Igu8lFDRHg0 (2012-08-29) t=961-982: https://archive.org/details/youtube-Igu8lFDRHg0
use super::*;
use crate::encounter::attacks::Schedule;
use crate::encounter::tomb::{RAGE, WAITING, bosses as b, xml_speed};

/// Each statue's `Metamorphose time` after the last Active Sarcophagus dies: Nut, Geb, Bes.
const STATUE_DELAYS: [u64; 3] = [0, 2000, 4000];
/// The anchor turns into the Realm Portal at once in the XML, but 1.3-2.6 s after the last boss's death in
/// eN6kH_v0zlQ (2012-09-26) t=1330.7-1333.3.
const PORTAL_DELAY_MS: u64 = 2000;

impl World {
    fn boss_brain(&self, id: i32) -> Result<&State> {
        self.entities
            .get(&id)
            .context("Tomb boss missing")?
            .tomb
            .as_ref()
            .context("Tomb boss state missing")
    }
    fn boss_brain_mut(&mut self, id: i32) -> Result<&mut State> {
        self.entities
            .get_mut(&id)
            .context("Tomb boss missing")?
            .tomb
            .as_mut()
            .context("Tomb boss state missing")
    }
    /// `Say` from the boss as an NPC (`#DisplayId`, 10 s bubble); `broadcast="1"` reaches the whole instance.
    fn boss_line(&self, id: i32, text: &str, broadcast: bool) {
        let kind = self.entities[&id].kind;
        let name = match kind {
            d::NUT => "Nut",
            d::GEB => "Geb",
            _ => "Bes",
        };
        tracing::info!(entity = id, kind, %text, "Tomb boss taunt");
        let packet = chat::text_packet(&format!("#{name}"), id, 10, text);
        for p in self.players.values().filter(|p| {
            if broadcast {
                !p.departing && p.persistence_failure.is_none()
            } else {
                p.known.contains(&id)
            }
        }) {
            send(p, packet.id, packet.body.clone());
        }
    }
    pub(in crate::world) fn tomb_guard(&self, id: i32) -> Option<i32> {
        let (caller, stint) = self.entities.get(&id)?.tomb.as_ref()?.guard?;
        self.entities
            .get(&caller)
            .filter(|e| e.tomb.as_ref().is_some_and(|b| b.stint == stint))
            .map(|e| e.id)
    }
    pub(super) fn tomb_enter(&mut self, id: i32, phase: u64) -> Result<()> {
        let kind = self.entities[&id].kind;
        ensure!(
            d::BOSSES.contains(&kind),
            "Tomb phase entered by non-boss {kind:#x}"
        );
        let variation = *self
            .boss_brain(id)?
            .variation
            .get(usize::try_from(phase)?)
            .context("Tomb boss phase out of range")?;
        let now = self.now;
        let e = self.entities.get_mut(&id).unwrap();
        // Leaving a state clears its ConditionEffects, whatever granted them.
        if let Some(previous) = e.stage {
            for (effect, _) in b::conditions(kind, previous) {
                e.condition &= !condition::bit(*effect);
                e.statuses.remove(effect);
            }
        }
        e.stage = Some(phase);
        e.activated = Some(now);
        e.next_shot = now;
        // Each state's Orbit draws its radius ±50 % and speed ±20 % once, when the boss is made.
        if let Some((radius, speed)) = b::orbit(kind, phase) {
            e.orbit = Some(realm_events::Orbit {
                speed: xml_speed(speed * variation[1]),
                radius: radius * variation[0],
                direction: e.orbit.map_or(-1., |o| o.direction),
            });
        }
        let brain = e.tomb.as_mut().context("Tomb boss state missing")?;
        brain.stint += 1;
        brain.reminds = 0;
        // MakeMinions restarts its clock on entry, so each state's first child appears at once.
        brain.makers = [now; 6];
        brain.circling = None;
        brain.leash = false;
        brain.leash_at = now;
        for &(effect, ms) in b::conditions(kind, phase) {
            if ms == 0 {
                self.entities.get_mut(&id).unwrap().condition |= condition::bit(effect);
            } else {
                self.apply_condition(id, effect, ms)?;
            }
        }
        if phase == RAGE {
            self.flash_inland(id, 0xffff0000, 10., 6000.);
        }
        for &(chance, text) in b::lines(kind, phase) {
            if self.rng.gen_bool(chance) {
                self.boss_line(id, text, false);
            }
        }
        tracing::info!(entity = id, kind, phase, "Tomb boss state entered");
        Ok(())
    }
    pub(super) fn tomb_boss_mechanics(&mut self, id: i32) -> Result<()> {
        let kind = self.entities[&id].kind;
        if !self.boss_brain(id)?.initialized {
            let mut variation = [[1.; 2]; 10];
            for v in &mut variation {
                *v = [self.rng.gen_range(0.5..=1.5), self.rng.gen_range(0.8..=1.2)];
            }
            let mut heal_left = [[0; 3]; 10];
            for (phase, slots) in heal_left.iter_mut().enumerate() {
                for (slot, heal) in b::heals(kind, phase as u64).iter().enumerate() {
                    slots[slot] = heal.cooldown;
                }
            }
            let now = self.now;
            let brain = self.boss_brain_mut(id)?;
            brain.initialized = true;
            brain.variation = variation;
            brain.heal_left = heal_left;
            brain.last_tick = now;
            brain.next_listen = now;
            self.boss_line(id, b::wake_line(kind), true);
            self.tomb_enter(id, WAITING)?;
        }
        let paralyzed =
            self.entities[&id].conditions(self.now) & condition::bit(condition::PARALYZED) != 0;
        let now = self.now;
        let e = self.entities.get_mut(&id).unwrap();
        let brain = e.tomb.as_mut().context("Tomb boss state missing")?;
        if paralyzed && !brain.paralyzed {
            e.orbit
                .as_mut()
                .context("Tomb boss orbit missing")?
                .direction *= -1.;
        }
        let brain = e.tomb.as_mut().unwrap();
        brain.paralyzed = paralyzed;
        let dt = now.saturating_sub(brain.last_tick);
        brain.last_tick = now;
        self.tomb_boss_step(id)?;
        self.tomb_follow_orders(id)?;
        self.tomb_boss_heals(id, dt)?;
        self.tomb_makers(id)
    }
    fn tomb_boss_step(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, hp) = (e.kind, e.hp);
        let phase = e.stage.context("Tomb boss phase missing")?;
        let age = self.now - e.activated.context("Tomb boss phase clock missing")?;
        let max = self.content.objects[&kind].hp;
        if let Some(next) = b::transition(kind, phase, age, hp, max)? {
            self.tomb_enter(id, next)?;
        }
        let e = &self.entities[&id];
        let phase = e.stage.context("Tomb boss phase missing")?;
        if b::reminds(kind, phase) {
            // The Remind child re-enters itself every 6 s; its Say rolls on each entry.
            let due = (self.now - e.activated.context("Tomb boss phase clock missing")?)
                / b::REMIND_MS
                + 1;
            while self.boss_brain(id)?.reminds < due {
                self.boss_brain_mut(id)?.reminds += 1;
                if let Some(text) = b::remind_line(kind, phase)
                    && self.rng.gen_bool(0.2)
                {
                    self.boss_line(id, text, false);
                }
            }
        }
        Ok(())
    }
    /// `FollowOrders`: lock onto the closest listened boss within 20 tiles until it dies (a miss waits 3 s), and obey
    /// whatever its current state orders this boss to do. A restarted order applies its effects again.
    fn tomb_follow_orders(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, pos) = (e.kind, e.pos);
        let brain = self.boss_brain(id)?;
        if brain
            .listen
            .is_none_or(|listen| !self.entities.contains_key(&listen))
        {
            let search = self.now >= brain.next_listen;
            let found = search
                .then(|| {
                    self.actors()
                        .filter(|o| b::listens(kind).contains(&o.kind) && o.pos.distance(pos) < 20.)
                        .min_by(|a, c| a.pos.distance(pos).total_cmp(&c.pos.distance(pos)))
                        .map(|o| o.id)
                })
                .flatten();
            let now = self.now;
            let brain = self.boss_brain_mut(id)?;
            brain.listen = found;
            if search {
                brain.next_listen = now + 3000;
            }
        }
        let order = self.boss_brain(id)?.listen.and_then(|listen| {
            let o = self.entities.get(&listen)?;
            let spec = b::order(o.kind, o.stage?, kind)?;
            let stint = o.tomb.as_ref()?.stint;
            let age = self.now.checked_sub(o.activated?)?;
            let remind = if spec.remind { age / b::REMIND_MS } else { 0 };
            Some((listen, stint, remind, spec))
        });
        let key = order.map(|(listen, stint, remind, _)| (listen, stint, remind));
        if key == self.boss_brain(id)?.order {
            return Ok(());
        }
        let brain = self.boss_brain_mut(id)?;
        brain.order = key;
        brain.guard = None;
        let Some((orderer, stint, _, spec)) = order else {
            return Ok(());
        };
        if spec.shield {
            self.apply_condition(id, condition::INVULNERABLE, 2000)?;
            self.apply_condition(id, condition::STASIS_IMMUNE, 2000)?;
        }
        if spec.flash {
            self.flash_inland(id, 0xff000000, 0.1, 60.);
        }
        if let Some((speed, acquire)) = spec.orbit
            && self.entities[&orderer].pos.distance(pos) < acquire
        {
            let orbit = (
                self.rng.gen_range(0.5..=1.5),
                xml_speed(speed * self.rng.gen_range(0.8..=1.2)),
            );
            let brain = self.boss_brain_mut(id)?;
            brain.guard = Some((orderer, stint));
            brain.guard_orbit = orbit;
        }
        tracing::debug!(entity = id, orderer, ?spec, "Tomb boss order taken");
        Ok(())
    }
    /// Nut's `Heal`s: each counts down only while its state is active and heals in `targetIds` order.
    fn tomb_boss_heals(&mut self, id: i32, dt: u64) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, pos) = (e.kind, e.pos);
        let phase = e.stage.context("Tomb boss phase missing")?;
        let row = usize::try_from(phase)?;
        for (slot, heal) in b::heals(kind, phase).iter().enumerate() {
            let left = &mut self.boss_brain_mut(id)?.heal_left[row][slot];
            *left = left.saturating_sub(dt);
            if *left > 0 {
                continue;
            }
            let targets: Vec<_> = heal
                .targets
                .iter()
                .filter_map(|kind| self.actors().find(|e| e.kind == *kind))
                .filter(|e| {
                    e.hp < self.content.objects[&e.kind].hp && e.pos.distance(pos) < heal.range
                })
                .map(|e| e.id)
                .take(heal.max)
                .collect();
            let next = if targets.is_empty() {
                1000
            } else {
                heal.cooldown
            };
            for target in targets {
                self.heal_enemy(id, target, heal.amount)?;
            }
            self.boss_brain_mut(id)?.heal_left[row][slot] = next;
        }
        Ok(())
    }
    /// `MakeMinions`: one child per cooldown, the first on entry, while that behaviour's own children are below its cap.
    fn tomb_makers(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, pos) = (e.kind, e.pos);
        let phase = e.stage.context("Tomb boss phase missing")?;
        for (slot, (child, cooldown, max)) in b::makers(kind, phase).into_iter().enumerate() {
            if self.now < self.boss_brain(id)?.makers[slot] {
                continue;
            }
            let now = self.now;
            self.boss_brain_mut(id)?.makers[slot] = now + cooldown;
            let tag = (phase, u8::try_from(slot)?);
            let live = self
                .actors()
                .filter(|e| {
                    e.tomb
                        .as_ref()
                        .is_some_and(|t| t.producer == Some(id) && t.maker == Some(tag))
                })
                .count();
            if live >= max {
                continue;
            }
            let child = self.tomb_spawn(Some(id), pos, child, 1, 0., None)?[0];
            self.boss_brain_mut(child)?.maker = Some(tag);
        }
        Ok(())
    }
    pub(super) fn tomb_boss_movement(
        &mut self,
        id: i32,
        target: Option<Pos>,
    ) -> Result<(Motion, f32)> {
        if let Some(caller) = self.tomb_guard(id) {
            let (radius, speed) = self.boss_brain(id)?.guard_orbit;
            return Ok(self.tomb_circle(id, caller, radius, speed));
        }
        let e = &self.entities[&id];
        let (kind, pos, home) = (e.kind, e.pos, e.home);
        if e.stage == Some(RAGE) {
            let (range, speed, check) = b::leash(kind);
            let now = self.now;
            let brain = self.boss_brain_mut(id)?;
            brain.circling = None;
            // StayCloseToSpawn checks every `check` ms; once engaged it walks home every tick until within range.
            if brain.leash || now >= brain.leash_at {
                brain.leash = pos.distance(home) >= range;
                if brain.leash {
                    return Ok((
                        Motion::Protect {
                            anchor: Anchor::Home,
                            distance: 0.,
                        },
                        xml_speed(speed),
                    ));
                }
                brain.leash_at = now + check;
            }
            return Ok(match kind {
                // KeepDistance with its default distance of 10 backs away from anyone inside 9 tiles.
                d::GEB if target.is_some_and(|p| pos.distance(p) < 9.) => {
                    (Motion::Retreat { distance: 9. }, xml_speed(1.8))
                }
                d::GEB => (Motion::Stationary, 0.),
                _ => (
                    Motion::Follow {
                        sight: 10.,
                        stop: 2.4,
                        idle: 0.,
                        duration: 30000,
                        cooldown: if kind == d::NUT { 6000 } else { 5000 },
                    },
                    xml_speed(if kind == d::NUT { 1.3 } else { 1. }),
                ),
            });
        }
        let anchor = self
            .boss_brain(id)?
            .anchor
            .context("Tomb boss arena identity missing")?;
        ensure!(
            self.entities.contains_key(&anchor),
            "Tomb boss arena anchor disappeared"
        );
        let orbit = e.orbit.context("Tomb boss orbit missing")?;
        Ok(self.tomb_circle(id, anchor, orbit.radius, orbit.speed))
    }
    /// Circle `center`, taking the angle from the current position whenever the center changes.
    fn tomb_circle(&mut self, id: i32, center: i32, radius: f32, speed: f32) -> (Motion, f32) {
        let from = self.entities[&center].pos;
        let e = self.entities.get_mut(&id).unwrap();
        let brain = e.tomb.as_mut().expect("Tomb boss state checked");
        if brain.circling != Some(center) {
            brain.circling = Some(center);
            e.phase = (e.pos.y - from.y).atan2(e.pos.x - from.x);
        }
        (
            Motion::Orbit {
                anchor: Anchor::BoundEntity(center),
                radius,
            },
            speed,
        )
    }
    pub(super) fn tomb_artifact_mechanics(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, pos) = (e.kind, e.pos);
        if !self.boss_brain(id)?.initialized {
            let (speed, _) = b::artifact_motion(kind);
            let orbit = realm_events::Orbit {
                speed: xml_speed(speed * self.rng.gen_range(0.8..=1.2)),
                radius: 2. * self.rng.gen_range(0.5..=1.5),
                direction: -1.,
            };
            let now = self.now;
            let e = self.entities.get_mut(&id).unwrap();
            e.stage.get_or_insert(0);
            e.orbit = Some(orbit);
            let brain = e.tomb.as_mut().context("Tomb artifact state missing")?;
            brain.initialized = true;
            brain.next_listen = now;
            self.apply_condition(id, condition::INVULNERABLE, 4000)?;
        }
        // Orbit's protectee is the closest boss of its kind within 20 tiles; a miss searches again 20 s later.
        let brain = self.boss_brain(id)?;
        if brain
            .anchor
            .is_none_or(|anchor| !self.entities.contains_key(&anchor))
            && self.now >= brain.next_listen
        {
            let boss = b::artifact_boss(kind).context("Tomb artifact has no bound boss")?;
            let found = self
                .actors()
                .filter(|e| e.kind == boss && e.pos.distance(pos) < 20.)
                .min_by(|a, c| a.pos.distance(pos).total_cmp(&c.pos.distance(pos)))
                .map(|e| e.id);
            let now = self.now;
            let brain = self.boss_brain_mut(id)?;
            brain.anchor = found;
            if found.is_none() {
                brain.next_listen = now + 20000;
            }
        }
        Ok(())
    }
    pub(super) fn tomb_artifact_movement(&self, id: i32) -> Result<(Motion, f32)> {
        let e = &self.entities[&id];
        if let Some(anchor) = self
            .boss_brain(id)?
            .anchor
            .filter(|anchor| self.entities.contains_key(anchor))
        {
            let orbit = e.orbit.context("Tomb artifact orbit missing")?;
            return Ok((
                Motion::Orbit {
                    anchor: Anchor::BoundEntity(anchor),
                    radius: orbit.radius,
                },
                orbit.speed,
            ));
        }
        // Without its boss the artifact keeps fighting: Follow (acquire 20, speed 1.4).
        let (_, stop) = b::artifact_motion(e.kind);
        Ok((
            Motion::Follow {
                sight: 20.,
                stop,
                idle: 0.,
                duration: 30000,
                cooldown: 5000,
            },
            xml_speed(1.4),
        ))
    }
    /// Statues and the anchor: each `Metamorphose`s once its deadline passes.
    pub(super) fn tomb_statue_step(&mut self, id: i32) -> Result<()> {
        let now = self.now;
        let e = self.entities.get_mut(&id).unwrap();
        e.stage.get_or_insert(0);
        let (kind, pos, stage) = (e.kind, e.pos, e.stage);
        let brain = e.tomb.as_mut().context("Tomb statue state missing")?;
        brain.initialized = true;
        let (due, bound) = (stage == Some(1) && now >= brain.next_spawn, brain.anchor);
        if !due {
            return Ok(());
        }
        if kind == d::ANCHOR {
            return self.defeat_entity(id);
        }
        let anchor = bound.context("Tomb statue anchor missing")?;
        let index = d::STATUES
            .iter()
            .position(|statue| *statue == kind)
            .context("not a Tomb statue")?;
        self.remove_entity(id);
        let boss = self.tomb_spawn(None, pos, d::BOSSES[index], 1, 0., Some(anchor))?[0];
        tracing::info!(
            statue = id,
            boss,
            kind = d::BOSSES[index],
            "Tomb statue came alive"
        );
        Ok(())
    }
    pub(super) fn tomb_awaken(&mut self) -> Result<()> {
        for kind in d::BOSSES {
            crate::encounter::validate(&self.content, kind)?;
            crate::loot::validate(&self.content, kind)?;
        }
        let mut statues = Vec::new();
        for kind in d::STATUES {
            let found: Vec<_> = self.actors().filter(|e| e.kind == kind).collect();
            ensure!(
                found.len() == 1 && self.walkable(found[0].pos),
                "Tomb awakening preflight rejected statue {kind:#x}"
            );
            statues.push(found[0].id);
        }
        for (&id, delay) in statues.iter().zip(STATUE_DELAYS) {
            let now = self.now;
            let e = self.entities.get_mut(&id).unwrap();
            e.stage = Some(1);
            e.tomb
                .as_mut()
                .context("Tomb statue state missing")?
                .next_spawn = now + delay;
        }
        self.tomb_statue_step(statues[0])?;
        tracing::info!("all objective sarcophagi defeated; Tomb statues coming alive");
        Ok(())
    }
    /// A boss's death passes its damage to the anchor; the last one starts the portal clock.
    pub(super) fn tomb_boss_death(&mut self, e: &Entity) -> Result<()> {
        let anchor = e
            .tomb
            .as_ref()
            .context("defeated Tomb boss state missing")?
            .anchor
            .context("defeated Tomb boss anchor missing")?;
        let root = self
            .entities
            .get_mut(&anchor)
            .context("Tomb completion anchor missing")?;
        for (character, damage) in &e.damage {
            let value = root.damage.entry(*character).or_default();
            *value = value
                .checked_add(*damage)
                .context("Tomb participation damage overflow")?;
        }
        if !self
            .actors()
            .any(|e| d::BOSSES.contains(&e.kind) || d::STATUES.contains(&e.kind))
        {
            let now = self.now;
            let root = self.entities.get_mut(&anchor).unwrap();
            root.stage = Some(1);
            let brain = root
                .tomb
                .as_mut()
                .context("Tomb completion state missing")?;
            brain.completion_pos = Some(e.pos);
            brain.next_spawn = now + PORTAL_DELAY_MS;
        }
        Ok(())
    }
    pub(in crate::world) fn tomb_boss_schedule(&self, id: i32, elapsed: u64) -> Result<Schedule> {
        let e = &self.entities[&id];
        let brain = self.boss_brain(id)?;
        let order = brain.order.and_then(|(orderer, stint, _)| {
            let o = self.entities.get(&orderer)?;
            let spec = b::order(o.kind, o.stage?, e.kind)?;
            let age = self.now.checked_sub(o.activated?)?;
            (o.tomb.as_ref()?.stint == stint).then_some(())?;
            Some((
                spec.volley?,
                if spec.remind { age % b::REMIND_MS } else { age },
            ))
        });
        b::schedule(
            e.kind,
            e.stage.context("Tomb attack phase missing")?,
            elapsed,
            brain.stint,
            order,
        )
    }
}
