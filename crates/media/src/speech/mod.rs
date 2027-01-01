//! Offline dictation. Device discovery and microphone activation are distinct,
//! explicit calls. A session retains just the latest completed phrase.
use anyhow::Result;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;
#[cfg(windows)]
mod sapi;

#[derive(Clone, Eq, PartialEq)]
pub struct Choice {
    id: String,
    name: String,
    ordinal: u32,
}
impl Choice {
    pub fn label(&self) -> &str {
        &self.name
    }
}

pub struct Devices {
    pub engines: Vec<Choice>,
    pub inputs: Vec<Choice>,
}

#[cfg(any(windows, test))]
fn desktop_token(id: &str, vendor: &str) -> bool {
    // The built-in Microsoft desktop dictation engines live under machine
    // Speech, not OneCore, Speech Server, a custom token or a user hive.
    let id = id.to_ascii_uppercase();
    let code = id
        .strip_prefix(r"HKEY_LOCAL_MACHINE\SOFTWARE\MICROSOFT\SPEECH\RECOGNIZERS\TOKENS\MS-")
        .and_then(|tail| tail.strip_suffix("-80-DESK"));
    matches!(vendor, "Microsoft" | "Microsoft Corporation")
        && code.is_some_and(|n| (3..=5).contains(&n.len()) && n.bytes().all(|c| c.is_ascii_digit()))
}

#[cfg(any(windows, test))]
fn unambiguous(list: &[Choice], choice: &Choice) -> bool {
    list.contains(choice)
        && list
            .iter()
            .filter(|c| c.name.eq_ignore_ascii_case(&choice.name) || c.id == choice.id)
            .count()
            == 1
}

/// Enumerate installed desktop tokens and WinMM endpoints, without opening
/// a recording device or instantiating a recognizer. Call off the UI thread.
pub fn devices() -> Result<Devices> {
    #[cfg(windows)]
    {
        sapi::devices()
    }
    #[cfg(not(windows))]
    anyhow::bail!("Requires Windows desktop speech recognition")
}

#[derive(Default)]
struct Mailbox {
    stop: AtomicBool,
    listening: AtomicBool,
    text: Mutex<Option<String>>,
}
impl Mailbox {
    #[cfg(any(windows, test))]
    fn publish(&self, phrase: String) {
        if phrase.len() <= 2048
            && !phrase.trim().is_empty()
            && let Ok(mut text) = self.text.lock()
            && !self.stop.load(Ordering::Acquire)
        {
            *text = Some(phrase);
        }
    }
    fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut text) = self.text.lock() {
            *text = None;
        }
    }
}

pub struct Session {
    mailbox: Arc<Mailbox>,
    worker: Option<JoinHandle<Result<()>>>,
}
impl Session {
    /// Starts only the exact pair returned by devices(), subject to a fresh
    /// check on the worker. There is no system-default or shared fallback.
    pub fn start(engine: Choice, input: Choice) -> Result<Self> {
        #[cfg(not(windows))]
        {
            let _ = (engine, input);
            anyhow::bail!("Requires Windows desktop speech recognition")
        }
        #[cfg(windows)]
        {
            let mailbox = Arc::new(Mailbox::default());
            let worker_mail = mailbox.clone();
            let worker = std::thread::Builder::new()
                .name("offline-dictation".into())
                .spawn(move || sapi::run(engine, input, &worker_mail))?;
            Ok(Self {
                mailbox,
                worker: Some(worker),
            })
        }
    }
    pub fn take(&self) -> Option<String> {
        let mut text = self.mailbox.text.lock().ok()?;
        if self.stopping() { None } else { text.take() }
    }
    pub fn stop(&self) {
        self.mailbox.cancel();
    }
    pub fn stopping(&self) -> bool {
        self.mailbox.stop.load(Ordering::Acquire)
    }
    pub fn listening(&self) -> bool {
        self.mailbox.listening.load(Ordering::Acquire) && !self.stopping()
    }
    pub fn finished(&self) -> bool {
        self.worker.as_ref().is_none_or(|t| t.is_finished())
    }
    pub fn close(mut self) -> Result<()> {
        self.stop();
        if let Some(t) = self.worker.take() {
            t.join()
                .map_err(|_| anyhow::anyhow!("Speech worker stopped unexpectedly"))??;
        }
        Ok(())
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_to_machine_desktop_tokens() {
        let prefix = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Recognizers\Tokens\";
        let id = format!("{prefix}MS-1033-80-DESK");
        assert!(desktop_token(&id, "Microsoft"));
        assert!(!desktop_token(&id, "Third party"));
        for other in [
            id.replace("HKEY_LOCAL_MACHINE", "HKEY_CURRENT_USER"),
            id.replace("Speech", "Speech_OneCore"),
            id.replace("1033", "en-US"),
            id.replace("DESK", "Cloud"),
            format!("{id}x"),
        ] {
            assert!(!desktop_token(&other, "Microsoft"));
        }
    }
    #[test]
    fn reject_removed_reordered_or_ambiguous_input() {
        let device = Choice {
            id: "A".into(),
            name: "Device".into(),
            ordinal: 1,
        };
        let same = std::slice::from_ref(&device);
        assert!(unambiguous(same, &device));
        let mut other = device.clone();
        other.ordinal = 2;
        assert!(!unambiguous(&[other.clone()], &device));
        other.id = "B".into();
        assert!(!unambiguous(&[device.clone(), other.clone()], &device));
        assert!(!unambiguous(&[other], &device));
    }
    #[test]
    fn bounded_latest_only_stop_discards_and_cannot_resume() {
        let m = Mailbox::default();
        m.publish("first".into());
        m.publish("second".into());
        m.publish("x".repeat(2049));
        assert_eq!(m.text.lock().unwrap().as_deref(), Some("second"));
        m.cancel();
        m.publish("after".into());
        assert!(m.text.lock().unwrap().is_none());
    }
}
