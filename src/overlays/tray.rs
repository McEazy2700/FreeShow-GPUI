use super::{Arc, Card, MAX_DURATION, MAX_ITEMS, V, id, json, string, text_item};
use crate::{
    Cmd, Context, Desk, Field, Input, Layer, Window, col, field, home, row, ui::button, value,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Div, Subscription, div, prelude::*, px, rgb};

#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    Page(usize),
    Capture,
    Edit(usize),
    Duplicate(usize),
    Link(usize),
    Export(usize, bool),
    ClearAll,
    Save,
    Cancel,
    Delete,
    Under,
    Lock,
    Previous,
    Next,
    Append,
    Remove,
    Raise,
    Lower,
    Position(&'static str),
    Size(i32),
    Bold,
    Italic,
    Align(&'static str),
    Color(u32),
}

fn put_css(style: &mut V, key: &str, value: &str) {
    let mut next = format!("{key}:{value};");
    for part in string(style).split(';').filter(|s| !s.trim().is_empty()) {
        if !part.split_once(':').is_some_and(|(k, _)| k.trim() == key) {
            next.push_str(part);
            next.push(';');
        }
    }
    *style = json!(next);
}

fn apply_item(item: &mut V, body: &str, action: Action) -> Result<()> {
    ensure!(body.len() <= 65536, "Overlay text exceeds 64 KiB");
    let mut layer = Layer::read(0, item);
    if item["locked"] == true {
        ensure!(
            body == layer.text
                && !matches!(
                    action,
                    Action::Position(_)
                        | Action::Size(_)
                        | Action::Bold
                        | Action::Italic
                        | Action::Align(_)
                        | Action::Color(_)
                        | Action::Remove
                        | Action::Raise
                        | Action::Lower
                ),
            "This item is locked"
        );
        return Ok(());
    }
    if let Action::Position(position) = action {
        let y = match position {
            "Top" => 40.,
            "Center" => (1080. - layer.bounds[3]) / 2.,
            _ => 1040. - layer.bounds[3],
        };
        put_css(&mut item["style"], "top", &format!("{}px", y.max(0.)));
    }
    if !layer.editable {
        return Ok(());
    }
    layer.text = body.to_owned();
    match action {
        Action::Size(delta) => layer.size = (layer.size + delta as f32).clamp(12., 400.),
        Action::Bold => layer.bold = !layer.bold,
        Action::Italic => layer.italic = !layer.italic,
        Action::Align(h) => layer.align = h.into(),
        Action::Color(c) => layer.fg = c,
        _ => {}
    }
    // Use the source bounds after a position change so formatting cannot
    // reapply the previous top coordinate.
    if matches!(action, Action::Position(_)) {
        layer.bounds = Layer::read(0, item).bounds;
    }
    crate::formatting::update(item, &layer, true);
    Ok(())
}
pub(super) fn change(
    card: &Card,
    index: usize,
    body: &str,
    action: Action,
) -> Result<(Card, usize)> {
    let mut doc = (*card.document).clone();
    let overlay = &mut doc["overlay"];
    let items = overlay["items"].as_array_mut().unwrap();
    let mut current = index;
    if let Some(item) = items.get_mut(index) {
        apply_item(item, body, action)?;
    }
    match action {
        Action::Next => current = (index + 1) % items.len().max(1),
        Action::Previous => {
            current = if index == 0 {
                items.len().saturating_sub(1)
            } else {
                index - 1
            }
        }
        Action::Append => {
            ensure!(items.len() < MAX_ITEMS, "Too many overlay items");
            current = items.len();
            items.push(text_item("New text"));
        }
        Action::Remove => {
            ensure!(items.len() > 1, "Keep at least one overlay item");
            items.remove(index);
            current = index.min(items.len() - 1);
        }
        Action::Raise if index + 1 < items.len() => {
            items.swap(index, index + 1);
            current = index + 1;
        }
        Action::Lower if index > 0 => {
            items.swap(index, index - 1);
            current = index - 1;
        }
        Action::Under => overlay["placeUnderSlide"] = json!(!card.under()),
        Action::Lock => overlay["locked"] = json!(!card.locked()),
        _ => {}
    }
    Ok((Card::read(card.key.clone(), doc)?, current))
}

pub(super) fn save_editor(card: &Card, name: &str, duration: &str) -> Result<Card> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.len() <= 1024,
        "Enter an overlay name up to 1 KiB"
    );
    let mut doc = (*card.document).clone();
    let v = &mut doc["overlay"];
    let seconds = duration
        .trim()
        .parse::<f64>()
        .context("Use a duration in seconds, or 0 to keep on screen")?;
    ensure!(
        (0.0..=MAX_DURATION).contains(&seconds),
        "Use 0 to 86400 seconds"
    );
    if seconds > 0. {
        if v["displayDuration"].as_f64() != Some(seconds) {
            v["displayDuration"] = json!(seconds);
        }
    } else {
        v.as_object_mut().unwrap().remove("displayDuration");
    }
    v["name"] = json!(name);
    v["modified"] = json!(chrono::Utc::now().timestamp_millis());
    Card::read(card.key.clone(), doc)
}

