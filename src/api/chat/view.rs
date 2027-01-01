use super::{Delivery, Entry, Log, Waiter};
use crate::*;
use gpui_component::input::InputEvent;

pub(in crate::api) struct Chat {
    log: Log,
    draft: Field,
    _events: Subscription,
    notice: String,
    clear: bool,
    pub(in crate::api) sharing: bool,
    pending: bool,
}
#[derive(Clone, Copy, Debug)]
enum Button {
    Send,
    Reply(u64, usize),
    Clear,
    ShareHistory,
    Confirm,
    Cancel,
}
impl Chat {
    pub(in crate::api) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        const HINT: &str = "Message authenticated WebSocket clients";
        let draft = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(locale::tr(HINT))
                .validate(|s, _| s.len() <= super::TEXT)
        });
        locale::watch(&draft, HINT);
        let events = cx.subscribe_in(&draft, w, |d, input, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && d.page == "Chat"
                && input.entity_id() == d.api.chat.draft.entity_id()
            {
                d.chat_action(Button::Send, w, cx);
            }
        });
        Self {
            log: Log::default(),
            draft,
            _events: events,
            notice: String::new(),
            clear: false,
            sharing: false,
            pending: false,
        }
    }
    pub(in crate::api) fn history(&self) -> Result<V> {
        ensure!(self.sharing, "Enable history sharing in Operator chat");
        Ok(self.log.history())
    }
    pub(in crate::api) fn unread(&self) -> usize {
        self.log.unread
    }
    pub(in crate::api) fn poll(&mut self, visible: bool) -> bool {
        if !visible {
            return false;
        }
        let unread = self.log.unread > 0;
        self.log.unread = 0;
        if self.pending {
            self.pending = self
                .log
                .entries
                .iter()
                .any(|m| m.waiter.is_some() && !m.expired(Instant::now()));
            return unread || !self.pending;
        }
        unread
    }
    pub(in crate::api) fn receive(
        &mut self,
        v: &V,
        waiter: Option<Waiter>,
        visible: bool,
    ) -> Result<V> {
        let waiting = waiter.is_some();
        let ack = self.log.receive(v, waiter, visible, Instant::now())?;
        self.pending |= waiting;
        self.clear = false;
        Ok(ack)
    }
}
fn key(cx: &Context<Desk>, button: Button, label: impl Into<String>) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("chat-{button:?}")))
        .h(px(30.))
        .px_2()
        .rounded_sm()
        .max_w_full()
        .cursor_pointer()
        .bg(crate::theme::chrome(match button {
            Button::Send => 0x254f47,
            Button::Confirm => 0x882c50,
            _ => 0x343c4e,
        }))
        .hover(|d| d.bg(theme::chrome(0x49576b)))
        .child(div().min_w_0().truncate().child(label.into()))
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            d.chat_action(button, w, cx);
        }))
}
fn card(entry: &Entry, locked: bool, cx: &Context<Desk>) -> Div {
    let time = chrono::DateTime::from_timestamp_millis(entry.timestamp)
        .map(|v| {
            v.with_timezone(&chrono::Local)
                .format(crate::welcome::clock::pattern(true))
                .to_string()
        })
        .unwrap_or_default();
    let label = if entry.outgoing {
        format!("You · {time}")
    } else {
        format!("Incoming · {time} · {}", entry.sender)
    };
    let mut view = col()
        .flex_none()
        .gap_2()
        .p_3()
        .rounded_md()
        .overflow_hidden()
        .bg(theme::chrome(if entry.outgoing {
            0x203e44
        } else {
            0x282e3c
        }))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(theme::chrome(0xb5c6e6))
                .child(label),
        )
        .child(div().w_full().child(entry.text.clone()));
    if let Some((answer, _)) = &entry.response {
        view = view.child(format!("You replied · {answer}"));
    } else if !entry.options.is_empty() {
        if entry.expired(Instant::now()) {
            view = view.child("Response time expired");
        } else if !locked {
            view =
                view.child(
                    row().flex_wrap().gap_2().child("Reply").children(
                        entry.options.iter().enumerate().map(|(i, option)| {
                            key(cx, Button::Reply(entry.key, i), option.clone())
                        }),
                    ),
                );
        }
    }
    view
}
impl Desk {
    fn chat_action(&mut self, button: Button, w: &mut Window, cx: &mut Context<Desk>) {
        if self.page != "Chat" || self.locked {
            return;
        }
        let Some(server) = self.api.server.as_ref() else {
            return;
        };
        let chat = &mut self.api.chat;
        let confirmation = std::mem::take(&mut chat.clear);
        chat.notice.clear();
        let result = match button {
            Button::Send => Some(
                chat.log
                    .send(&value(&chat.draft, cx), |event| server.publish(event)),
            ),
            Button::Reply(key, i) => Some(
                chat.log
                    .respond(key, i, Instant::now(), |event| server.publish(event)),
            ),
            Button::ShareHistory => {
                chat.sharing = !chat.sharing;
                None
            }
            Button::Clear => {
                chat.clear = true;
                None
            }
            Button::Confirm if confirmation => {
                chat.log.clear();
                // Replacing the input also discards its undo history.
                *chat = Chat::new(w, cx);
                None
            }
            _ => None,
        };
        match result {
            Some(Ok(Delivery { accepted, clients })) => {
                if matches!(button, Button::Send) {
                    chat.draft.update(cx, |f, cx| f.set_value("", w, cx));
                }
                chat.notice = format!("Queued for {accepted} of {clients} clients");
            }
            Some(Err(e)) => chat.notice = e.to_string(),
            None => {}
        }
        cx.notify();
    }
    pub(crate) fn chat_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let chat = &self.api.chat;
        let mut panel = col().size_full().min_h_0().p_3().gap_2().text_sm().child(
            row()
                .flex_none()
                .gap_2()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child("Operator chat"),
                )
                .child(div().flex_1())
                .child(ui::button(cx, "settings", "FreeShow API", Page("API")))
                .child(ui::button(cx, "back", "Show", Page("Show"))),
        );
        if self.api.server.is_none() {
            return main.child(panel.child("Start the local API to receive messages."));
        }
        panel=panel.child(format!("{} WebSocket clients · Messages and choices you send go to all authenticated clients. Incoming names are unverified.",self.api.clients));
        if self.locked {
            panel = panel.child("Unlock to send and receive messages.");
        } else {
            panel = panel.child(
                row()
                    .flex_none()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&chat.draft)))
                    .child(key(cx, Button::Send, "Send"))
                    .child(key(cx, Button::Clear, "Clear history")),
            );
            panel = panel.child(
                row()
                    .gap_2()
                    .flex_none()
                    .child(key(
                        cx,
                        Button::ShareHistory,
                        if chat.sharing {
                            "Stop sharing history"
                        } else {
                            "Share history with API"
                        },
                    ))
                    .child(div().text_xs().child(if chat.sharing {
                        "All authenticated clients can read this session’s messages and replies."
                    } else {
                        "Sharing lets all authenticated clients read existing and future messages."
                    })),
            );
            if chat.clear {
                panel = panel.child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child("Discard history and cancel pending replies?")
                        .child(key(cx, Button::Cancel, "Cancel"))
                        .child(key(cx, Button::Confirm, "Clear")),
                );
            }
        }
        if !chat.notice.is_empty() {
            panel = panel.child(
                div()
                    .text_color(theme::chrome(0xffbbdb))
                    .child(chat.notice.clone()),
            );
        }
        let log = col()
            .id("operator-chat-messages")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2()
            .when(chat.log.entries.is_empty(), |s| {
                s.child("No messages yet. History is cleared when the API stops.")
            })
            .children(chat.log.entries.iter().map(|m| card(m, self.locked, cx)));
        main.child(panel.child(log))
    }
}

