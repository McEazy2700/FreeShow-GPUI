use super::*;
use crate::{Cmd, Desk};
use gpui::Window;
use std::collections::HashSet;

#[test]
fn every_pack_loads_and_falls_back() {
    let keys: HashMap<String, String> =
        serde_json::from_slice(include_bytes!("../../assets/locales/en.json")).unwrap();
    assert!(keys.len() > 300);
    let mut seen = HashSet::new();
    for (code, name) in choices() {
        assert!(seen.insert(code));
        assert!(!name.trim().is_empty());
        let catalog = load(code).unwrap();
        for (key, word) in &catalog.labels {
            assert!(keys.contains_key(key), "{code} has unknown label {key}");
            assert!(!word.is_empty() && !word.contains(['{', '}', '<', '>']));
            assert!(!word.chars().any(char::is_control));
        }
        CURRENT.set(catalog);
        assert_eq!(
            tr("Untranslated operator label"),
            "Untranslated operator label"
        );
    }
    assert!(load("../names").is_err());
    CURRENT.set(load("en").unwrap());
    assert_eq!(tr("Calendar"), "Calendar");
    assert_eq!(tr("Keyboard shortcuts"), "Keyboard shortcuts");
    assert_eq!(show_verb(), "Show");
}

#[test]
fn only_static_labels_are_translated() {
    CURRENT.set(load("es").unwrap());
    assert_eq!("Calendar".localized(), "Calendario");
    assert_eq!("Search…".localized(), "Buscar…");
    assert_eq!("Show".localized(), "Presentación");
    assert_eq!(show_verb(), "Mostrar");
    assert_eq!("Previous slide".localized(), "Diapositiva anterior");
    for label in [
        "Calendar",
        "Show",
        "New show",
        "Search…",
        "Delete",
        "Current",
    ] {
        let title = label.to_owned();
        assert_eq!((&title).localized(), label);
        assert_eq!(title.localized(), label);
        assert_eq!(SharedString::new_static(label).localized(), label);
        assert_eq!(SharedString::new(label).localized(), label);
    }
    let pretranslated = tr("Show");
    assert_eq!((&pretranslated).localized(), pretranslated);
    CURRENT.set(load("en").unwrap());
}

impl Desk {
    pub(crate) fn exercise_locale(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use Cmd::{Language, Page};
        assert_eq!(crate::operator::DATA.get(), Some(&home()));
        let index = |code: &str| choices().iter().position(|(k, _)| k == code).unwrap();
        let before = self.show().export().unwrap();
        match step {
            0 => {
                self.handle(Page("Language"), w, cx);
                let sample = crate::field("Calendar", "Calendar", 1, w, cx);
                self.handle(Language(index("es")), w, cx);
                assert!(selected("es"), "{}", self.status);
                assert_eq!(crate::value(&sample, cx), "Calendar");
                assert_eq!(tr("Calendar"), "Calendario");
            }
            1 => {
                self.handle(Page("Settings"), w, cx);
                assert_eq!(
                    std::fs::read_to_string(home().join("language.txt")).unwrap(),
                    "es"
                );
                assert_eq!(tr("Language"), "Idioma");
            }
            _ => {
                self.handle(Language(index("en")), w, cx);
                self.handle(Page("Show"), w, cx);
                assert_eq!(tr("Calendar"), "Calendar");
                assert!(selected("en"));
            }
        }
        assert_eq!(self.show().export().unwrap(), before);
    }
}