fn text_field(item: &V, w: &mut Window, cx: &mut Context<Desk>) -> (Field, Subscription) {
    let text = if item["lines"].is_array() {
        Layer::read(0, item).text
    } else {
        String::new()
    };
    let input = field(&text, "Overlay text", 2, w, cx);
    let listener = cx.subscribe(&input, |_, _, _: &gpui_component::input::InputEvent, cx| {
        cx.notify()
    });
    (input, listener)
}

pub(crate) struct Editor {
    original: Arc<V>,
    card: Card,
    name: Field,
    pub(super) duration: Field,
    pub(super) text: Field,
    item: usize,
    _listener: Subscription,
}
impl Editor {
    fn new(card: Card, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let (text, listener) = text_field(&card.source()["items"][0], w, cx);
        let name = field(card.name(), "Name", 1, w, cx);
        let duration = field(
            &card
                .duration()
                .unwrap_or_default()
                .as_secs_f64()
                .to_string(),
            "Seconds",
            1,
            w,
            cx,
        );
        Self {
            original: card.document.clone(),
            card,
            name,
            duration,
            text,
            item: 0,
            _listener: listener,
        }
    }
    fn edit(&mut self, action: Action, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        let (next, current) = change(&self.card, self.item, &value(&self.text, cx), action)?;
        if current != self.item || matches!(action, Action::Remove | Action::Append) {
            (self.text, self._listener) = text_field(&next.source()["items"][current], w, cx);
        }
        self.item = current;
        self.card = next;
        Ok(())
    }
    fn preview(&self, desk: &Desk, cx: &Context<Desk>) -> Div {
        let mut cue = (*self.card.cue).clone();
        let text = value(&self.text, cx);
        if let Some((index, layer)) = cue
            .layers
            .iter()
            .enumerate()
            .find(|(_, l)| l.item == self.item && l.editable)
            && layer.text != text
        {
            let mut item = self.card.source()["items"][self.item].clone();
            if apply_item(&mut item, &text, Action::Save).is_ok() {
                Arc::make_mut(&mut cue.layers)[index] = Layer::read(self.item, &item);
            }
        }
        crate::screen::slide(Some(&cue), 168., false, false, &desk.fonts)
    }
}

pub(super) fn link(show: &mut crate::Show, n: usize, key: &str) -> Result<bool> {
    let cue = show.cues.get(n).context("Missing slide")?.clone();
    let parent = string(&show.data["layouts"][show.layout()]["slides"][cue.index]["id"]);
    ensure!(
        show.data["locked"] != true
            && show.data["slides"][&cue.id]["locked"] != true
            && show.data["slides"][parent]["locked"] != true,
        "This slide is locked"
    );
    let entry = &mut show.order()[cue.index];
    let opts = if cue.child {
        &mut entry["children"][&cue.id]
    } else {
        entry
    };
    ensure!(opts.is_null() || opts.is_object(), "Invalid slide options");
    if opts["overlays"].is_null() {
        opts["overlays"] = json!([]);
    }
    let keys = opts["overlays"]
        .as_array_mut()
        .context("Invalid overlay list")?;
    let linked = !keys.iter().any(|k| k == key);
    if linked {
        ensure!(keys.len() < 64, "Up to 64 overlays per slide");
        keys.push(json!(key));
    } else {
        keys.retain(|k| k != key);
    }
    show.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    show.compile()?;
    Ok(linked)
}

