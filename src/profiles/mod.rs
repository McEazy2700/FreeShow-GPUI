//! Profile choice is evaluated exactly once per process. The Settings page
//! changes only the registry for the next application launch.
mod store;
#[cfg(test)]
mod tests;
mod view;

use crate::{Desk, Field, field, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use std::{path::PathBuf, sync::OnceLock};
use store::{Launch, Registry};

#[cfg(not(test))]
fn base_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("FreeShow-GPUI")
}

#[cfg(test)]
fn base_path() -> PathBuf {
    // The dedicated GPUI test owns its temporary environment. Unit tests
    // must never fall through to the user's own application data.
    crate::operator::DATA.get().cloned().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("freeshow-test-{}", uuid::Uuid::new_v4()))
    })
}

fn current() -> &'static Launch {
    static PROFILE: OnceLock<Launch> = OnceLock::new();
    PROFILE.get_or_init(|| Launch::resolve(base_path()))
}

pub(super) fn home() -> PathBuf {
    current().home.clone()
}

// Inspect before the session writer and GPUI preferences initialize.
// A stale lock is not evidence of a completed first launch.
fn pristine(path: &std::path::Path) -> bool {
    if let Err(err) = std::fs::symlink_metadata(path) {
        return err.kind() == std::io::ErrorKind::NotFound;
    }
    if store::directory(path).is_err() {
        return false;
    }
    std::fs::read_dir(path).is_ok_and(|mut entries| {
        entries.all(|e| {
            e.is_ok_and(|item| {
                item.file_name() == "session.lock" && item.file_type().is_ok_and(|m| m.is_file())
            })
        })
    })
}

pub(crate) fn empty_home() -> bool {
    current().warning.is_none() && pristine(&current().home)
}

pub(crate) fn read_preference(path: &std::path::Path) -> Result<Option<std::fs::File>> {
    store::open_file(path, false)
}

pub(super) fn initial_status(status: String) -> String {
    match &current().warning {
        Some(issue) if status.is_empty() => issue.clone(),
        Some(issue) => format!("{issue}  •  {status}"),
        None => status,
    }
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    Create,
    Select(String),
    Reload,
}

pub(super) struct Panel {
    name: Field,
    registry: Option<Registry>,
    unavailable: Vec<String>,
    message: String,
}

impl Panel {
    fn reload(&mut self) {
        self.message.clear();
        self.unavailable.clear();
        let base = &current().base;
        self.registry = match Registry::read(base) {
            Ok(registry) => {
                for p in &registry.profiles {
                    if p.directory(base).is_err() {
                        self.unavailable.push(p.id.clone());
                    }
                }
                Some(registry)
            }
            Err(e) => {
                self.message = format!(
                    "{e}. No profile settings were changed. Restore profiles.json from a trusted backup, then reload."
                );
                None
            }
        }
    }
    fn apply(&mut self, action: Action, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        self.message.clear();
        if matches!(action, Action::Reload) {
            self.reload();
            return Ok(());
        }
        let registry = self
            .registry
            .as_mut()
            .context("Reload the profile list before making changes")?;
        let base = &current().base;
        match action {
            Action::Create => {
                let name = value(&self.name, cx);
                registry.create(base, &name)?;
                self.name.update(cx, |state, cx| state.set_value("", w, cx));
                self.message = format!(
                    "Created {}. Choose Use next launch to open it next time.",
                    name.trim()
                );
            }
            Action::Select(id) => {
                registry.select(base, &id)?;
                self.message = if id == current().id() {
                    format!(
                        "{} will stay selected on the next launch.",
                        current().name()
                    )
                } else {
                    format!(
                        "{} will open after a restart. You’re still using {}.",
                        registry.selected_name(),
                        current().name()
                    )
                };
            }
            Action::Reload => unreachable!(),
        }
        Ok(())
    }
}

impl Desk {
    pub(super) fn open_profiles(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let panel = self.profiles.get_or_insert_with(|| Panel {
            name: field("", "New profile name", 1, w, cx),
            registry: None,
            unavailable: vec![],
            message: String::new(),
        });
        panel.reload();
    }
    pub(super) fn profile_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(self.page == "Profiles", "Open Settings → Profiles first");
        let panel = self
            .profiles
            .as_mut()
            .context("Open Settings → Profiles first")?;
        if let Err(e) = panel.apply(action, w, cx) {
            panel.message = e.to_string();
            return Err(e);
        }
        Ok(())
    }
}
