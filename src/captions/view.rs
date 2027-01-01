use super::{Feed, Track, speech, track::validate};
use crate::*;
use anyhow::Context as _;
use gpui::PathPromptOptions;
use gpui_component::input::Input;

#[derive(Clone, Copy, Debug)]
pub(super) enum Action {
    Speech(speech::Action),
    Send,
    Hold,
    StopFeed,
    Reset,
    Reference,
    Load,
    Start,
    Unload,
    Adjust(i32),
    Select(usize),
    Copy,
}
pub(super) fn button(cx: &Context<Desk>, a: Action, label: &'static str) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("caption-{a:?}-{label}")))
        .flex_none()
        .px_2()
        .h(px(30.))
        .rounded_sm()
        .bg(theme::chrome(match a {
            Action::StopFeed | Action::Speech(speech::Action::Stop) => 0x9c284e,
            Action::Send | Action::Start => 0x22604c,
            _ => 0x343c4d,
        }))
        .cursor_pointer()
        .hover(|d| d.bg(theme::chrome(0x555c70)))
        .child(locale::tr(label))
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            d.captions.note.clear();
            if let Err(e) = d.caption_action(a, w, cx) {
                d.captions.note = e.to_string();
            }
            d.sync(cx);
        }))
}
pub(super) fn line() -> Div {
    row().gap_2().flex_wrap().flex_none()
}
fn clock(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
pub(super) fn preview(text: &str) -> Div {
    div()
        .flex_none()
        .w_full()
        .min_h(px(62.))
        .p_3()
        .bg(rgb(0x0f1118))
        .text_center()
        .text_lg()
        .text_color(rgb(0xffffff))
        .child(text.to_owned())
}
impl Desk {
    #[cfg(test)]
    pub(crate) fn check_caption_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // Use a private synthetic panel so neither a pending caption nor a
        // live feed can be overwritten by this operator test.
        let prior = std::mem::replace(&mut self.captions, super::Panel::new(w, cx));
        let (page, locked) = (self.page, self.locked);
        self.page = "Captions";
        self.captions.draft.update(cx, |f, cx| {
            f.set_value(
                "Private. Field chapter two verses one through three.",
                w,
                cx,
            )
        });
        self.locked = true;
        assert!(self.caption_action(Action::Reference, w, cx).is_err());
        self.locked = false;
        self.caption_action(Action::Reference, w, cx).unwrap();
        assert!(self.captions.feed.is_none());
        self.captions = prior;
        self.page = page;
        self.locked = locked;
    }
    pub(crate) fn finish_caption_lookup(
        &mut self,
        installed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != "Captions"
            || self.locked
            || self.captions.speech.active()
            || self.captions.speech.open
        {
            return;
        }
        if !installed {
            self.captions.note = "Import a local Bible, then choose Find scripture again.".into();
        } else if let Err(e) = self.caption_action(Action::Reference, w, cx) {
            self.captions.note = e.to_string();
        }
    }
    fn caption_action(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        use self::Action::*;
        if let Action::Speech(action) = a {
            return self.speech_action(action);
        }
        if matches!(a, StopFeed) {
            self.captions.stop();
            return Ok(());
        }
        ensure!(
            self.page == "Captions" && !self.locked,
            "Open Captions and unlock first"
        );
        ensure!(
            !self.captions.speech.open && !self.captions.speech.active(),
            "Stop speech input first"
        );
        let timeout = self.caption_timeout();
        let panel = &mut self.captions;
        match a {
            Send => {
                let draft = value(&panel.draft, cx).replace("\r\n", "\n");
                validate(&draft)?;
                panel.feed = Some(Feed::Manual {
                    text: Arc::from(draft.trim()),
                    started: Instant::now(),
                    timeout: (!panel.hold).then_some(timeout),
                });
            }
            Reference => {
                let draft = value(&panel.draft, cx).replace("\r\n", "\n");
                validate(&draft)?;
                self.captions.note = self.lookup_caption(&draft, w, cx)?.into();
            }
            Hold => panel.hold = !panel.hold,
            Reset => panel.draft.update(cx, |f, cx| f.set_value("", w, cx)),
            Load => {
                ensure!(
                    !panel.picking && !panel.timed(),
                    "Stop subtitles before selecting another file"
                );
                panel.picking = true;
                panel.serial = panel.serial.wrapping_add(1);
                let token = panel.serial;
                let ask = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Review local SRT or WebVTT".into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    let file = match ask.await {
                        Ok(Ok(Some(files))) => files.into_iter().next(),
                        _ => None,
                    };
                    let authorized = this.update_in(cx, |d, _, _| {
                        d.page == "Captions" && !d.locked
                            && d.captions.picking && d.captions.serial == token
                    }).unwrap_or(false);
                    if !authorized {
                        return;
                    }
                    let result = cx.background_executor()
                        .spawn(async move { file.map(|path| Track::open(&path)) })
                        .await;
                    let _ = this.update_in(cx, |d, _, cx| {
                        let panel = &mut d.captions;
                        if panel.serial != token {
                            return;
                        }
                        panel.picking = false;
                        if d.page != "Captions" || d.locked {
                            return;
                        }
                        match result {
                            Some(Ok(track)) => {
                                panel.track = Some(track);
                                panel.delay = 0;
                                panel.selected = 0;
                                panel.note = "Review the loaded cues before starting. Nothing from this file is live.".into();
                            }
                            Some(Err(e)) => panel.note = format!("Subtitle file • {e:#}"),
                            None => {}
                        }
                        cx.notify();
                    });
                }).detach();
            }
            Start => {
                ensure!(
                    !panel.picking && panel.track.is_some(),
                    "Review a subtitle file first"
                );
                let d = self
                    .decoder
                    .as_ref()
                    .context("Start or take a video first")?;
                let status = d.0.status();
                ensure!(
                    self.screen.motion.is_some() && !status.ended && !self.screen.hide_bg,
                    "Wait for a visible video frame"
                );
                panel.feed = Some(Feed::Sidecar(Arc::downgrade(&d.1)));
            }
            Unload => {
                if panel.timed() {
                    panel.stop();
                }
                panel.track = None;
                panel.delay = 0;
                panel.selected = 0;
            }
            Adjust(ms) => panel.delay = (panel.delay + ms).clamp(-60000, 60000),
            Select(i) => {
                if let Some(t) = &panel.track {
                    panel.selected = i.min(t.cues.len() - 1);
                }
            }
            Copy => {
                let c = panel
                    .track
                    .as_ref()
                    .and_then(|t| t.cues.get(panel.selected))
                    .context("Choose a cue first")?;
                panel
                    .draft
                    .update(cx, |f, cx| f.set_value(c.text.to_string(), w, cx));
            }
            StopFeed | Speech(_) => {}
        }
        Ok(())
    }
    pub(crate) fn caption_badge(&self, head: Div, cx: &Context<Desk>) -> Div {
        if self.captions.speech.active() {
            let label = if self.captions.speech.stopping() {
                "Speech stopping…"
            } else {
                "Speech mic · Stop"
            };
            return head.child(button(cx, Action::Speech(speech::Action::Stop), label));
        }
        if self.captions.feed.is_none() {
            return head;
        }
        head.child(
            ui::button(cx, "text", "Captions", Page("Captions"))
                .h_full()
                .bg(theme::chrome(0x236054)),
        )
        .when(self.page != "Captions", |s| {
            s.child(button(cx, Action::StopFeed, "Stop captions"))
        })
    }
    pub(crate) fn caption_panel(&self, main: Div, cx: &Context<Desk>) -> Div {
        use self::Action::*;
        let p = &self.captions;
        let btn = |a, label| button(cx, a, label);
        let count = self
            .screen
            .current
            .iter()
            .flat_map(|c| c.layers.iter())
            .filter(|l| matches!(l.widget.as_deref(), Some(widget::Widget::Captions(_))))
            .count();
        let status = if p.speech.active() {
            "Speech"
        } else if p.timed() {
            "Following video"
        } else if p.feed.is_some() {
            "Manual feed"
        } else {
            "Feed off"
        };
        let head = line()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .child("Captions"),
            )
            .child(div().flex_1())
            .when(cfg!(windows) && !p.speech.open && !self.locked, |row| {
                row.child(btn(Speech(speech::Action::Open), "Offline speech…"))
            })
            .child(btn(StopFeed, "Stop captions"))
            .child(ui::button(cx, "back", "Show", Page("Show")));
        let help = if cfg!(windows) {
            "All visible captions items follow this local feed. Add one in Edit."
        } else {
            "All visible captions items follow this local feed. Add one in Edit. No microphone, speech service or translation is used."
        };
        let mut body = col()
            .id("caption-console")
            .size_full()
            .overflow_y_scroll()
            .gap_2()
            .p_3()
            .text_sm()
            .child(head)
            .child(help)
            .child(
                line()
                    .child(format!("Current slide · {count} items"))
                    .child(status),
            )
            .child(preview(p.display.text.as_deref().unwrap_or("—")));
        if !p.note.is_empty() {
            body = body.child(
                div()
                    .text_color(theme::chrome(0xffcb78))
                    .child(p.note.clone()),
            );
        }
        if self.locked {
            return main.child(body.child("Unlock to edit captions."));
        }
        if p.speech.open {
            return main.child(p.speech.render(body, self.api_running(), cx));
        }
        if p.speech.active() {
            return main.child(body.child("Stopping speech microphone…"));
        }
        let draft = value(&p.draft, cx);
        let demo = if draft.is_empty() {
            "—"
        } else if validate(&draft).is_ok() {
            &draft
        } else {
            "Use up to 512 characters and six lines."
        };
        body = body
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child("Manual draft · private until sent"),
            )
            .child(div().flex_none().child(Input::new(&p.draft)))
            .child(preview(demo))
            .child(
                line()
                    .child(btn(Send, "Send caption"))
                    .child(btn(
                        Hold,
                        if p.hold {
                            "Hold until stopped"
                        } else {
                            "Use item timeout"
                        },
                    ))
                    .child(btn(Reset, "Erase draft"))
                    .when(!self.locked && !draft.trim().is_empty(), |line| {
                        line.child(btn(Reference, "Find scripture"))
                    })
                    .child(format!(
                        "Longest current timeout · {} s",
                        self.caption_timeout()
                    )),
            )
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child("Video subtitles · UTF-8 SRT or WebVTT"),
            );
        if p.picking {
            return main.child(body.child("Reading subtitles…"));
        }
        if !p.timed() {
            body = body.child(
                line()
                    .child(btn(Load, "Choose file…"))
                    .child("Select a sidecar explicitly. This will not start playback."),
            );
        }
        if let Some(track) = &p.track {
            let i = p.selected;
            let cue = &track.cues[i];
            let current = self.decoder.as_ref().map(|v| v.0.status());
            let position = current
                .map(|s| format!("Video {} / {}", clock(s.position_ms), clock(s.duration_ms)))
                .unwrap_or_else(|| "No active video".into());
            body = body
                .child(
                    line()
                        .child(track.name.clone())
                        .child(position)
                        .child(btn(Unload, "Remove file")),
                )
                .child(
                    line()
                        .child(btn(Select(i.saturating_sub(1)), "Previous cue"))
                        .child(format!(
                            "{} / {} · {} – {}",
                            i + 1,
                            track.cues.len(),
                            clock(cue.start),
                            clock(cue.end)
                        ))
                        .child(btn(Select(i + 1), "Next cue"))
                        .child(btn(Copy, "Copy to draft")),
                )
                .child(preview(&cue.text))
                .child(
                    line()
                        .child(btn(Adjust(-1000), "−1 s"))
                        .child(btn(Adjust(-100), "−100 ms"))
                        .child(format!("Delay {:+} ms", p.delay))
                        .child(btn(Adjust(100), "+100 ms"))
                        .child(btn(Adjust(1000), "+1 s"))
                        .when(!p.timed(), |s| {
                            s.child(btn(Start, "Start for current video"))
                        }),
                );
        }
        main.child(body)
    }
}

