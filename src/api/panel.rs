use super::*;
#[derive(Debug, Clone, Copy)]
enum Button {
    Start,
    StartRest,
    Stop,
    Generate,
    Copy,
    Address,
}
fn button(cx: &Context<Desk>, action: Button, label: &'static str) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("api-{action:?}")))
        .h(px(30.))
        .px_2()
        .flex_none()
        .cursor_pointer()
        .rounded_sm()
        .bg(rgb(match action {
            Button::Start | Button::StartRest => 0x27604c,
            Button::Stop => 0x882c50,
            _ => 0x343c4e,
        }))
        .hover(|d| d.bg(crate::theme::chrome(0x536079)))
        .child(crate::locale::tr(label))
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            d.api.notice.clear();
            match action {
                Button::Start | Button::StartRest => {
                    if let Err(e) = d.start_api(matches!(action, Button::StartRest), w, cx) {
                        d.api.notice = e.to_string()
                    }
                }
                Button::Stop => {
                    d.api.stop(w, cx);
                    d.macro_guard();
                }
                Button::Generate => {
                    if d.api.server.is_none() {
                        d.api.password.update(cx, |f, cx| f.set_value(id(), w, cx));
                        d.api.notice = "New session password generated".into();
                    }
                }
                Button::Copy => {
                    cx.write_to_clipboard(ClipboardItem::new_string(value(&d.api.password, cx)));
                    d.api.notice = "Password copied to the system clipboard".into();
                }
                Button::Address => {
                    if let Some(server) = &d.api.server {
                        cx.write_to_clipboard(ClipboardItem::new_string(format!(
                            "ws://127.0.0.1:{}/",
                            server.port
                        )));
                        d.api.notice = "Address copied".into();
                    }
                }
            }
            cx.notify();
        }))
}
fn wrap() -> Div {
    row().gap_2().flex_wrap().flex_none()
}
impl Desk {
    pub(crate) fn api_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        if self.api.server.is_none() {
            return head;
        }
        let count = self.api.chat.unread();
        let head = head.when(
            self.api.close.visible(Instant::now()) && !self.locked,
            |h| {
                h.child(
                    ui::button(cx, "", "Quit request", Page("API"))
                        .h_full()
                        .bg(rgb(0x834127)),
                )
            },
        );
        head.when(self.api.chat.sharing, |h| {
            h.child(
                ui::button(cx, "", "Chat shared", Page("Chat"))
                    .h_full()
                    .bg(rgb(0x752737)),
            )
        })
        .when(count > 0, |h| {
            h.child(
                ui::button(cx, "", format!("Chat • {count}"), Page("Chat"))
                    .h_full()
                    .bg(rgb(0x72406f)),
            )
        })
        .child(
            row()
                .id("local-api-status")
                .h_full()
                .px_2()
                .ml_2()
                .bg(rgb(0x28594d))
                .cursor_pointer()
                .child(format!("API • {}", self.api.clients))
                .on_click(cx.listener(|d, _, w, cx| d.handle(Page("API"), w, cx))),
        )
    }
    pub(crate) fn api_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let api = &self.api;
        let mut panel=col().id("api-panel").size_full().overflow_y_scroll().p_3().gap_3().text_sm()
            .child(wrap()
                .child(div().text_lg().font_weight(FontWeight::BOLD).child("FreeShow API"))
                .child(div().flex_1())
                .child(ui::button(cx,"settings","Settings",Page("Settings")))
                .child(ui::button(cx,"back","Show",Page("Show"))))
            .child("Local tools with the password can read slides, present scripture, control live outputs and create shows and edit text, templates, chords, arrangements, timers, variables and output settings.");
        if let Some(server) = &api.server {
            panel = panel
                .child(
                    wrap()
                        .child(format!("ws://127.0.0.1:{}/", server.port))
                        .child(button(cx, Button::Address, "Copy address"))
                        .child(button(cx, Button::Stop, "Stop API")),
                )
                .child(
                    wrap()
                        .child(format!("Authenticated clients • {} of 4", api.clients))
                        .child(button(cx, Button::Copy, "Copy password"))
                        .child(ui::button(cx, "", "Operator chat", Page("Chat"))),
                );
            panel = panel.child(self.playback_panel(cx));
            panel = panel.child(self.thumbnail_panel(cx));
            panel = panel.child(self.emitter_view(cx));
            if self.api.close.visible(Instant::now()) && !self.locked {
                panel = panel.child(self.close_request(cx));
            }
            if let Some(port) = server.rest_port {
                panel = panel.child(format!("REST • http://127.0.0.1:{port}/"));
            }
        } else {
            panel = panel
                .child("WebSocket port • optional REST uses the following port")
                .child(Input::new(&api.port))
                .child("Session password • 12 to 256 bytes, stored in memory only")
                .child(Input::new(&api.password))
                .child(
                    wrap()
                        .child(button(cx, Button::Generate, "Generate password"))
                        .child(button(cx, Button::Copy, "Copy password"))
                        .child(button(cx, Button::Start, "Start WebSockets"))
                        .child(button(cx, Button::StartRest, "Start WebSockets + REST")),
                );
        }
        if !api.notice.is_empty() {
            panel = panel.child(
                div()
                    .text_color(crate::theme::chrome(0xffbbdb))
                    .child(api.notice.clone()),
            );
        }
        panel=panel.child(div().text_color(crate::theme::chrome(0xff54b0)).font_weight(FontWeight::BOLD).child("Client setup"))
            .child("Use Socket.IO 4 with WebSocket transport and a password in handshake auth. Send and receive the data event. Raw JSON WebSockets can use an Authorization bearer header.")
            .child("REST accepts JSON POST requests and GET requests with action and data parameters. Use an Authorization bearer header or X-API-Key. Use POST for saved changes. Successful commands return HTTP 204.")
            .child("Selection starts at 1. Arrangement edits and lookup results start at 0. Successful commands are silent. Query get_state for feedback.")
            .child(r#"{"action":"index_select_slide","index":2}"#)
            .child(r#"{"action":"get_shows"}"#)
            .child("WebSockets can request change-only updates. Use unsubscribe to clear your event list.")
            .child(r#"{"action":"subscribe","events":["slide","timers","audio"],"intervalMs":500}"#)
            .child("The operator lock and Edit view block remote changes. Stop the API to disconnect all clients.");
        main.child(panel)
    }
}
