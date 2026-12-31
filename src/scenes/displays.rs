//! Stable local output bindings. A removed display's index may later be
//! reused, so scene files must use a persistent opaque ID instead.
use super::Manager;
use anyhow::{Result, ensure};

impl Manager {
    pub(crate) fn scene_targets(&self) -> impl Iterator<Item = (usize, String, Option<&str>)> {
        self.config
            .0
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.is_stage(*i))
            .map(|(i, p)| (i, self.title(i), p.scene_id.as_deref()))
    }
    pub(crate) fn register_scene_target(&mut self, i: usize) -> Result<String> {
        ensure!(
            i < self.count() && !self.is_stage(i),
            "Select an audience output"
        );
        if let Some(key) = &self.config.0[i].scene_id {
            return Ok(key.clone());
        }
        let key = format!("gpui:{}", crate::show::id());
        let mut next = self.config.clone();
        next.0[i].scene_id = Some(key.clone());
        self.commit(next)?;
        Ok(key)
    }
}

impl Manager {
    pub(crate) fn scene_mask(&self, i: usize, screen: &crate::Screen) -> crate::Screen {
        self.config.0[i].hidden.apply(screen)
    }
}
