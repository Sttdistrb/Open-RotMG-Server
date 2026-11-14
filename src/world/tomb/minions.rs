// Swarms, jackals, the Bloated Mummy, Scarabs, turrets, the bomb-trap room and the Tomb Gang follow the Release 7.0
// server XML (data/reference/release-7.0/xml/dungeons/tombOfTheAncients.xml). The switch's "1", "2", "3", "*click*"
// countdown is in chat in Igu8lFDRHg0 (2012-08-29): https://archive.org/details/youtube-Igu8lFDRHg0
use super::*;
use crate::encounter::tomb::{minions as m, xml_speed};

const WARRIOR: u16 = 0xd16;
const VETERAN: u16 = 0xd17;
const ASSASSIN: u16 = 0xd18;
const LORD: u16 = 0xd19;
const MUMMY: u16 = 0xd1a;
const SCARAB: u16 = 0xd1b;
const EAGLE: u16 = 0xd3a;
const JACKAL_PRIEST: u16 = 0xd3b;
const LION: u16 = 0xd3c;
/// The `ShowEffect` Throw colour of an `ObjectToss`.
const TOSS_COLOR: u32 = 0xffffc600;
const RED: u32 = 0xffff0000;

pub(in crate::world) fn owns(kind: u16) -> bool {
    matches!(kind, 0xd10..=0xd1b | 0xd31..=0xd38 | 0xd3a..=0xd3c)
}

/// `Follow`: chase within `sight` down to `stop`, give up after 30 s for 5 s, and move at `idle` meanwhile.
fn follow(sight: f32, stop: f32, idle: f32) -> Motion {
    Motion::Follow {
        sight,
        stop,
        idle,
        duration: 30000,
        cooldown: 5000,
    }
}

/// `Heal`: every `cooldown`, up to `count` hurt `patient`s within `range` regain `amount` (`None`: full HP).
struct Heal {
    patient: u16,
    range: f32,
    count: usize,
    amount: Option<i32>,
    cooldown: u64,
}

