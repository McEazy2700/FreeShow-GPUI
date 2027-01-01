//! The local operator owns session discovery, attachment and one-shot API consent.
//! A project or a remote request can never perform these steps.
use super::*;
use crate::recording::Grant;
use anyhow::Context as _;
pub(crate) use freeshow_controls::spotify::Action;
use freeshow_controls::spotify::{Player, Snapshot};
mod view;

#[derive(Debug, Copy, Clone)]
enum Button {
    Scan,
    Attach,
    Disconnect,
    Local(Action),
    Review(Action),
    Allow(Action),
    Revoke,
}
#[derive(Default)]
struct Permission {
    review: Option<(Action, u64)>,
    allowed: Option<(Action, Grant<Action>)>,
}
impl Permission {
    fn refresh(&mut self, generation: Option<u64>, now: Instant) -> bool {
        let invalid = self.review.is_some_and(|(_, id)| Some(id) != generation)
            || self
                .allowed
                .as_ref()
                .is_some_and(|(_, g)| !g.current(generation, now));
        if invalid {
            *self = Self::default()
        }
        invalid
    }
    fn review(&mut self, action: Action, id: u64) {
        self.allowed = None;
        self.review = Some((action, id));
    }
    fn allow(&mut self, action: Action, id: u64) -> Result<()> {
        self.allowed = None;
        ensure!(
            self.review.take() == Some((action, id)),
            "Review this action again"
        );
        self.allowed = Some((action, Grant::new(id, action)));
        Ok(())
    }
    fn redeem(&mut self, action: Action, id: u64, queued: Instant, now: Instant) -> Result<()> {
        let (_, grant) = self
            .allowed
            .take()
            .context("Allow this action once at Settings → Spotify desktop")?;
        ensure!(
            grant.redeem(id, queued, now)? == action,
            "Action does not match local approval"
        );
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct Panel {
    player: Option<Player>,
    state: Snapshot,
    attached: bool,
    approval: Permission,
    error: String,
}
impl Panel {
    pub(super) fn disconnect(&mut self) {
        *self = Self::default()
    }
    fn ensure_ready(&self, action: Action) -> Result<&Player> {
        ensure!(self.attached, "Select the local Spotify session first");
        let player = self.player.as_ref().context("Session unavailable")?;
        let state = player.snapshot();
        ensure!(
            state.pending.is_none() && state.info.is_some_and(|i| i.allows(action)),
            "Command unavailable"
        );
        Ok(player)
    }
    fn poll(&mut self, enabled: bool, api: Option<u64>) -> bool {
        let Some(player) = self.player.as_ref() else {
            return false;
        };
        if !enabled {
            self.disconnect();
            return true;
        }
        let new = player.snapshot();
        let changed = self.state != new;
        if changed {
            if new.lost {
                self.attached = false;
                self.approval = Permission::default();
            }
            self.state = new;
        }
        self.approval.refresh(api, Instant::now()) || changed
    }
}
impl Desk {
    pub(crate) fn tick_spotify(&mut self) -> bool {
        if self.spotify.player.is_none() {
            return false;
        }
        let active = self.page == "Spotify" && !self.locked;
        let api = self.api_running().then(|| self.api_generation());
        self.spotify.poll(active, api)
    }
    fn spotify_button(&mut self, button: Button) -> Result<()> {
        if matches!(button, Button::Disconnect) {
            self.spotify.disconnect();
            return Ok(());
        }
        ensure!(
            !self.locked && self.page == "Spotify",
            "Open Spotify desktop on an unlocked desk"
        );
        self.tick_spotify();
        self.spotify.error.clear();
        let generation = self.api_running().then(|| self.api_generation());
        let panel = &mut self.spotify;
        match button {
            Button::Scan => {
                panel.disconnect();
                panel.player = Some(Player::scan()?);
            }
            Button::Attach => {
                ensure!(
                    !panel.attached && panel.state.info.is_some() && !panel.state.lost,
                    "Scan for a live Spotify session first"
                );
                panel.attached = true;
            }
            Button::Disconnect => unreachable!(),
            Button::Local(action) => {
                panel.approval = Permission::default();
                panel.ensure_ready(action)?.send(action)?;
            }
            Button::Review(action) => {
                panel.ensure_ready(action)?;
                panel
                    .approval
                    .review(action, generation.context("Start the local API first")?);
            }
            Button::Allow(action) => {
                panel.ensure_ready(action)?;
                panel
                    .approval
                    .allow(action, generation.context("Start the local API first")?)?;
            }
            Button::Revoke => panel.approval = Permission::default(),
        }
        self.tick_spotify();
        Ok(())
    }
    pub(crate) fn api_spotify(
        &mut self,
        action: Action,
        queued: Instant,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.tick_spotify();
        ensure!(
            !self.locked && self.page == "Spotify" && self.api_running(),
            "Local Spotify control unavailable"
        );
        let id = self.api_generation();
        cx.notify();
        self.spotify
            .approval
            .redeem(action, id, queued, Instant::now())?;
        self.spotify.ensure_ready(action)?.send(action)?;
        self.spotify.error.clear();
        self.tick_spotify();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::{Action, Instant, Panel, Permission};
    use std::time::Duration;
    #[test]
    fn approvals_are_exact_single_use_and_require_later_requests() {
        let mut p = Permission::default();
        let before = Instant::now() - Duration::from_secs(1);
        assert!(p.allow(Action::Play, 1).is_err());
        for (requested, generation, old) in [
            (Action::Pause, 1, false),
            (Action::Play, 2, false),
            (Action::Play, 1, true),
            (Action::Play, 1, false),
        ] {
            p.review(Action::Play, 1);
            p.allow(Action::Play, 1).unwrap();
            let now = Instant::now() + Duration::from_secs(1);
            assert_eq!(
                p.redeem(requested, generation, if old { before } else { now }, now)
                    .is_ok(),
                requested == Action::Play && generation == 1 && !old
            );
            assert!(p.redeem(Action::Play, 1, now, now).is_err());
        }
    }
    #[test]
    fn restart_timeout_and_disconnect_clear_permission() {
        let mut d = Panel::default();
        for (id, seconds) in [(None, 0), (Some(5), 0), (Some(4), 31)] {
            d.approval.review(Action::Fade, 4);
            d.approval.allow(Action::Fade, 4).unwrap();
            assert!(
                d.approval
                    .refresh(id, Instant::now() + Duration::from_secs(seconds))
            );
            assert!(d.approval.allowed.is_none());
        }
        d.approval.review(Action::Next, 4);
        d.disconnect();
        assert!(d.approval.review.is_none());
        assert!(d.ensure_ready(Action::Next).is_err());
    }
}
