use super::*;
use crate::{Cmd, Input, Screen, col, row, styles::Renderer, theme::chrome, ui::button};
use Action as A;
use gpui::{Div, SharedString, Stateful, div, px};

fn press(
    cx: &Context<Desk>,
    label: impl crate::locale::ButtonLabel,
    a: A,
    on: bool,
) -> Stateful<Div> {
    button(cx, "", label, Cmd::Scene(a))
        .rounded_sm()
        .bg(chrome(if on { 0x505974 } else { 0x303746 }))
        .when(on, |b| b.text_color(chrome(0xffb3dc)))
}
fn band() -> Div {
    row().flex_none().flex_wrap().gap_1()
}
fn tag(label: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .text_color(chrome(0xff7abb))
        .child(label.into())
}
fn name(label: impl Into<SharedString>) -> Div {
    div().min_w_0().flex_1().truncate().child(label.into())
}
impl Desk {
    fn scene_image(
        &self,
        scene: &Screen,
        i: usize,
        style: Option<Style>,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let size = self.output_size(i, cx);
        let style = style.unwrap_or_else(|| self.displays.style(i).unwrap_or_default());
        Renderer::new(style).view(
            scene,
            size,
            (width / size[0]).min(width * 0.7 / size[1]),
            &self.fonts,
        )
    }
    pub(crate) fn scene_monitor(&self, side: f32, cx: &Context<Self>) -> Div {
        let bus = &self.screen.scenes;
        if let Some(t) = bus.get(0) {
            return self.scene_image(&self.scene_for(0), 0, t.style.clone(), side, cx);
        }
        self.screen.frame(side, &self.fonts)
    }
    pub(crate) fn scenes_panel(&self, main: Div, width: f32, cx: &Context<Self>) -> Div {
        let Some(s) = &self.scenes else { return main };
        let bus = &self.screen.scenes;
        let head = band()
            .child(button(cx, "back", "Show", Cmd::Page("Show")))
            .child(tag("Scenes"))
            .child(press(cx, "New", A::New, false))
            .child(press(cx, "Import…", A::Import, false))
            .child(press(cx, "Export…", A::Export, false));
        let main = main.p_2().gap_2().child(head);
        if let Some(error) = &s.error {
            return main.child(error.clone());
        }
        let left = (width * 0.30).clamp(122., 208.);
        let room = (width - left - 52.).clamp(130., 400.);
        let mut list = col()
            .flex_none()
            .w(px(left))
            .gap_1()
            .child(Input::new(&s.search));
        let query = value(&s.search, cx).trim().to_lowercase();
        let mut entries = s
            .book
            .scenes
            .iter()
            .filter(|(_, v)| v.label().to_lowercase().contains(&query))
            .collect::<Vec<_>>();
        entries.sort_by_cached_key(|(_, v)| v.label().to_lowercase());
        let count = entries.len();
        let page = s.page.min(count.saturating_sub(1) / 32);
        if count > 32 {
            list = list.child(
                band()
                    .child(press(cx, "‹", A::Page(page.saturating_sub(1)), false))
                    .child(format!("{}/{}", page + 1, count.div_ceil(32)))
                    .child(press(cx, "›", A::Page(page + 1), false)),
            );
        }
        if count == 0 {
            list = list.child(if query.is_empty() {
                "No scenes"
            } else {
                "No matches"
            })
        }
        for (key, v) in entries.into_iter().skip(page * 32).take(32) {
            let current = s.draft.as_ref().is_some_and(|d| d.key == *key);
            let label = if bus.contains(key) {
                format!("● {}", v.label())
            } else {
                v.label().to_owned()
            };
            list = list.child(
                press(cx, label, A::Cue(key.clone()), current)
                    .justify_start()
                    .w_full(),
            );
        }
        let mut pane = col().gap_2().flex_1().min_w_0();
        for (i, label, _) in self.displays.scene_targets() {
            if let Some(t) = bus.get(i) {
                pane = pane.child(
                    band()
                        .child(name(format!("● {label} · {}", t.name)))
                        .child(press(cx, "Clear", A::Clear(Some(i)), false)),
                );
            }
        }
        if let Some(d) = &s.draft {
            pane = pane.child(Input::new(&d.name));
            let dirty = s.dirty(cx);
            if s.confirm {
                pane = pane.child(
                    band()
                        .child("Delete this scene?")
                        .child(press(cx, "Delete", A::Delete(true), true))
                        .child(press(cx, "Cancel", A::Cue(d.key.clone()), false)),
                );
            } else {
                pane = pane.child(
                    band()
                        .child(press(
                            cx,
                            if dirty { "Save *" } else { "Save" },
                            A::Save,
                            dirty,
                        ))
                        .when(!dirty, |r| {
                            r.child(press(cx, "Take", A::Take, true))
                                .child(press(cx, "Duplicate", A::Duplicate, false))
                                .child(press(cx, "Delete", A::Delete(false), false))
                        })
                        .child(press(
                            cx,
                            if dirty { "Discard" } else { "Close" },
                            A::Discard,
                            false,
                        )),
                );
            }
            let c = &d.scene.content;
            match d.preview(&s.book) {
                Err(e) => pane = pane.child(e.to_string()),
                Ok(t) => {
                    let targets = d.targets(self);
                    let first = targets
                        .as_ref()
                        .ok()
                        .and_then(|ids| ids.first())
                        .copied()
                        .unwrap_or(0);
                    let scene = self.displays.scene_mask(first, &t.compose(self));
                    pane = pane
                        .child(tag(if first == 0 {
                            "Preview • Audience".into()
                        } else {
                            format!("Preview • Audience {first}")
                        }))
                        .child(self.scene_image(&scene, first, t.style.clone(), room, cx));
                    if let Err(e) = t.ready(self).and(targets.map(|_| ())) {
                        pane = pane.child(e.to_string());
                    }
                }
            }
            if d.scene.action.as_deref().is_some_and(|a| !a.is_empty()) {
                pane = pane.child("Imported action retained but disabled.");
            }
            pane = pane.child(tag("Output style")).child(
                band()
                    .child(press(
                        cx,
                        "Scene only",
                        A::Program(false),
                        c.style.is_empty(),
                    ))
                    .child(press(
                        cx,
                        "Include program",
                        A::Program(true),
                        matches!(c.style.as_str(), PROGRAM | "default"),
                    )),
            );
            if c.style == SNAPSHOT {
                pane = pane.child("Using a saved copy of the display style.");
            } else if !matches!(c.style.as_str(), "" | PROGRAM | "default") {
                pane=pane.child("Imported style • Check layer visibility, fit and size. External templates and effects are inactive.");
            }
            let mut capture = band();
            let mut outputs = band().child(press(cx, "All", A::All, d.scene.bindings.is_empty()));
            for (i, label, key) in self.displays.scene_targets() {
                let selected = key.is_some_and(|k| d.scene.bindings.iter().any(|b| b == k));
                capture =
                    capture.child(press(cx, format!("Copy {label} style"), A::Style(i), false));
                outputs = outputs.child(press(cx, label, A::Bind(i), selected));
            }
            pane = pane
                .child(capture)
                .child(tag("Media input"))
                .child(
                    band()
                        .child(press(cx, "None", A::Media(false), c.media.is_null()))
                        .child(press(
                            cx,
                            "On-air input",
                            A::Media(true),
                            c.media["id"] == FEED,
                        ))
                        .child(button(cx, "display", "Camera", Cmd::Page("Camera"))),
                )
                .child(tag("Audience outputs"))
                .child(outputs)
                .child(tag("Overlays • front to back"));
            for (i, key) in c.overlays.iter().enumerate().rev() {
                let hidden = c.hidden_overlays.contains(key);
                let label = d
                    .cards
                    .get(key)
                    .map_or_else(|| format!("Missing • {key}"), |card| card.name().to_owned());
                pane = pane.child(
                    col()
                        .flex_none()
                        .p_1()
                        .bg(chrome(0x242832))
                        .child(div().truncate().child(label))
                        .child(
                            band()
                                .child(press(
                                    cx,
                                    if hidden { "Show" } else { "Hide" },
                                    A::Layer(i, 0),
                                    hidden,
                                ))
                                .when(i + 1 < c.overlays.len(), |b| {
                                    b.child(button(cx, "up", "", Cmd::Scene(A::Layer(i, 1))))
                                })
                                .when(i > 0, |b| {
                                    b.child(button(cx, "down", "", Cmd::Scene(A::Layer(i, -1))))
                                })
                                .child(button(cx, "remove", "", Cmd::Scene(A::Remove(i)))),
                        ),
                );
            }
            pane = pane.child(tag("Add from project"));
            let cards = &self.project().overlays;
            let offset = s.offset.min(cards.len().saturating_sub(1) / 16);
            if cards.len() > 16 {
                pane = pane.child(
                    band()
                        .child(press(
                            cx,
                            "Previous",
                            A::Overlays(offset.saturating_sub(1)),
                            false,
                        ))
                        .child(press(cx, "Next", A::Overlays(offset + 1), false)),
                );
            }
            if cards.is_empty() {
                pane = pane.child("Create project overlays in the Overlays drawer.");
            }
            for (i, card) in cards.iter().enumerate().skip(offset * 16).take(16) {
                pane = pane.child(
                    press(cx, format!("+   {}", card.name()), A::Add(i), false)
                        .justify_start()
                        .w_full(),
                );
            }
        } else {
            pane=pane.child(tag("Cue a scene"))
                .child("Select a scene to preview it. Save changes, then choose Take to send it to the selected audience outputs.")
                .child("Import a scene library or Config/settings_synced.json and its adjacent overlays.json. Imported inputs must be remapped.");
        }
        main.child(
            row()
                .items_start()
                .min_h_0()
                .flex_1()
                .gap_2()
                .id("scene-editor")
                .overflow_y_scroll()
                .child(list)
                .child(pane),
        )
    }
}
