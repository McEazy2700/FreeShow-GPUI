//! Translations from FreeShow's language files, keyed only by operator labels.
//! No lookup is ever performed on editable show titles, slides or audience text.
use crate::{Assets, home, save};
use anyhow::{Context, Result, ensure};
use gpui::SharedString;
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
pub fn select(code: &str) -> Result<()> {
    let next = load(code)?;
    save(&home().join("language.txt"), code.as_bytes())?;
    CURRENT.set(next);
    Ok(())
}
pub fn init() {
    let code = std::fs::read_to_string(home().join("language.txt")).unwrap_or_default();
    CURRENT.set(load(code.trim()).unwrap_or_else(|_| Catalog {
        code: "en".to_string(),
        ..Default::default()
    }));
}
pub fn selected(code: &str) -> bool {
    CURRENT.with_borrow(|c| c.code == code)
}
pub fn tr(label: &'static str) -> SharedString {
    CURRENT
        .with_borrow(|c| c.labels.get(label).cloned())
        .unwrap_or_else(|| label.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_pack_loads_and_falls_back() {
        for (code, _) in choices() {
            CURRENT.set(load(code).unwrap());
            assert_eq!(
                tr("Untranslated operator label"),
                "Untranslated operator label"
            );
        }
        assert!(load("../names").is_err());
        CURRENT.set(load("es").unwrap());
        assert_eq!(tr("Calendar"), "Calendario");
        CURRENT.set(load("en").unwrap());
        assert_eq!(tr("Calendar"), "Calendar");
    }
}