impl Desk {
    fn overlay_card(&self, i: usize) -> Result<Card> {
        self.project()
            .overlays
            .get(i)
            .cloned()
            .context("Missing overlay")
    }
    pub(crate) fn overlay_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match action {
            Action::Page(n) => {
                self.overlay_page = n;
                return Ok(());
            }
            Action::ClearAll => {
                ensure!(!self.locked, "Unlock output first");
                self.screen.clear_overlays(true);
                return Ok(());
            }
            Action::Edit(i) => {
                self.overlay_editor = Some(Editor::new(self.overlay_card(i)?, w, cx));
                return Ok(());
            }
            Action::Cancel => {
                self.overlay_editor = None;
                return Ok(());
            }
            Action::Export(i, packed) => {
                self.export_overlay(self.overlay_card(i)?, packed, w, cx);
                return Ok(());
            }
            Action::Capture | Action::Duplicate(_) => {
                let card = if let Action::Duplicate(i) = action {
                    let old = self.overlay_card(i)?;
                    let mut doc = (*old.document).clone();
                    doc["overlay"]["name"] = json!(format!("{} copy", old.name()));
                    Card::read(id(), doc)?
                } else {
                    Card::capture(self.show(), self.cue())?
                };
                self.checkpoint();
                self.overlay_page = page_for(self.selection.project.overlays.len());
                self.selection.project.overlays.push(card.clone());
                self.overlay_editor = Some(Editor::new(card, w, cx));
            }
            Action::Link(i) => {
                let card = self.overlay_card(i)?;
                let mut show = self.show().clone();
                let linked = link(&mut show, self.selection.cue, &card.key)?;
                self.checkpoint();
                self.selection.project.shows[self.selection.show] = Arc::new(show);
                self.status = if linked {
                    "Overlay will appear when taking this slide"
                } else {
                    "Removed overlay from this slide"
                }
                .into();
            }
            Action::Save | Action::Delete => {
                let editor = self.overlay_editor.as_ref().context("Select an overlay")?;
                let i = self
                    .project()
                    .overlays
                    .iter()
                    .position(|card| {
                        card.key == editor.card.key && Arc::ptr_eq(&card.document, &editor.original)
                    })
                    .context("The overlay changed. Cancel and reopen it before saving")?;
                if matches!(action, Action::Delete) {
                    ensure!(
                        !self.screen.overlay_layers.contains(&editor.card.key),
                        "Clear this overlay before deleting it"
                    );
                    ensure!(
                        !self.project().referenced(&editor.card.key),
                        "Unlink this overlay from the project first"
                    );
                    self.checkpoint();
                    self.selection.project.overlays.remove(i);
                } else {
                    let (card, _) = change(
                        &editor.card,
                        editor.item,
                        &value(&editor.text, cx),
                        Action::Save,
                    )?;
                    let card = save_editor(
                        &card,
                        &value(&editor.name, cx),
                        &value(&editor.duration, cx),
                    )?;
                    self.checkpoint();
                    if self.screen.overlay_layers.contains(&card.key) {
                        self.status =
                            "Saved. Toggle the live overlay off and on to show changes".into();
                    }
                    self.selection.project.overlays[i] = card;
                }
                self.overlay_editor = None;
            }
            _ => {
                return self
                    .overlay_editor
                    .as_mut()
                    .context("Select an overlay")?
                    .edit(action, w, cx);
            }
        }
        self.changed(w, cx);
        Ok(())
    }
    fn export_overlay(&mut self, card: Card, packed: bool, w: &mut Window, cx: &mut Context<Self>) {
        let safe = card
            .name()
            .chars()
            .take(96)
            .map(|c| {
                if c.is_control() || "/\\:?<>|*\"".contains(c) {
                    '_'
                } else {
                    c
                }
            })
            .collect::<String>();
        let prompt = cx.prompt_for_new_path(
            &dirs::document_dir().unwrap_or_else(home),
            Some(&format!("{safe}.fsoverlay")),
        );
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let message = match prompt.await {
                Ok(Ok(Some(mut path))) => {
                    if path.extension().is_none() {
                        path.set_extension("fsoverlay");
                    }
                    let result = executor
                        .spawn(async move { card.export(&path, packed).map(|_| path) })
                        .await;
                    match result {
                        Ok(path) => format!("Exported {}", path.display()),
                        Err(e) => format!("Overlay • {e:#}"),
                    }
                }
                Ok(Err(e)) => e.to_string(),
                _ => return,
            };
            let _ = this.update_in(cx, |d, _, cx| {
                d.status = message;
                cx.notify();
            });
        })
        .detach();
    }
}

