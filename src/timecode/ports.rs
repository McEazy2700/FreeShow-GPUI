//! Devices are opened only when the operator arms a specific port. Neither a
//! project nor a startup preference can connect to hardware on its own.
use super::{
    follower::{Mode, TIMEOUT},
    protocol::{Decoder, Packet, Rate},
};
use anyhow::{Context, Result, ensure};
use freeshow_controls::{
    Device,
    midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    time::Instant,
};

pub(super) struct Source {
    _port: Option<MidiInputConnection<()>>,
    _audio: Option<cpal::Stream>,
    pub messages: Receiver<(Instant, Packet)>,
    pub overflow: Arc<AtomicBool>,
}
impl Source {
    pub fn open(d: &Device, mode: Mode, rate: Rate) -> Result<Self> {
        if mode == Mode::Listen {
            let (tx, messages) = mpsc::sync_channel(64);
            let overflow = Arc::new(AtomicBool::new(false));
            let audio = super::audio::listen(d, rate, tx, overflow.clone())?;
            return Ok(Self {
                _port: None,
                _audio: Some(audio),
                messages,
                overflow,
            });
        }
        let mut input = MidiInput::new("FreeShow timecode input")?;
        input.ignore(Ignore::ActiveSense);
        let port = input
            .ports()
            .into_iter()
            .find(|p| p.id() == d.id && input.port_name(p).ok().as_ref() == Some(&d.name))
            .context("MIDI input disconnected. Scan again.")?;
        let (tx, messages) = mpsc::sync_channel(64);
        let overflow = Arc::new(AtomicBool::new(false));
        let dropped = overflow.clone();
        let mut decoder = Decoder::default();
        let mut last = Instant::now();
        let connection = input
            .connect(
                &port,
                "FreeShow timecode",
                move |_, bytes, _| {
                    let now = Instant::now();
                    if bytes.first() == Some(&0xf1) {
                        if now.duration_since(last) > TIMEOUT {
                            decoder = Decoder::default();
                        }
                        last = now;
                    }
                    if let Some(message) = decoder.decode(bytes)
                        && mode.accepts(message)
                        && tx.try_send((now, message)).is_err()
                    {
                        dropped.store(true, Ordering::Release);
                    }
                },
                (),
            )
            .map_err(|e| anyhow::anyhow!("Cannot open timecode input: {e}"))?;
        Ok(Self {
            _port: Some(connection),
            _audio: None,
            messages,
            overflow,
        })
    }
    #[cfg(test)]
    pub fn fixture() -> (Self, SyncSender<(Instant, Packet)>) {
        let (tx, messages) = mpsc::sync_channel(64);
        (
            Self {
                _port: None,
                _audio: None,
                messages,
                overflow: Arc::default(),
            },
            tx,
        )
    }
}

#[derive(Clone, Copy)]
struct Epoch {
    at: Instant,
    pos: u64,
}
pub(super) struct Sender {
    control: SyncSender<Option<Epoch>>,
    failed: Receiver<String>,
    last: Option<Epoch>,
    stop: Arc<AtomicBool>,
}
impl Sender {
    pub fn open(d: &Device, rate: Rate) -> Result<Self> {
        let output = MidiOutput::new("FreeShow timecode output")?;
        let port = output
            .ports()
            .into_iter()
            .find(|p| p.id() == d.id && output.port_name(p).ok().as_ref() == Some(&d.name))
            .context("MIDI output disconnected. Scan again.")?;
        let conn = output
            .connect(&port, "FreeShow timecode")
            .map_err(|e| anyhow::anyhow!("Cannot open timecode output: {e}"))?;
        let (control, commands) = mpsc::sync_channel(4);
        let (error, failed) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        std::thread::Builder::new()
            .name("MTC output".into())
            .spawn(move || {
                if let Err(e) = stream(conn, rate, commands, &stopping) {
                    let _ = error.try_send(e.to_string());
                }
            })?;
        Ok(Self {
            control,
            failed,
            last: None,
            stop,
        })
    }
    pub fn set(&mut self, pos: Option<u64>) -> Result<()> {
        if let Ok(message) = self.failed.try_recv() {
            anyhow::bail!("MIDI timecode failed: {message}");
        }
        let now = Instant::now();
        if self.last.is_none() && pos.is_none() {
            return Ok(());
        }
        if let (Some(old), Some(p)) = (self.last, pos) {
            let d = now.duration_since(old.at).as_millis() as u64;
            if d < 100 && (old.pos + d).abs_diff(p) < 10 {
                return Ok(());
            }
        }
        self.last = pos.map(|pos| Epoch { at: now, pos });
        self.control
            .try_send(self.last)
            .context("MIDI timecode output unavailable")?;
        Ok(())
    }
}
impl Drop for Sender {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Quarter frames are sent from a monotonic, absolute schedule. GPUI redraws
/// need not run at 120 Hz. Heartbeats expire if the operator thread stalls.
fn stream(
    mut conn: MidiOutputConnection,
    rate: Rate,
    commands: Receiver<Option<Epoch>>,
    stop: &AtomicBool,
) -> Result<()> {
    let mut epoch: Option<Epoch> = None;
    let mut heartbeat = Instant::now();
    let mut index = 0;
    let mut first = 0;
    let mut position = 0;
    while !stop.load(Ordering::Acquire) {
        let command = if let Some(origin) = epoch {
            let due = origin.at + rate.quarter(index);
            match commands.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(msg) => msg,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let now = Instant::now();
                    ensure!(now.duration_since(heartbeat) <= TIMEOUT, "Timeline stalled");
                    if now.saturating_duration_since(due) > rate.quarter(4) {
                        // Skip stale partial cycles instead of a burst of late messages.
                        index = (rate.frame(now.duration_since(origin.at).as_millis() as u64) * 4)
                            .div_ceil(8)
                            * 8;
                        if origin.at + rate.quarter(index + 4) < now {
                            index += 8;
                        }
                        continue;
                    }
                    position = first + index / 4;
                    let label = rate.label(first + index / 8 * 2);
                    conn.send(&label.piece((index % 8) as u8))?;
                    index += 1;
                    continue;
                }
            }
        } else if let Ok(msg) = commands.recv() {
            msg
        } else {
            break;
        };
        if stop.load(Ordering::Acquire) {
            break;
        }
        match command {
            Some(next) => {
                heartbeat = next.at;
                if let Some(old) = epoch {
                    let expected = old.pos + next.at.duration_since(old.at).as_millis() as u64;
                    if expected.abs_diff(next.pos) < 10 {
                        continue;
                    }
                }
                epoch = Some(next);
                index = 0;
                first = rate.frame(next.pos);
                position = first;
                conn.send(&rate.label(first).full())?;
            }
            None => {
                if epoch.take().is_some() {
                    conn.send(&rate.label(position).full())?;
                }
            }
        }
    }
    if epoch.is_some() {
        conn.send(&rate.label(position).full())?;
    }
    Ok(())
}
