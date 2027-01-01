use super::StreamButton::*;
use super::{Control, Desk, StreamButton};
use crate::{Cmd, Cmd::Page, Input, col, row, ui};
use gpui::{prelude::*, *};
fn key(cx: &Context<Desk>, label: &'static str, action: StreamButton) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("stream-{action:?}")))
        .cursor_pointer()
        .flex_none()
        .px_2()
        .h(px(30.))
        .rounded_sm()
        .bg(crate::theme::chrome(if matches!(action, Stop) {
            0x9c2542
        } else {
            0x353b4a
        }))
        .hover(|s| s.bg(crate::theme::chrome(0x535a6b)))
        .child(crate::locale::tr(label))
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.stream_command(action, w, cx) {
                d.audio.streams.error = e.to_string();
            }
            cx.notify();
        }))
}
fn line() -> Div {
    row().flex_none().flex_wrap().gap_2()
}
fn warning(s: String) -> Div {
    div().flex_none().text_color(rgb(0xffcf88)).child(s)
}
impl Desk {
    pub(crate) fn stream_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        if !self.streaming() {
            return head;
        }
        head.child(key(cx, "Stream • Stop", Stop).h_full())
    }
    pub(crate) fn stream_transport(&self, cx: &Context<Self>) -> Div {
        let mut controls = line();
        let Some(player) = self.player.0.as_ref().filter(|p| p.streaming()) else {
            return controls;
        };
        let s = player.status();
        let control = |label: &'static str, cmd: Control| {
            ui::button(cx, "", label, Cmd::Playback(false, cmd)).px_1()
        };
        let time = s.position_ms / 1000;
        controls = controls.child(if s.paused {
            "Paused".to_string()
        } else if s.position_ms == 0 {
            "Connecting…".to_string()
        } else {
            format!("Live • {}:{:02}", time / 60, time % 60)
        });
        if !self.locked {
            controls = controls
                .child(control(
                    if s.paused { "Resume" } else { "Pause" },
                    Control::Pause(!s.paused),
                ))
                .child(control(
                    if s.muted { "Unmute" } else { "Mute" },
                    Control::Mute(!s.muted),
                ))
                .child(control("−", Control::Volume(s.volume.saturating_sub(5))))
                .child(format!("{}%", s.volume))
                .child(control("+", Control::Volume((s.volume + 5).min(100))));
        }
        controls.child(key(cx, "Stop stream", Stop))
    }
    pub(crate) fn streams_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.audio.streams;
        let mut body = col()
            .id("audio-streams")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_3()
            .text_sm()
            .child(
                line()
                    .child(ui::button(cx, "back", "Show", Page("Show")))
                    .child(div().font_weight(FontWeight::BOLD).child("Audio streams"))
                    .child(ui::button(cx, "audio", "Playlists", Page("Playlists")))
                    .child(ui::button(cx, "", "Audio outputs", Page("Routing"))),
            );
        if self.streaming() {
            body = body
                .child(p.playing.clone().unwrap_or_default())
                .child(self.stream_transport(cx));
        }
        if self.locked {
            return main.child(body.child("Unlock to manage streams."));
        }
        if !p.error.is_empty() {
            body = body.child(warning(p.error.clone()));
        }
        if let Some(entry) = &p.entry {
            return main.child(body.child("Add a direct HTTPS MP3 feed that you trust and have permission to play. This step makes no connection.")
                .child(div().max_w(px(560.)).child(Input::new(&entry.name)))
                .child(div().max_w(px(700.)).child(Input::new(&entry.address)))
                .child(line().child(key(cx,"Cancel",Cancel)).child(key(cx,"Add for this session",Save))));
        }
        if let Some(r) = &p.review {
            let output = r.route.as_ref().map_or("System default", |d| d.name());
            body=body.child(div().font_weight(FontWeight::BOLD).child(format!("Connect to {}?",r.station.name)))
                .child(format!("HTTPS • {} • Main audio • {} • {}%",r.station.link.host,output,r.volume))
                .child("The provider can see this computer’s network address. Playback continues across pages. Use Stop in the header to disconnect.");
            if r.token.is_some() {
                return main.child(body.child(warning("Any authenticated local API client can start this stream once within 30 seconds. Leaving this page revokes permission.".into()))
                    .child(line().child(key(cx,"Revoke API start",Cancel))));
            }
            let mut buttons = line()
                .child(key(cx, "Cancel", Cancel))
                .child(key(cx, "Connect and play", Play).bg(rgb(0x245652)));
            if self.api_running() {
                body=body.child("Allow API start gives any authenticated local client 30 seconds to connect to this exact stream once.");
                buttons = buttons.child(key(cx, "Allow API start once", Allow));
            }
            return main.child(body.child(buttons));
        }
        body=body.child("Direct MP3 streams • Names and links stay in this session. The app never reconnects automatically.")
            .child(line().child(key(cx,"Add stream…",Add)).child("Starting volume")
                .child(key(cx,"−5%",Adjust(-5))).child(format!("{}%",p.volume)).child(key(cx,"+5%",Adjust(5))));
        for (i, station) in p.stations.iter().enumerate() {
            body = body.child(
                row()
                    .gap_2()
                    .flex_none()
                    .p_2()
                    .bg(crate::theme::chrome(0x252a35))
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().child(station.name.clone()))
                            .child(div().truncate().child(station.link.host.clone())),
                    )
                    .when(self.stream_ready(), |r| {
                        r.child(key(cx, "Review…", Review(i)))
                    })
                    .child(key(cx, "Remove", Remove(i))),
            );
        }
        if !self.stream_ready() {
            body=body.child("Stop Main audio and the project timeline before starting a stream. Playlist decks can continue playing.");
        }
        main.child(body)
    }
}
