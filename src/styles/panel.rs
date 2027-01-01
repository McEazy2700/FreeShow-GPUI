use super::{
    Renderer,
    library::{self, Library, PRESETS},
    model::{Fit, Layout, Preset, Style},
};
use crate::{Cmd, Desk, Field, col, field, row, ui::button, value};
use anyhow::{Result, ensure};
use gpui::{App, Div, SharedString, Stateful, Window, div, prelude::*, px, rgb};
use gpui_component::input::Input;
use std::{cell::RefCell, sync::Arc};

const HIGHLIGHT: u32 = 0xb51c69;
const PALETTE: [u32; 10] = [
    0xffffff, 0xffdf60, 0xff7486, 0xb29dff, 0x74d7ff, 0x76e4c0, 0x00ff00, 0x0042ff, 0x101731, 0,
];
#[derive(Clone, Copy, Debug)]
pub enum Ink {
    Text,
    Background,
    Band,
}
#[derive(Clone, Copy, Debug)]
pub enum Action {
    Edit(usize),
    Close,
    Apply,
    Preview,
    Live,
    SaveNamed,
    UseNamed(usize),
    DeleteNamed(usize),
    NamedPage(usize),
    Copy(usize),
    Preset(Preset),
    Resolution(Option<[u16; 2]>),
    Fit(Fit),
    Layout(Layout),
    Font(i16),
    Bold(Option<bool>),
    Italic(Option<bool>),
    Color(Ink, Option<u32>),
    Hex(Ink),
    Family(bool),
    Template(bool, Option<usize>),
    Page(usize),
}
pub struct Editor {
    pub(crate) index: usize,
    pub(super) name: Field,
    saved: Result<Library, String>,
    named_page: usize,
    deleting: Option<usize>,
    pub(super) draft: Style,
    pub(super) fields: [Field; 6],
    live: bool,
    hex: Field,
    face: Field,
    page: usize,
    preview: RefCell<Renderer>,
}
const PER_PAGE: usize = 5;
fn numbers(s: &Style) -> [String; 6] {
    let [width, height] = s
        .resolution
        .map(|a| a.map(|n| n.to_string()))
        .unwrap_or_default();
    let [t, r, b, l] = s.crop.map(|v| v.to_string());
    [width, height, t, r, b, l]
}
impl Editor {
    fn new(index: usize, draft: Style, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let fields = numbers(&draft).map(|s| field(&s, "Auto", 1, w, cx));
        Self {
            index,
            name: field("", "Style name", 1, w, cx),
            saved: Library::read(&library::path()).map_err(|e| e.to_string()),
            named_page: 0,
            deleting: None,
            face: field(
                draft.family.as_deref().unwrap_or_default(),
                "Installed font name",
                1,
                w,
                cx,
            ),
            hex: field("", "#RRGGBB", 1, w, cx),
            draft,
            fields,
            live: false,
            page: 0,
            preview: Default::default(),
        }
    }
    fn read(&self, cx: &App) -> Result<Style> {
        let mut next = self.draft.clone();
        let fields = self.fields.each_ref().map(|f| value(f, cx));
        let parse = |n: usize| {
            fields[n]
                .trim()
                .parse::<u16>()
                .map_err(|_| anyhow::anyhow!("Use whole pixels for size and margins"))
        };
        next.resolution = if fields[0].trim().is_empty() && fields[1].trim().is_empty() {
            None
        } else {
            Some([parse(0)?, parse(1)?])
        };
        next.crop = [parse(2)?, parse(3)?, parse(4)?, parse(5)?];
        next.validate()?;
        Ok(next)
    }
    fn replace(&mut self, s: Style, w: &mut Window, cx: &mut Context<Desk>) {
        for (f, num) in self.fields.iter().zip(numbers(&s)) {
            if value(f, cx) != num {
                f.update(cx, |e, cx| e.set_value(num, w, cx));
            }
        }
        self.face.update(cx, |f, cx| {
            f.set_value(s.family.clone().unwrap_or_default(), w, cx)
        });
        self.draft = s;
    }
}
fn band() -> Div {
    row().w_full().flex_wrap().gap_1().flex_none()
}
fn label(s: impl Into<SharedString>) -> Div {
    div()
        .text_color(crate::theme::chrome(0xb4bfd4))
        .child(s.into())
}
fn btn(
    cx: &Context<Desk>,
    label: impl crate::locale::ButtonLabel,
    action: Action,
    selected: bool,
) -> Stateful<Div> {
    button(cx, "", label, Cmd::AudienceStyle(action))
        .bg(crate::theme::chrome(if selected {
            HIGHLIGHT
        } else {
            0x363d51
        }))
        .px_2()
}
pub(super) fn parse_hex(s: &str) -> Result<u32> {
    let s = s.trim();
    let digits = s.strip_prefix('#').unwrap_or(s);
    ensure!(
        digits.len() == 6 && digits.bytes().all(|c| c.is_ascii_hexdigit()),
        "Use six hex digits, such as #FFE080"
    );
    Ok(u32::from_str_radix(digits, 16)?)
}
fn paint(cx: &Context<Desk>, title: &'static str, key: Ink, current: Option<u32>) -> Div {
    band()
        .child(label(title))
        .when_some(current, |d, c| d.child(label(format!("#{c:06X}"))))
        .child(btn(
            cx,
            "Original",
            Action::Color(key, None),
            current.is_none(),
        ))
        .children(PALETTE.map(|ink| {
            btn(cx, "", Action::Color(key, Some(ink)), false)
                .size(px(21.))
                .bg(rgb(ink))
                .when(current == Some(ink), |d| {
                    d.border_2().border_color(crate::theme::chrome(0xf0008c))
                })
        }))
}