#[cfg(test)]
impl Desk {
    pub(crate) fn captions_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::{Hold, Send, Start, StopFeed, Unload};
        assert!(crate::operator::DATA.get().is_some());
        assert!(self.captions.feed.is_none() && self.decoder.is_none());
        self.handle(Page("Captions"), w, cx);
        self.captions
            .draft
            .update(cx, |f, cx| f.set_value("Operator caption", w, cx));
        self.sync(cx);
        assert!(self.captions.display.text.is_none());
        self.caption_action(Hold, w, cx).unwrap();
        self.caption_action(Send, w, cx).unwrap();
        self.sync(cx);
        assert_eq!(
            cx.global::<super::Display>().text.as_deref(),
            Some("Operator caption")
        );
        self.captions
            .draft
            .update(cx, |f, cx| f.set_value("Private revision", w, cx));
        self.sync(cx);
        assert_eq!(
            cx.global::<super::Display>().text.as_deref(),
            Some("Operator caption")
        );
        self.handle(Cmd::Lock, w, cx);
        assert!(self.caption_action(Send, w, cx).is_err());
        self.caption_action(StopFeed, w, cx).unwrap();
        self.sync(cx);
        assert!(cx.global::<super::Display>().text.is_none());
        self.handle(Cmd::Lock, w, cx);
        self.captions.track =
            Some(Track::parse(b"WEBVTT\n\n00:00.000 --> 00:02.000\nReviewed cue", true).unwrap());
        assert!(self.caption_action(Start, w, cx).is_err());
        self.caption_action(Action::Copy, w, cx).unwrap();
        assert_eq!(value(&self.captions.draft, cx), "Reviewed cue");
        self.caption_action(Unload, w, cx).unwrap();
        self.caption_action(Action::Reset, w, cx).unwrap();
        self.caption_action(Hold, w, cx).unwrap();
        self.synthetic_speech_check(cx);
        self.handle(Page("Show"), w, cx);
    }
}
