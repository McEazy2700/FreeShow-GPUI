//! Operator themes. Only controls explicitly calling these helpers opt in.
//! Never mutate the GPUI application theme or translate a show's own ink.
mod model;
mod panel;
#[cfg(test)]
mod tests;

use crate::{Desk, Field, V, field, home, json, string, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Context, SharedString, Window};
pub use model::read;
use model::{Book, Palette, ROLES, builtins, color, light};
use std::{cell::Cell, path::PathBuf};

thread_local! {
    static ACTIVE:Cell<Option<Palette>>=const{Cell::new(None)};
}
fn blend(a: u32, b: u32) -> u32 {
    let ch = |shift: u32| (((a >> shift) & 255) * 3 + ((b >> shift) & 255)) / 4;
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}
/// Interpret only statically identified operator surface and label colors.
/// Keeping the original values in the call sites preserves the classic UI.
pub fn tone(original: u32) -> u32 {
    let Some(p) = ACTIVE.get() else {
        return original;
    };
    let [panel, raised, workspace, deep, accent, text, _] = p.rgb;
    match original {
        0x242832 | 0x252a35 | 0x242736 => panel,
        0x2f3542 | 0x343a49 | 0x323846 | 0x353b4a | 0x343949 | 0x373b4e | 0x383b4f | 0x383d49
        | 0x383e4c | 0x303643 | 0x33394a | 0x363d51 => raised,
        0x191923 | 0x171b27 | 0x20232d => workspace,
        0x161620 | 0x12121c | 0x101018 => deep,
        0xf0008c | 0xb51c69 | 0xbc1667 | 0xb10f64 | 0xc60876 | 0xb90972 | 0xba0b75 | 0x733159
        | 0x8d2862 => accent,
        0xf0f0ff => text,
        0xbcbccc | 0xb5b9cc | 0xb4bfd4 | 0xc3c5d2 | 0xc0c5d4 | 0xaeb9d1 => blend(text, panel),
        0xff54b0 | 0xff58b3 | 0xff63b1 | 0xff6cb4 | 0xff82c3 | 0xffbbdb | 0xffbcdf => {
            blend(accent, text)
        }
        0x536079 | 0x545b6b | 0x55596f | 0x52596a | 0x53596f | 0x535a6b | 0x49546b | 0x535773
        | 0x454d61 | 0x576279 | 0x434e68 | 0x505769 => blend(raised, text),
        0xffdc96 | 0xffcf51 | 0xffce56 | 0xffcd75 | 0xffca68 if light(panel) => 0x835100,
        _ => original,
    }
}
pub fn chrome(n: u32) -> gpui::Rgba {
    gpui::rgb(tone(n))
}
pub fn accent_text() -> gpui::Rgba {
    gpui::rgb(ACTIVE.get().map_or(0xf0f0ff, |p| p.rgb[6]))
}
pub fn hover(pressed: bool) -> gpui::Rgba {
    gpui::rgba(
        ACTIVE
            .get()
            .map_or(if pressed { 0xffffff28 } else { 0xffffff18 }, |p| {
                if pressed { p.focus } else { p.hover }
            }),
    )
}
pub fn size(original: f32) -> f32 {
    ACTIVE.get().map_or(original, |p| original * p.scale)
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Use(usize),
    Save,
    Duplicate,
    Delete,
    Cancel,
    Preview,
    Revert,
    Export,
    Role(usize),
    Swatch(u32),
}

struct Draft {
    name: Field,
    family: Field,
    size: Field,
    colors: [Field; 7],
    originals: [String; 7],
    original_size: String,
    selected: usize,
    deleting: bool,
}
impl Draft {
    fn new(doc: &V, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let p = Palette::from_document(doc).expect("validated operator theme");
        let originals = p.rgb.map(|c| format!("#{c:06X}"));
        let original_size = format!("{:.0}", p.scale * 100.);
        Self {
            name: field(string(&doc["name"]), "Theme name", 1, w, cx),
            family: field(string(&doc["font"]["family"]), "System font", 1, w, cx),
            size: field(&original_size, "%", 1, w, cx),
            colors: originals.each_ref().map(|v| field(v, "#RRGGBB", 1, w, cx)),
            originals,
            original_size,
            selected: 4,
            deleting: false,
        }
    }
    fn document(&self, base: &V, cx: &App) -> Result<V> {
        let mut doc = base.clone();
        let name = value(&self.name, cx);
        if name != string(&base["name"]) {
            doc["name"] = json!(name.trim());
        }
        let family = value(&self.family, cx);
        if family != string(&base["font"]["family"]) {
            doc["font"]["family"] = json!(family.trim());
        }
        let size = value(&self.size, cx);
        if size != self.original_size {
            let percent = size
                .trim()
                .trim_end_matches('%')
                .parse::<u16>()
                .context("Use a whole font percentage")?;
            doc["font"]["size"] = json!(format!("{}em", percent as f32 / 100.));
        }
        for (n, (key, title)) in ROLES.iter().enumerate() {
            let raw = value(&self.colors[n], cx);
            if raw == self.originals[n] {
                continue;
            }
            let rgba = color(&raw).with_context(|| format!("Invalid color for {title}"))?;
            let [r, g, b, a] = rgba.to_be_bytes();
            ensure!(a != 0, "Choose a visible color for {title}");
            doc["colors"][*key] = json!(if a == 255 {
                format!("#{:06X}", rgba >> 8)
            } else {
                format!("#{rgba:08X}")
            });
            if *key == "secondary" {
                doc["colors"]["secondary-opacity"] = json!(format!("rgba({r}, {g}, {b}, 0.5)"));
            }
        }
        model::document(doc)
    }
}

