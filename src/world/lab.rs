// GPL-3.0 comparator: realm-src@1855c017eab870d13f0b61b1cf0b9e66a01922ff,
// BehaviorDb.Lab.cs (sebastianfra12, ossimc82); data/REALM-SRC-LICENSE.
use super::*;
use crate::{
    condition,
    dungeon::lab::{self, hc, xml_speed},
    encounter::{Anchor, Motion, nr_speed},
};

pub(super) struct Toss {
    owner: i32,
    pub(super) kind: u16,
    position: Pos,
    deadline: u64,
}

// Dr Terrible's Say sets by state, Release 7.0 server data (early 2013), madLab.xml: GreenPotion, AutomatedTurret,
// SummonMonster, HideInBubble, FinalState. Lines also read in t0f0_BWpBtw (2012-09-08) t=170-330, t=908-926 keep that
// chat's wording.
pub(super) const POTION_TAUNTS: &[&str] = &[
    "Have a deadly potion!",
    "Try my latest concoction.",
    "For Science!",
];
pub(super) const TURRET_TAUNTS: &[&str] = &[
    "My automatic turret will destroy you!",
    "If my calculations are correct, this will hurt you.",
    "Side effects may include your death!",
];
pub(super) const FEED_TAUNTS: &[&str] = &[
    "Time to feed my pets!",
    "You'll make a nice snack for my creations.",
    "Don't worry, your death will be documented closely.",
];
pub(super) const RETREAT_TAUNTS: &[&str] = &[
    "Great Scott! I must retreat.",
    "You've beaten me back.",
    "Time to delegate your death to my minions!",
];
pub(super) const RAGE_TAUNTS: &[&str] = &[
    "At least my final creation is safe.",
    "This isn't going to plan at all!",
    "What a terrible situation.",
    "You must have eaten your apple today.",
];
/// Dr Terrible tosses only at a player within 5 tiles (Release 7.0 server data (early 2013), madLab.xml ObjectToss
/// range 5). t0f0_BWpBtw (2012-09-08) t=922.75-924.5: rage potions land 3.7-4.6 tiles from him while the kiting archer
/// stands 6-8 tiles off, so the 2012 reach fits it.
const TOSS_RANGE: f32 = 5.;

impl World {
    /// Speech bubble and chat line, with the Say's chance. `everyone` broadcasts it to the whole Lab.
    fn lab_say(&mut self, id: i32, chance: f64, lines: &[&str], everyone: bool) {
        if !self.rng.gen_bool(chance) {
            return;
        }
        let text = *lines.choose(&mut self.rng).expect("Lab taunt lines");
        let e = &self.entities[&id];
        tracing::info!(entity = id, kind = e.kind, %text, "Mad Lab taunt");
        let name = format!("#{}", self.content.objects[&e.kind].name);
        let packet = chat::text_packet(&name, id, 5, text);
        for p in self
            .players
            .values()
            .filter(|p| everyone || p.pos.distance(e.pos) < 20.)
        {
            send(p, packet.id, packet.body.clone());
        }
    }

    pub(super) fn lab_step(&mut self) {
        let pools: Vec<_> = self
            .world_effect_actors()
            .filter(|e| matches!(e.kind, lab::HEXXER | lab::DEHEXXER))
            .map(|e| (e.kind, e.pos))
            .collect();
        for (id, player) in &mut self.players {
            if !player.character.alive || player.death_pending || player.departing {
                player.lab_conditions = 0;
                continue;
            }
            if player.paused {
                continue;
            }
            // Pools act on players standing in a vat, so a walkway beside one stays dry.
            let wet = matches!(
                self.map.cells
                    [(player.pos.y as i32 * self.map.width + player.pos.x as i32) as usize]
                    .ground,
                lab::BAD_VAT | lab::GOOD_VAT
            );
            let inside = |center: Pos| {
                (center.x as i32 - player.pos.x as i32).abs() < 2
                    && (center.y as i32 - player.pos.y as i32).abs() < 2
            };
            // Actor geometry is reconstructed, not inferred from particle extents or water IDs; blue wins overlaps.
            let blue = wet
                && pools
                    .iter()
                    .any(|(kind, pos)| *kind == lab::DEHEXXER && inside(*pos));
            let old = player.lab_conditions;
            if blue {
                player.lab_conditions = 0;
                player.statuses.remove(&condition::HEXED);
            } else if wet
                && pools
                    .iter()
                    .any(|(kind, pos)| *kind == lab::HEXXER && inside(*pos))
            {
                player.lab_conditions =
                    condition::bit(condition::HEXED) | condition::bit(condition::SPEEDY) | STUNNED;
                // A Hexxer also clears Invisible (Release 7.0 server data (early 2013), madLab.xml Hexxer
                // ClearConditionEffectAura).
                player.statuses.remove(&condition::INVISIBLE);
            }
            if old != player.lab_conditions {
                tracing::info!(
                    player = id,
                    before = old,
                    after = player.lab_conditions,
                    remedy = blue,
                    "Lab pool source conditions changed"
                );
            }
        }
        let mut i = 0;
        while i < self.lab_tosses.len() {
            if self.lab_tosses[i].deadline > self.now {
                i += 1;
                continue;
            }
            let toss = self.lab_tosses.remove(i);
            if let Err(error) = self.lab_spawn(toss.owner, toss.kind, toss.position) {
                tracing::error!(owner=toss.owner, kind=toss.kind, %error, "admitted Lab toss failed to land");
            }
        }
    }

