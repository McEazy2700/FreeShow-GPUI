//! Private stage link. An encrypted chat alone never authorizes a stage view.
pub(super) mod layouts;
pub(super) mod mirror;
use mirror::{Choice, Mode};
mod wire;
use super::{Action, Cache, Designer, Layout};
use crate::{Desk, Field, field, value};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{AppContext, ClipboardItem, Context, Window};
use gpui_component::input::InputState;
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
    time::Instant,
};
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
        cache: Cache,
        project: Option<Weak<crate::Show>>,
        layouts: Box<layouts::Access>,
    },
}
impl Panel {
    fn start(session: Link, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self::Live {
            session,
            composer: field("", "New message for both stages", 1, w, cx),
            unread: 0,
            cache: Cache::default(),
            project: None,
            layouts: Default::default(),
        }
    }
    pub fn followed(&self) -> Option<(Arc<Layout>, Arc<super::sources::Sources>, Cache)> {
        let Self::Live { session, cache, .. } = self else {
            return None;
        };
        Some((
            session.mirror.received.clone()?,
            session.mirror.sources.clone(),
            cache.clone(),
        ))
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
    pub(super) fn can_share_stage(&self) -> bool {
        self.active().items.iter().any(mirror::supported)
    }
    fn stop_link(&mut self) {
        if self.chat_connected() {
            self.posted.unpair();
        }
        self.link = Panel::Off;
    }
    fn drain_link(&mut self, on_stage: bool) -> Result<bool> {
        let Panel::Live {
            session,
            unread,
            cache,
            project,
            layouts,
            ..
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
                Event::Stage(signal) => {
                    session.mirror.receive(signal)?;
                    if session.mirror.mode == Mode::Chat {
                        *cache = Cache::default();
                        *project = None;
                        *layouts = Default::default();
                    }
                }
                Event::Posted(text) => self.posted.push(true, format!("You · {text}")),
                Event::Incoming(text) => {
                    self.posted.push(true, format!("Peer · {text}"));
                    if !on_stage {
                        *unread = unread.saturating_add(1);
                    }
                }
            }
        }
        ensure!(
            !session.mirror.expired(Instant::now()),
            "Stage view expired"
        );
        Ok(changed)
    }
}

impl Desk {
    pub(crate) fn guard_stage_chat(&mut self) {
        // Sharing is tied to the current project. Never carry consent over
        // to a new project. Replacing the first show also ends the link.
        if let Panel::Live {
            project: Some(anchor),
            ..
        } = &self.designer.link
            && !self
                .project()
                .shows
                .first()
                .is_some_and(|s| anchor.as_ptr() == Arc::as_ptr(s))
        {
            self.designer.stop_link();
            return;
        }
        let api = self.api_running().then(|| self.api_generation());
        let d = &mut self.designer;
        if matches!(d.link, Panel::Off) {
            return;
        }
        d.link.guard_layouts(api);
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
        let update = self.designer.drain_link(self.page == "Stage").and_then(|changed| {
            let now = Instant::now();
            if matches!(&self.designer.link, Panel::Live { session, .. } if session.mirror.due(now)) {
                let scene = self.sharing_snapshot().context("Stage unavailable")?;
                let frame = scene.stage_frame(&self.screen);
                if let Panel::Live { session, .. } = &mut self.designer.link {
                    session.update_stage(now, frame)?;
                }
            }
            Ok(changed)
        });
        match update {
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
        let anchor = if matches!(action, ShareStage(Choice::Review | Choice::Follow)) {
            ensure!(
                self.designer.can_share_stage() || matches!(action, ShareStage(Choice::Follow)),
                "Select a layout containing stage text"
            );
            Some(Arc::downgrade(
                self.project()
                    .shows
                    .first()
                    .context("Project unavailable")?,
            ))
        } else {
            None
        };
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
            (
                Panel::Live {
                    session,
                    cache,
                    project,
                    ..
                },
                ShareStage(choice),
            ) => {
                if let Err(error) = session.choose(choice) {
                    d.stop_link();
                    return Err(error);
                }
                if choice == Choice::Stop {
                    *cache = Cache::default();
                    *project = None;
                } else if let Some(anchor) = anchor {
                    *project = Some(anchor);
                }
            }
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