const PINK: u32 = 0xf0008c;
const PANEL: u32 = 0x191923;
const PAGE: usize = 12;
pub(crate) fn page_for(index: usize) -> usize {
    index / PAGE
}
impl Desk {
    pub(crate) fn overlay_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        let cmd =
            |icon: &str, text: &'static str, a| button(cx, icon, text, Cmd::OverlayTool(a)).px_1();
        let mut head = row().gap_1().flex_none();
        if let Some(e) = &self.overlay_editor {
            let card = &e.card;
            head = head
                .child(cmd("back", "Cancel", Action::Cancel))
                .child(div().w(px(174.)).child(Input::new(&e.name)))
                .child(cmd("save", "Save", Action::Save).bg(crate::theme::chrome(PANEL)))
                .child("Seconds")
                .child(div().w(px(68.)).child(Input::new(&e.duration)))
                .child(
                    cmd("overlays", "Under slide", Action::Under)
                        .when(card.under(), |v| v.bg(crate::theme::chrome(PANEL))),
                )
                .child(
                    cmd(
                        if card.locked() { "locked" } else { "unlocked" },
                        "Keep on clear",
                        Action::Lock,
                    )
                    .when(card.locked(), |v| v.bg(crate::theme::chrome(PANEL))),
                )
                .child(cmd("delete", "Delete overlay", Action::Delete));
            let list = card.source()["items"].as_array().unwrap();
            let selected = list.get(e.item);
            let editable = selected.is_some_and(|v| v["lines"].is_array() && v["locked"] != true);
            let mut controls = row()
                .gap_1()
                .flex_wrap()
                .child(cmd("previous", "", Action::Previous))
                .child(format!(
                    "Item {} of {}",
                    (e.item + 1).min(list.len()),
                    list.len()
                ))
                .child(cmd("next", "", Action::Next))
                .child(cmd("add", "Text", Action::Append))
                .when(list.len() > 1, |v| {
                    v.child(cmd("up", "Front", Action::Raise))
                        .child(cmd("down", "Back", Action::Lower))
                        .child(cmd("delete", "Item", Action::Remove))
                });
            if editable {
                controls = controls
                    .child(cmd("bold", "", Action::Bold))
                    .child(cmd("italic", "", Action::Italic))
                    .child(cmd("remove", "", Action::Size(-4)))
                    .child(cmd("add", "", Action::Size(4)));
            }
            let mut line = row()
                .gap_1()
                .flex_wrap()
                .children(["Top", "Center", "Bottom"].map(|p| cmd("", p, Action::Position(p))));
            if editable {
                line = line
                    .children(
                        [
                            ("alignLeft", "left"),
                            ("alignCenter", "center"),
                            ("alignRight", "right"),
                        ]
                        .map(|(icon, a)| cmd(icon, "", Action::Align(a))),
                    )
                    .children(
                        [
                            0xffffff, 0xffcf51, 0xff426d, 0x9e7bff, 0x63bbff, 0x4de6b3, 0x090918,
                        ]
                        .map(|c| cmd("", "", Action::Color(c)).bg(rgb(c)).size(px(22.))),
                    );
            }
            let body = row()
                .flex_wrap()
                .gap_2()
                .flex_none()
                .child(e.preview(self, cx))
                .child(
                    col()
                        .w(px(245.))
                        .gap_1()
                        .child(if editable {
                            div().child(Input::new(&e.text).h(px(64.)))
                        } else {
                            div().child(if selected.is_some_and(|v| v["locked"] == true) {
                                "Locked item"
                            } else {
                                "Select a text item to change its wording"
                            })
                        })
                        .child("Set seconds to 0 to keep on screen"),
                )
                .child(col().flex_1().gap_1().child(controls).child(line));
            return (head, body);
        }
        let cards = &self.project().overlays;
        let pages = cards.len().div_ceil(PAGE).max(1);
        let page = self.overlay_page.min(pages - 1);
        head = head
            .child(div().w(px(195.)).child(Input::new(&self.overlay)))
            .child(button(cx, "add", "Message", Cmd::AddOverlay))
            .child(cmd("save", "Capture slide", Action::Capture))
            .child(button(cx, "import", "Import", Cmd::Open("Overlays")))
            .child(button(cx, "close", "Clear", Cmd::Clear("Overlays")))
            .when(!self.screen.overlay_layers.empty(), |v| {
                v.child(cmd("clear", "Clear all overlays", Action::ClearAll))
            })
            .when(pages > 1, |v| {
                v.child(cmd("previous", "", Action::Page(page.saturating_sub(1))))
                    .child(format!("{} / {pages}", page + 1))
                    .child(cmd("next", "", Action::Page((page + 1).min(pages - 1))))
            });
        if cards.is_empty() {
            return (
                head,
                div().child(
                    "Add a message, capture the current slide, or import a FreeShow overlay.",
                ),
            );
        }
        let ids = &self.show().options(self.cue())["overlays"];
        let body = row().flex_wrap().gap_2().flex_none().children(
            cards
                .iter()
                .enumerate()
                .skip(page * PAGE)
                .take(PAGE)
                .map(|(i, card)| {
                    let live = self.screen.overlay_layers.contains(&card.key);
                    let linked = ids
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(&card.key)));
                    let label = if card.unsupported > 0 {
                        format!("Review • {}", card.name())
                    } else {
                        card.name().to_owned()
                    };
                    let mut info = String::new();
                    if card.under() {
                        info.push_str("Under ");
                    }
                    if let Some(duration) = card.duration() {
                        info.push_str(&format!("{}s ", duration.as_secs_f64()));
                    }
                    if card.locked() {
                        info.push_str("Pinned");
                    }
                    col()
                        .flex_none()
                        .bg(crate::theme::chrome(PANEL))
                        .border_1()
                        .border_color(crate::theme::chrome(if live { PINK } else { 0x383d49 }))
                        .child(
                            row()
                                .child(
                                    div()
                                        .id(("overlay-thumb", i))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |d, _, win, cx| {
                                            d.handle(Cmd::Overlay(i), win, cx)
                                        }))
                                        .child(crate::screen::slide(
                                            Some(&card.cue),
                                            112.,
                                            false,
                                            false,
                                            &self.fonts,
                                        )),
                                )
                                .child(
                                    col()
                                        .child(
                                            button(
                                                cx,
                                                if live { "close" } else { "play" },
                                                label,
                                                Cmd::Overlay(i),
                                            )
                                            .w(px(151.))
                                            .when(live, |v| v.bg(rgb(0x752737))),
                                        )
                                        .child(
                                            row()
                                                .child(cmd("edit", "", Action::Edit(i)))
                                                .child(cmd("duplicate", "", Action::Duplicate(i)))
                                                .child(
                                                    cmd(
                                                        "overlays",
                                                        if linked { "Unlink" } else { "Link" },
                                                        Action::Link(i),
                                                    )
                                                    .when(linked, |v| {
                                                        v.bg(crate::theme::chrome(0x535773))
                                                    }),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            row()
                                .gap_1()
                                .child(cmd("export", "Export", Action::Export(i, false)))
                                .child(cmd("export", "With media", Action::Export(i, true)))
                                .child(div().max_w(px(85.)).truncate().child(info)),
                        )
                }),
        );
        (head, body)
    }
}
