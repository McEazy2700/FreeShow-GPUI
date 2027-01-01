use super::*;
const ACTIVE: u32 = 0xb90972;
pub(super) fn line() -> Div {
    row().flex_wrap().gap_1().flex_none()
}
pub(super) fn button(cx: &Context<Desk>, text: &'static str, cmd: Button) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("playlist-{cmd:?}")))
        .flex_none()
        .h(px(28.))
        .px_2()
        .rounded_sm()
        .bg(crate::theme::chrome(0x353b4a))
        .cursor_pointer()
        .hover(|s| s.bg(crate::theme::chrome(0x545b6b)))
        .child(crate::locale::tr(text))
        .on_click(cx.listener(move |d, _, w, cx| {
            d.status.clear();
            w.focus(&d.focus);
            if let Err(e) = d.playlist_action(cmd, w, cx) {
                d.status = e.to_string();
            }
            cx.notify();
        }))
}
pub(super) fn note(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div().text_color(crate::theme::chrome(0xc3c5d2)).child(text)
}
fn fill(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div().min_w_0().flex_1().truncate().child(text)
}
fn entry(f: &Field, width: f32) -> Div {
    div().w(px(width)).child(Input::new(f))
}
fn clock(ms: u64) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}
impl Desk {
    pub(crate) fn playlists_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let a = &self.audio;
        let current = a.current();
        let mut page = col()
            .id("audio-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_2()
            .text_sm()
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(crate::theme::chrome(0xff58b3))
                            .child("Audio playlists"),
                    )
                    .child(ui::button(cx, "audio", "Streams", Page("Streams")))
                    .child(fill(if a.lists.len() == 1 {
                        "1 playlist".into()
                    } else {
                        format!("{} playlists", a.lists.len())
                    }))
                    .when(a.browser.is_none() && a.load_error.is_none(), |line| {
                        line.child(button(cx, "Browse", Button::Browse(browse::Action::Open)))
                            .child(button(cx, "New", Button::New))
                            .child(button(
                                cx,
                                if a.confirm {
                                    "Confirm deletion"
                                } else {
                                    "Delete"
                                },
                                Button::Delete,
                            ))
                    })
                    .when(a.browser.is_some(), |line| {
                        line.child(button(
                            cx,
                            "Close browser",
                            Button::Browse(browse::Action::Close),
                        ))
                    }),
            );
        if let Some(error) = &a.load_error {
            return main
                .child(page.child(note(format!("Cannot open audioPlaylists.json • {error}"))));
        }
        for (n, name) in ["A", "B"].into_iter().enumerate() {
            let control = |caption, cmd| button(cx, caption, Button::Deck(n, cmd));
            let mut strip = col()
                .flex_none()
                .bg(crate::theme::chrome(0x252a35))
                .p_2()
                .gap_1();
            let target = button(
                cx,
                if n == 0 { "Deck A" } else { "Deck B" },
                Button::Target(n),
            )
            .when(a.target == n, |d| {
                d.bg(crate::theme::chrome(ACTIVE))
                    .text_color(crate::theme::accent_text())
            });
            if let Some(deck) = &self.player.1.decks[n] {
                let (pos, end) = deck.position();
                strip = strip
                    .child(
                        row()
                            .gap_2()
                            .child(target)
                            .child(fill(format!(
                                "{} • {}",
                                deck.list.name,
                                deck.list.title(deck.index())
                            )))
                            .child(note(format!(
                                "{} / {}",
                                clock(pos),
                                end.map(clock).unwrap_or_else(|| "—".into())
                            ))),
                    )
                    .child(
                        line()
                            .child(control("‹", Transport::Previous))
                            .child(control(
                                if deck.paused { "Resume" } else { "Pause" },
                                Transport::Pause,
                            ))
                            .child(control("›", Transport::Next))
                            .child(control("−5s", Transport::Seek(-5000)))
                            .child(control("+5s", Transport::Seek(5000)))
                            .child(control("−", Transport::Volume(-5)))
                            .child(note(format!("{}%", deck.volume())))
                            .child(control("+", Transport::Volume(5)))
                            .child(control(
                                if deck.muted { "Unmute" } else { "Mute" },
                                Transport::Mute,
                            ))
                            .child(control("Fade", Transport::Fade))
                            .child(control("Stop", Transport::Stop)),
                    );
            } else {
                strip = strip.child(
                    row()
                        .gap_2()
                        .child(target)
                        .child(note(format!("{} is idle", name))),
                );
            }
            page = page.child(strip);
        }
        if let Some(b) = &a.browser {
            return main.child(page.child(b.view(a, cx)));
        }
        page = page
            .child(
                row()
                    .gap_1()
                    .child(button(cx, "‹", Button::Switch(-1)))
                    .child(div().min_w_0().flex_1().child(Input::new(&a.name)))
                    .child(button(cx, "›", Button::Switch(1)))
                    .child(
                        button(
                            cx,
                            if a.target == 0 {
                                "Play on A"
                            } else {
                                "Play on B"
                            },
                            Button::Play(None),
                        )
                        .bg(crate::theme::chrome(ACTIVE))
                        .text_color(crate::theme::accent_text()),
                    ),
            )
            .child(
                line()
                    .child(note("Volume %"))
                    .child(entry(&a.volume, 61.))
                    .child(note("Crossfade s"))
                    .child(entry(&a.cross, 64.))
                    .child(button(cx, "Save", Button::Save))
                    .child(button(cx, "Loop", Button::Loop).when(current.looping, |d| {
                        d.bg(crate::theme::chrome(ACTIVE))
                            .text_color(crate::theme::accent_text())
                    }))
                    .child(
                        button(cx, "Auto next", Button::Auto).when(current.auto_next, |d| {
                            d.bg(crate::theme::chrome(ACTIVE))
                                .text_color(crate::theme::accent_text())
                        }),
                    )
                    .child(button(cx, "Shuffle", Button::Shuffle).when(
                        current.mode == "shuffle",
                        |d| {
                            d.bg(crate::theme::chrome(ACTIVE))
                                .text_color(crate::theme::accent_text())
                        },
                    )),
            )
            .child(
                row()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(Input::new(&a.query)))
                    .child(button(cx, "Import", Button::Import))
                    .child(button(cx, "Add matches", Button::AppendAll)),
            );
        if let Some(i) = a.selected {
            page = page.child(
                col()
                    .flex_none()
                    .bg(crate::theme::chrome(0x242832))
                    .gap_2()
                    .p_2()
                    .child(
                        row()
                            .gap_1()
                            .child(note(format!("Cue {}", i + 1)))
                            .child(div().min_w_0().flex_1().child(Input::new(&a.title)))
                            .when(a.effects.is_none(), |r| {
                                r.child(button(cx, "Effects", Button::Fx(effects::Action::Open)))
                            })
                            .child(button(cx, "Save cue", Button::Update)),
                    )
                    .child(note(
                        "Times in seconds. Leave Out empty to play the entire file.",
                    ))
                    .child(
                        line()
                            .child(note("In"))
                            .child(entry(&a.start, 76.))
                            .child(note("Out"))
                            .child(entry(&a.end, 76.))
                            .child(note("Fade in"))
                            .child(entry(&a.fade_in, 61.))
                            .child(note("Fade out"))
                            .child(entry(&a.fade_out, 61.))
                            .child(note("Level %"))
                            .child(entry(&a.level, 61.)),
                    )
                    .when_some(a.effects.as_ref(), |r, panel| {
                        r.child(panel.controls(&current.gpui_cues[i], &current.songs[i], cx))
                    }),
            );
        }
        let needle = value(&a.query, cx).trim().to_lowercase();
        let shown = current
            .songs
            .iter()
            .enumerate()
            .filter(|(i, p)| model::matches(p, &current.gpui_cues[*i].name, &needle))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        page = page.child(note(format!(
            "Playlist • {} cues. Changes to order and cue points apply on the next start.",
            shown.len()
        )));
        if !shown.is_empty() {
            let len = shown.len();
            page = page.child(
                uniform_list(
                    "audio-cues",
                    len,
                    cx.processor(move |d, range: std::ops::Range<usize>, _, cx| {
                        let list = d.audio.current();
                        range
                            .filter_map(|k| {
                                let i = *shown.get(k)?;
                                let cue = list.gpui_cues.get(i)?;
                                let range = format!(
                                    "{} – {}",
                                    seconds(cue.start_ms),
                                    cue.end_ms.map(seconds).unwrap_or_else(|| "end".into())
                                );
                                Some(
                                    row()
                                        .id(("audio-cue", i))
                                        .h(px(34.))
                                        .gap_1()
                                        .child(button(cx, "Play", Button::Play(Some(i))))
                                        .child(fill(format!("{}  {}", i + 1, list.title(i))))
                                        .when_some(cue.effects.as_ref(), |r, applied| {
                                            r.child(note(if applied.bypass { "Dry" } else { "FX" }))
                                        })
                                        .child(note(range))
                                        .child(button(cx, "Cue", Button::Select(i)))
                                        .child(button(cx, "↑", Button::Shift(i, -1)))
                                        .child(button(cx, "↓", Button::Shift(i, 1)))
                                        .child(button(cx, "Copy", Button::Duplicate(i)))
                                        .child(button(cx, "×", Button::Remove(i))),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .h(px((len.min(6) * 34) as f32))
                .flex_none(),
            );
        }
        let shown = self
            .project()
            .audio
            .iter()
            .enumerate()
            .filter(|(_, p)| model::matches(p, "", &needle))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        page = page.child(note(format!("Project audio • {} files", shown.len())));
        if !shown.is_empty() {
            let len = shown.len();
            page = page.child(
                uniform_list(
                    "audio-library",
                    len,
                    cx.processor(move |d, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter_map(|k| {
                                let i = *shown.get(k)?;
                                let path = d.project().audio.get(i)?;
                                Some(
                                    row()
                                        .h(px(34.))
                                        .gap_2()
                                        .child(fill(model::filename(path)))
                                        .child(button(cx, "+ Add", Button::Append(i))),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .h(px((len.min(6) * 34) as f32))
                .flex_none(),
            );
        }
        main.child(page)
    }
}
