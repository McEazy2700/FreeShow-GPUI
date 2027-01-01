//! Translations from FreeShow's language files, keyed only by operator labels.
//! No lookup is ever performed on editable show titles, slides or audience text.
mod hints;
#[cfg(test)]
mod tests;
use crate::{Assets, home, save};
use anyhow::{Context, Result, ensure};
use gpui::SharedString;
pub(crate) use hints::watch;
use std::{cell::RefCell, collections::HashMap, sync::OnceLock};

#[derive(Default)]
struct Catalog {
    code: String,
    labels: HashMap<String, SharedString>,
}
thread_local! {
    static CURRENT:RefCell<Catalog>=RefCell::new(Catalog::default());
}
pub fn choices() -> &'static [(String, String)] {
    static NAMES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    NAMES.get_or_init(|| {
        serde_json::from_slice(include_bytes!("../assets/locales/names.json"))
            .expect("built-in language names")
    })
}
fn load(code: &str) -> Result<Catalog> {
    ensure!(choices().iter().any(|(c, _)| c == code), "Unknown language");
    let labels = if code == "en" {
        HashMap::new()
    } else {
        let data = Assets::get(&format!("locales/{code}.json")).context("Language missing")?;
        serde_json::from_slice::<HashMap<String, String>>(&data.data)?
            .into_iter()
            .map(|(k, v)| (k, SharedString::from(v)))
            .collect()
    };
    Ok(Catalog {
        code: code.to_owned(),
        labels,
    })
}
pub fn select(code: &str, w: &mut gpui::Window, cx: &mut gpui::App) -> Result<()> {
    let next = load(code)?;
    let path = home().join("language.txt");
    crate::profiles::read_preference(&path)?;
    save(&path, code.as_bytes())?;
    CURRENT.set(next);
    hints::refresh(w, cx);
    Ok(())
}
pub fn init() {
    // A language code is a short, validated entry from names.json.
    use std::io::Read;
    let mut code = String::new();
    if let Ok(Some(file)) = crate::profiles::read_preference(&home().join("language.txt")) {
        if !matches!(file.take(65).read_to_string(&mut code), Ok(0..=64)) {
            code.clear();
        }
    }
    CURRENT.set(load(code.trim()).unwrap_or_else(|_| Catalog {
        code: "en".to_string(),
        ..Default::default()
    }));
}
pub fn selected(code: &str) -> bool {
    CURRENT.with_borrow(|c| c.code == code)
}
pub fn tr(label: &'static str) -> SharedString {
    if label.is_empty() {
        return SharedString::new_static(label);
    }
    CURRENT.with_borrow(|c| {
        if !c.labels.is_empty()
            && let Some(found) = c.labels.get(label)
        {
            return found.clone();
        }
        SharedString::new_static(label)
    })
}

/// Preserve the distinction between a program label and data. Owned names,
/// paths, status text and already localized captions must bypass lookup, even
/// if their full value happens to match a built-in English label.
pub(crate) trait ButtonLabel {
    fn localized(self) -> SharedString;
}

impl ButtonLabel for &'static str {
    fn localized(self) -> SharedString {
        tr(self)
    }
}
impl ButtonLabel for String {
    fn localized(self) -> SharedString {
        self.into()
    }
}
impl ButtonLabel for SharedString {
    fn localized(self) -> SharedString {
        self
    }
}
impl ButtonLabel for &SharedString {
    fn localized(self) -> SharedString {
        self.clone()
    }
}
impl ButtonLabel for &String {
    fn localized(self) -> SharedString {
        self.clone().into()
    }
}

/// In calendar controls "Show" is a verb, unlike the presentation menu.
pub(crate) fn show_verb() -> SharedString {
    CURRENT
        .with_borrow(|c| c.labels.get("@show_verb").cloned())
        .unwrap_or_else(|| "Show".into())
}

/// The animation named Slide is a motion, separate from a slide in a show.
pub(crate) fn slide_motion() -> SharedString {
    CURRENT
        .with_borrow(|c| c.labels.get("@slide_motion").cloned())
        .unwrap_or_else(|| "Slide".into())
}
