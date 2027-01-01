//! Only the operator can connect to OBS. External API control requires
//! additional, explicit permission in the connected OBS panel.
use super::*;
use protocol::{Command, OutputChange, State};
use wire::Client;
use zeroize::Zeroizing;
#[path = "api.rs"]
mod access;
pub(crate) use access::ApiRequest;
mod panel;
mod protocol;
#[cfg(test)]
mod tests;
mod wire;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Scenes,
    Sources,
    Audio,
    Transitions,
    Access,
}
#[derive(Clone, Debug)]
enum Button {
    Connect,
    Disconnect,
    Tab(Tab),
    Request(Command),
    Arm(OutputChange),
    Confirm(OutputChange),
    Cancel,
}
#[derive(Default)]
struct Confirmation(Option<(OutputChange, Instant)>);
impl Confirmation {
    fn valid(&self, change: OutputChange, state: &State, now: Instant) -> bool {
        self.0.is_some_and(|(armed, at)| {
            armed == change && now.saturating_duration_since(at) < Duration::from_secs(6)
        }) && change.allowed(state)
    }
    fn consume(&mut self, change: OutputChange, state: &State, now: Instant) -> Result<Command> {
        let valid = self.valid(change, state, now);
        self.0 = None;
        ensure!(valid, "Confirmation expired or OBS status changed");
        Ok(Command::Output(change))
    }
}
pub(super) struct Panel {
    address: Field,
    password: Field,
    client: Option<Client>,
    state: Option<State>,
    remote: access::Access,
    confirmation: Confirmation,
    message: String,
    tab: Tab,
}
fn password_field(w: &mut Window, cx: &mut Context<Desk>) -> Field {
    cx.new(|cx| {
        InputState::new(w, cx)
            .masked(true)
            .placeholder("Server password")
    })
}
impl Panel {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            address: field("127.0.0.1:4455", "Server address", 1, w, cx),
            password: password_field(w, cx),
            client: None,
            state: None,
            remote: Default::default(),
            confirmation: Confirmation::default(),
            message: String::new(),
            tab: Tab::Scenes,
        }
    }
    fn reset(&mut self) {
        self.remote = Default::default();
        self.client = None;
        self.state = None;
        self.confirmation.0 = None;
    }
    pub(super) fn permission(&mut self, enable: bool) {
        if let Some(client) = &self.client {
            client.permit(enable);
        }
        if !enable {
            self.confirmation.0 = None;
        }
    }
    fn action(
        &mut self,
        btn: Button,
        enabled: bool,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<()> {
        self.message.clear();
        self.permission(enabled);
        if !matches!(btn, Button::Arm(_) | Button::Confirm(_)) {
            self.confirmation.0 = None;
        }
        // A local output decision takes precedence over pending external control.
        if matches!(
            &btn,
            Button::Arm(_)
                | Button::Confirm(_)
                | Button::Request(Command::Program(_) | Command::Cut(_))
        ) {
            self.remote = Default::default();
        }
        if !matches!(&btn, Button::Tab(Tab::Access)) {
            self.remote.pending = None;
        }
        let cmd = match btn {
            Button::Connect => {
                ensure!(self.client.is_none(), "OBS is already connected");
                let key = Zeroizing::new(value(&self.password, cx));
                // Replace the field as well as its undo history, even on failure.
                self.password = password_field(w, cx);
                let client = Client::connect(&value(&self.address, cx), key)?;
                client.permit(enabled);
                self.client = Some(client);
                return Ok(());
            }
            Button::Disconnect => {
                self.reset();
                return Ok(());
            }
            Button::Tab(tab) => {
                self.tab = tab;
                return Ok(());
            }
            Button::Cancel => return Ok(()),
            Button::Request(Command::Output(_)) => anyhow::bail!("Confirm this operation first"),
            Button::Request(c) => c,
            Button::Arm(change) => {
                ensure!(enabled, "OBS controls are locked");
                ensure!(
                    self.state.as_ref().is_some_and(|s| change.allowed(s)),
                    "Waiting for fresh OBS status"
                );
                self.confirmation.0 = Some((change, Instant::now()));
                return Ok(());
            }
            Button::Confirm(change) => {
                let state = self
                    .state
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("Not connected"))?;
                self.confirmation.consume(change, state, Instant::now())?
            }
        };
        ensure!(enabled, "OBS controls are locked");
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Not connected"))?;
        client.send(cmd)
    }
    pub(crate) fn dynamic_stream(&self, key: &str) -> Option<String> {
        let s = self.state.as_ref()?;
        let streaming = s.stream.active == Some(true);
        let rec = s.recording.active == Some(true);
        Some(match key {
            "stream_status" => {
                if streaming {
                    "Live".into()
                } else {
                    String::new()
                }
            }
            "stream_duration" => {
                crate::dynamic::duration(if streaming { s.stream.ms / 1000 } else { 0 })
            }
            "stream_recording_duration" => {
                crate::dynamic::duration(if rec { s.recording.ms / 1000 } else { 0 })
            }
            "stream_fps" if streaming => format!("{:.2}", s.fps),
            "stream_bitrate" if streaming && s.stream.ms > 0 => {
                (s.stream.bytes.saturating_mul(8) / s.stream.ms).to_string()
            }
            "stream_fps" | "stream_bitrate" => String::new(),
            _ => return None,
        })
    }
    fn indicator(&self) -> Option<(bool, bool)> {
        self.state.as_ref().map(|s| {
            (
                s.stream.active == Some(true),
                s.recording.active == Some(true),
            )
        })
    }
}

impl Desk {
    pub(super) fn tick_obs(&mut self, cx: &mut Context<Self>) {
        let visible = self.page == "OBS";
        let obs = &mut self.obs;
        if obs.client.is_none() {
            return;
        }
        let before = obs.indicator();
        let mut dirty = false;
        if let Some(snapshot) = obs.client.as_ref().and_then(Client::poll) {
            match snapshot {
                Ok(state) => obs.state = Some(state),
                Err(e) => {
                    obs.reset();
                    obs.message = e;
                    self.status = "OBS disconnected".into();
                }
            }
            dirty = visible || before != obs.indicator();
        }
        if let Some((change, _)) = obs.confirmation.0
            && !obs
                .state
                .as_ref()
                .is_some_and(|s| obs.confirmation.valid(change, s, Instant::now()))
        {
            obs.confirmation.0 = None;
            dirty = true;
        }
        dirty |= self.guard_obs_permissions();
        if dirty {
            cx.notify();
        }
    }
}