    fn lab_spawn(&mut self, owner: i32, kind: u16, position: Pos) -> Result<i32> {
        ensure!(self.walkable(position), "Lab summon landing blocked");
        crate::encounter::validate(&self.content, kind)?;
        crate::loot::validate(&self.content, kind)?;
        ensure!(
            self.summon_count() + self.lab_tosses.len() < self.summon_limit(),
            SummonBudget("Lab shared summon budget exhausted".into())
        );
        let id = self.spawn_entity(kind, position, vec![])?;
        // TossObject's admitted 1500ms landing survives its thrower's death.
        let parent = self.entities.contains_key(&owner).then_some(owner);
        self.entities
            .get_mut(&id)
            .unwrap()
            .parent
            .set(parent, id, &mut self.timed_ids);
        Ok(id)
    }

    fn lab_stage(&mut self, id: i32, stage: u64) {
        let e = self.entities.get_mut(&id).unwrap();
        e.stage = Some(stage);
        e.activated = Some(self.now);
        e.next_aux = self.now;
        e.next_shot = self.now;
        tracing::info!(
            entity = id,
            kind = e.kind,
            stage,
            "Lab encounter phase entered"
        );
    }

    /// Distance from `pos` to the nearest player in play.
    fn lab_nearest(&self, pos: Pos) -> f32 {
        self.players
            .values()
            .filter(|p| p.character.alive && !p.death_pending && !p.departing && !p.paused)
            .map(|p| p.pos.distance(pos))
            .fold(f32::INFINITY, f32::min)
    }

    /// ChangeSize: grow `rate` × 5 size units a second from `from`, never past `to` or below the present size.
    fn lab_grow(&mut self, id: i32, from: i32, to: i32, rate: f32, elapsed: u64) {
        let e = self.entities.get_mut(&id).unwrap();
        e.size = e
            .size
            .max((from + (rate * 5. * elapsed as f32 / 1000.) as i32).min(to));
    }

