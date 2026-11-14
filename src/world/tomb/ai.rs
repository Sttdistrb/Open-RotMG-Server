use super::*;

impl World {
    pub(in crate::world) fn tomb_mechanics(&mut self, id: i32, target: Option<Pos>) -> Result<()> {
        let kind = self.entities[&id].kind;
        if d::BOSSES.contains(&kind) {
            return self.tomb_boss_mechanics(id);
        }
        if (0xd1c..=0xd24).contains(&kind) {
            return self.tomb_artifact_mechanics(id);
        }
        if kind == d::ANCHOR || d::STATUES.contains(&kind) {
            return self.tomb_statue_step(id);
        }
        let fresh = !self.entities[&id]
            .tomb
            .as_ref()
            .context("Tomb actor state missing")?
            .initialized;
        if fresh {
            let e = self.entities.get_mut(&id).unwrap();
            e.stage.get_or_insert(0);
            e.activated.get_or_insert(self.now);
            let b = e.tomb.as_mut().unwrap();
            b.initialized = true;
            b.next_heal = self.now;
            b.next_spawn = self.now;
            if matches!(kind, 0xd2a | 0xd2b) && self.entities[&id].stage == Some(0) {
                self.enter_worship(id, 0)?;
            }
        }
        match kind {
            d::SARCOPHAGUS => self.sarcophagus_step(id)?,
            d::TREASURE => self.treasure_step(id)?,
            0xd2a | 0xd2b => {
                if self.worshipper_step(id)? {
                    return Ok(());
                }
            }
            kind if minions::owns(kind) => self.minion_step(id, target, fresh)?,
            _ => {}
        }
        Ok(())
    }

    pub(in crate::world) fn tomb_movement(
        &mut self,
        id: i32,
        target: Option<Pos>,
    ) -> Result<(Motion, f32)> {
        let kind = self.entities[&id].kind;
        if d::BOSSES.contains(&kind) {
            return self.tomb_boss_movement(id, target);
        }
        if (0xd1c..=0xd24).contains(&kind) {
            return self.tomb_artifact_movement(id);
        }
        if matches!(kind, 0xd2a | 0xd2b) {
            return self.worshipper_movement(id, target);
        }
        self.minion_movement(id, target)
    }
}
