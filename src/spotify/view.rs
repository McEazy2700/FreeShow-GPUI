use super::*;
const ACTIONS: [Action; 5] = [
    Action::Previous,
    Action::Play,
    Action::Pause,
    Action::Next,
    Action::Fade,
];

fn button(cx: &Context<Desk>, title: &'static str, button: Button) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("spotify-{button:?}")))
        .h(px(32.))
        .px_2()
        .flex_none()
        .rounded_sm()
        .cursor_pointer()
        .bg(theme::chrome(match button {
            Button::Disconnect | Button::Revoke => 0x86324a,
            Button::Allow(_) | Button::Attach => 0x186350,
            _ => 0x353b4a,
        }))
        .hover(|s| s.bg(theme::hover(false)))
        .child(title)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.spotify_button(button) {
                d.spotify.error = e.to_string()
            }
            cx.notify();
        }))
}
fn line() -> Div {
    row().w_full().flex_none().flex_wrap().gap_2()
}
fn hint(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div()
        .flex_none()
        .text_sm()
        .text_color(theme::chrome(0xbcbccc))
        .child(text)
}
fn heading(text: &'static str) -> Div {
    div()
        .flex_none()
        .text_color(theme::chrome(0xff54b0))
        .font_weight(FontWeight::BOLD)
        .child(text)
}
fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
impl Desk {
    pub(crate) fn spotify_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.spotify;
        let mut body=col().id("spotify-local").size_full().overflow_y_scroll().p_4().gap_3()
            .child(line().child(crate::ui::button(cx,"back","Settings",Page("Settings")))
                .child(heading("Spotify desktop"))
                .when(p.player.is_some(),|row|row.child(button(cx,"Disconnect",Button::Disconnect))))
            .child(hint("Windows media session controls only. No account login, track details, images or audio are read."))
            .child(hint("Leaving this page or locking disconnects control. Playback may continue in Spotify."))
            .when(!p.error.is_empty(),|v|v.child(div().text_color(theme::chrome(0xffcf51)).child(p.error.clone())))
            .when(!p.state.message.is_empty(),|v|v.child(div().child(p.state.message.clone())));
        if self.locked {
            return main.child(body.child(hint("Unlock to use local transport.")));
        }
        if !cfg!(windows) {
            return main.child(body.child(hint("Available on Windows only.")));
        }
        if p.player.is_none() || p.state.lost {
            return main.child(body.child(line().child(button(
                cx,
                "Scan Windows sessions",
                Button::Scan,
            ))));
        }
        let Some(info) = p.state.info else {
            return main.child(body.child(hint("Checking Windows media sessions…")));
        };
        let mut summary = line()
            .child(div().font_weight(FontWeight::BOLD).child(info.source))
            .child(if info.playing {
                "Playing"
            } else {
                "Not playing"
            });
        if let Some((pos, len)) = info.timeline {
            summary = summary.child(format!("{} / {}", clock(pos), clock(len)));
        }
        body=body.child(summary)
            .child(hint("Fade & pause lowers the active Spotify.exe mixer session for 3 seconds, pauses, then restores its original volume. It requires one active local audio session."));
        if !p.attached {
            return main.child(body.child(hint("Only select the local session if you recognize it. These commands can start or interrupt playback."))
                .child(line().child(button(cx,"Select this session",Button::Attach))));
        }
        if let Some(action) = p.state.pending {
            return main.child(body.child(hint(format!("{} in progress…", action.label()))));
        }
        let actions = |remote: bool| {
            let mut r = line();
            for a in ACTIONS {
                if info.allows(a) {
                    r = r.child(button(
                        cx,
                        a.label(),
                        if remote {
                            Button::Review(a)
                        } else {
                            Button::Local(a)
                        },
                    ));
                }
            }
            r
        };
        body = body.child(heading("Local controls")).child(actions(false));
        if self.api_running() {
            body = body.child(heading("Review a local API request"));
            if let Some((a, _)) = &p.approval.allowed {
                body = body.child(
                    line()
                        .child(format!("{} allowed once within 30 seconds", a.label()))
                        .child(button(cx, "Revoke", Button::Revoke)),
                );
            } else if let Some((a, _)) = p.approval.review {
                body=body.child(hint(format!("Allow any authenticated local API client to send {} once to this session within 30 seconds?",a.label())))
                    .child(line().child(button(cx,"Allow once",Button::Allow(a))).child(button(cx,"Cancel",Button::Revoke)));
            } else {
                body = body
                    .child(hint(
                        "Choose one action for review. A second click is required to allow it.",
                    ))
                    .child(actions(true));
            }
        } else {
            body = body.child(hint(
                "To review a one-time API action, first start FreeShow API in Settings.",
            ));
        }
        main.child(body)
    }
}