    pub(super) fn lab_mechanics(
        &mut self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> Result<()> {
        let e = &self.entities[&id];
        let kind = e.kind;
        if kind == lab::BOSS {
            let mut stage = e.stage.unwrap_or(0);
            // Approved reconstruction makes the comparator's idle-only rage gate global and irreversible.
            let rage = e.hp < self.content.objects[&kind].hp / 5;
            // Even stages walk out with gas, odd ones hide in the bubble, 20 s each; stage 8 is rage.
            // t0f0_BWpBtw (2012-09-08, 2x clip) t=269-330 and hiaac1s96Ow (2012-09-01) t=484-545: 40 s period.
            let entered = e.stage.is_none() || stage < 8 && (rage || elapsed >= 20000);
            if entered {
                stage = if rage {
                    8
                } else if e.stage.is_none() {
                    0
                } else {
                    (stage + 1) % 8
                };
                self.lab_stage(id, stage);
                let hide = stage % 2 == 1;
                let e = self.entities.get_mut(&id).unwrap();
                if hide {
                    e.condition |= condition::bit(condition::INVINCIBLE);
                } else {
                    e.condition &= !condition::bit(condition::INVINCIBLE);
                }
                // The second Say of a phase: AutomatedTurret 10 s out, HideInBubble 1 s into the bubble.
                e.reaction_until = match (rage, hide) {
                    (true, _) => 0,
                    (_, true) => self.now + 1000,
                    _ => self.now + 10000,
                };
                self.landmark_texture(id, i32::from(hide));
                let lines = match (rage, hide) {
                    (true, _) => RAGE_TAUNTS,
                    (_, true) => FEED_TAUNTS,
                    _ => POTION_TAUNTS,
                };
                self.lab_say(id, 0.25, lines, false);
                // Mad Gas Controller picks the safe corner at random each cycle; the other three spawners flash for
                // 5 s (PreSpawn) before their gas.
                let safe = (!hide && !rage).then(|| 0x993 + self.rng.gen_range(0..4));
                let fixtures: Vec<_> = self
                    .entities
                    .values()
                    .filter(|e| matches!(e.kind, lab::CAGE | 0x993..=0x996))
                    .map(|e| (e.id, e.kind))
                    .collect();
                for (fixture, kind) in fixtures {
                    let e = self.entities.get_mut(&fixture).unwrap();
                    if kind == lab::CAGE {
                        // A cage flashes for 2 s (PreSummon) before it releases a minion.
                        if hide {
                            e.next_aux = self.now + 2000;
                            self.npc_flash(fixture, 0xffffff, 0.2, 2.);
                        }
                    } else {
                        let warned = safe.is_some_and(|safe| safe != kind);
                        e.stage = Some(if warned { 2 } else { 0 });
                        if warned {
                            self.npc_flash(fixture, 0xffffff, 0.5, 5.);
                        }
                    }
                }
            }
            let elapsed = if entered { 0 } else { elapsed };
            let hide = stage % 2 == 1;
            let fixtures: Vec<_> = self
                .entities
                .values()
                .filter(|e| matches!(e.kind, lab::BUBBLE | lab::CAGE | 0x993..=0x996))
                .map(|e| e.id)
                .collect();
            for fixture in fixtures {
                let e = self.entities.get_mut(&fixture).unwrap();
                e.parent.set(Some(id), fixture, &mut self.timed_ids);
                let kind = e.kind;
                // Release 7.0 server data (early 2013), madLab.xml Red Gas Spawner SpawnGas: an 18-shot ring every 2 s
                // from 5 s out until the bubble, flashing.
                if (0x993..=0x996).contains(&kind) && e.stage == Some(2) && elapsed >= 5000 {
                    e.stage = Some(1);
                    e.next_shot = self.now;
                    self.npc_flash(fixture, 0xffffff, 0.5, 20.);
                }
                if kind == lab::BUBBLE {
                    // Dr Terrible Bubble BubbleActive: alternate textures every 0.5 s.
                    self.landmark_texture(
                        fixture,
                        if hide {
                            1 + ((self.now / 500) % 2) as i32
                        } else {
                            0
                        },
                    );
                }
                if kind == lab::CAGE {
                    self.landmark_texture(fixture, if hide { 2 } else { 0 });
                }
            }
            let e = self.entities.get_mut(&id).unwrap();
            if e.reaction_until != 0 && self.now >= e.reaction_until {
                e.reaction_until = 0;
                let (chance, lines) = if hide {
                    (0.5, RETREAT_TAUNTS)
                } else {
                    (0.25, TURRET_TAUNTS)
                };
                self.lab_say(id, chance, lines, false);
            }
            if hide {
                // Monster Cage Summoning: MakeMinions (maxChildren 1, cooldown 4 s) from 2 s into the bubble, so a
                // killed minion is replaced. At most four live (C4sKt3Se0T0 2012-09-27 minimap); the uniform kind draw
                // is the XML's childIds.
                let home = self.entities[&id].home;
                let cages: Vec<_> = self
                    .entities
                    .values()
                    .filter(|e| e.kind == lab::CAGE && self.now >= e.next_aux)
                    .map(|e| (e.id, e.pos))
                    .collect();
                for (cage, position) in cages {
                    self.entities.get_mut(&cage).unwrap().next_aux = self.now + 4000;
                    let caged: Vec<_> = self
                        .actors()
                        .filter(|e| e.parent == Some(id) && matches!(e.kind, 0x1e23..=0x1e25))
                        .map(|e| e.home)
                        .collect();
                    if caged.len() >= 4 || caged.iter().any(|h| h.distance(position) < 0.1) {
                        continue;
                    }
                    // Selected cages occupy their wall cell: release straight into the room without bypassing collision.
                    let landing = Pos {
                        x: position.x + (home.x - position.x).signum(),
                        y: position.y,
                    };
                    let kind = [0x1e23, 0x1e24, 0x1e25][self.rng.gen_range(0..3)];
                    let child = self.lab_spawn(id, kind, landing)?;
                    self.entities.get_mut(&child).unwrap().home = position;
                }
            }
            if !hide
                && self.now >= self.entities[&id].next_aux
                && self.entities[&id].conditions(self.now) & STUNNED == 0
            {
                let pos = self.entities[&id].pos;
                let players: Vec<_> = self
                    .players
                    .values()
                    .filter(|p| {
                        p.character.alive
                            && !p.death_pending
                            && !p.departing
                            && !p.paused
                            && p.conditions(self.now) & condition::bit(condition::INVISIBLE) == 0
                            && p.pos.distance(pos) <= TOSS_RANGE
                            && self.walkable(p.pos)
                    })
                    .map(|p| p.pos)
                    .collect();
                if let Some(&position) = players.choose(&mut self.rng) {
                    // Out of the bubble: GreenPotion for 10 s (a potion every 2 s), then AutomatedTurret (a Turret
                    // Attack every 3 s); each toss restarts at its sub-state's entry. Rage tosses potions only, about
                    // every 8 s, and no turrets: t0f0_BWpBtw (2012-09-08, 2x clip) t=908-926.
                    let turret = stage < 8 && elapsed >= 10000;
                    let cooldown = match (stage, turret) {
                        (8, _) => 8000,
                        (_, true) => 3000,
                        _ => 2000.min(10000 - elapsed),
                    };
                    ensure!(
                        self.actors().filter(|e| e.parent == Some(id)).count()
                            + self.lab_tosses.iter().filter(|t| t.owner == id).count()
                            < 128,
                        SummonBudget("Dr Terrible owned summon budget exhausted".into())
                    );
                    self.telegraph_throw(id, position, 0xffffbf00);
                    self.lab_tosses.push(Toss {
                        owner: id,
                        kind: if turret { 0x12aa } else { 0x978 },
                        position,
                        deadline: self.now + 1500,
                    });
                    self.entities.get_mut(&id).unwrap().next_aux = self.now + cooldown;
                }
            }
        } else if matches!(kind, 0x981 | 0x1e23) {
            let (pos, stage) = (e.pos, e.stage.unwrap_or(0));
            if stage == 0 {
                // Ini wanders until a player is within 10; the dungeon one's Heal waits its first 3 s cooldown.
                if target.is_some_and(|p| pos.distance(p) <= 10.) {
                    self.lab_stage(id, 1);
                    if kind == 0x981 {
                        self.entities.get_mut(&id).unwrap().next_aux = self.now + 3000;
                    }
                }
            } else {
                // Protect: walk to the ward once it is more than 5 tiles away (in its acquire range), until within 2.
                let ward = if kind == 0x1e23 {
                    e.parent
                        .and_then(|boss| self.entities.get(&boss))
                        .map(|b| (b.pos.distance(pos), 9.))
                } else {
                    self.actors()
                        .filter(|c| c.kind == 0x983)
                        .map(|c| (c.pos.distance(pos), 8.))
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                };
                let next = match (stage, ward) {
                    (1, Some((d, acquire))) if d > 5. && d <= acquire => 2,
                    (2, Some((d, _))) if d >= 2. => 2,
                    _ => 1,
                };
                // A movement sub-state only: the heal and shot clocks run on.
                self.entities.get_mut(&id).unwrap().stage = Some(next);
            }
            let e = &self.entities[&id];
            if self.now < e.next_aux {
                return Ok(());
            }
            if kind == 0x1e23 {
                // Dr Terrible's Experiments heal him +500, also inside his bubble: t0f0_BWpBtw (2012-09-08) t=332-335,
                // C4sKt3Se0T0 (2012-09-27) t=40. The 2-tile reach and the 2.5 s cadence are estimates; the Release 7.0
                // data has this heal commented out (the post-2012 nerf).
                let healed = e.parent.filter(|boss| {
                    self.entities
                        .get(boss)
                        .is_some_and(|b| b.pos.distance(e.pos) <= 2.)
                });
                if let Some(boss) = healed {
                    self.heal_enemy(id, boss, 500)?;
                    self.entities.get_mut(&id).unwrap().next_aux = self.now + 2500;
                }
            } else if stage > 0 {
                // Release 7.0 server data (early 2013), madLab.xml Escaped Experiment Heal: every damaged Crusher
                // Abomination within 8 tiles +300, every 3 s (1 s while none needs it).
                let patients: Vec<_> = self
                    .actors()
                    .filter(|c| {
                        c.kind == 0x983
                            && c.pos.distance(e.pos) < 8.
                            && c.hp < self.content.objects[&c.kind].hp
                    })
                    .map(|c| c.id)
                    .collect();
                for &patient in &patients {
                    self.heal_enemy(id, patient, 300)?;
                }
                self.entities.get_mut(&id).unwrap().next_aux =
                    self.now + if patients.is_empty() { 1000 } else { 3000 };
            }
        } else if kind == 0x978 {
            // Green Potion: Explode, initialDelay 1 s.
            if elapsed >= 1000 && e.stage.is_none() {
                self.lab_stage(id, 1);
                self.entities.get_mut(&id).unwrap().expires.set(
                    Some(self.now + 50),
                    id,
                    &mut self.timed_ids,
                );
            }
        } else if matches!(kind, 0x980 | 0x1e24) {
            // Rampage Cyborg: Ini until a player is within 15; Engaged, Enrage after 15 s (flash, ChangeSize .5 to 150);
            // below 30 % HP Explode: 1 s red flash, then 8 Directed Explosions and gone.
            let (stage, pos) = (e.stage.unwrap_or(0), e.pos);
            let low = i64::from(e.hp) * 10 < i64::from(self.content.objects[&kind].hp) * 3;
            if stage == 0 && target.is_some_and(|p| pos.distance(p) <= 15.) {
                self.lab_stage(id, 1);
            } else if (1..3).contains(&stage) && low {
                self.lab_stage(id, 3);
                self.npc_flash(id, 0xff0000, 0.1, 1.);
            } else if stage == 1 && elapsed >= 15000 {
                self.lab_stage(id, 2);
                self.npc_flash(id, 0xd8d822, 0.1, 1.5);
            } else if stage == 3 && elapsed >= 1000 && e.expires.is_none() {
                self.entities.get_mut(&id).unwrap().expires.set(
                    Some(self.now + 50),
                    id,
                    &mut self.timed_ids,
                );
            } else if stage == 2 {
                let base = self.content.objects[&kind].size;
                self.lab_grow(id, base, 150, 0.5, elapsed);
            }
            // Charge waits 2.6 s after each charge, or after a check that found nobody within 12 tiles.
            let e = self.entities.get_mut(&id).unwrap();
            if matches!(e.stage, Some(1 | 2))
                && matches!(e.motion, Some(Motion::Charge { .. }))
                && e.charge.as_ref().is_some_and(|c| !c.active())
            {
                e.next_aux = self.now + 2600;
                e.charge = None;
            }
        } else if kind == 0x982 {
            // Enforcer Bot 3000: PlayerClose while a player is within 4 tiles.
            let close = u64::from(target.is_some_and(|p| e.pos.distance(p) <= 4.));
            if e.stage.unwrap_or(0) != close {
                self.lab_stage(id, close);
            }
        } else if kind == 0x983 {
            // Crusher Abomination: Ini until a player is within 10; EngagedOne/Two/Three below 75/50/25 % HP for good
            // (the Experiments' heals do not turn it back), each flashing and growing (ChangeSize 1.2) to 200/235/265.
            let maximum = self.content.objects[&kind].hp;
            let stage = e.stage.unwrap_or(0);
            let next = if stage == 0 {
                u64::from(target.is_some_and(|p| e.pos.distance(p) <= 10.))
            } else {
                stage.max(
                    1 + [3, 2, 1]
                        .into_iter()
                        .filter(|quarter| i64::from(e.hp) * 4 < i64::from(maximum) * quarter)
                        .count() as u64,
                )
            };
            if next != stage {
                self.lab_stage(id, next);
                if next > 1 {
                    self.npc_flash(id, 0xb50000, 0.1, 1.5);
                }
            }
            if next > 1 {
                let sizes = [self.content.objects[&kind].size, 200, 235, 265];
                let i = next as usize - 1;
                let elapsed = if next == stage { elapsed } else { 0 };
                self.lab_grow(id, sizes[i - 1], sizes[i], 1.2, elapsed);
            }
        } else if matches!(kind, 0x990 | 0x991) {
            // Keep each turret on its own beat: the shot due (cooldown less half an interval, or now before the first
            // shot and once the turret has idled past it) moves to the turret's next beat.
            let interval = lab::profile(kind).interval;
            let beat = lab::turret_beat(kind, e.home.y as i32, interval);
            let e = self.entities.get_mut(&id).unwrap();
            let due = if e.next_shot == 0 || e.next_shot + interval / 2 < self.now {
                self.now
            } else {
                e.next_shot.saturating_sub(interval / 2)
            };
            e.next_shot = due + (beat + interval - due % interval) % interval;
        } else if kind == lab::CREATION {
            self.creation_mechanics(id, elapsed)?;
        }
        Ok(())
    }

    /// Horrific Creation, Release 7.0 server data (early 2013), madLab.xml: the state machine with the 123.5.1 client's
    /// HP and DEF. It is invulnerable except as the vat pet.
    fn creation_mechanics(&mut self, id: i32, elapsed: u64) -> Result<()> {
        let e = &self.entities[&id];
        let (stage, pos) = (e.stage, e.pos);
        let maximum = self.content.objects[&e.kind].hp;
        let below = |tenths: i64| i64::from(e.hp) * 10 < i64::from(maximum) * tenths;
        let nearest = self.lab_nearest(pos);
        let vat = self
            .map
            .cell(pos.x, pos.y)
            .is_some_and(|c| c.ground == lab::BAD_VAT);
        use hc::*;
        let next = match stage {
            // Coils AND Dr Terrible open the room: https://web.archive.org/web/20261025211723/https://wikiwiki.jp/rmd/Tesla%20Coil (2012-08-30). realm-src's coil-only Open Wall is marked "need fix".
            None if self.cleared && !self.actors().any(|e| e.kind == lab::TESLA) => {
                let walls: Vec<_> = self
                    .entities
                    .values()
                    .filter(|e| e.kind == lab::DOOR)
                    .map(|e| e.id)
                    .collect();
                for &wall in &walls {
                    self.remove_entity(wall);
                }
                tracing::info!(walls = walls.len(), "Mad Lab secret room opened");
                // t0f0_BWpBtw (2012-09-08) t=982-984.
                self.lab_say(id, 1., &["Me door is open. Come let me crush you!"], true);
                Some(INI)
            }
            None => None,
            Some(INI) if nearest <= 10. => Some(FIRST),
            Some(FIRST) if nearest > 6. => Some(CHARGE),
            Some(NORMAL) if nearest > 6. && elapsed >= 4000 => {
                Some(if below(6) { BLAST } else { CHARGE })
            }
            Some(CHARGE) if nearest <= 1.6 => Some(SLOW),
            Some(SLOW) if elapsed >= 200 && nearest <= 3. => Some(UP1),
            Some(SLOW) if elapsed >= 1800 && nearest > 3. => Some(NORMAL),
            Some(UP1) if elapsed >= 2000 => Some(UP1X),
            // onTile "Lab Bad Vat Rug": the pet (RandomTexture, AltTex2-7).
            Some(FIRST | NORMAL | CHARGE | SLOW | UP1) if vat => Some(PET),
            Some(BLAST) if elapsed >= 9000 && nearest <= 7. => Some(CHARGE),
            Some(BLAST) if elapsed >= 12000 => Some(BLAST),
            Some(CLOSE) if elapsed >= 4000 => Some(NORMAL),
            Some(UP1X) if elapsed >= 1000 => Some(UP2),
            Some(UP2) if elapsed >= 1000 => Some(if below(4) {
                UP2X_40
            } else if below(7) {
                UP2X_70
            } else {
                UP2X
            }),
            Some(UP2X | UP2X_70 | UP2X_40) if elapsed >= 750 => Some(NORMAL),
            // inVat: 6.6 s, then Normal with a player within 6, else CloseAttack.
            Some(PET) if elapsed >= 6600 => Some(if nearest <= 6. { NORMAL } else { CLOSE }),
            Some(_) => None,
        };
        if let Some(next) = next {
            self.lab_stage(id, next);
            let e = self.entities.get_mut(&id).unwrap();
            e.goal = None;
            e.reaction_until = if next == BLAST { self.now + 1200 } else { 0 };
            if next == PET {
                e.condition &= !condition::bit(condition::INVINCIBLE);
                // The vat Heal's first cooldown.
                e.next_aux = self.now + 400;
            } else {
                e.condition |= condition::bit(condition::INVINCIBLE);
            }
            // Charge Up1 and Up2 grow it (ChangeSize 2: 10 a second) for 2 s and 1 s, up to 300.
            match next {
                UP1X => e.size = (e.size + 20).min(300),
                UP2X | UP2X_70 | UP2X_40 => e.size = (e.size + 10).min(300),
                _ => {}
            }
            let texture = match next {
                PET => self.rng.gen_range(2..=7),
                UP1X | UP2X | UP2X_70 | UP2X_40 => 1,
                _ => 0,
            };
            self.landmark_texture(id, texture);
            match next {
                UP1 => {
                    self.npc_flash(id, 0xf7c0c1, 0.1, 2.);
                    let lines = &[
                        "You hurt master!",
                        "You no hurt me.",
                        "Attacks no hurt me!!!",
                    ];
                    self.lab_say(id, 0.85, lines, false);
                }
                UP2 => {
                    self.npc_flash(id, 0xf7c0c1, 0.1, 1.);
                    self.lab_say(id, 0.25, &["RAHHHHHHHHH"], false);
                    self.lab_say(id, 0.25, &["Little people's attacks tickle."], false);
                }
                _ => {}
            }
            return Ok(());
        }
        let e = &self.entities[&id];
        if stage == Some(BLAST) && e.reaction_until != 0 && self.now >= e.reaction_until {
            // ShootBlast sub-states: GetCentered 1.2 s, ChargeUp (flash) 2 s, Shoot (texture 1) until the Taunt at 9.2 s.
            let entry = e.activated.context("Creation blast clock missing")?;
            let (at, texture) = match elapsed {
                0..3200 => (entry + 3200, None),
                3200..9200 => (entry + 9200, Some(1)),
                _ => (0, Some(0)),
            };
            self.entities.get_mut(&id).unwrap().reaction_until = at;
            match texture {
                None => self.npc_flash(id, 0xf7c0c1, 0.1, 2.),
                Some(1) => {
                    self.landmark_texture(id, 1);
                    self.lab_say(id, 0.5, &["What, you scared???"], false);
                }
                Some(_) => {
                    self.landmark_texture(id, 0);
                    let lines = &["Me can do this all day!", "You stay still!"];
                    self.lab_say(id, 0.85, lines, false);
                }
            }
        } else if stage == Some(PET) && elapsed < 5000 && self.now >= e.next_aux {
            // The pet heals itself +250 every 0.4 s with 9 or more players within 12 tiles, +500 with 14 or more.
            let crowd = self
                .players
                .values()
                .filter(|p| p.character.alive && !p.paused && p.pos.distance(pos) <= 12.)
                .count();
            if crowd >= 9 {
                self.heal_enemy(id, id, if crowd >= 14 { 500 } else { 250 })?;
            }
            self.entities.get_mut(&id).unwrap().next_aux = self.now + 400;
        }
        Ok(())
    }

    pub(super) fn lab_movement(&self, id: i32) -> (Motion, f32) {
        let e = &self.entities[&id];
        let age = self.now - e.activated.unwrap_or(self.now);
        let home = |distance| Motion::Protect {
            anchor: Anchor::Home,
            distance,
        };
        // StayCloseToSpawn: back toward the spawn once `range` or more away.
        let leash = |range: f32, speed| {
            (e.pos.distance(e.home) >= range).then_some((home(range - 0.5), speed))
        };
        let p = lab::profile(e.kind);
        match e.kind {
            lab::BOSS if e.stage.is_some_and(|s| s % 2 == 1) => (home(0.1), nr_speed(1.)),
            // Phase1/FinalState: StayCloseToSpawn 3 at 1, Follow, Wander (.8 in FinalState).
            lab::BOSS => leash(3., xml_speed(1.)).unwrap_or(match p.motion {
                Motion::Follow {
                    sight,
                    stop,
                    duration,
                    cooldown,
                    ..
                } if e.stage == Some(8) => (
                    Motion::Follow {
                        sight,
                        stop,
                        idle: xml_speed(0.8),
                        duration,
                        cooldown,
                    },
                    p.speed,
                ),
                _ => (p.motion, p.speed),
            }),
            0x979 | 0x1e25 => leash(if e.kind == 0x979 { 5. } else { 10. }, xml_speed(0.4))
                .unwrap_or((p.motion, p.speed)),
            // Engaged/Enrage: Charge (cooldown 2.6, range 12) at 1.4/2, else a predictive Follow at .5/.8 (stop 2/1).
            0x980 | 0x1e24 if matches!(e.stage, Some(1 | 2)) => {
                let enraged = e.stage == Some(2);
                if e.charge.as_ref().is_some_and(|c| c.active()) || self.now >= e.next_aux {
                    (
                        Motion::Charge {
                            sight: 12.,
                            cooldown: 2600,
                            delay: 0,
                            stop: 0.1,
                            idle: 0.,
                        },
                        xml_speed(if enraged { 2. } else { 1.4 }),
                    )
                } else {
                    (
                        Motion::Follow {
                            sight: if enraged { 8. } else { 7. },
                            stop: if enraged { 1. } else { 2. },
                            idle: 0.,
                            duration: 30000,
                            cooldown: 5000,
                        },
                        xml_speed(if enraged { 0.8 } else { 0.5 }),
                    )
                }
            }
            0x980 | 0x1e24 if e.stage == Some(3) => (Motion::Stationary, 0.),
            // Engaged: StayCloseToSpawn 5 at .5, then Protect a Crusher at 1, else Wander 1.
            0x981 if e.stage.is_some_and(|s| s > 0) => {
                leash(5., xml_speed(0.5)).unwrap_or(if e.stage == Some(2) {
                    (
                        Motion::Protect {
                            anchor: Anchor::Kind(0x983),
                            distance: 2.,
                        },
                        xml_speed(1.),
                    )
                } else {
                    (Motion::Wander, xml_speed(1.))
                })
            }
            // Engaged: Protect Dr Terrible at 1 (t0f0_BWpBtw 2012-09-08 t=332: they walk to his bubble). Between 2 and
            // 5 tiles it waits by him: the movers' Wander circles the spawn, here the cage.
            0x1e23 if e.stage.is_some_and(|s| s > 0) => {
                if e.stage == Some(2) && e.parent.is_some() {
                    (
                        Motion::Protect {
                            anchor: Anchor::Parent,
                            distance: 2.,
                        },
                        xml_speed(1.),
                    )
                } else {
                    (Motion::Stationary, 0.)
                }
            }
            // PlayerClose: StayBack 5 at .8.
            0x982 if e.stage == Some(1) => (Motion::Retreat { distance: 5. }, xml_speed(0.8)),
            // Engaged..Three: Charge (cooldown 2, range 7) at 1, else Wander .6.
            0x983 if e.stage.is_some_and(|s| s > 0) => (
                Motion::Charge {
                    sight: 7.,
                    cooldown: 2000,
                    delay: 0,
                    stop: 0.1,
                    idle: xml_speed(0.6),
                },
                xml_speed(1.),
            ),
            // StayCloseToSpawn 12.5 at 3 runs beside every state's own movement.
            lab::CREATION if e.stage.is_some() && e.pos.distance(e.home) >= 12.5 => {
                (home(12.), xml_speed(3.))
            }
            lab::CREATION => match e.stage {
                Some(hc::INI) => (Motion::Wander, xml_speed(0.4)),
                Some(hc::FIRST | hc::NORMAL) => (p.motion, p.speed),
                // GetCentered: StayCloseToSpawn 1 at 1.2.
                Some(hc::BLAST) if age < 1200 => (home(1.), xml_speed(1.2)),
                Some(hc::CLOSE) => leash(3.85, xml_speed(0.7)).unwrap_or((
                    Motion::Follow {
                        sight: 6.,
                        stop: 0.,
                        idle: 0.,
                        duration: 3600,
                        cooldown: 400,
                    },
                    xml_speed(0.45),
                )),
                // Charge at 3 (15 tiles/s), cooldown .8, range 10; StayCloseToSpawn 11 first.
                Some(hc::CHARGE) => leash(11., xml_speed(0.7)).unwrap_or((
                    Motion::Charge {
                        sight: 10.,
                        cooldown: 800,
                        delay: 0,
                        stop: 0.1,
                        idle: 0.,
                    },
                    xml_speed(3.),
                )),
                // inVat: 5 s BackAndForth (radius 1) at 1, then Move 11.7 tiles east at 2.
                Some(hc::PET) if age < 5000 => (Motion::Pace { distance: 1. }, xml_speed(1.)),
                Some(hc::PET) => match e.motion {
                    Some(
                        motion @ Motion::Protect {
                            anchor: Anchor::Point { .. },
                            ..
                        },
                    ) => (motion, xml_speed(2.)),
                    _ => (
                        Motion::Protect {
                            anchor: Anchor::Point {
                                x: e.pos.x + 11.7,
                                y: e.pos.y,
                            },
                            distance: 0.1,
                        },
                        xml_speed(2.),
                    ),
                },
                _ => (Motion::Stationary, 0.),
            },
            _ => (p.motion, p.speed),
        }
    }

    /// Unscheduled Lab shooters (`lab::scheduled` covers the rest): potions, gas spawners and Defense Turrets.
    pub(super) fn lab_shots(&self, id: i32) -> Vec<(u8, f32)> {
        let e = &self.entities[&id];
        let ring = |count: usize, offset: f32| {
            (0..count)
                .map(|n| (0, (offset + n as f32 * 360. / count as f32).to_radians()))
                .collect()
        };
        match e.kind {
            0x978 if e.stage == Some(1) => ring(6, 22.5),
            // 18 shots per burst: https://wikiwiki.jp/rmd/Red%20Gas%20Spawner (2012-10-05).
            0x993..=0x996 if e.stage == Some(1) => ring(18, 22.5),
            0x990 => vec![(0, 0.)],
            0x991 => vec![(0, std::f32::consts::PI)],
            _ => vec![],
        }
    }

    pub(super) fn lab_death(&mut self, defeated: &Entity) -> Result<()> {
        if defeated.kind == lab::BOSS {
            let children: Vec<_> = self
                .actors()
                .filter(|e| e.parent == Some(defeated.id))
                .map(|e| e.id)
                .collect();
            for child in children {
                let e = self.entities.get_mut(&child).unwrap();
                e.parent.set(None, child, &mut self.timed_ids);
                if (0x993..=0x996).contains(&e.kind) {
                    e.stage = Some(0);
                }
                // Turret Attack: Decay .5 s once Dr Terrible is gone.
                if e.kind == 0x12aa {
                    e.expires
                        .set(Some(self.now + 500), child, &mut self.timed_ids);
                }
                if e.kind == lab::BUBBLE {
                    self.landmark_texture(child, 0);
                }
            }
            let cages: Vec<_> = self
                .entities
                .values()
                .filter(|e| e.kind == lab::CAGE)
                .map(|e| e.id)
                .collect();
            for cage in cages {
                self.entities
                    .get_mut(&cage)
                    .unwrap()
                    .parent
                    .set(None, cage, &mut self.timed_ids);
                self.landmark_texture(cage, 0);
            }
            // C4sKt3Se0T0 (2012-09-27) t=162.
            let creation = self
                .actors()
                .find(|e| e.kind == lab::CREATION)
                .map(|e| e.id);
            if let Some(creation) = creation {
                self.lab_say(creation, 1., &["WHO KILL MASTER? RAHHHH!"], true);
            }
        } else if defeated.kind == 0x982 {
            // 1-3 Mini Bots: https://web.archive.org/web/20261025211742/https://wikiwiki.jp/rmd/Mad%20Lab (body 2013-01-30).
            let count = self.rng.gen_range(1..=3);
            for n in 0..count {
                let angle = n as f32 * std::f32::consts::TAU / count as f32;
                let position = Pos {
                    x: defeated.pos.x + 0.2 * angle.cos(),
                    y: defeated.pos.y + 0.2 * angle.sin(),
                };
                self.spawn_entity(0x979, position, vec![])?;
            }
        }
        Ok(())
    }

    pub(super) fn lab_loot(&mut self, boss: &Entity) -> Result<()> {
        // Loots.cs compares threshold .32/.1 against integer damage, not a fraction of boss HP.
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
        // The wiki guarantees at least one DEF; retain Lab's per-contributor allocation as reconstruction: https://wikiwiki.jp/rmd/::cmd/source?page=Horrific+Creation
        let potion = i32::from(
            crate::loot::participation_reward(boss.kind)
                .with_context(|| format!("lab loot requested for {:#x}", boss.kind))?,
        );
        for account in owners {
            let mut rewards: Vec<_> = crate::loot::rewards(&self.content, boss.kind, &mut self.rng)
                .into_iter()
                .map(i32::from)
                .collect();
            rewards.push(potion);
            self.loot_bags(boss.pos, Some(account), &rewards, boss.kind)?;
        }
        Ok(())
    }
}
