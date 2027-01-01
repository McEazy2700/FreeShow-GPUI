//! Operator-facing template library. File and archive work runs on a worker.
//! Applying is explicit and updates a cloned show via the usual undo history.
use super::*;
use crate::ui::button;
use anyhow::Context as _;
use document::Template as Style;
mod document;
mod guard;
pub(super) use guard::background;
#[path = "../migration/templates.rs"]
mod migration;

#[derive(Clone, Debug)]
pub(super) enum Action {
    Save,
    Select(usize),
    Rename,
    Import,
    Export { packed: bool },
    Apply { whole: bool },
}
struct Card {
    style: Arc<Style>,
    preview: (u32, bool, bool),
}
impl From<Style> for Card {
    fn from(style: Style) -> Self {
        Self {
            preview: style.preview(),
            style: Arc::new(style),
        }
    }
}
#[derive(Default)]
pub(super) struct Library {
    loaded: bool,
    busy: bool,
    cards: Vec<Card>,
    selected: Option<usize>,
    name: Option<Field>,
}
enum Update {
    Catalog(Vec<Card>, usize),
    Saved(Card, Option<usize>),
    Exported(PathBuf),
}
impl Library {
    pub(crate) fn group_styles(&self) -> impl Iterator<Item = (&str, &str)> {
        self.cards
            .iter()
            .map(|card| (card.style.group_id(), card.style.name()))
    }
    pub(crate) fn apply_group(&self, id: &str, show: &Show, key: &str) -> Result<Show> {
        ensure!(
            self.loaded && !self.busy,
            "Loading templates. Try adding this group again shortly."
        );
        let mut matches = self.cards.iter().filter(|c| c.style.group_id() == id);
        let card = matches
            .next()
            .context("Missing template. Choose another in Manage groups.")?;
        ensure!(
            matches.next().is_none(),
            "Duplicate template IDs. Choose another in Manage groups."
        );
        card.style.apply(show, Some(key))
    }
    pub(crate) fn styles(&self) -> impl Iterator<Item = (usize, &str)> {
        self.cards
            .iter()
            .enumerate()
            .map(|(i, c)| (i, c.style.name()))
    }
    pub(crate) fn audience(&self, i: usize) -> Result<crate::styles::StyleTemplate> {
        self.cards
            .get(i)
            .context("Missing template")?
            .style
            .audience()
    }
    fn select(&mut self, i: usize, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        let style = &self.cards.get(i).context("Missing template")?.style;
        self.name = Some(field(style.name(), "Template name", 1, w, cx));
        self.selected = Some(i);
        Ok(())
    }
    fn current(&self) -> Result<(usize, Arc<Style>)> {
        let i = self.selected.context("Select a template first")?;
        Ok((
            i,
            self.cards.get(i).context("Missing template")?.style.clone(),
        ))
    }
    fn finish(&mut self, update: Update, w: &mut Window, cx: &mut Context<Desk>) -> Result<String> {
        let mut message = String::new();
        match update {
            Update::Catalog(cards, skipped) => {
                self.loaded = true;
                self.cards = cards;
                if skipped > 0 {
                    message = format!("{skipped} unreadable templates skipped");
                }
                if !self.cards.is_empty() {
                    self.select(0, w, cx)?;
                }
            }
            Update::Saved(card, position) => {
                message = format!("Saved template {}", card.style.name());
                let i = if let Some(i) = position {
                    self.cards[i] = card;
                    i
                } else {
                    self.cards.push(card);
                    self.cards.len() - 1
                };
                self.select(i, w, cx)?;
            }
            Update::Exported(path) => message = format!("Exported {}", path.display()),
        }
        Ok(message)
    }
}
impl Desk {
    fn template_worker(
        &mut self,
        work: impl FnOnce() -> Result<Update> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.templates.busy = true;
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |desk, w, cx| {
                desk.templates.busy = false;
                match result.and_then(|u| desk.templates.finish(u, w, cx)) {
                    Ok(message) if !message.is_empty() => desk.status = message,
                    Err(e) => desk.status = format!("Template • {e:#}"),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn open_templates(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.templates.loaded || self.templates.busy {
            return;
        }
        self.templates.name = Some(field("", "Template name", 1, w, cx));
        self.template_worker(
            || {
                let (items, bad) = Style::catalog(&home().join("templates"))?;
                Ok(Update::Catalog(
                    items.into_iter().map(Card::from).collect(),
                    bad,
                ))
            },
            w,
            cx,
        );
    }
    pub(super) fn template_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(!self.templates.busy, "Template operation in progress");
        match action {
            Action::Select(i) => self.templates.select(i, w, cx)?,
            Action::Save | Action::Rename => {
                let name = value(self.templates.name.as_ref().context("Enter a name")?, cx);
                let (mut style, position) = if matches!(action, Action::Save) {
                    if self.page == "Edit" && self.editor.changed(self.show(), cx) {
                        self.execute(Apply, w, cx)?;
                    }
                    (Style::from_slide(self.show(), &self.cue().id, &name)?, None)
                } else {
                    let (i, style) = self.templates.current()?;
                    let mut changed = (*style).clone();
                    changed.rename(&name)?;
                    (changed, Some(i))
                };
                self.template_worker(
                    move || {
                        style.install(&home().join("templates"))?;
                        Ok(Update::Saved(style.into(), position))
                    },
                    w,
                    cx,
                );
            }
            Action::Apply { whole } => {
                let (_, style) = self.templates.current()?;
                if self.page == "Edit" && self.editor.changed(self.show(), cx) {
                    self.execute(Apply, w, cx)?;
                }
                let show = style.apply(self.show(), (!whole).then_some(self.cue().id.as_str()))?;
                self.checkpoint();
                self.selection.project.shows[self.selection.show] = Arc::new(show);
                self.changed(w, cx);
                self.status = format!(
                    "Applied {} to {}",
                    style.name(),
                    if whole { "show" } else { "slide" }
                );
            }
            Action::Import => {
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Import FreeShow template".into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    let response = prompt.await;
                    let _ = this.update_in(cx, |desk, w, cx| {
                        match response {
                            Ok(Ok(Some(files))) => {
                                if let Some(path) = files.first().cloned() {
                                    desk.template_worker(
                                        move || {
                                            Ok(Update::Saved(
                                                Style::import(&home().join("templates"), &path)?
                                                    .into(),
                                                None,
                                            ))
                                        },
                                        w,
                                        cx,
                                    );
                                }
                            }
                            Ok(Err(e)) => desk.status = e.to_string(),
                            _ => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::Export { packed } => {
                let (_, style) = self.templates.current()?;
                let safe = style
                    .name()
                    .replace(['/', '\\', ':', '?', '<', '>', '|', '*', '"'], "_");
                let prompt = cx.prompt_for_new_path(
                    &dirs::document_dir().unwrap_or_else(home),
                    Some(&format!("{safe}.fstemplate")),
                );
                cx.spawn_in(w, async move |this, cx| {
                    let response = prompt.await;
                    let _ = this.update_in(cx, |desk, w, cx| {
                        match response {
                            Ok(Ok(Some(mut path))) => {
                                if path.extension().is_none() {
                                    path.set_extension("fstemplate");
                                }
                                desk.template_worker(
                                    move || {
                                        style.export(&path, packed)?;
                                        Ok(Update::Exported(path))
                                    },
                                    w,
                                    cx,
                                );
                            }
                            Ok(Err(e)) => desk.status = e.to_string(),
                            _ => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        Ok(())
    }

    pub(super) fn template_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        let action =
            |symbol: &str, label: &'static str, a| button(cx, symbol, label, Cmd::StyleTemplate(a));
        let mut head = row().gap_1().flex_none();
        if self.templates.busy {
            head = head.child("Working on templates…");
        } else if let Some(name) = &self.templates.name {
            head = head
                .child(div().w(px(175.)).child(Input::new(name)))
                .child(action("save", "Save slide style", Action::Save))
                .child(action("import", "Import", Action::Import));
            if self.templates.selected.is_some() {
                head = head
                    .child(action("edit", "Rename", Action::Rename))
                    .child(action(
                        "templates",
                        "Apply to slide",
                        Action::Apply { whole: false },
                    ))
                    .child(action(
                        "templates",
                        "Apply to show",
                        Action::Apply { whole: true },
                    ))
                    .child(action("export", "Export", Action::Export { packed: false }))
                    .child(action(
                        "export",
                        "Pack with media",
                        Action::Export { packed: true },
                    ));
            }
        }
        let mut body = row().flex_wrap().gap_2();
        for (i, card) in self.templates.cards.iter().enumerate() {
            let (fg, bold, italic) = card.preview;
            body = body.child(
                col()
                    .id(("style-template", i))
                    .w(px(142.))
                    .gap_1()
                    .flex_none()
                    .cursor_pointer()
                    .child(
                        row()
                            .justify_center()
                            .w_full()
                            .h(px(54.))
                            .text_size(px(26.))
                            .text_color(rgb(fg))
                            .bg(rgb(color(card.style.color(), 0x303649)))
                            .border_2()
                            .border_color(rgb(if self.templates.selected == Some(i) {
                                0xf0008c
                            } else {
                                0x171724
                            }))
                            .when(bold, |d| d.font_weight(FontWeight::BOLD))
                            .when(italic, |d| d.italic())
                            .child("Aa"),
                    )
                    .child(div().truncate().child(card.style.name().to_owned()))
                    .on_click(cx.listener(move |d, _, w, cx| {
                        d.handle(Cmd::StyleTemplate(Action::Select(i)), w, cx)
                    })),
            );
        }
        if self.templates.cards.is_empty() {
            body=body.child("Enter a name to save the current slide’s formatting, or import a .fstemplate file.");
        }
        let backgrounds = row().gap_1().flex_wrap().child("Show background").children(
            [
                ("Night", "night"),
                ("Black", "#000000"),
                ("Violet", "#402852"),
                ("Indigo", "#1e2650"),
                ("Pine", "#184643"),
                ("Wine", "#622441"),
            ]
            .map(|(n, b)| button(cx, "", n, Template(b)).bg(rgb(color(b, 0x111728)))),
        );
        (
            head,
            col().gap_1().flex_none().child(body).child(backgrounds),
        )
    }
}