#[cfg(test)]
impl Desk {
    pub(crate) fn exercise_chat(&mut self, step: usize, w: &mut Window, cx: &mut Context<Desk>) {
        assert_eq!(crate::operator::DATA.get(), Some(&home()));
        let before = self.show().export().unwrap();
        let position = self.screen.position.clone();
        match step {
            0 => {
                self.api.server = Some(crate::api::wire::Server::start(0, &id()).unwrap());
                self.api.chat.receive(&json!({"action":"send_chat_message","sender":"Stage","text":"PRIVATE operator question","options":["Yes","Wait"]}),None,false).unwrap();
                assert_eq!(self.api.chat.unread(), 1);
                self.handle(Page("API"), w, cx);
            }
            1 => {
                let data = json!({"action":"get_chat_messages"});
                assert!(self.api_request(&data, w, cx).is_err());
                self.handle(Page("Chat"), w, cx);
                self.chat_action(Button::ShareHistory, w, cx);
                let history = self.api_request(&data, w, cx).unwrap().unwrap();
                assert_eq!(history["data"][0]["sender"], "Stage");
                self.locked = true;
                assert!(self.api_request(&data, w, cx).is_err());
                self.locked = false;
                self.api.chat.poll(true);
                assert_eq!(self.api.chat.unread(), 0);
                assert_eq!(self.api.chat.log.entries.len(), 1);
            }
            2 => {
                self.chat_action(Button::Clear, w, cx);
                assert!(self.api.chat.clear);
                assert_eq!(self.api.chat.log.entries.len(), 1);
            }
            _ => {
                self.chat_action(Button::Confirm, w, cx);
                assert!(self.api.chat.log.entries.is_empty());
                assert!(self.api.chat.history().is_err());
                self.api.stop(w, cx);
                self.handle(Page("Show"), w, cx);
            }
        }
        assert_eq!(self.screen.position, position);
        assert_eq!(self.show().export().unwrap(), before);
    }
}