impl World {
    fn minion_brain(&mut self, id: i32) -> &mut super::State {
        self.entities.get_mut(&id).unwrap().tomb.as_mut().unwrap()
    }
    fn minion_clock(&self, id: i32) -> Result<(u64, u64)> {
        let e = &self.entities[&id];
        Ok((
            e.stage.context("Tomb minion phase missing")?,
            self.now - e.activated.context("Tomb minion clock missing")?,
        ))
    }
    fn minion_enter(&mut self, id: i32, stage: u64) {
        let e = self.entities.get_mut(&id).unwrap();
        e.stage = Some(stage);
        e.activated = Some(self.now);
    }
    /// `hitpointsLessThan`.
    fn below(&self, id: i32, percent: i32) -> bool {
        let e = &self.entities[&id];
        e.hp * 100 < self.content.objects[&e.kind].hp * percent
    }
    /// `playerWithin`.
    fn player_within(&self, pos: Pos, range: f32) -> bool {
        self.players
            .values()
            .any(|p| p.active() && !p.paused && p.pos.distance(pos) <= range)
    }
    fn nearest_of(&self, pos: Pos, kinds: &[u16], range: f32) -> Option<i32> {
        self.actors()
            .filter(|e| kinds.contains(&e.kind) && e.pos.distance(pos) < range)
            .min_by(|a, b| {
                a.pos
                    .distance(pos)
                    .total_cmp(&b.pos.distance(pos))
                    .then(a.id.cmp(&b.id))
            })
            .map(|e| e.id)
    }
    /// `FollowOrders` and `Protect` keep the leader they found until it dies, then take the nearest within `range`.
    fn minion_leader(&mut self, id: i32, kinds: &[u16], range: f32) -> Option<i32> {
        let pos = self.entities[&id].pos;
        let leader = self.entities[&id]
            .tomb
            .as_ref()
            .unwrap()
            .anchor
            .filter(|l| {
                self.entities
                    .get(l)
                    .is_some_and(|e| kinds.contains(&e.kind))
            })
            .or_else(|| self.nearest_of(pos, kinds, range));
        self.minion_brain(id).anchor = leader;
        leader
    }
    /// `Explode` and `Metamorphose`: the actor leaves without loot or experience; its death behaviours still run.
    fn minion_vanish(&mut self, id: i32) -> Result<()> {
        let e = self.remove_entity(id);
        self.tomb_death(&e)
    }
    fn set_alt_texture(&mut self, id: i32, texture: i32) {
        let e = self.entities.get_mut(&id).unwrap();
        e.extra_stats.retain(|(stat, _)| *stat != 61);
        if texture != 0 {
            e.extra_stats.push((61, texture));
        }
    }
    /// `ObjectToss`: a placeholder lands at `pos` and becomes the child 1.5 s later.
    fn queue_toss(&mut self, id: i32, pos: Pos) {
        self.telegraph_throw(id, pos, TOSS_COLOR);
        let deadline = self.now + 1500;
        self.minion_brain(id).tosses.push((deadline, pos));
    }
    fn land_tosses(&mut self, id: i32, child: u16) -> Result<()> {
        let now = self.now;
        let brain = self.minion_brain(id);
        let (due, later): (Vec<_>, Vec<_>) = brain.tosses.drain(..).partition(|(at, _)| *at <= now);
        brain.tosses = later;
        for (_, pos) in due {
            if self.walkable(pos) {
                // A switch's traps answer to it; tossed Scarabs are free.
                let anchor = (child == d::TRAP).then_some(id);
                self.tomb_spawn(Some(id), pos, child, 1, 0., anchor)?;
            }
        }
        Ok(())
    }
    /// An off-floor `ObjectToss` landing moves to the nearest walkable point within 1.5 tiles.
    fn nearby_walkable(&self, pos: Pos) -> Option<Pos> {
        std::iter::once(pos)
            .chain((1..=3).flat_map(|ring| {
                (0..8).map(move |n| {
                    let (r, a) = (ring as f32 * 0.5, n as f32 * TAU / 8.);
                    Pos {
                        x: pos.x + r * a.cos(),
                        y: pos.y + r * a.sin(),
                    }
                })
            }))
            .find(|p| self.walkable(*p))
    }
    fn minion_heal(&mut self, id: i32, heal: Heal, ordered: bool) -> Result<()> {
        let brain = self.entities[&id].tomb.as_ref().unwrap();
        let due = if ordered {
            brain.next_spawn
        } else {
            brain.next_heal
        };
        if self.now < due {
            return Ok(());
        }
        let pos = self.entities[&id].pos;
        let mut hurt: Vec<_> = self
            .actors()
            .filter(|e| {
                e.kind == heal.patient
                    && e.hp < self.content.objects[&e.kind].hp
                    && e.pos.distance(pos) < heal.range
            })
            .map(|e| (e.pos.distance(pos), e.id))
            .collect();
        hurt.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        hurt.truncate(heal.count);
        for &(_, patient) in &hurt {
            self.tomb_heal(patient, heal.amount.unwrap_or(i32::MAX))?;
        }
        // With nobody hurt, Heal looks again 1 s later.
        let next = self.now + if hurt.is_empty() { 1000 } else { heal.cooldown };
        let brain = self.minion_brain(id);
        if ordered {
            brain.next_spawn = next;
        } else {
            brain.next_heal = next;
        }
        Ok(())
    }

