//! Included by crate::templates, using its normal validation and refresh path.
use super::*;
impl Desk {
    pub(crate) fn install_migrated_template(
        &mut self,
        mut doc: V,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(!self.templates.busy, "Template operation in progress");
        ensure!(doc.is_object(), "Malformed template");
        doc["id"] = json!(id());
        self.template_worker(
            move || {
                let mut template = Style::parse(doc)?;
                template.install(&home().join("templates"))?;
                Ok(Update::Saved(Card::from(template), None))
            },
            w,
            cx,
        );
        Ok(())
    }
}
