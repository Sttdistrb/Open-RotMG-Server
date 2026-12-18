// Ocean Trench encounter behaviour, from the Release 7.0 server data (early 2013):
// data/reference/release-7.0/xml/dungeons/oceanTrench.xml, with Shoot/ObjectToss/Explode/MakeMinions semantics from
// data/reference/release-7.0/behavior.cc. Thessal's cycle is checked against 2012 footage:
// https://www.youtube.com/watch?v=WFcQwMhz9SE (2012-05-29) shows the same 2.0 s Thunder Swirl rings and 1.6 s Super
// Trident pairs (t=100.4-112.0), the 2 s yellow flash before the first 30-shot Yellow Wall ring at half health
// (t=123.6-125.6, with damage still landing on her), 16-shot rings 1.6 s apart below half (t=134.6-139.6) and 1.2 s
// apart near death (t=211.4-213.8).
use super::*;
use crate::{
    condition,
    dungeon::trench::{
        BEAST, BOMB, FISHMAN, FISHMAN_WARRIOR, GIFT, INK, SEA_HORSE, SEA_MARE, SHARD, SLURP,
        SLURP_HOME, SPAWNER, SQUID, THESSAL, VENT, WOUNDED,
    },
    encounter::{Anchor, Motion},
};
use std::f32::consts::TAU;

/// Release 7.0 behaviours move `5 x speed` tiles per second (`MoveToward(..., speed_ * dt * 5)`); the engine moves an
/// NPC `speed / 1.5` tiles per second.
fn r7(speed: f32) -> f32 {
    speed * 5. * 1.5
}

/// A Release 7.0 Shoot first fires `offset` ms after its state is entered, then every `cooldown` ms.
fn fires(t: u64, offset: u64, cooldown: u64) -> bool {
    t >= offset && (t - offset) % cooldown < 50
}

/// `auto` volley: `n` shots `step` degrees apart starting at `angle - step * floor(n / 2)` (`ShootBehavior::Shoot`).
fn spread(out: &mut Vec<(u8, f32)>, index: u8, angle: f32, n: usize, step: f32) {
    let first = angle - step * (n / 2) as f32;
    out.extend((0..n).map(|k| (index, (first + step * k as f32).to_radians())));
}

/// `targeted` volley: `n` shots `step` degrees apart centred on `heading` (radians).
fn aimed(out: &mut Vec<(u8, f32)>, index: u8, heading: f32, n: usize, step: f32) {
    let first = heading - step.to_radians() * (n - 1) as f32 / 2.;
    out.extend((0..n).map(|k| (index, first + step.to_radians() * k as f32)));
}

/// Thessal's sub-states.
const TRIDENT: u64 = 0;
const THUNDER: u64 = 1;
const BIG: u64 = 2;