    pub(in crate::world) fn minion_step(
        &mut self,
        id: i32,
        target: Option<Pos>,
        fresh: bool,
    ) -> Result<()> {
        if fresh {
            self.minion_birth(id)?;
        }
        match self.entities[&id].kind {
            0xd10 | 0xd12 | 0xd14 => self.swarm_minion_step(id, target),
            0xd11 | 0xd13 | 0xd15 => self.swarm_master_step(id),
            WARRIOR..=ASSASSIN => self.jackal_step(id),
            LORD => self.jackal_lord_step(id),
            MUMMY => self.mummy_step(id, target),
            0xd31..=0xd36 => self.turret_step(id),
            d::SWITCH => self.switch_step(id),
            d::TRAP => self.trap_step(id),
            EAGLE..=LION => self.gang_step(id),
            _ => Ok(()),
        }
    }
    fn minion_birth(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, pos) = (e.kind, e.pos);
        let now = self.now;
        match kind {
            // MakeMinions startWithMinions: the full escort appears on its leader, then one more per cooldown.
            0xd11 | 0xd13 | 0xd15 => {
                self.minion_brain(id).next_spawn = now + 1400;
                self.tomb_spawn(Some(id), pos, kind - 1, 6, 0., Some(id))?;
            }
            LORD => {
                let brain = self.minion_brain(id);
                brain.next_spawn = now + 60000;
                brain.next_heal = now + 2000;
                self.apply_condition(id, condition::ARMORED, 5000)?;
                self.tomb_spawn(Some(id), pos, WARRIOR, 4, 0., Some(id))?;
            }
            VETERAN => self.apply_condition(id, condition::ARMORED, 2000)?,
            0xd31..=0xd36 => {
                // The centre turrets carry a lifelong top-level "Stasis Immune"; edge turrets do not.
                if kind >= 0xd34 {
                    self.entities.get_mut(&id).unwrap().condition |=
                        condition::bit(condition::STASIS_IMMUNE);
                }
                self.set_alt_texture(id, i32::from(m::turret_attacking(kind, 0)))
            }
            d::SWITCH => self.toss_traps(id),
            JACKAL_PRIEST => self.minion_brain(id).next_heal = now + 1600,
            LION => self.circle(id, 1.),
            _ => {}
        }
        Ok(())
    }
    /// `Circle` keeps `distance` 8 around its target in a direction rolled once.
    fn circle(&mut self, id: i32, speed: f32) {
        let direction = if self.rng.gen_bool(0.5) { 1. } else { -1. };
        self.entities.get_mut(&id).unwrap().orbit = Some(realm_events::Orbit {
            speed: xml_speed(speed),
            radius: 8.,
            direction,
        });
    }

    fn swarm_minion_step(&mut self, id: i32, target: Option<Pos>) -> Result<()> {
        let (kind, pos) = (self.entities[&id].kind, self.entities[&id].pos);
        let (stage, age) = self.minion_clock(id)?;
        if stage == m::EXPLODING {
            if age >= 50 {
                self.minion_vanish(id)?;
            }
            return Ok(());
        }
        let leader = self.minion_leader(id, &[kind + 1], 15.);
        // OrderKamakaze adds Explode (range 2) to the rush.
        if leader.is_some_and(|l| self.entities[&l].stage == Some(m::KAMIKAZE))
            && target.is_some_and(|p| p.distance(pos) <= 2.)
        {
            self.minion_enter(id, m::EXPLODING);
        }
        Ok(())
    }
    fn swarm_master_step(&mut self, id: i32) -> Result<()> {
        let (kind, pos) = (self.entities[&id].kind, self.entities[&id].pos);
        let (stage, _) = self.minion_clock(id)?;
        let next = match stage {
            0 if self.below(id, 60) => Some(m::SWARM),
            m::SWARM if self.below(id, 15) => Some(m::KAMIKAZE),
            _ => None,
        };
        if let Some(next) = next {
            self.minion_enter(id, next);
        }
        if self.now >= self.entities[&id].tomb.as_ref().unwrap().next_spawn {
            self.minion_brain(id).next_spawn = self.now + 1400;
            if self.tomb_owned(id, kind - 1).len() < 6 {
                self.tomb_spawn(Some(id), pos, kind - 1, 1, 0., Some(id))?;
            }
        }
        Ok(())
    }

    fn jackal_lord_step(&mut self, id: i32) -> Result<()> {
        let pos = self.entities[&id].pos;
        let (stage, _) = self.minion_clock(id)?;
        let next = match stage {
            0 if self.below(id, 65) => Some(m::RANK1),
            m::RANK1 if self.below(id, 35) => Some(m::RANK2),
            _ => None,
        };
        if let Some(next) = next {
            self.minion_enter(id, next);
            self.minion_brain(id).next_heal = self.now + 2000;
            self.apply_condition(id, condition::ARMORED, 5000)?;
        }
        if self.now >= self.entities[&id].tomb.as_ref().unwrap().next_spawn {
            self.minion_brain(id).next_spawn = self.now + 60000;
            if self.tomb_owned(id, WARRIOR).len() < 4 {
                self.tomb_spawn(Some(id), pos, WARRIOR, 1, 0., Some(id))?;
            }
        }
        // Wait mends two Warriors and PromoteRank1 one Veteran, both to full; PromoteRank2 names a "Jackal Master"
        // that does not exist, so it heals nobody.
        let (patient, count) = match next.unwrap_or(stage) {
            0 => (WARRIOR, 2),
            m::RANK1 => (VETERAN, 1),
            _ => return Ok(()),
        };
        self.minion_heal(
            id,
            Heal {
                patient,
                range: 15.,
                count,
                amount: None,
                cooldown: 2000,
            },
            false,
        )
    }
    fn jackal_step(&mut self, id: i32) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, pos, producer) = (e.kind, e.pos, e.tomb.as_ref().unwrap().producer);
        let (stage, age) = self.minion_clock(id)?;
        let lord = self.minion_leader(id, &[LORD], 15.);
        let (order, child) = match kind {
            WARRIOR => (m::RANK1, VETERAN),
            VETERAN => (m::RANK2, ASSASSIN),
            _ => return Ok(()),
        };
        if lord.is_none_or(|l| self.entities[&l].stage != Some(order)) {
            if stage == m::PROMOTING {
                self.minion_enter(id, 0);
            }
            return Ok(());
        }
        if stage != m::PROMOTING {
            self.minion_enter(id, m::PROMOTING);
        } else if age >= 200 {
            // Metamorphose (time 0.2): the promoted jackal takes this one's place.
            self.tomb_spawn(producer, pos, child, 1, 0., lord)?;
            self.minion_vanish(id)?;
        }
        Ok(())
    }

    fn mummy_step(&mut self, id: i32, target: Option<Pos>) -> Result<()> {
        let pos = self.entities[&id].pos;
        let (stage, age) = self.minion_clock(id)?;
        if stage == m::MUMMY_EXPLODING {
            if age >= 50 {
                self.minion_vanish(id)?;
            }
            return Ok(());
        }
        self.land_tosses(id, SCARAB)?;
        let near = self.player_within(pos, 10.);
        let next = match stage {
            0 if near => Some(m::STOVE),
            m::STOVE if near && age >= 200 => Some(m::HEATING),
            m::HEATING..=m::BOILING if age >= 3000 => Some(stage + 1),
            m::BOILING_OVER if age >= 4000 => Some(m::EXPLODE),
            // Explode waits for a visible player within 8 tiles.
            m::EXPLODE if target.is_some_and(|p| p.distance(pos) <= 8.) => Some(m::MUMMY_EXPLODING),
            _ => None,
        };
        if let Some(next) = next {
            self.minion_enter(id, next);
            // Each state's ObjectToss starts afresh, so its first toss is due at once.
            self.minion_brain(id).next_spawn = self.now;
            let stasis_immune = condition::bit(condition::STASIS_IMMUNE);
            match next {
                m::HALF => self.flash_inland(id, RED, 0.1, 10.),
                m::BOILING => self.flash_inland(id, RED, 0.1, 30.),
                m::BOILING_OVER => {
                    self.flash_inland(id, RED, 0.1, 60.);
                    self.entities.get_mut(&id).unwrap().condition |= stasis_immune;
                }
                m::EXPLODE if !self.content.objects[&MUMMY].stasis_immune => {
                    self.entities.get_mut(&id).unwrap().condition &= !stasis_immune;
                }
                _ => {}
            }
        }
        let (stage, age) = self.minion_clock(id)?;
        // ChangeSize rate 20: +20 % per 0.2 s up to the state's size.
        let size = match stage {
            m::HEATING => Some(100),
            m::HALF => Some(120),
            m::BOILING => Some(140),
            m::BOILING_OVER => Some(160),
            _ => None,
        };
        if let Some(size) = size {
            let grown = (size - 20 + i32::try_from(age / 10)?).min(size);
            let e = self.entities.get_mut(&id).unwrap();
            e.size = e.size.max(grown);
        }
        if self.now < self.entities[&id].tomb.as_ref().unwrap().next_spawn {
            return Ok(());
        }
        match stage {
            m::HEATING..=m::BOILING => {
                let cooldown = [2000, 1800, 1400][usize::try_from(stage - m::HEATING)?];
                // Targeted ObjectToss: onto a player within 7; one within 27 is retried every tick.
                match target.map(|p| (p, p.distance(pos))) {
                    Some((p, distance)) if distance <= 7. => {
                        self.queue_toss(id, p);
                        self.minion_brain(id).next_spawn = self.now + cooldown;
                    }
                    Some((_, distance)) if distance <= 27. => {}
                    _ => self.minion_brain(id).next_spawn = self.now + cooldown,
                }
            }
            m::BOILING_OVER => {
                // Four auto tosses 3 tiles out; `offset` is not an ObjectToss attribute, so they leave together.
                for angle in [90f32, 270., 180., 0.] {
                    let angle = angle.to_radians();
                    let spot = Pos {
                        x: pos.x + 3. * angle.cos(),
                        y: pos.y + 3. * angle.sin(),
                    };
                    if let Some(spot) = self.nearby_walkable(spot) {
                        self.queue_toss(id, spot);
                    }
                }
                self.minion_brain(id).next_spawn = self.now + 3500;
            }
            _ => {}
        }
        Ok(())
    }
    /// ReleaseSpawnAtDeath of the state the mummy died in; Scarabs still in flight land at once.
    pub(super) fn mummy_death(&mut self, e: &Entity) -> Result<()> {
        let (least, most) = match e.stage {
            Some(m::HEATING) => (0, 1),
            Some(m::HALF) => (1, 2),
            Some(m::BOILING | m::BOILING_OVER) => (2, 3),
            Some(m::EXPLODE | m::MUMMY_EXPLODING) => (3, 4),
            _ => (0, 0),
        };
        let count = self.rng.gen_range(least..=most);
        if count > 0 {
            self.tomb_spawn(Some(e.id), e.pos, SCARAB, count, 0., None)?;
        }
        let tosses = e
            .tomb
            .as_ref()
            .map(|b| b.tosses.clone())
            .unwrap_or_default();
        for (_, pos) in tosses {
            if self.walkable(pos) {
                self.tomb_spawn(Some(e.id), pos, SCARAB, 1, 0., None)?;
            }
        }
        Ok(())
    }

    fn turret_step(&mut self, id: i32) -> Result<()> {
        let (kind, pos) = (self.entities[&id].kind, self.entities[&id].pos);
        let (stage, age) = self.minion_clock(id)?;
        let near = |range| self.player_within(pos, range);
        let next = match (kind, stage) {
            (0xd31, 0) if near(7.) => Some(1),
            (0xd31, 1) if !near(8.) => Some(0),
            (0xd32, 0) if age >= 3000 => Some(1),
            (0xd32, 1) | (0xd33, _) if age >= 2000 => Some(1 - stage),
            (0xd34, 0) if near(10.) => Some(1),
            (0xd34, 1 | 2) if !near(11.) => Some(0),
            (0xd34, 1 | 2) if age >= 2200 => Some(3 - stage),
            (0xd35 | 0xd36, 0) if age >= 2000 => Some(1),
            (0xd35, 1) if age >= 2000 && near(20.) => Some(0),
            (0xd36, 1) if age >= 2000 && near(6.) => Some(0),
            _ => None,
        };
        if let Some(next) = next {
            self.minion_enter(id, next);
            self.set_alt_texture(id, i32::from(m::turret_attacking(kind, next)));
        }
        Ok(())
    }

    /// Six auto ObjectTosses at 0°, 60° … 300° land a trap 7 ± 2 tiles out on a tile centre; a no-walk landing
    /// is thrown again with a new jitter.
    fn toss_traps(&mut self, id: i32) {
        let origin = self.entities[&id].pos;
        for n in 0..6 {
            let angle = (60. * n as f32).to_radians();
            for _ in 0..64 {
                let distance = 7. + self.rng.gen_range(-2. ..=2.);
                let spot = Pos {
                    x: (origin.x + distance * angle.cos()).floor() + 0.5,
                    y: (origin.y + distance * angle.sin()).floor() + 0.5,
                };
                if self.walkable(spot) {
                    self.queue_toss(id, spot);
                    break;
                }
            }
        }
    }
    fn switch_say(&self, id: i32, text: &str) {
        tracing::info!(entity = id, %text, "Tomb switch countdown");
        let packet = chat::text_packet("#Switch", id, 10, text);
        for p in self.players.values().filter(|p| p.known.contains(&id)) {
            send(p, packet.id, packet.body.clone());
        }
    }
    fn switch_step(&mut self, id: i32) -> Result<()> {
        self.land_tosses(id, d::TRAP)?;
        let pos = self.entities[&id].pos;
        let (stage, age) = self.minion_clock(id)?;
        let on = self.player_within(pos, 1.);
        // WaitAgain, Wait, Tick1-3: stepping off during the countdown returns to Wait.
        let next = match stage {
            0 if on && age >= 200 => Some(m::WAIT),
            m::WAIT if !on && age >= 400 => Some(0),
            m::WAIT if on && age >= 600 => Some(m::TICK1),
            m::TICK1..=m::TICK3 if !on => Some(m::WAIT),
            m::TICK1..=m::TICK3 if age >= 1200 => Some(stage + 1),
            _ => None,
        };
        let Some(next) = next else {
            return Ok(());
        };
        self.minion_enter(id, next);
        match next {
            m::TICK1..=m::TICK3 => {
                self.switch_say(id, ["1", "2", "3"][usize::try_from(next - m::TICK1)?]);
            }
            m::DONE => {
                self.switch_say(id, "*click*");
                self.set_alt_texture(id, 1);
                let traps: Vec<_> = self
                    .actors()
                    .filter(|e| {
                        e.kind == d::TRAP && e.tomb.as_ref().is_some_and(|b| b.anchor == Some(id))
                    })
                    .map(|e| e.id)
                    .collect();
                for trap in traps {
                    self.disarm_trap(trap)?;
                }
                tracing::info!(switch = id, "Tomb bomb room deactivated");
            }
            _ => {}
        }
        Ok(())
    }
    /// The switch's Done order: Metamorphose into a Deactivated Tomb Bomb Trap.
    fn disarm_trap(&mut self, id: i32) -> Result<()> {
        let pos = self.entities[&id].pos;
        self.minion_vanish(id)?;
        self.insert_entity(d::DISABLED_TRAP, pos, vec![])?;
        Ok(())
    }
    fn trap_step(&mut self, id: i32) -> Result<()> {
        let pos = self.entities[&id].pos;
        let switch = self.minion_leader(id, &[d::SWITCH], 15.);
        if switch.is_some_and(|s| self.entities[&s].stage == Some(m::DONE)) {
            return self.disarm_trap(id);
        }
        if self.now < self.entities[&id].tomb.as_ref().unwrap().next_spawn {
            return Ok(());
        }
        self.minion_brain(id).next_spawn = self.now + 3000;
        // GrenadeToss auto, defaultAngle 0, range 0.2: onto its own plate, and only while a player can see the trap.
        if self.players.values().any(|p| p.known.contains(&id)) {
            self.throw_grenade(
                id,
                Pos {
                    x: pos.x + 0.2,
                    y: pos.y,
                },
                4.2,
                120,
            )?;
        }
        Ok(())
    }

    /// The order a Tomb Gang member's leader is giving it: Eagle 1-2 (OrderSentry, OrderSentry2), Priest 1 (the
    /// Archer's OrderPriest states), Archer 1-2 (the Priest's OrderArcher states) or 3 (the Eagle's).
    fn gang_order(&mut self, id: i32) -> u64 {
        let kind = self.entities[&id].kind;
        let (listen, range): (&[u16], f32) = match kind {
            EAGLE => (&[JACKAL_PRIEST], 20.),
            JACKAL_PRIEST => (&[LION], 15.),
            _ => (&[JACKAL_PRIEST, EAGLE], 15.),
        };
        let Some(leader) = self.minion_leader(id, listen, range) else {
            return 0;
        };
        let leader = &self.entities[&leader];
        match (kind, leader.kind, leader.stage.unwrap_or(0) % m::ORDER) {
            (EAGLE, _, 1) | (JACKAL_PRIEST, _, 1 | 3) | (LION, JACKAL_PRIEST, 2) => 1,
            (EAGLE, _, 3) | (LION, JACKAL_PRIEST, 4) => 2,
            (LION, EAGLE, 2 | 4) => 3,
            _ => 0,
        }
    }
    fn gang_step(&mut self, id: i32) -> Result<()> {
        let kind = self.entities[&id].kind;
        let (stage, _) = self.minion_clock(id)?;
        let (own, heard) = (stage % m::ORDER, stage / m::ORDER);
        let next = (own < 4 && self.below(id, [80, 55, 30, 15][own as usize])).then_some(own + 1);
        let order = self.gang_order(id);
        if let Some(next) = next {
            self.minion_enter(id, next + m::ORDER * order);
            match (kind, next) {
                (EAGLE, 1) => {
                    self.apply_condition(id, condition::ARMORED, 3000)?;
                    self.circle(id, 1.6);
                }
                (EAGLE, 2) => self.apply_condition(id, condition::ARMORED, 4400)?,
                (EAGLE, 3) => self.apply_condition(id, condition::ARMORED, 3000)?,
                (JACKAL_PRIEST, 1..=3) => self.apply_condition(id, condition::INVULNERABLE, 400)?,
                (LION, 1..=3) => self.apply_condition(id, condition::INVULNERABLE, 500)?,
                _ => {}
            }
        } else if order != heard {
            self.entities.get_mut(&id).unwrap().stage = Some(own + m::ORDER * order);
        }
        if order != heard && order != 0 {
            // A new order: its ConditionEffect applies once and its Heal starts a fresh cooldown.
            match (kind, order) {
                (EAGLE, _) | (LION, 1 | 2) => self.apply_condition(id, condition::ARMORED, 4000)?,
                (JACKAL_PRIEST, _) => self.minion_brain(id).next_spawn = self.now + 1200,
                _ => {}
            }
        }
        if kind == JACKAL_PRIEST {
            let mend = |patient, cooldown| Heal {
                patient,
                range: 12.,
                count: 1,
                amount: Some(100),
                cooldown,
            };
            self.minion_heal(id, mend(EAGLE, 1600), false)?;
            if order == 1 {
                self.minion_heal(id, mend(LION, 1200), true)?;
            }
        }
        Ok(())
    }

    pub(in crate::world) fn minion_movement(
        &self,
        id: i32,
        target: Option<Pos>,
    ) -> Result<(Motion, f32)> {
        let e = &self.entities[&id];
        let (kind, pos) = (e.kind, e.pos);
        // A child made this tick (a tossed Scarab, a promoted jackal) moves before its first mechanics tick.
        let stage = e.stage.unwrap_or(0);
        let leader = e
            .tomb
            .as_ref()
            .and_then(|b| b.anchor)
            .filter(|l| self.entities.contains_key(l));
        let distance = target.map(|p| p.distance(pos));
        let within = |range: f32| distance.is_some_and(|d| d < range);
        let wander = (Motion::Wander, xml_speed(0.4));
        Ok(match kind {
            0xd10 | 0xd12 | 0xd14 => {
                let (range, speed) = match kind {
                    0xd10 => (2., 0.6),
                    0xd12 => (1., 0.6),
                    _ => (4., 1.8),
                };
                let order = leader.map(|l| (l, self.entities[&l].stage, self.entities[&l].pos));
                match order {
                    _ if stage == m::EXPLODING => (Motion::Stationary, 0.),
                    // Wait: Protect the master (acquire 11), closing to 0.2 tiles.
                    Some((master, Some(0), at)) if at.distance(pos) < 11. => (
                        Motion::Protect {
                            anchor: Anchor::BoundEntity(master),
                            distance: 0.2,
                        },
                        xml_speed(1.2),
                    ),
                    // Swarm and OrderKamakaze: Follow players to 1.2 tiles.
                    Some((_, Some(m::SWARM | m::KAMIKAZE), _)) => {
                        (follow(10., 1.2, 0.), xml_speed(1.8))
                    }
                    _ => (follow(10., range, 0.), xml_speed(speed)),
                }
            }
            0xd11 | 0xd13 | 0xd15 => {
                let (range, speed) = match kind {
                    0xd11 => (6., 0.6),
                    0xd13 => (7., 0.7),
                    _ => (8., 0.8),
                };
                (follow(10., range, xml_speed(0.4)), xml_speed(speed))
            }
            WARRIOR..=ASSASSIN => {
                let (range, speed) = if kind == ASSASSIN {
                    (2., 1.7)
                } else {
                    (4., 1.)
                };
                if within(10.) {
                    (follow(10., range, 0.), xml_speed(speed))
                } else if let Some(lord) = leader
                    && self.entities[&lord].pos.distance(pos) > 4.
                {
                    // Protect the Lord: walk back once more than 4 tiles away.
                    (
                        Motion::Protect {
                            anchor: Anchor::BoundEntity(lord),
                            distance: 4.,
                        },
                        xml_speed(0.7),
                    )
                } else {
                    wander
                }
            }
            LORD => match stage {
                // KeepDistance: `range` is not one of its attributes, so it keeps the default 10 tiles.
                m::RANK2 => match distance {
                    Some(d) if d < 15. && (d - 10.).abs() >= 1. => (
                        Motion::Maintain {
                            sight: 15.,
                            distance: 10.,
                        },
                        xml_speed(0.8),
                    ),
                    _ => wander,
                },
                _ => (
                    follow(10., if stage == 0 { 3. } else { 4. }, xml_speed(0.4)),
                    xml_speed(0.8),
                ),
            },
            MUMMY => match stage {
                m::HEATING..=m::BOILING if within(9.) => (
                    Motion::Maintain {
                        sight: 10.,
                        distance: 10.,
                    },
                    xml_speed(if stage == m::HEATING { 0.5 } else { 0.4 }),
                ),
                m::BOILING_OVER | m::EXPLODE => (follow(10., 1., 0.), xml_speed(0.8)),
                _ => (Motion::Stationary, 0.),
            },
            SCARAB => (follow(20., 0.2, xml_speed(0.4)), xml_speed(2.4)),
            EAGLE => match stage % m::ORDER {
                1 if within(15.) => (
                    Motion::Orbit {
                        anchor: Anchor::Player,
                        radius: 8.,
                    },
                    xml_speed(1.6),
                ),
                1 => (Motion::Stationary, 0.),
                own => {
                    let (range, speed) = match own {
                        0 => (2., 1.4),
                        2 => (1.8, 1.4),
                        3 => (1.6, 1.6),
                        _ => (1.4, 1.6),
                    };
                    (follow(10., range, 0.), xml_speed(speed))
                }
            },
            // Follow down to 6 tiles and KeepDistance 10 inside it hold the Priest about 6 tiles out.
            JACKAL_PRIEST if within(10.) => (
                Motion::Maintain {
                    sight: 10.,
                    distance: 6.,
                },
                xml_speed(1.2),
            ),
            LION if within(10.) => (
                Motion::Orbit {
                    anchor: Anchor::Player,
                    radius: 8.,
                },
                xml_speed(1.),
            ),
            _ => (Motion::Stationary, 0.),
        })
    }
}