impl Desk {
    pub(crate) fn output_size(&self, index: usize, cx: &App) -> [f32; 2] {
        self.outputs
            .get(index)
            .copied()
            .flatten()
            .and_then(|h| h.read(cx).ok().map(|o| o.viewport))
            .filter(|size| size.iter().all(|v| *v > 0.))
            .unwrap_or_else(|| self.displays.window_size(index))
    }
    pub fn style_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use self::Action::*;
        match action {
            Edit(i) => {
                let style = self.displays.style(i)?;
                self.open_templates(w, cx);
                self.style_editor = Some(Editor::new(i, style, w, cx));
                return Ok(());
            }
            Close => {
                self.style_editor = None;
                return Ok(());
            }
            _ => {}
        }
        let Some(edit) = &self.style_editor else {
            return Ok(());
        };
        let index = edit.index;
        let size = self.output_size(index, cx);
        let edit = self.style_editor.as_mut().unwrap();
        let deleting = edit.deleting.take();
        if let Page(n) = action {
            edit.page = n;
            return Ok(());
        }
        if matches!(action, Live) && edit.live {
            edit.live = false;
            return Ok(());
        }
        let mut next = edit.draft.clone();
        match action {
            Edit(_) | Close | Page(_) => unreachable!(),
            NamedPage(page) => {
                edit.named_page = page;
                return Ok(());
            }
            SaveNamed => {
                let style = edit.read(cx)?;
                ensure!(
                    style.bounds(size).is_some(),
                    "Margins leave no visible screen"
                );
                let saved = edit
                    .saved
                    .as_mut()
                    .map_err(|e| anyhow::anyhow!(e.clone()))?;
                saved.save(&library::path(), &value(&edit.name, cx), style)?;
                edit.named_page = (saved.0.len() - 1) / PER_PAGE;
                edit.name.update(cx, |f, cx| f.set_value("", w, cx));
                self.status = "Saved output style".into();
                return Ok(());
            }
            UseNamed(i) => {
                next = edit
                    .saved
                    .as_ref()
                    .ok()
                    .and_then(|l| l.0.get(i))
                    .ok_or_else(|| anyhow::anyhow!("Style unavailable"))?
                    .style
                    .clone()
            }
            DeleteNamed(i) => {
                if deleting == Some(i) {
                    let saved = edit
                        .saved
                        .as_mut()
                        .map_err(|e| anyhow::anyhow!(e.clone()))?;
                    saved.remove(&library::path(), i)?;
                    edit.named_page = edit
                        .named_page
                        .min(saved.0.len().saturating_sub(1) / PER_PAGE);
                    self.status = "Removed saved style".into();
                } else {
                    edit.deleting = Some(i);
                }
                return Ok(());
            }
            Copy(other) => next = self.displays.style(other)?,
            Preset(p) => next = p.style(),
            Resolution(size) => next.resolution = size,
            Fit(fit) => next.fit = fit,
            Layout(layout) => next.layout = layout,
            Font(amount) => next.scale = (next.scale as i16 + amount).clamp(25, 300) as u16,
            Bold(v) => next.bold = v,
            Italic(v) => next.italic = v,
            Hex(key) => {
                let color = Some(parse_hex(&value(&edit.hex, cx))?);
                match key {
                    Ink::Text => next.fg = color,
                    Ink::Background => next.bg = color,
                    Ink::Band => next.band = color,
                }
            }
            Family(reset) => {
                if reset {
                    next.family = None;
                } else {
                    let name = value(&edit.face, cx);
                    next.family = Some(
                        self.fonts
                            .all_font_names()
                            .into_iter()
                            .find(|s| s.eq_ignore_ascii_case(name.trim()))
                            .ok_or_else(|| {
                                anyhow::anyhow!("Enter a font installed on this computer")
                            })?,
                    );
                }
            }
            Color(Ink::Text, c) => next.fg = c,
            Color(Ink::Background, c) => next.bg = c,
            Color(Ink::Band, c) => next.band = c,
            Template(scripture, n) => {
                let t = n
                    .map(|i| self.templates.audience(i).map(Arc::new))
                    .transpose()?;
                if scripture {
                    next.scripture = t;
                } else {
                    next.template = t;
                }
            }
            Apply | Live | Preview => next = edit.read(cx)?,
        }
        next.validate()?;
        if matches!(action, Apply | Live) || edit.live {
            ensure!(!self.locked, "Unlock output first");
            ensure!(
                next.bounds(size).is_some(),
                "Margins leave no visible screen"
            );
            self.displays.save_style(index, next.clone())?;
            self.status = "Audience style applied and saved".into();
        }
        if matches!(action, Live) {
            edit.live = true;
        }
        if matches!(action, Resolution(_) | Preset(_) | Copy(_) | UseNamed(_)) {
            edit.replace(next, w, cx);
        } else {
            edit.draft = next;
        }
        Ok(())
    }

    pub fn style_controls(&self, i: usize, cx: &Context<Self>) -> Div {
        use self::Action as A;
        let Ok(current) = self.displays.style(i) else {
            return div();
        };
        let Some(e) = self.style_editor.as_ref().filter(|e| e.index == i) else {
            return band()
                .child(label("Output style"))
                .child(btn(cx, "Edit style", A::Edit(i), false))
                .child(label(format!(
                    "{:?}  •  {}  •  Text {}%",
                    current.layout,
                    current.resolution.map_or_else(
                        || "Display ratio".to_string(),
                        |[w, h]| format!("{w} × {h}")
                    ),
                    current.scale
                )));
        };
        let s = &e.draft;
        let size = self.output_size(i, cx);
        let mut preview = e.preview.borrow_mut();
        preview.set_style(s.clone());
        let scene = self.scene_for(i);
        let visual = preview.view(
            &scene,
            size,
            (286. / size[0]).min(168. / size[1]),
            &self.fonts,
        );
        let top = band()
            .child(label("Output style"))
            .child(btn(cx, "Apply & save", A::Apply, true))
            .child(btn(
                cx,
                if e.live {
                    "Live changes on"
                } else {
                    "Live changes off"
                },
                A::Live,
                e.live,
            ))
            .child(btn(cx, "Revert", A::Edit(i), false))
            .child(btn(cx, "Close", A::Close, false))
            .when(*s != current, |d| d.child(label("Preview only")));
        let presets = band()
            .child(label("Presets"))
            .children(PRESETS.map(|(_, name, p)| btn(cx, name, A::Preset(p), *s == p.style())));
        let saved = match &e.saved {
            Err(err) => band().child(label(format!("Cannot load output styles • {err}"))),
            Ok(l) => {
                let mut shelf = band()
                    .child(label("Saved styles"))
                    .child(div().w(px(172.)).child(Input::new(&e.name)))
                    .child(btn(cx, "Save as", A::SaveNamed, false));
                for (i, r) in
                    l.0.iter()
                        .enumerate()
                        .skip(e.named_page * PER_PAGE)
                        .take(PER_PAGE)
                {
                    let remove = e.deleting == Some(i);
                    let item = row()
                        .flex_none()
                        .child(
                            btn(cx, r.name.clone(), A::UseNamed(i), r.style == *s)
                                .max_w(px(260.))
                                .overflow_hidden(),
                        )
                        .child(btn(
                            cx,
                            if remove { "Confirm delete" } else { "×" },
                            A::DeleteNamed(i),
                            remove,
                        ))
                        .when(remove, |d| {
                            d.child(btn(cx, "Cancel", A::NamedPage(e.named_page), false))
                        });
                    shelf = shelf.child(item);
                }
                if e.named_page > 0 {
                    shelf = shelf.child(btn(cx, "Previous", A::NamedPage(e.named_page - 1), false));
                }
                if (e.named_page + 1) * PER_PAGE < l.0.len() {
                    shelf = shelf.child(btn(cx, "Next", A::NamedPage(e.named_page + 1), false));
                }
                shelf
            }
        };
        let resolutions = band()
            .child(label("Canvas"))
            .child(btn(
                cx,
                "Use display ratio",
                A::Resolution(None),
                s.resolution.is_none(),
            ))
            .children(
                [
                    [1920, 1080],
                    [1024, 768],
                    [1920, 1200],
                    [1080, 1920],
                    [1080, 1080],
                    [2560, 1080],
                ]
                .map(|v| {
                    btn(
                        cx,
                        format!("{} × {}", v[0], v[1]),
                        A::Resolution(Some(v)),
                        s.resolution == Some(v),
                    )
                }),
            );
        let input = |n: usize| div().w(px(73.)).child(Input::new(&e.fields[n]));
        let geometry = band()
            .child(label("Custom canvas"))
            .child(input(0))
            .child("×")
            .child(input(1))
            .child(label("Margins in px"))
            .children(
                ["Top", "Right", "Bottom", "Left"]
                    .into_iter()
                    .enumerate()
                    .map(|(j, l)| row().gap_1().child(label(l)).child(input(j + 2))),
            )
            .child(btn(cx, "Set dimensions", A::Preview, false));
        let media = band().child(label("Background media")).children(
            [
                ("Cover", Fit::Cover),
                ("Contain", Fit::Contain),
                ("Stretch", Fit::Stretch),
            ]
            .map(|(name, f)| btn(cx, name, A::Fit(f), s.fit == f)),
        );
        let layout = band().child(label("Text placement")).children(
            [
                ("Original", Layout::Source),
                ("Centered", Layout::Center),
                ("Upper third", Layout::Upper),
                ("Lower third", Layout::Lower),
            ]
            .map(|(name, l)| btn(cx, name, A::Layout(l), s.layout == l)),
        );
        let font = band()
            .child(label("Text scale"))
            .child(btn(cx, "−", A::Font(-5), false))
            .child(format!("{}%", s.scale))
            .child(btn(cx, "+", A::Font(5), false))
            .children([("Weight", true), ("Italic", false)].map(|(name, bold)| {
                row().gap_1().child(label(name)).children(
                    [("Original", None), ("On", Some(true)), ("Off", Some(false))].map(
                        |(label, v)| {
                            let (cmd, active) = if bold {
                                (A::Bold(v), s.bold)
                            } else {
                                (A::Italic(v), s.italic)
                            };
                            btn(cx, label, cmd, active == v)
                        },
                    ),
                )
            }));
        let mut panel = col()
            .w_full()
            .gap_2()
            .flex_none()
            .p_2()
            .bg(crate::theme::chrome(0x171b27))
            .child(top)
            .child(
                band()
                    .child(visual)
                    .child(label(if s.bounds(size).is_none() {
                        "Margins leave no visible screen"
                    } else if e.live {
                        "Changes are applied immediately"
                    } else {
                        "Preview • Apply to send live"
                    })),
            )
            .child(presets)
            .child(saved)
            .child(resolutions)
            .child(geometry)
            .child(media)
            .child(layout)
            .child(font)
            .child(
                band()
                    .child(label("Font"))
                    .child(div().w(px(182.)).child(Input::new(&e.face)))
                    .child(btn(cx, "Use font", A::Family(false), false))
                    .child(btn(cx, "Original", A::Family(true), s.family.is_none()))
                    .when_some(s.family.as_ref(), |d, name| d.child(label(name.clone()))),
            )
            .child(paint(cx, "Text", Ink::Text, s.fg))
            .child(paint(cx, "Solid background", Ink::Background, s.bg))
            .child(paint(cx, "Text box", Ink::Band, s.band))
            .child(
                band()
                    .child(label("Custom color"))
                    .child(div().w(px(104.)).child(Input::new(&e.hex)))
                    .child(btn(cx, "Text", A::Hex(Ink::Text), false))
                    .child(btn(cx, "Background", A::Hex(Ink::Background), false))
                    .child(btn(cx, "Text box", A::Hex(Ink::Band), false)),
            );
        let count = self.templates.styles().count();
        if count > 8 {
            panel = panel.child(
                band()
                    .child(label("Templates"))
                    .when(e.page > 0, |d| {
                        d.child(btn(cx, "Previous", A::Page(e.page - 1), false))
                    })
                    .when((e.page + 1) * 8 < count, |d| {
                        d.child(btn(cx, "Next", A::Page(e.page + 1), false))
                    }),
            );
        }
        for (scripture, choice) in [(false, &s.template), (true, &s.scripture)] {
            panel =
                panel.child(
                    band()
                        .child(label(if scripture {
                            "Scripture template"
                        } else {
                            "Slide template"
                        }))
                        .child(btn(
                            cx,
                            if scripture {
                                "Use slide style"
                            } else {
                                "Original"
                            },
                            A::Template(scripture, None),
                            choice.is_none(),
                        ))
                        .children(self.templates.styles().skip(e.page * 8).take(8).map(
                            |(n, name)| {
                                btn(
                                    cx,
                                    name.to_owned(),
                                    A::Template(scripture, Some(n)),
                                    choice.as_ref().is_some_and(|t| t.name == name),
                                )
                                .max_w(px(165.))
                            },
                        ))
                        .when_some(choice.as_ref(), |d, t| d.child(label(t.name.clone()))),
                );
        }
        if count == 0 {
            panel = panel.child(label(
                "Save or import a text template in Templates to reuse it here.",
            ));
        }
        if self.displays.scene_targets().nth(1).is_some() {
            panel = panel.child(
                band().child(label("Copy style from")).children(
                    (0..self.displays.count())
                        .filter(|&j| !self.displays.is_stage(j) && j != i)
                        .map(|j| btn(cx, self.displays.title(j), A::Copy(j), false)),
                ),
            );
        }
        panel
    }
}