fn sub_duration(sub: u64) -> u64 {
    if sub == TRIDENT { 5200 } else { 5400 }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Clocks {
    /// Thessal's part (1-3); 0 before her first tick.
    part: u8,
    /// Next targeted Coral Bomb Big toss (Thessal, wounded Thessal) or Ink Bubble toss (Giant Squid).
    bomb_at: u64,
    /// Next corner Coral Bomb Big tosses, or a Sea Slurp Home's next order check.
    corner_at: u64,
    /// Next MakeMinions check.
    make_at: u64,
    /// Children made by this entity's MakeMinions, or a Grey Sea Slurp's home.
    children: Vec<i32>,
    /// When the enclosing state was entered (a Fishman's `Regular`).
    since: u64,
    /// Chosen variant: Sea Horse orbit 1-4, Sea Slurp Home size 1 (large) / 2 (small).
    variant: u8,
    /// Sea Slurp Home order (0 safe, 1 danger, 2 attack); a Grey Sea Slurp's own mode.
    order: u8,
}

/// Release 7.0 ObjectToss: a placeholder lands the child 1.5 s after the throw (`ObjectTossBehavior::Toss`).
pub(super) struct Toss {
    owner: i32,
    kind: u16,
    position: Pos,
    deadline: u64,
}

impl World {
    /// Deterministic per-tick roll in [0, 1) for shot choices made from `&self`.
    fn trench_roll(&self, id: i32, salt: u64) -> f32 {
        let mut h = (self.now / 50).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (id as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ salt.wrapping_mul(0x1656_67B1_9E37_79F9);
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 32;
        (h >> 40) as f32 / (1u64 << 24) as f32
    }

    fn trench_landing(&self, p: Pos) -> Option<Pos> {
        if self.walkable(p) {
            return Some(p);
        }
        (1..=2)
            .flat_map(|r| (0..8).map(move |k| (r as f32, k as f32 * TAU / 8.)))
            .map(|(r, a)| Pos {
                x: p.x + r * a.cos(),
                y: p.y + r * a.sin(),
            })
            .find(|q| self.walkable(*q))
    }

    pub(super) fn trench_toss(&mut self, owner: i32, kind: u16, position: Pos) -> Result<()> {
        ensure!(
            self.summon_occupancy() < self.summon_limit(),
            SummonBudget("Ocean Trench toss exceeds summon budget".into())
        );
        self.telegraph_throw(owner, position, 0xffffc600);
        self.trench_births.push(Toss {
            owner,
            kind,
            position,
            deadline: self.now + 1500,
        });
        Ok(())
    }

    pub(super) fn trench_birth_step(&mut self) {
        let mut i = 0;
        while i < self.trench_births.len() {
            if self.trench_births[i].deadline > self.now {
                i += 1;
                continue;
            }
            let toss = self.trench_births.remove(i);
            if !self.walkable(toss.position) {
                continue;
            }
            if let Err(error) = self.trench_place(toss.kind, toss.position) {
                tracing::error!(owner=toss.owner, kind=toss.kind, %error, "Ocean Trench toss failed to land");
            }
        }
    }

    fn trench_place(&mut self, kind: u16, pos: Pos) -> Result<i32> {
        crate::encounter::validate(&self.content, kind)?;
        crate::loot::validate(&self.content, kind)?;
        ensure!(
            self.summon_occupancy() < self.summon_limit(),
            SummonBudget("Ocean Trench summon budget exhausted".into())
        );
        let id = self.spawn_entity(kind, pos, vec![])?;
        self.entities.get_mut(&id).unwrap().activated = Some(self.now);
        Ok(id)
    }

    fn trench_expire(&mut self, id: i32) {
        let now = self.now;
        let e = self.entities.get_mut(&id).unwrap();
        e.expires.set(Some(now), id, &mut self.timed_ids);
    }

    /// Release 7.0 Explode with range 0: `n` shots evenly spaced from 0 degrees, regardless of players.
    fn trench_burst(&mut self, id: i32, index: u8, n: usize) -> Result<()> {
        ensure!(
            self.bullets.len() + self.detached_bullets + n <= 2048,
            "Ocean Trench burst exceeds the projectile budget"
        );
        let shots = (0..n).map(|k| (index, k as f32 * TAU / n as f32)).collect();
        for packet in self.emit_enemy_shots(id, shots) {
            self.send_enemy_shot(id, packet);
        }
        Ok(())
    }

    fn thessal_alive(&self) -> bool {
        self.actors().any(|e| e.kind == THESSAL)
    }

    pub(super) fn trench_mechanics(
        &mut self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> Result<()> {
        match self.entities[&id].kind {
            THESSAL => self.thessal(id, target, elapsed),
            WOUNDED => self.wounded_thessal(id, target, elapsed),
            GIFT => {
                self.entities.get_mut(&id).unwrap().extra_stats =
                    vec![(61, (elapsed / 500 % 3) as i32)];
                Ok(())
            }
            BOMB | SHARD => self.coral_bomb(id, elapsed),
            SPAWNER => self.beast_spawner(id),
            BEAST => self.deep_sea_beast(id),
            FISHMAN_WARRIOR | FISHMAN => {
                self.fishman(id, target, elapsed);
                Ok(())
            }
            SEA_HORSE => {
                self.sea_horse(id);
                Ok(())
            }
            SEA_MARE => self.sea_mare(id, target, elapsed),
            SQUID => self.giant_squid(id, target, elapsed),
            SLURP_HOME => self.slurp_home(id, target),
            SLURP => {
                self.grey_slurp(id, elapsed);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    // Thessal: Part 1 above half health, Part 2 below it, Part 3 below a fifth (`hitpointsLessThan .5` / `.2`).
    // Part 1 alternates Super Trident (5.2 s) and Thunder Swirl (5.4 s); Parts 2-3 cycle Big Attack, Super Trident and
    // Thunder Swirl. There is no invulnerable window at the switch (WFcQwMhz9SE t=124.4 shows damage numbers).
    fn thessal(&mut self, id: i32, target: Option<Pos>, elapsed: u64) -> Result<()> {
        let max = self.content.objects[&THESSAL].hp;
        let e = &self.entities[&id];
        let part = if e.hp * 5 < max {
            3
        } else if e.hp * 2 < max {
            2
        } else {
            1
        };
        if e.trench.part != part {
            let now = self.now;
            let c = &mut self.entities.get_mut(&id).unwrap().trench;
            c.part = part;
            c.bomb_at = now;
            c.corner_at = now;
            self.thessal_enter(id, part, if part == 1 { TRIDENT } else { BIG });
        } else if let Some(stage) = e.stage {
            let sub = stage % 10;
            // Each state change lands about 0.2 s late: the 2012 cycles last 11.1 s (Thunder to Thunder) and 16.9 s
            // (Yellow Wall to Yellow Wall) against 10.6 s and 16.0 s of state time
            // (https://www.youtube.com/watch?v=b_h-_GRqNRk (2012-07-14) t=17.84-51.36, 58.6-92.36).
            if elapsed >= sub_duration(sub) + 200 {
                let next = match (part, sub) {
                    (1, TRIDENT) => THUNDER,
                    (1, _) => TRIDENT,
                    (_, BIG) => TRIDENT,
                    (_, TRIDENT) => THUNDER,
                    _ => BIG,
                };
                self.thessal_enter(id, part, next);
            }
        }
        let part = usize::from(part) - 1;
        self.trench_bombs(
            id,
            target,
            [2600, 1600, 1000][part],
            [8000, 6000, 4000][part],
        )
    }

    fn thessal_enter(&mut self, id: i32, part: u8, sub: u64) {
        self.ocean_stage(id, u64::from(part) * 10 + sub);
        if sub == BIG {
            // Big Attack Pt1: `ShowEffect Flash color 888800 flashPeriod .2 flashRepeats 10`.
            self.npc_flash(id, 0xff888800, 0.2, 2.);
        }
    }

    /// Coral Bomb Big tosses onto the nearest player within 18 tiles every `targeted` ms, and to 15 +- 1 tiles at
    /// 45/135/225/315 degrees every `corners` ms.
    fn trench_bombs(
        &mut self,
        id: i32,
        target: Option<Pos>,
        targeted: u64,
        corners: u64,
    ) -> Result<()> {
        let e = &self.entities[&id];
        let (pos, now) = (e.pos, self.now);
        let stunned = e.conditions(now) & condition::bit(condition::STUNNED) != 0;
        if now >= e.trench.bomb_at
            && !stunned
            && let Some(t) = target.filter(|t| pos.distance(*t) <= 18.)
        {
            self.trench_toss(id, BOMB, t)?;
            self.entities.get_mut(&id).unwrap().trench.bomb_at = now + targeted;
        }
        if now >= self.entities[&id].trench.corner_at {
            for angle in [45f32, 135., 225., 315.] {
                let r = 15. + self.rng.gen_range(-1f32..1.);
                let a = angle.to_radians();
                let p = Pos {
                    x: pos.x + r * a.cos(),
                    y: pos.y + r * a.sin(),
                };
                if let Some(p) = self.trench_landing(p) {
                    self.trench_toss(id, BOMB, p)?;
                }
            }
            self.entities.get_mut(&id).unwrap().trench.corner_at = now + corners;
        }
        Ok(())
    }

    // Wounded Thessal (4 % at death): asks the riddle after 1.2 s; the right answer within 15 s earns three Coral
    // Gifts, otherwise "You speak LIES!!!" and a 6 s suicide attack. The 2012 wiki describes the riddle, the gifts and
    // the "suicide attack ... armor break ... has killed alot of players":
    // https://web.archive.org/web/20120223033443id_/http://forums.wildshadow.com:80/wiki/realm-mad-god/thessal-mermaid-goddess
    // and https://web.archive.org/web/20120613202818id_/http://forums.wildshadow.com/wiki/realm-mad-god/thessal-mermaid-goddess.
    fn wounded_thessal(&mut self, id: i32, target: Option<Pos>, elapsed: u64) -> Result<()> {
        match self.entities[&id].stage {
            None => self.ocean_stage(id, 0),
            Some(0) if elapsed >= 1200 => {
                self.wounded_say(id, "Is King Alexander alive?");
                self.ocean_stage(id, 1);
            }
            Some(1) => {
                self.entities.get_mut(&id).unwrap().extra_stats =
                    vec![(61, (elapsed / 800 % 2) as i32)];
                if elapsed >= 15000 {
                    self.wounded_say(id, "You speak LIES!!!");
                    self.ocean_stage(id, 3);
                }
            }
            Some(2) => {
                if (400..450).contains(&elapsed) {
                    self.wounded_say(id, "Thank you kind sailor.");
                }
                if (800..850).contains(&elapsed) {
                    let pos = self.entities[&id].pos;
                    for angle in [90f32, 210., 330.] {
                        let r = 6. + self.rng.gen_range(-1f32..1.);
                        let a = angle.to_radians();
                        if let Some(p) = self.trench_landing(Pos {
                            x: pos.x + r * a.cos(),
                            y: pos.y + r * a.sin(),
                        }) {
                            self.trench_toss(id, GIFT, p)?;
                        }
                    }
                }
                if elapsed >= 4400 && self.entities[&id].expires.is_none() {
                    self.trench_expire(id);
                }
            }
            Some(3) if elapsed >= 400 => {
                self.ocean_stage(id, 4);
                let now = self.now;
                let c = &mut self.entities.get_mut(&id).unwrap().trench;
                c.bomb_at = now;
                c.corner_at = now;
            }
            Some(4) => {
                self.trench_bombs(id, target, 1600, 1000)?;
                if elapsed >= 6000 && self.entities[&id].expires.is_none() {
                    self.trench_expire(id);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The wounded form's lines appear under its `DisplayId`, "Thessal the Mermaid Goddess"
    /// (https://www.youtube.com/watch?v=-joqUZjup8k (2012-07-06) t=0.8-2.6).
    fn wounded_say(&self, id: i32, text: &str) {
        let packet = chat::text_packet("#Thessal the Mermaid Goddess", id, 5, text);
        for p in self
            .players
            .values()
            .filter(|p| p.pos.distance(self.entities[&id].pos) < 20.)
        {
            send(p, packet.id, packet.body.clone());
        }
    }

    pub(super) fn trench_response(&mut self, speaker: i32, text: &str) -> Result<()> {
        // The period answer is in the image hovertext: https://web.archive.org/web/20120613202818id_/http://forums.wildshadow.com/wiki/realm-mad-god/thessal-mermaid-goddess
        if !text
            .trim()
            .trim_end_matches('.')
            .eq_ignore_ascii_case("He lives and reigns and conquers the world")
        {
            return Ok(());
        }
        let p = &self.players[&speaker];
        let wounded: Vec<_> = self
            .actors()
            .filter(|e| {
                e.kind == WOUNDED
                    && e.stage == Some(1)
                    && p.known.contains(&e.id)
                    && e.pos.distance(p.pos) < 10.
            })
            .map(|e| e.id)
            .collect();
        for id in wounded {
            self.ocean_stage(id, 2);
        }
        Ok(())
    }

    // Coral Bomb Big tosses six Coral Bomb Small to 1.5 tiles and bursts into five Coral Spikes after 0.8 s; a small
    // bomb bursts after 0.4 s. Pink bombs land on the player: WFcQwMhz9SE t=109.0-110.6.
    fn coral_bomb(&mut self, id: i32, elapsed: u64) -> Result<()> {
        let e = &self.entities[&id];
        let (kind, pos) = (e.kind, e.pos);
        if e.stage.is_none() {
            self.ocean_stage(id, 0);
            if kind == BOMB {
                for k in 0..6 {
                    let a = (k as f32 * 60.).to_radians();
                    if let Some(p) = self.trench_landing(Pos {
                        x: pos.x + 1.5 * a.cos(),
                        y: pos.y + 1.5 * a.sin(),
                    }) {
                        self.trench_toss(id, SHARD, p)?;
                    }
                }
            }
            return Ok(());
        }
        let fuse = if kind == BOMB { 800 } else { 400 };
        if elapsed >= fuse && e.expires.is_none() {
            self.trench_burst(id, 0, 5)?;
            self.trench_expire(id);
        }
        Ok(())
    }

    // Deep Sea Beast Spawner: invisible and invincible at a bubble spot; it starts with one beast and every 21 s
    // (`Make` 1 s, `Wait` 20 s) replaces it if it died. It decays once Thessal is gone. The 2012 wiki: "4 spots with
    // bubbles that 4 Deep Sea Beasts protect and even spawn from".
    fn beast_spawner(&mut self, id: i32) -> Result<()> {
        if !self.thessal_alive() {
            if self.entities[&id].expires.is_none() {
                self.trench_expire(id);
            }
            return Ok(());
        }
        let e = &self.entities[&id];
        let (pos, now) = (e.pos, self.now);
        if e.stage.is_none() || now >= e.trench.make_at {
            let alive = e
                .trench
                .children
                .iter()
                .any(|child| self.entities.contains_key(child));
            if e.stage.is_none() {
                self.ocean_stage(id, 0);
            }
            if !alive {
                let beast = self.trench_place(BEAST, pos)?;
                self.entities.get_mut(&id).unwrap().trench.children = vec![beast];
            }
            self.entities.get_mut(&id).unwrap().trench.make_at = now + 21000;
        }
        Ok(())
    }

    // Deep Sea Beast: grows to size 120, follows within 6 tiles but stays near its bubbles, and fires all four Deep Sea
    // Blasts every 0.8 s. Once Thessal is dead it hunts (they keep firing after "Quest Complete!":
    // https://www.youtube.com/watch?v=ONyp1a7aN8s (2012-04-10) t=569-573). Below 5 % health it explodes.
    fn deep_sea_beast(&mut self, id: i32) -> Result<()> {
        let max = self.content.objects[&BEAST].hp;
        let alive = self.thessal_alive();
        let e = self.entities.get_mut(&id).unwrap();
        e.size = (e.size + 15).min(120);
        if e.hp * 20 < max && e.expires.is_none() {
            self.trench_burst(id, 2, 8)?;
            self.trench_expire(id);
            return Ok(());
        }
        match self.entities[&id].stage {
            None => self.ocean_stage(id, 0),
            Some(0) if !alive => self.ocean_stage(id, 1),
            _ => {}
        }
        Ok(())
    }

    // Fishman Warrior and Fishman: `Close` while a player is within 5.5 tiles, otherwise a 1.6 s `Far` charge with
    // boomerangs. Fishmen guard a Fishman Warrior within 8 tiles.
    fn fishman(&mut self, id: i32, target: Option<Pos>, elapsed: u64) {
        let e = &self.entities[&id];
        let near = target.is_some_and(|t| e.pos.distance(t) <= 5.5);
        match e.stage {
            None => self.ocean_stage(id, 0),
            Some(0) if elapsed >= 500 => {
                self.ocean_stage(id, 1);
                let now = self.now;
                self.entities.get_mut(&id).unwrap().trench.since = now;
            }
            Some(1) if !near => self.ocean_stage(id, 2),
            Some(2) if elapsed >= 1600 => self.ocean_stage(id, 1),
            _ => {}
        }
    }

    fn sea_horse(&mut self, id: i32) {
        let e = &self.entities[&id];
        // Horse orders: circle right/left at 2 tiles, or right/left at 3 tiles (chooser .4 / .3 / .15 / .15), re-chosen
        // with probability .2 every 2 s.
        if e.trench.variant == 0 || (e.stage.is_some() && self.now >= e.trench.make_at) {
            let roll: f32 = self.rng.gen_range(0. ..1.);
            let keep = e.trench.variant != 0 && self.rng.gen_bool(0.8);
            let now = self.now;
            let e = self.entities.get_mut(&id).unwrap();
            if !keep {
                e.trench.variant = match roll {
                    r if r < 0.4 => 1,
                    r if r < 0.7 => 2,
                    r if r < 0.85 => 3,
                    _ => 4,
                };
            }
            e.trench.make_at = now + 2000;
            if e.stage.is_none() {
                e.stage = Some(0);
            }
        }
    }

    // Sea Mare: `Part1` (5.4 s) fans of Squid Shots and paralysing Spinners, `Part2` (4 s) spinner wheel and horse
    // rebirth, `Part3` dash when no player is near. A mare starts with eight Sea Horses (`MakeMinions maxChildren 8
    // startWithMinions`).
    fn sea_mare(&mut self, id: i32, target: Option<Pos>, elapsed: u64) -> Result<()> {
        let e = &self.entities[&id];
        let (pos, now) = (e.pos, self.now);
        let within = |r: f32| target.is_some_and(|t| pos.distance(t) <= r);
        match e.stage {
            None => {
                let mut horses = Vec::new();
                for _ in 0..8 {
                    horses.push(self.trench_place(SEA_HORSE, pos)?);
                }
                self.entities.get_mut(&id).unwrap().trench.children = horses;
                self.ocean_stage(id, 1);
            }
            Some(1) if !within(7.4) => self.ocean_stage(id, 3),
            Some(1) if elapsed >= 5400 => {
                self.ocean_stage(id, 2);
                self.entities.get_mut(&id).unwrap().trench.make_at = now;
            }
            Some(2) => {
                if now >= e.trench.make_at {
                    let mut horses = e.trench.children.clone();
                    horses.retain(|h| self.entities.contains_key(h));
                    if horses.len() < 8 {
                        horses.push(self.trench_place(SEA_HORSE, pos)?);
                    }
                    let e = self.entities.get_mut(&id).unwrap();
                    e.trench.children = horses;
                    e.trench.make_at = now + 1800;
                }
                if !within(7.) {
                    self.ocean_stage(id, 3);
                } else if elapsed >= 4000 {
                    self.ocean_stage(id, 1);
                }
            }
            Some(3) if within(3.5) || elapsed >= 1800 => {
                self.ocean_stage(id, 2);
                self.entities.get_mut(&id).unwrap().trench.make_at = now;
            }
            _ => {}
        }
        Ok(())
    }

    // Giant Squid: picks a 3 s charge (laying Squid Suckers), a 3.2 s shot attack (4 x 9 degrees every 0.2 s for
    // 0.8 s, then 0.8 s rest) or a 1.8 s Ink Bubble toss (every 0.4 s onto a player within 6 tiles, no cap; about
    // 10-12 bubbles float around players near a squid room in https://www.youtube.com/watch?v=czYguQ9HzTc
    // (2012-09-07) t=71). Chooser odds .5 / .6 / .6 with a re-roll give 25:15:6.
    fn giant_squid(&mut self, id: i32, target: Option<Pos>, elapsed: u64) -> Result<()> {
        let e = &self.entities[&id];
        let (pos, now) = (e.pos, self.now);
        let done = match e.stage {
            None => {
                self.ocean_stage(id, 0);
                false
            }
            Some(0) => elapsed >= 500,
            Some(1) => elapsed >= 3000,
            Some(2) => elapsed >= 3200,
            Some(3) => {
                if now >= e.trench.bomb_at
                    && let Some(t) = target.filter(|t| pos.distance(*t) <= 6.)
                {
                    self.trench_toss(id, INK, t)?;
                    self.entities.get_mut(&id).unwrap().trench.bomb_at = now + 400;
                }
                elapsed >= 1800
            }
            _ => false,
        };
        if done {
            let roll: f32 = self.rng.gen_range(0. ..46.);
            let next = if roll < 25. {
                1
            } else if roll < 40. {
                2
            } else {
                3
            };
            self.ocean_stage(id, next);
            let e = self.entities.get_mut(&id).unwrap();
            e.trench.bomb_at = now;
        }
        Ok(())
    }

    // Sea Slurp Home: 55 % large (up to 9 Grey Sea Slurps) or small (alt texture, up to 4), one slurp every 0.75 s.
    // Every 0.5 s it orders its slurps: defend while a player is within 5 tiles, charge for good below a third health.
    fn slurp_home(&mut self, id: i32, target: Option<Pos>) -> Result<()> {
        let max = self.content.objects[&SLURP_HOME].hp;
        let e = &self.entities[&id];
        let (pos, now, hp) = (e.pos, self.now, e.hp);
        if e.stage.is_none() {
            let large = self.rng.gen_bool(0.55);
            let e = self.entities.get_mut(&id).unwrap();
            e.trench.variant = if large { 1 } else { 2 };
            if !large {
                e.extra_stats = vec![(61, 1)];
            }
            e.trench.make_at = now;
            e.trench.corner_at = now;
            self.ocean_stage(id, 0);
            return Ok(());
        }
        let limit = if e.trench.variant == 1 { 9 } else { 4 };
        if now >= e.trench.make_at {
            let mut slurps = e.trench.children.clone();
            slurps.retain(|s| self.entities.contains_key(s));
            if slurps.len() < limit {
                let slurp = self.trench_place(SLURP, pos)?;
                self.entities.get_mut(&slurp).unwrap().trench.children = vec![id];
                slurps.push(slurp);
            }
            let e = self.entities.get_mut(&id).unwrap();
            e.trench.children = slurps;
            e.trench.make_at = now + 750;
        }
        if now >= self.entities[&id].trench.corner_at {
            let order = if hp * 3 < max {
                2
            } else if target.is_some_and(|t| pos.distance(t) <= 5.) {
                1
            } else {
                0
            };
            let e = self.entities.get_mut(&id).unwrap();
            e.trench.order = order;
            e.trench.corner_at = now + 500;
        }
        Ok(())
    }

    fn grey_slurp(&mut self, id: i32, elapsed: u64) {
        let e = &self.entities[&id];
        let order = e
            .trench
            .children
            .first()
            .and_then(|home| self.entities.get(home))
            .map(|home| home.trench.order);
        let mode = match (e.stage, order) {
            (None, _) => {
                self.ocean_stage(id, 0);
                return;
            }
            (Some(0), _) if elapsed < 500 => return,
            // `charge` is set and never cleared: aggression is permanent.
            (Some(3), _) | (_, Some(2)) => 3,
            (_, Some(1)) => 2,
            (Some(0), _) | (_, Some(0)) => 1,
            (Some(stage), _) => stage,
        };
        if e.stage != Some(mode) {
            self.ocean_stage(id, mode);
        }
    }

    pub(super) fn trench_movement(
        &self,
        id: i32,
        target: Option<Pos>,
        elapsed: u64,
    ) -> (Motion, f32) {
        let e = &self.entities[&id];
        let pos = e.pos;
        let within = |r: f32| target.is_some_and(|t| pos.distance(t) <= r);
        let home = |distance| Motion::Protect {
            anchor: Anchor::Home,
            distance,
        };
        let point = |p: Pos| Anchor::Point { x: p.x, y: p.y };
        let nearest = |kind: u16, r: f32| {
            self.actors()
                .filter(|x| x.kind == kind && x.pos.distance(pos) <= r)
                .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
        };
        match e.kind {
            THESSAL => {
                if e.stage.is_some_and(|s| s % 10 == BIG) && elapsed < 2000 {
                    // Big Attack Pt1: `StayCloseToSpawn range 0 speed 2`.
                    (home(0.), r7(2.))
                } else if pos.distance(e.home) >= 4. {
                    // `StayCloseToSpawn speed .4 range 4`, then `Wander speed .3`.
                    (home(3.9), r7(0.4))
                } else {
                    (Motion::Wander, r7(0.3))
                }
            }
            BEAST if e.stage == Some(1) => (
                Motion::Follow {
                    sight: 10.,
                    stop: 2.25,
                    idle: 0.,
                    duration: 1600,
                    cooldown: 800,
                },
                r7(0.65),
            ),
            BEAST => {
                if within(6.) && target.is_some_and(|t| t.distance(e.home) <= 6. + 2.25) {
                    (
                        Motion::Follow {
                            sight: 6.,
                            stop: 2.25,
                            idle: 0.,
                            duration: 1600,
                            cooldown: 1500,
                        },
                        r7(0.65),
                    )
                } else if pos.distance(e.home) > 2.25 {
                    (home(2.25), r7(0.65))
                } else {
                    (Motion::Stationary, 0.)
                }
            }
            FISHMAN_WARRIOR => {
                if e.stage == Some(2) {
                    (
                        Motion::Chase {
                            sight: 10.,
                            stop: 0.5,
                        },
                        r7(0.8),
                    )
                } else if within(4.5) {
                    (
                        Motion::Orbit {
                            anchor: Anchor::Player,
                            radius: 3.,
                        },
                        r7(0.65),
                    )
                } else {
                    (Motion::Wander, r7(0.43))
                }
            }
            FISHMAN => {
                if let Some(warrior) =
                    nearest(FISHMAN_WARRIOR, 8.).filter(|w| w.pos.distance(pos) > 4.)
                {
                    (
                        Motion::Protect {
                            anchor: point(warrior.pos),
                            distance: 2.,
                        },
                        r7(1.2),
                    )
                } else if e.stage == Some(2) {
                    (
                        Motion::Chase {
                            sight: 10.,
                            stop: 0.5,
                        },
                        r7(1.2),
                    )
                } else if within(4.5) {
                    (
                        Motion::Orbit {
                            anchor: Anchor::Player,
                            radius: 2.4,
                        },
                        r7(0.8),
                    )
                } else {
                    (Motion::Wander, r7(0.55))
                }
            }
            SEA_HORSE => {
                if let Some(mare) = nearest(SEA_MARE, 8.) {
                    if mare.stage == Some(1) {
                        let wide = e.trench.variant >= 3;
                        (
                            Motion::Orbit {
                                anchor: point(mare.pos),
                                radius: if wide { 3. } else { 2. },
                            },
                            r7(if wide { 0.6 } else { 0.4 }),
                        )
                    } else if mare.pos.distance(pos) > 3.2 {
                        (
                            Motion::Protect {
                                anchor: point(mare.pos),
                                distance: 2.35,
                            },
                            r7(0.8),
                        )
                    } else {
                        (Motion::Wander, r7(0.25))
                    }
                } else if within(4.) && target.is_some_and(|t| (pos.distance(t) - 3.5).abs() >= 1.)
                {
                    (
                        Motion::Maintain {
                            sight: 4.,
                            distance: 3.5,
                        },
                        r7(0.5),
                    )
                } else if pos.distance(e.home) > 1.2 {
                    (home(1.2), r7(0.5))
                } else if within(4.5) {
                    (
                        Motion::Orbit {
                            anchor: Anchor::Player,
                            radius: 2.,
                        },
                        r7(1.),
                    )
                } else {
                    (Motion::Wander, r7(0.25))
                }
            }
            SEA_MARE => match e.stage {
                Some(1) if within(2.5) => (
                    Motion::Maintain {
                        sight: 2.5,
                        distance: 3.,
                    },
                    r7(0.4),
                ),
                Some(1) if pos.distance(e.home) > 1. => (home(1.), r7(0.4)),
                Some(3) => (
                    Motion::Chase {
                        sight: 10.,
                        stop: 2.5,
                    },
                    r7(1.4),
                ),
                _ => (Motion::Wander, r7(0.25)),
            },
            SQUID => match e.stage {
                Some(1) => (
                    Motion::Chase {
                        sight: 10.,
                        stop: 0.1,
                    },
                    r7(1.25),
                ),
                Some(2) if within(8.) => (
                    Motion::Chase {
                        sight: 8.,
                        stop: 2.6,
                    },
                    r7(1.1),
                ),
                Some(2 | 3) => (Motion::Wander, r7(0.7)),
                _ => (Motion::Stationary, 0.),
            },
            SLURP => {
                let home_pos = e
                    .trench
                    .children
                    .first()
                    .and_then(|h| self.entities.get(h))
                    .map(|h| h.pos);
                match (e.stage, home_pos) {
                    (Some(0), Some(h)) => (
                        Motion::Orbit {
                            anchor: point(h),
                            radius: 3.,
                        },
                        r7(0.8),
                    ),
                    (Some(2), _) => (Motion::Stationary, 0.),
                    (Some(3), _) if within(6.) => (
                        Motion::Chase {
                            sight: 6.,
                            stop: 2.,
                        },
                        r7(0.8),
                    ),
                    (Some(1), _) if within(7.) => (
                        Motion::Chase {
                            sight: 7.,
                            stop: 2.,
                        },
                        r7(0.5),
                    ),
                    _ => (Motion::Wander, r7(0.2)),
                }
            }
            _ => (Motion::Stationary, 0.),
        }
    }

    /// Adds full lead to `shots` with probability `chance` (Release 7.0 `predictive`).
    fn trench_lead(
        &self,
        id: i32,
        target: Pos,
        mut shots: Vec<(u8, f32)>,
        chance: f32,
        salt: u64,
    ) -> Result<Vec<(u8, f32)>> {
        if self.trench_roll(id, salt) < chance {
            self.predict_enemy_shots(id, target, &mut shots, |_| 1.)?;
        }
        Ok(shots)
    }

    pub(super) fn trench_shots(&self, id: i32, target: Pos) -> Result<Vec<(u8, f32)>> {
        let e = &self.entities[&id];
        let t = self.now - e.activated.expect("active ocean encounter");
        let d = e.pos.distance(target);
        let heading = (target.y - e.pos.y).atan2(target.x - e.pos.x);
        let mut out = Vec::new();
        let group = |out: &mut Vec<(u8, f32)>,
                     shots: Vec<(u8, f32)>,
                     chance: f32,
                     salt: u64|
         -> Result<()> {
            out.extend(self.trench_lead(id, target, shots, chance, salt)?);
            Ok(())
        };
        match e.kind {
            THESSAL => {
                let part = u64::from(e.trench.part.max(1)) - 1;
                match e.stage.map(|s| s % 10).filter(|s| t < sub_duration(*s)) {
                    Some(TRIDENT) => {
                        let cooldown = [1600, 1000, 800][part as usize];
                        for (angle, offset) in [(55., 0), (35., 0), (10., 600), (350., 600)] {
                            if fires(t, offset, cooldown) {
                                spread(&mut out, 2, angle, 4, 90.);
                            }
                        }
                    }
                    Some(THUNDER) => {
                        let (n, cooldown) = [(8, 2000), (16, 1600), (16, 1200)][part as usize];
                        if fires(t, 0, cooldown) {
                            spread(&mut out, 0, 55., n, 360. / n as f32);
                        }
                    }
                    Some(BIG) if t >= 2000 && fires(t - 2000, 0, 1400) => {
                        spread(&mut out, 3, 55., 30, 12.)
                    }
                    _ => {}
                }
            }
            WOUNDED if e.stage == Some(4) => {
                if fires(t, 0, 1600) {
                    spread(&mut out, 3, 0., 15, 24.);
                }
                if fires(t, 800, 1600) {
                    spread(&mut out, 0, 12., 15, 24.);
                }
                for (angle, offset) in [(55., 0), (35., 0), (10., 600), (350., 600)] {
                    if fires(t, offset, 1200) {
                        spread(&mut out, 2, angle, 4, 90.);
                    }
                }
            }
            BEAST if d <= 10. => {
                let cooldown = if e.stage == Some(1) { 600 } else { 800 };
                if fires(t, 0, cooldown) {
                    let shots = (0..4).map(|i| (i, heading)).collect();
                    group(&mut out, shots, 1., 1)?;
                }
            }
            FISHMAN_WARRIOR => {
                match e.stage {
                    Some(1) if d <= 10. => {
                        for (offset, chance, salt) in [(200, 1., 1), (600, 0.65, 2)] {
                            if fires(t, offset, 1400) {
                                let mut shots = Vec::new();
                                aimed(&mut shots, 0, heading, 3, 8.);
                                group(&mut out, shots, chance, salt)?;
                            }
                        }
                    }
                    Some(2) if d <= 12. => {
                        for (offset, chance, salt) in [(0, 1., 3), (800, 0.6, 4)] {
                            if fires(t, offset, 2000) {
                                group(&mut out, vec![(1, heading)], chance, salt)?;
                            }
                        }
                    }
                    _ => {}
                }
                if matches!(e.stage, Some(1 | 2))
                    && d <= 4.
                    && fires(self.now - e.trench.since, 800, 3000)
                {
                    let mut shots = Vec::new();
                    aimed(&mut shots, 2, heading, 6, 60.);
                    group(&mut out, shots, 1., 5)?;
                }
            }
            FISHMAN => match e.stage {
                Some(1) if d <= 10. => {
                    if fires(t, 200, 800) {
                        group(&mut out, vec![(0, heading)], 1., 1)?;
                    }
                    if fires(t, 600, 800) {
                        let mut shots = Vec::new();
                        aimed(&mut shots, 0, heading, 3, 12.);
                        group(&mut out, shots, 0.65, 2)?;
                    }
                }
                Some(2) if d <= 12. && fires(t, 400, 1200) => {
                    group(&mut out, vec![(1, heading)], 1., 3)?;
                }
                _ => {}
            },
            // Random bubbles: one volley a second of 1, 2 x 5, 2 x 10 or 3 x 10 degrees.
            SEA_HORSE if d <= 10. && fires(t, 0, 1000) => {
                let (n, step) = match self.trench_roll(id, 6) {
                    r if r < 0.25 => (1, 0.),
                    r if r < 0.5 => (2, 5.),
                    r if r < 0.75 => (2, 10.),
                    _ => (3, 10.),
                };
                aimed(&mut out, 0, heading, n, step);
            }
            SEA_MARE => match e.stage {
                Some(1) if d <= 10. => {
                    if fires(t, 0, 600) {
                        for step in [40., 60., 80., 100.] {
                            aimed(&mut out, 0, heading, 2, step);
                        }
                    }
                    if fires(t, 2400, 2400) {
                        aimed(&mut out, 1, heading, 2, 10.);
                    }
                }
                Some(2) => {
                    for (angle, offset) in [(0., 0), (60., 400), (120., 800)] {
                        if fires(t, offset, 2800) {
                            spread(&mut out, 1, angle, 3, 120.);
                        }
                    }
                    if d <= 10. && fires(t, 2000, 2800) {
                        group(&mut out, vec![(1, heading)], 0.8, 7)?;
                    }
                }
                _ => {}
            },
            // Ink Blots drift out in one of seven fixed directions each second (0 degrees twice as often).
            INK if fires(t, 0, 1000) => {
                let pick = (self.trench_roll(id, 8) * 8.) as usize;
                let angle = [0f32, 0., 45., 90., 135., 180., 225., 315.][pick.min(7)];
                out.push((0, angle.to_radians()));
            }
            SQUID => match e.stage {
                // Squid Suckers (speed 0) laid while charging: `cooldown 0` fires on every behaviour tick, which the
                // developers' XML documentation puts at 0.2 s (data/reference/deca-xml-documentation, Shoot `offset`).
                Some(1) if d <= 10. && fires(t, 0, 200) => out.push((0, heading)),
                Some(2) if d <= 10. && t % 1600 < 800 && fires(t % 1600, 0, 200) => {
                    let mut shots = Vec::new();
                    aimed(&mut shots, 1, heading, 4, 9.);
                    group(&mut out, shots, 1., 9)?;
                }
                _ => {}
            },
            SLURP => match e.stage {
                Some(1 | 3) if d <= 7.5 => {
                    for (offset, salt) in [(0, 10), (400, 11)] {
                        if fires(t, offset, 2000) {
                            group(&mut out, vec![(0, heading)], 0.6, salt)?;
                        }
                    }
                }
                Some(2) => {
                    if fires(t, 0, 2000) {
                        spread(&mut out, 1, 0., 6, 60.);
                    }
                    if fires(t, 400, 2000) {
                        spread(&mut out, 1, 30., 6, 60.);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Ok(out)
    }

    pub(super) fn trench_death(&mut self, e: &Entity) -> Result<()> {
        if e.kind == THESSAL {
            // Build 122.3 (2012-03-31): "Thessal drops an air pocket where she died".
            self.spawn_entity(VENT, e.pos, vec![])?;
            // `MetamorphoseAtDeath prob 0.04` into the wounded form; the 2012 wiki calls it rare.
            if self.rng.gen_bool(0.04) {
                self.spawn_entity(WOUNDED, e.pos, vec![])?;
            }
        }
        Ok(())
    }

    /// Breath: the Release 7.0 Trench `UsesBreath 7.25` drains 7.25 % a second, vents (`RestoresBreath radius 1 speed
    /// 50`) add 50 % a second while the drain continues. 2012 footage measures 6.8-7.4 % a second away from vents and
    /// about 45 % a second on one (breath bar widths, https://www.youtube.com/watch?v=WFcQwMhz9SE (2012-05-29)
    /// t=100.4-112.2, 130.0-131.6; https://www.youtube.com/watch?v=ONyp1a7aN8s (2012-04-10) t=305-341). Build 123
    /// (2012-04-22): "Lag/disconnect will no longer cause you to run out of breath in the Trench" - a human player
    /// whose client has sent no movement for a second keeps their breath. Empty lungs cost 20 HP every 0.3 s.
    pub(super) fn trench_breath_step(&mut self) {
        if self.name != crate::dungeon::trench::NAME || !self.now.is_multiple_of(100) {
            return;
        }
        let vents: Vec<_> = self
            .entities
            .values()
            .filter(|e| e.kind == VENT)
            .map(|e| e.pos)
            .collect();
        let now = self.now;
        for (id, p) in self.players.iter_mut().filter(|(_, p)| {
            p.character.alive && !p.paused && !p.departing && !p.death_pending && !p.death_started
        }) {
            if p.controller == Controller::Human {
                if p.last_move_at != p.breath.seen_move {
                    p.breath.seen_move = p.last_move_at;
                    p.breath.since = now;
                }
                if now.saturating_sub(p.breath.since) > 1000 {
                    continue;
                }
            }
            let on_vent = vents.iter().any(|v| v.distance(p.pos) < 1.);
            let total = p.oxygen * 1000 + p.breath.milli;
            if total == 0 && !on_vent {
                if now.is_multiple_of(300) {
                    let hp_before = p.character.hp;
                    if std::env::var_os("OPENROTMG_VIDEO_GOD").is_none() {
                        p.character.hp = (p.character.hp - 20).max(0);
                    }
                    p.audit_hp(*id, &self.name, now, "suffocation", hp_before);
                    if p.character.hp == 0 {
                        p.death_pending = true;
                        p.killer = "suffocation".into();
                        p.bot_goal = None;
                        p.bot_aim = None;
                    }
                    tracing::debug!(
                        player = id,
                        hp = p.character.hp,
                        "suffocation damage committed"
                    );
                }
                continue;
            }
            let total = (total - 725 + if on_vent { 5000 } else { 0 }).clamp(0, 100_000);
            p.oxygen = total / 1000;
            p.breath.milli = total % 1000;
        }
    }
}

/// Per-player breath bookkeeping: the thousandths of a percent below `oxygen`, and the lag rule's movement clock.
#[derive(Clone, Debug, Default)]
pub(super) struct Breath {
    milli: i32,
    seen_move: u64,
    since: u64,
}

#[cfg(test)]
#[path = "trench_ai_tests.rs"]
mod tests;