fn path() -> PathBuf {
    home().join("operator-themes.json")
}
fn resolve_family(doc: &V, w: &Window) -> SharedString {
    let normal = if cfg!(windows) {
        "Segoe UI"
    } else {
        "DejaVu Sans"
    };
    let requested = string(&doc["font"]["family"])
        .split(',')
        .next()
        .unwrap_or_default()
        .trim_matches([' ', '\'', '"']);
    let family = match requested {
        "" | "sans-serif" | "system-ui" => return normal.into(),
        "monospace" => {
            if cfg!(windows) {
                "Consolas"
            } else {
                "DejaVu Sans Mono"
            }
        }
        "serif" => {
            if cfg!(windows) {
                "Times New Roman"
            } else {
                "DejaVu Serif"
            }
        }
        _ => requested,
    };
    w.text_system()
        .all_font_names()
        .into_iter()
        .find(|f| f.eq_ignore_ascii_case(family))
        .map(SharedString::from)
        .unwrap_or_else(|| normal.into())
}

pub struct Manager {
    book: Book,
    draft: Option<Draft>,
    running: SharedString,
    family: SharedString,
    preview: bool,
    error: Option<String>,
}
impl Manager {
    pub fn load(w: &Window) -> Self {
        let (book, error) = match Book::load(&path()) {
            Ok(b) => (b, None),
            Err(e) => (
                Book::default(),
                Some(format!("Cannot read operator-themes.json • {e}")),
            ),
        };
        let doc = book.get(book.active).expect("validated theme");
        let family = resolve_family(doc, w);
        ACTIVE.set((book.active != 0).then(|| Palette::from_document(doc).unwrap()));
        Self {
            book,
            draft: None,
            running: family.clone(),
            family,
            preview: false,
            error,
        }
    }
    pub fn family(&self) -> SharedString {
        self.running.clone()
    }
    pub fn open(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        self.draft = Some(Draft::new(self.book.get(self.book.active).unwrap(), w, cx));
    }
    pub fn end_preview(&mut self) {
        if !self.preview {
            return;
        }
        self.preview = false;
        self.running = self.family.clone();
        ACTIVE
            .set((self.book.active != 0).then(|| {
                Palette::from_document(self.book.get(self.book.active).unwrap()).unwrap()
            }));
    }
    fn commit(&mut self, book: Book, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        ensure!(
            self.error.is_none(),
            "Repair operator-themes.json before saving"
        );
        let active = book.get(book.active)?;
        let p = Palette::from_document(active)?;
        book.save(&path())?;
        self.family = resolve_family(active, w);
        self.running = self.family.clone();
        self.preview = false;
        ACTIVE.set((book.active != 0).then_some(p));
        self.book = book;
        self.open(w, cx);
        Ok(())
    }
}

impl Desk {
    pub fn import_themes(
        &mut self,
        docs: Vec<V>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let count = docs.len();
        let mut next = self.themes.book.clone();
        for doc in docs {
            next.append(doc)?;
        }
        self.themes.commit(next, w, cx)?;
        self.page = "Themes";
        self.drawer = "";
        self.status = format!("{count} themes imported • Select a theme to use it");
        Ok(())
    }
    pub fn theme_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        let m = &mut self.themes;
        let Some(draft) = m.draft.as_mut() else {
            return Ok(());
        };
        let delete = std::mem::take(&mut draft.deleting);
        let active = m.book.get(m.book.active)?;
        match a {
            Role(n) => {
                ensure!(n < ROLES.len(), "Select a color");
                draft.selected = n;
            }
            Swatch(n) => {
                draft.colors[draft.selected]
                    .update(cx, |f, cx| f.set_value(format!("#{n:06X}"), w, cx));
            }
            Delete if !delete => draft.deleting = true,
            Cancel => {}
            Revert => {
                m.end_preview();
                m.open(w, cx);
            }
            Preview => {
                let doc = draft.document(active, cx)?;
                let palette = Palette::from_document(&doc)?;
                m.running = resolve_family(&doc, w);
                m.preview = true;
                ACTIVE.set(Some(palette));
            }
            Export => {
                let doc = draft.document(active, cx)?;
                let safe = string(&doc["name"])
                    .replace(['/', '\\', ':', '?', '<', '>', '|', '*', '"'], "_");
                let prompt = cx.prompt_for_new_path(
                    &dirs::document_dir().unwrap_or_else(home),
                    Some(&format!("{safe}.fstheme")),
                );
                let exec = cx.background_executor().clone();
                cx.spawn(async move |this, cx| {
                    let status = match prompt.await {
                        Ok(Ok(Some(mut target))) => {
                            if target.extension().is_none() {
                                target.set_extension("fstheme");
                            }
                            exec.spawn(async move { model::export(&target, &doc) })
                                .await
                                .map_or_else(|e| e.to_string(), |_| "Theme exported".into())
                        }
                        Ok(Err(e)) => e.to_string(),
                        _ => return,
                    };
                    let _ = this.update(cx, |d, cx| {
                        d.status = status;
                        cx.notify();
                    });
                })
                .detach();
            }
            _ => {
                let mut book = m.book.clone();
                match a {
                    Use(n) => book.active = n,
                    Delete => book.remove()?,
                    Save | Duplicate => {
                        let mut next = draft.document(active, cx)?;
                        let copy = matches!(a, Duplicate) || book.active < builtins().len();
                        if copy && next["name"] == active["name"] {
                            next["name"] = json!(format!("{} copy", string(&active["name"])));
                        }
                        book.update(next, copy)?;
                    }
                    _ => unreachable!(),
                }
                m.commit(book, w, cx)?;
            }
        }
        Ok(())
    }
}
