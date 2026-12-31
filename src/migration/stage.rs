//! Included by crate::stage. This appends to the current book without selecting
//! a new stage, replacing an unsaved draft or changing an active output.
use super::*;
impl Designer {
    pub(crate) fn install_migrated_stage(&mut self, doc: &serde_json::Value) -> Result<()> {
        let layout = Layout::decode(&serde_json::to_vec(doc)?)?;
        let mut book = self.book.clone();
        book.layouts.push(Arc::new(layout));
        self.commit(book)
    }
}
