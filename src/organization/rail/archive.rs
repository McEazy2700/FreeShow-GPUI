use super::*;
use crate::api::archive::{Install, Source, Stage, Target};

impl Desk {
    pub(crate) fn check_archive_title(&self, t: &Target, cx: &App) -> Result<()> {
        if t.source == Source::Project {
            ensure!(
                self.organization
                    .name
                    .as_ref()
                    .is_some_and(|f| value(f, cx) == t.name),
                "Finish renaming this saved copy first"
            );
        }
        Ok(())
    }

    pub(crate) fn project_archive_target(&self) -> Option<Target> {
        let o = &self.organization;
        let r = &o.rail;
        if !self.project_home_visible()
            || !o.loaded
            || o.busy
            || !r.form
            || r.history
            || r.confirm.is_some()
        {
            return None;
        }
        let key = o.selection.as_ref()?;
        let item = o.shelf.items.get(key)?;
        item.count?;
        Some(Target {
            source: Source::Project,
            id: key.clone(),
            name: item.name.clone(),
            archive: !item.archived,
            revision: o.shelf.revision,
        })
    }

    pub(crate) fn stage_project_archive(&self, t: &Target, preview: bool) -> Result<Stage> {
        ensure!(
            self.project_archive_target().as_ref() == Some(t),
            "Selection changed"
        );
        let key = t.id.clone();
        let on = t.archive;
        let shelf = self.organization.shelf.clone();
        let root = home().join("shelf");
        Ok(Box::new(move || {
            if preview {
                shelf.check_archive(&root, &key, on)?;
                return Ok(None);
            }
            let (next, write) = (*shelf).clone().stage_archive(&root, key, on)?;
            let next = Arc::new(next);
            let install: Install = Box::new(move |d, w, cx| {
                let o = &mut d.organization;
                o.shelf = next;
                o.rail.rebuild(&o.shelf);
                o.rail.form = false;
                o.rail.confirm = None;
                o.selection = None;
                o.name = Some(field("", "Folder or project name", 1, w, cx));
                o.page = 0;
            });
            Ok(Some((write, install)))
        }))
    }
}
