// All WinRT and Core Audio objects live on this worker's MTA. The desk only
// exchanges a command and a small, sanitized snapshot with it.
use super::{Action, Info, Shared, executable, fade, unique};
use anyhow::{Context, Result, bail, ensure};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as State,
    },
    Win32::{
        Foundation::CloseHandle,
        Media::Audio::{
            AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2,
            IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
            eRender,
        },
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
    },
    core::{Interface, PWSTR},
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
fn active(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "Disconnected");
    Ok(())
}
macro_rules! wait {
    ($op:expr,$stop:expr) => {{
        active($stop)?;
        let op = $op?;
        let begin = Instant::now();
        while op.Status()?.0 == 0 {
            if begin.elapsed() > Duration::from_secs(3) || active($stop).is_err() {
                let _ = op.Cancel();
                bail!("Windows transport cancelled or timed out");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        op.GetResults()?
    }};
}
fn find(
    manager: &Manager,
    pinned: Option<(&Session, &'static str)>,
) -> Result<(Session, &'static str)> {
    let list = manager.GetSessions()?;
    let count = list.Size()?;
    ensure!(count <= 64, "Too many media sessions");
    unique(
        (0..count).map(|i| {
            let item = list.GetAt(i)?;
            let id = item.SourceAppUserModelId()?.to_string_lossy();
            Ok((item, id))
        }),
        pinned,
    )
}
fn timeline(s: &Session) -> Option<(u64, u64)> {
    let t = s.GetTimelineProperties().ok()?;
    let start = t.StartTime().ok()?.Duration;
    let length = t.EndTime().ok()?.Duration.checked_sub(start)?;
    let pos = t.Position().ok()?.Duration.checked_sub(start)?;
    if length <= 0 || !(0..=length).contains(&pos) {
        return None;
    }
    Some((pos as u64 / 10_000_000, length as u64 / 10_000_000))
}
struct Pinned {
    manager: Manager,
    session: Session,
    label: &'static str,
}
impl Pinned {
    fn info(&self) -> Result<Info> {
        find(&self.manager, Some((&self.session, self.label)))?;
        let info = self.session.GetPlaybackInfo()?;
        let state = info.PlaybackStatus()?;
        ensure!(state != State::Closed, "Spotify closed");
        let controls = info.Controls()?;
        Ok(Info {
            source: self.label,
            playing: state == State::Playing,
            timeline: timeline(&self.session),
            play: controls.IsPlayEnabled()?,
            pause: controls.IsPauseEnabled()?,
            next: controls.IsNextEnabled()?,
            previous: controls.IsPreviousEnabled()?,
        })
    }
    fn command(&self, action: Action, stop: &AtomicBool) -> Result<()> {
        active(stop)?;
        let info = self.info()?;
        ensure!(info.allows(action), "Command unavailable");
        let sent = match action {
            Action::Play if info.playing => true,
            Action::Pause if !info.playing => true,
            Action::Play => wait!(self.session.TryPlayAsync(), stop),
            Action::Pause => wait!(self.session.TryPauseAsync(), stop),
            Action::Previous => wait!(self.session.TrySkipPreviousAsync(), stop),
            Action::Next => wait!(self.session.TrySkipNextAsync(), stop),
            Action::Fade => {
                let volume = spotify_volume(stop)?;
                active(stop)?;
                ensure!(self.info()?.playing, "Playback stopped before fade");
                return fade::run(
                    &volume,
                    |duration| {
                        let begin = Instant::now();
                        while let Some(rem) = duration.checked_sub(begin.elapsed()) {
                            std::thread::sleep(rem.min(Duration::from_millis(10)));
                            active(stop)?;
                        }
                        Ok(())
                    },
                    || self.command(Action::Pause, stop),
                );
            }
        };
        ensure!(sent, "Command declined by Spotify");
        Ok(())
    }
}
pub(super) fn run(shared: &Shared, stop: &AtomicBool, rx: Receiver<Action>) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let _apartment = Apartment;
    let manager = wait!(Manager::RequestAsync(), stop);
    let (session, label) = find(&manager, None)?;
    let pinned = Pinned {
        session,
        label,
        manager,
    };
    loop {
        active(stop)?;
        let info = pinned.info()?;
        shared.lock().unwrap_or_else(|e| e.into_inner()).info = Some(info);
        match rx.recv_timeout(Duration::from_millis(850)) {
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => continue,
            Ok(action) => {
                let result = pinned.command(action, stop);
                let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                state.pending = None;
                state.message = match result {
                    Ok(()) => format!("{} accepted", action.label()),
                    Err(e) => format!("{} failed. {e}", action.label()),
                };
            }
        }
    }
}

struct Volume(ISimpleAudioVolume);
impl fade::Mixer for Volume {
    fn read(&self) -> Result<f32> {
        Ok(unsafe { self.0.GetMasterVolume()? })
    }
    fn write(&self, level: f32) -> Result<()> {
        // ISimpleAudioVolume is the *per-session* mixer. Never use endpoint volume.
        Ok(unsafe { self.0.SetMasterVolume(level, std::ptr::null())? })
    }
}
fn is_spotify_process(session: &IAudioSessionControl2) -> bool {
    let mut pid = 0;
    // AUDCLNT_S_NO_SINGLE_PROCESS is a success code but is not safe to adjust.
    let hr = unsafe { (session.vtable().GetProcessId)(session.as_raw(), &mut pid) };
    if hr.0 != 0 || pid == 0 {
        return false;
    }
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let mut buf = [0u16; 4096];
    let mut n = buf.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n)
    };
    let _ = unsafe { CloseHandle(process) };
    result.is_ok()
        && buf
            .get(..n as usize)
            .is_some_and(|path| executable(&String::from_utf16_lossy(path)))
}
fn spotify_volume(stop: &AtomicBool) -> Result<Volume> {
    let devices: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let active_devices = unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
    let count = unsafe { active_devices.GetCount()? };
    ensure!(count <= 64, "Too many render devices");
    let mut found = None;
    for i in 0..count {
        active(stop)?;
        let device = unsafe { active_devices.Item(i)? };
        let manager: IAudioSessionManager2 = unsafe { device.Activate(CLSCTX_ALL, None)? };
        let sessions = unsafe { manager.GetSessionEnumerator()? };
        let n = unsafe { sessions.GetCount()? };
        ensure!((0..=256).contains(&n), "Invalid session count");
        for j in 0..n {
            active(stop)?;
            let control: IAudioSessionControl2 = unsafe { sessions.GetSession(j)? }.cast()?;
            if unsafe { control.GetState()? } == AudioSessionStateActive
                && is_spotify_process(&control)
            {
                ensure!(
                    found.is_none(),
                    "Several active Spotify mixer sessions. Use Pause instead"
                );
                found = Some(Volume(control.cast()?));
            }
        }
    }
    found.context("No unique active Spotify.exe mixer session. Use Pause instead")
}
