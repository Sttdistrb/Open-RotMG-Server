// Behavior follows a reconstruction, not recovered official code: https://github.com/trapped/rotmg_svr/blob/593e490803fe0ad168ead408cacd5287d778acfe/wServer/logic/db/BehaviorDb.Tomb.cs; selected 123.5.1 XML takes precedence.
use super::*;
mod ai;
#[cfg(test)]
mod boss_tests;
mod bosses;
#[cfg(test)]
mod minion_tests;
mod minions;
#[cfg(test)]
mod tests;
mod worship;

use crate::{
    condition,
    dungeon::tomb as d,
    encounter::{Anchor, Motion},
};
use std::f32::consts::TAU;

#[derive(Clone, Debug, Default, Serialize)]
pub(super) struct State {
    pub anchor: Option<i32>,
    pub producer: Option<i32>,
    /// An ordered boss orbits (orderer, orderer's state entry count).
    pub guard: Option<(i32, u64)>,
    /// `ObjectToss` landings in flight: (deadline, position).
    pub tosses: Vec<(u64, Pos)>,
    pub next_heal: u64,
    pub next_spawn: u64,
    pub initialized: bool,
    pub completion_pos: Option<Pos>,
    pub paralyzed: bool,
    /// The entity a boss is circling; a new center re-takes the angle from the boss's position.
    pub circling: Option<i32>,
    /// Boss state entries so far: one attack clock set and one order identity per entry.
    pub stint: u64,
    /// `Remind` child entries in the current state.
    pub reminds: u64,
    /// `FollowOrders` target and the next search; artifacts search their protectee with the same clock.
    pub listen: Option<i32>,
    pub next_listen: u64,
    /// The order being obeyed: (orderer, orderer stint, Remind entry).
    pub order: Option<(i32, u64, u64)>,
    /// Ordered Orbit: (radius, speed).
    pub guard_orbit: (f32, f32),
    /// `MakeMinions` deadlines of the current state; children remember (state, behaviour).
    pub makers: [u64; 6],
    pub maker: Option<(u64, u8)>,
    /// Nut's `Heal` countdowns per state and behaviour, which run only while that state is active.
    pub heal_left: [[u64; 3]; 10],
    pub last_tick: u64,
    /// Per-state Orbit radius and speed factors, drawn once.
    pub variation: [[f32; 2]; 10],
    /// GoInsane `StayCloseToSpawn`: engaged, and the next check.
    pub leash: bool,
    pub leash_at: u64,
}
impl State {
    pub fn for_kind(kind: u16) -> Option<Self> {
        d::contains(kind).then(Self::default)
    }
    pub fn suspend(&mut self, delta: u64) {
        self.next_heal += delta;
        self.next_spawn += delta;
        self.next_listen += delta;
        self.last_tick += delta;
        self.leash_at += delta;
        for deadline in &mut self.makers {
            *deadline += delta;
        }
        for (deadline, _) in &mut self.tosses {
            *deadline += delta;
        }
    }
}

