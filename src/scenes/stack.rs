//! A scene owns its layers until cleared. Reuse normal overlay timing and
//! drawing while keeping slide-triggered overlays independently clearable.
use super::{Arc, Card, Desk, Instant, Result, Stack};

impl Stack {
    pub(crate) fn scene(cards: &[Card], now: Instant) -> Result<Self> {
        let mut stack = Self::default();
        for card in cards {
            stack.activate(card, false, now)?;
        }
        Ok(stack)
    }
    pub(crate) fn compose_scene(&self, desk: &Desk, program: &Self) -> (Self, String) {
        let mut stack = self.clone();
        for (i, a) in self.0.iter().enumerate() {
            if let Some(source) = &a.dynamic {
                Arc::make_mut(&mut stack.0)[i].card.cue = desk.dynamic_overlay(source);
            }
        }
        if !program.empty() {
            Arc::make_mut(&mut stack.0).extend(
                program
                    .0
                    .iter()
                    .filter(|a| !self.contains(&a.card.key))
                    .cloned(),
            );
        }
        let summary = stack.summary();
        (stack, summary)
    }
}
