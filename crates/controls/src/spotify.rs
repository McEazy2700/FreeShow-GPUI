//! Explicit local transport only. Never query media properties, artwork or account data.
use anyhow::{Result, ensure};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::SyncSender,
};
use std::time::Duration;
#[cfg(any(test, windows))]
mod fade;
#[cfg(windows)]
mod native;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Play,
    Pause,
    Next,
    Previous,
    Fade,
}
impl Action {
    pub fn parse(data: &serde_json::Value) -> Result<Self> {
        ensure!(
            data.as_object().is_some_and(|o| o.len() == 1),
            "Expected a transport command without arguments"
        );
        Ok(match data["action"].as_str() {
            Some("spotify_play") => Self::Play,
            Some("spotify_pause") => Self::Pause,
            Some("spotify_next") => Self::Next,
            Some("spotify_previous") => Self::Previous,
            Some("spotify_fade_out") => Self::Fade,
            _ => anyhow::bail!("Unknown Spotify transport"),
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Next => "Next",
            Self::Previous => "Previous",
            Self::Fade => "Fade & pause",
        }
    }
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub source: &'static str,
    pub playing: bool,
    pub timeline: Option<(u64, u64)>,
    pub play: bool,
    pub pause: bool,
    pub next: bool,
    pub previous: bool,
}
impl Info {
    pub fn allows(self, a: Action) -> bool {
        match a {
            Action::Play => self.play || self.playing,
            Action::Pause => self.pause || !self.playing,
            Action::Next => self.next,
            Action::Previous => self.previous,
            Action::Fade => self.playing && self.pause,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub info: Option<Info>,
    pub pending: Option<Action>,
    pub lost: bool,
    pub message: String,
}
type Shared = Arc<Mutex<Snapshot>>;
pub struct Player {
    shared: Shared,
    cancel: Arc<AtomicBool>,
    tx: Option<SyncSender<Action>>,
    done: std::sync::mpsc::Receiver<()>,
}
impl Player {
    #[cfg(not(windows))]
    pub fn scan() -> Result<Self> {
        anyhow::bail!("Windows desktop required")
    }
    #[cfg(windows)]
    pub fn scan() -> Result<Self> {
        let shared = Shared::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let (notify, done) = std::sync::mpsc::sync_channel(1);
        let worker = shared.clone();
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("local-transport".into())
            .spawn(move || {
                if let Err(err) = native::run(&worker, &stop, rx) {
                    let mut state = worker.lock().unwrap_or_else(|e| e.into_inner());
                    state.lost = true;
                    state.info = None;
                    state.pending = None;
                    state.message = format!("Session unavailable. {err}");
                }
                let _ = notify.send(());
            })?;
        Ok(Self {
            shared,
            cancel,
            tx: Some(tx),
            done,
        })
    }
    pub fn snapshot(&self) -> Snapshot {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub fn send(&self, action: Action) -> Result<()> {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(
            !state.lost && state.info.is_some_and(|s| s.allows(action)),
            "Unavailable on the selected session"
        );
        ensure!(
            state.pending.is_none(),
            "Wait for the active transport command"
        );
        ensure!(
            self.tx
                .as_ref()
                .is_some_and(|tx| tx.try_send(action).is_ok()),
            "Session disconnected"
        );
        state.pending = Some(action);
        state.message.clear();
        Ok(())
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.tx.take();
        // Wake idle workers immediately. Allow a fading worker time to restore its
        // session, but never let a stuck system service block the desk indefinitely.
        let _ = self.done.recv_timeout(Duration::from_millis(350));
    }
}

#[cfg(any(test, windows))]
fn source(id: &str) -> Option<&'static str> {
    if id.eq_ignore_ascii_case("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify") {
        Some("Spotify · Microsoft Store")
    } else if id.eq_ignore_ascii_case("Spotify") || executable(id) {
        Some("Spotify · Desktop")
    } else {
        None
    }
}
#[cfg(any(test, windows))]
fn executable(path: &str) -> bool {
    path.rsplit('\\')
        .next()
        .is_some_and(|v| v.eq_ignore_ascii_case("Spotify.exe"))
}

#[cfg(any(test, windows))]
fn unique<T: PartialEq>(
    sessions: impl Iterator<Item = Result<(T, String)>>,
    pinned: Option<(&T, &'static str)>,
) -> Result<(T, &'static str)> {
    let mut found = None;
    for session in sessions {
        let (item, id) = session?;
        let Some(label) = source(&id) else { continue };
        ensure!(
            found.is_none(),
            "Close duplicate Spotify sessions and scan again"
        );
        ensure!(
            pinned.is_none_or(|(old, previous)| *old == item && previous == label),
            "Spotify session changed. Scan again"
        );
        found = Some((item, label));
    }
    found.ok_or_else(|| anyhow::anyhow!("No Spotify desktop session exposed by Windows"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_spotify_identities_no_browser_or_substring() {
        assert!(source(r"C:\Test\Spotify.EXE").is_some());
        assert!(source("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify").is_some());
        for id in [
            "Spotify Web Player",
            "NotSpotify.exe",
            "chrome.exe",
            "Spotify.exe.browser",
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Other",
        ] {
            assert!(source(id).is_none());
        }
        assert!(!executable("Spotify"));
    }
    #[test]
    fn same_id_replacement_is_not_the_same_session() {
        let media = |id: u32| Ok((id, "Spotify.exe".to_owned()));
        let (selected, label) =
            unique([Ok((1, "Browser".to_owned())), media(2)].into_iter(), None).unwrap();
        let pinned = Some((&selected, label));
        assert_eq!(selected, 2);
        assert!(unique([media(2)].into_iter(), pinned).is_ok());
        assert!(unique([media(3)].into_iter(), pinned).is_err());
        assert!(unique([media(2), media(3)].into_iter(), pinned).is_err());
        assert!(unique([media(2), media(3)].into_iter(), None).is_err());
        assert!(unique(std::iter::empty(), pinned).is_err());
    }
    #[test]
    fn at_most_one_in_flight_and_no_implicit_target() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let (_, done) = std::sync::mpsc::sync_channel(1);
        let p = Player {
            shared: Shared::default(),
            cancel: Arc::new(false.into()),
            tx: Some(tx),
            done,
        };
        assert!(p.send(Action::Play).is_err());
        p.shared.lock().unwrap().info = Some(Info {
            source: "Test",
            playing: true,
            timeline: None,
            play: false,
            pause: true,
            previous: true,
            next: false,
        });
        assert!(p.send(Action::Next).is_err());
        p.send(Action::Fade).unwrap();
        assert_eq!(rx.try_recv().unwrap(), Action::Fade);
        assert!(p.send(Action::Previous).is_err());
        assert!(rx.try_recv().is_err());
    }
}