impl World {
    pub(super) fn populate_tomb_entry(&mut self) -> Result<()> {
        // One selected PerRealmMax site feeds the shared director, which reserves and earns the actor.
        let pos = self.place_named_setpiece(d::SPHINX, realm_events::EVENT_TERRAINS)?;
        let id = self.spawn_entity(d::SPHINX, pos, vec![])?;
        self.entities
            .get_mut(&id)
            .unwrap()
            .quest
            .set(Some(id), id, &mut self.quest_ids);
        tracing::info!(
            entity = id,
            kind = d::SPHINX,
            x = pos.x,
            y = pos.y,
            "finite Tomb entrance Sphinx site prepared"
        );
        Ok(())
    }
    pub(super) fn tomb_bindings(&mut self) -> Result<()> {
        let anchors: Vec<_> = self
            .actors()
            .filter(|e| e.kind == d::ANCHOR)
            .map(|e| e.id)
            .collect();
        if anchors.is_empty() {
            return Ok(());
        }
        ensure!(
            anchors.len() == 1,
            "Tomb must have exactly one arena anchor"
        );
        let anchor = anchors[0];
        for kind in d::STATUES {
            ensure!(
                self.actors().filter(|e| e.kind == kind).count() == 1,
                "Tomb statue {kind:#x} is missing or duplicated"
            );
        }
        ensure!(
            self.actors().any(|e| e.kind == d::SARCOPHAGUS),
            "Tomb has no objective sarcophagi"
        );
        let ids: Vec<_> = self
            .actors()
            .filter(|e| d::contains(e.kind))
            .map(|e| e.id)
            .collect();
        for id in ids {
            let e = &self.entities[&id];
            let bound = if d::STATUES.contains(&e.kind) {
                Some(anchor)
            } else if matches!(e.kind, 0xd2a | 0xd2b) {
                // Bomb traps are not map objects: each switch tosses its own and binds them as they land.
                let owners: Vec<_> = self
                    .actors()
                    .filter(|other| other.kind == d::SARCOPHAGUS && other.pos.distance(e.pos) < 10.)
                    .map(|e| e.id)
                    .collect();
                ensure!(
                    owners.len() == 1,
                    "Tomb actor {id} has {} candidate room owners",
                    owners.len()
                );
                Some(owners[0])
            } else {
                None
            };
            self.entities
                .get_mut(&id)
                .unwrap()
                .tomb
                .as_mut()
                .context("Tomb actor state missing")?
                .anchor = bound;
        }
        Ok(())
    }
    fn tomb_spawn(
        &mut self,
        producer: Option<i32>,
        origin: Pos,
        kind: u16,
        count: usize,
        radius: f32,
        anchor: Option<i32>,
    ) -> Result<Vec<i32>> {
        crate::encounter::validate(&self.content, kind)?;
        crate::loot::validate(&self.content, kind)?;
        ensure!(count > 0 && count <= 16, "invalid Tomb summon count");
        let owned = self
            .actors()
            .filter(|e| {
                e.parent.is_some()
                    || e.quest.is_some()
                    || e.tomb.as_ref().is_some_and(|b| b.producer.is_some())
            })
            .count();
        ensure!(
            owned + self.named_births.len() + (if producer.is_some() { count } else { 0 })
                <= self.summon_limit(),
            SummonBudget("Tomb summon budget exhausted".into())
        );
        let positions: Vec<_> = (0..count)
            .map(|n| {
                let angle = n as f32 * TAU / count as f32;
                Pos {
                    x: origin.x + radius * angle.cos(),
                    y: origin.y + radius * angle.sin(),
                }
            })
            .collect();
        ensure!(
            positions.iter().all(|p| self.walkable(*p)),
            "Tomb summon site is blocked, producer {producer:?}, kind {kind:#x}"
        );
        let mut ids = Vec::with_capacity(count);
        for position in positions {
            let id = self.insert_entity(kind, position, vec![])?;
            let brain = self
                .entities
                .get_mut(&id)
                .unwrap()
                .tomb
                .as_mut()
                .context("Tomb summon state missing")?;
            // Room occupants and artifacts survive their summoner; generic parent expiry must not erase them.
            brain.producer = producer;
            brain.anchor = anchor;
            ids.push(id);
        }
        Ok(ids)
    }
    fn tomb_owned(&self, producer: i32, kind: u16) -> Vec<i32> {
        self.actors()
            .filter(|e| {
                e.kind == kind
                    && e.tomb
                        .as_ref()
                        .is_some_and(|b| b.producer == Some(producer))
            })
            .map(|e| e.id)
            .collect()
    }
    fn tomb_heal(&mut self, id: i32, amount: i32) -> Result<()> {
        let e = self
            .entities
            .get_mut(&id)
            .context("Tomb heal target missing")?;
        if e.conditions(self.now) & condition::bit(condition::SICK) != 0 {
            return Ok(());
        }
        let delta = (self.content.objects[&e.kind].hp - e.hp).min(amount).max(0);
        if delta == 0 {
            return Ok(());
        }
        e.hp += delta;
        let mut out = Writer::new();
        out.i32(id).utf(&format!("+{delta}")).u32(0xff00ff00);
        for player in self.players.values().filter(|p| p.known.contains(&id)) {
            send(player, wire::NOTIFICATION, out.0.clone());
        }
        Ok(())
    }
    pub(super) fn tomb_death(&mut self, e: &Entity) -> Result<()> {
        if e.kind == d::SARCOPHAGUS && !self.actors().any(|e| e.kind == d::SARCOPHAGUS) {
            self.tomb_awaken()?;
        }
        if d::BOSSES.contains(&e.kind) {
            self.tomb_boss_death(e)?;
        }
        if e.kind == 0xd1a {
            self.mummy_death(e)?;
        }
        // MetamorphoseAtDeath prob 0.33 in the Release 7.0 server XML: only some jars hide a Scarab.
        if (0xd2d..=0xd30).contains(&e.kind) && self.rng.gen_bool(0.33) {
            self.tomb_spawn(Some(e.id), e.pos, 0xd1b, 1, 0., None)?;
        }
        Ok(())
    }
}
