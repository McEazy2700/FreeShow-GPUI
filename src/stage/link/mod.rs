//! Private, single-peer messages. This module never accesses project data,
//! dynamic fields, remote-control commands, media or the audience screen.
mod wire;
use super::{Action, Designer};
use crate::{Desk, Field, field, value};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{AppContext, ClipboardItem, Context, Window};
use gpui_component::input::InputState;
use std::{collections::VecDeque, sync::Arc};
use wire::{Event, Invitation, Link};
use zeroize::Zeroizing;

#[derive(Default)]
pub(super) struct Board {
    lines: VecDeque<(bool, String)>,
    pub text: Arc<str>,
}
impl Board {
    pub fn push(&mut self, paired: bool, text: String) {
        if self.lines.len() == 3 {
            self.lines.pop_front();
        }
        self.lines.push_back((paired, text));
        self.refresh()
    }
    fn refresh(&mut self) {
        self.text = Arc::from(
            self.lines
                .iter()
                .map(|(_, s)| s.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    fn unpair(&mut self) {
        self.lines.retain(|(paired, _)| !*paired);
        self.refresh();
    }
}

#[derive(Default)]
pub(super) enum Panel {
    #[default]
    Off,
    Setup {
        interface: Field,
        invite: Field,
    },
    Check(Invitation),
    Live {
        session: Link,
        composer: Field,
        unread: u16,
    },
}
impl Panel {
    fn start(session: Link, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self::Live {
            session,
            composer: field("", "New message for both stages", 1, w, cx),
            unread: 0,
        }
    }
    pub fn clear_draft(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        if let Self::Live { composer, .. } = self {
            composer.update(cx, |f, cx| f.set_value("", w, cx));
        }
    }
    fn setup(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self::Setup {
            interface: field("", "Host IPv4 (auto)", 1, w, cx),
            invite: cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder("Paste private stage invitation")
                    .masked(true)
                    .validate(|s, _| s.len() <= 128)
            }),
        }
    }
}

impl Designer {
    pub(crate) fn chat_connected(&self) -> bool {
        matches!(self.link, Panel::Live { .. })
    }
    fn stop_link(&mut self) {
        if self.chat_connected() {
            self.posted.unpair();
        }
        self.link = Panel::Off;
    }
    fn drain_link(&mut self, on_stage: bool) -> Result<bool> {
        let Panel::Live {
            session, unread, ..
        } = &mut self.link
        else {
            return Ok(false);
        };
        let mut changed = false;
        for _ in 0..8 {
            let Some(e) = session.receive()? else { break };
            changed = true;
            match e {
                Event::Ready(_) => {}
                Event::Posted(text) => self.posted.push(true, format!("You · {text}")),
                Event::Incoming(text) => {
                    self.posted.push(true, format!("Peer · {text}"));
                    if !on_stage {
                        *unread = unread.saturating_add(1);
                    }
                }
            }
        }
        Ok(changed)
    }
}

impl Desk {
    pub(crate) fn guard_stage_chat(&mut self) {
        let d = &mut self.designer;
        if matches!(d.link, Panel::Off) {
            return;
        }
        if self.locked
            || d.draft.is_some()
            || !d.accepts_chat()
            || (self.page != "Stage" && !d.chat_connected())
        {
            d.stop_link();
        } else if self.page == "Stage"
            && let Panel::Live { unread, .. } = &mut d.link
        {
            *unread = 0;
        }
    }
    pub(crate) fn stage_chat_tick(&mut self) -> bool {
        if !self.designer.chat_connected() {
            return false;
        }
        self.guard_stage_chat();
        if !self.designer.chat_connected() {
            return true;
        }
        match self.designer.drain_link(self.page == "Stage") {
            Ok(changed) => changed,
            Err(_) => {
                self.designer.stop_link();
                self.status =
                    "Stage link ended or could not connect. Create a new invitation to retry."
                        .into();
                true
            }
        }
    }

    pub(super) fn link_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        let d = &mut self.designer;
        if matches!(action, StopLink) {
            d.stop_link();
            return Ok(());
        }
        ensure!(
            self.page == "Stage" && !self.locked && d.draft.is_none() && d.accepts_chat(),
            "Unlock Stage and select a saved chat layout"
        );
        match (&mut d.link, action) {
            (Panel::Off, SetupLink) => d.link = Panel::setup(w, cx),
            (Panel::Setup { interface, .. }, HostLink) => {
                let session = Link::host(&value(interface, cx))?;
                d.link = Panel::start(session, w, cx);
            }
            (Panel::Setup { invite, .. }, ReviewLink) => {
                let text = Zeroizing::new(value(invite, cx));
                let dest = Invitation::parse(&text)?;
                d.link = Panel::Check(dest);
            }
            (Panel::Check(dest), JoinLink) => {
                let session = Link::join(dest.clone())?;
                d.link = Panel::start(session, w, cx);
            }
            (Panel::Live { session, .. }, CopyLink) => {
                let token = session
                    .invite
                    .as_ref()
                    .context("Stage invitation expired")?;
                cx.write_to_clipboard(ClipboardItem::new_string(token.copy_text()));
                self.status =
                    "Private stage invitation copied. Share securely with one person.".into();
            }
            (
                Panel::Live {
                    session, composer, ..
                },
                SendLink,
            ) => {
                session.post(&value(composer, cx))?;
                composer.update(cx, |f, cx| f.set_value("", w, cx));
            }
            _ => bail!("Stage link state changed"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Board;
    #[test]
    fn unpair_removes_remote_messages_without_revealing_old_stage_notes() {
        let mut board = Board::default();
        board.push(false, "Old".into());
        board.push(true, "Peer · Ready".into());
        board.push(false, "Local".into());
        board.push(true, "You · Go".into());
        assert_eq!(&*board.text, "Peer · Ready\nLocal\nYou · Go");
        board.unpair();
        assert_eq!(&*board.text, "Local");
    }
}
