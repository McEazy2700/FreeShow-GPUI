use super::*;
use crate::{Cmd, Desk};
use gpui::Window;
use std::collections::HashSet;

#[test]
fn every_pack_loads_and_falls_back() {
    let keys: HashMap<String, String> =
        serde_json::from_slice(include_bytes!("../../assets/locales/en.json")).unwrap();
    for required in [
        "Import from clipboard",
        "Cut slide in half",
        "Organize shows and projects…",
        "Text with chords (.txt)…",
        "Search shows…",
        "+ Stage output",
        "‹  File",
        "Export song text  ›",
    ] {
        assert!(
            keys.contains_key(required),
            "Missing operator caption {required}"
        );
    }
    let mut seen = HashSet::new();
    for (code, name) in choices() {
        assert!(seen.insert(code));
        assert!(!name.trim().is_empty());
        let catalog = load(code).unwrap();
        for (key, word) in &catalog.labels {
            assert!(keys.contains_key(key), "{code} has unknown label {key}");
            assert!(!word.is_empty() && !word.contains(['{', '}', '<', '>']));
            assert!(!word.chars().any(char::is_control));
            assert!(!word.contains(['\u{202e}', '\u{202d}', '\u{2066}', '\u{2067}']));
            for prefix in ["+ ", "+  ", "‹ ", "‹  "] {
                if key.starts_with(prefix) {
                    assert!(word.starts_with(prefix), "{code} {key}: {word}");
                }
            }
            if key.ends_with("  ›") {
                assert!(word.ends_with("  ›"), "{code} {key}: {word}");
            }
            for token in ["(PDF)", "(.txt)", "PowerPoint", "OpenLyrics", "SongBeamer"] {
                if key.contains(token) {
                    assert!(word.contains(token), "{code} {key}: {word}");
                }
            }
        }
        CURRENT.set(catalog);
        // Every known operator caption is also a valid user-provided title.
        for key in keys.keys() {
            assert_eq!(key.localized().as_ref(), key.as_str());
            assert_eq!(
                SharedString::new(key.clone()).localized().as_ref(),
                key.as_str()
            );
        }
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
    assert_eq!(slide_motion(), "Slide");
}

#[test]
fn only_static_labels_are_translated() {
    CURRENT.set(load("es").unwrap());
    assert_eq!("Calendar".localized(), "Calendario");
    assert_eq!("Search…".localized(), "Buscar…");
    assert_eq!("Show".localized(), "Presentación");
    assert_eq!(show_verb(), "Mostrar");
    assert_eq!(tr("Slide"), "Diapositiva");
    assert_eq!(slide_motion(), "Deslizar");
    assert_eq!("Previous slide".localized(), "Diapositiva anterior");
    for label in [
        "Calendar",
        "Show",
        "New show",
        "Search…",
        "Delete",
        "Current",
        "Import from clipboard",
        "Search shows…",
        "Add video",
        "Cut slide in half",
        "‹ Settings",
        "Calendar > Show",
        "file:///tmp/Calendar",
        "a\nNew show\tb",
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

#[test]
fn menus_hints_and_file_names_keep_their_roles() {
    CURRENT.set(load("es").unwrap());
    assert_eq!(tr("Import from clipboard"), "Importar · Portapapeles");
    assert_eq!(tr("Cut slide in half"), "Dividir en dos");
    assert_eq!(tr("Search shows…"), "Buscar · Presentaciones…");
    assert_eq!(tr("Theme name"), "Tema · Nombre");
    assert_eq!(tr("‹ Settings"), "‹ Ajustes");
    assert_eq!(tr("Export song text  ›"), "Exportar · Letras  ›");
    assert_eq!(tr("OpenSong (.xml)…"), "OpenSong (.xml)…");
    assert_eq!(tr("Export PowerPoint…"), "Exportar PowerPoint…");
    CURRENT.set(load("en_GB").unwrap());
    assert_eq!(tr("Color"), "Colour");
    assert_eq!(tr("Import from clipboard"), "Import from clipboard");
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
                let title = crate::field("Search shows…", "Search shows…", 1, w, cx);
                self.handle(Language(index("es")), w, cx);
                assert!(selected("es"), "{}", self.status);
                assert_eq!(crate::value(&sample, cx), "Calendar");
                assert_eq!(crate::value(&title, cx), "Search shows…");
                assert_eq!(tr("Search shows…"), "Buscar · Presentaciones…");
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
