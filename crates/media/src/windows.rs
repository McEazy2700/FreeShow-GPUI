//! WinRT owns demux, decode, clock and audio sync. Copy only frames that are
//! requested by the player worker, reusing the same two Direct3D surfaces.
use super::{Control, Endpoint, Frame, Status, output, readback::Seek};
use anyhow::{Context as _, Result, ensure};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{cell::Cell, time::Instant};
use windows::{
    Devices::Enumeration::{
        DeviceClass, DeviceInformation, DeviceInformationUpdate, DeviceWatcher,
    },
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Graphics::DirectX::Direct3D11::IDirect3DSurface,
    Media::{
        Core::MediaSource,
        Playback::{MediaPlaybackSession, MediaPlayer, MediaPlayerFailedEventArgs},
    },
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                IDXGISurface,
            },
        },
        System::WinRT::{
            Direct3D11::CreateDirect3D11SurfaceFromDXGISurface, RO_INIT_MULTITHREADED,
            RoInitialize, RoUninitialize,
        },
    },
    core::{HSTRING, IInspectable, Interface},
};

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self> {
        // Each media or enumeration worker owns a separate MTA initialization.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // The worker that initialized this apartment owns all of its objects.
        unsafe { RoUninitialize() }
    }
}
fn devices() -> Result<Vec<(Endpoint, DeviceInformation)>> {
    let all = DeviceInformation::FindAllAsyncDeviceClass(DeviceClass::AudioRender)?.get()?;
    let mut devices = Vec::new();
    for i in 0..all.Size()?.min(256) {
        let device = all.GetAt(i)?;
        if device.IsEnabled()?
            && let Ok(info) = Endpoint::new(device.Id()?.to_string(), device.Name()?.to_string())
        {
            devices.push((info, device));
        }
    }
    Ok(devices)
}

pub(super) fn outputs() -> Result<Vec<Endpoint>> {
    let _apartment = Apartment::enter()?;
    Ok(devices()?.into_iter().map(|(d, _)| d).collect())
}

// Only named sessions own a watcher. A callback may race shutdown, so it
// holds no COM handles and never talks to the media player or the GPUI desk.
struct Watch {
    watcher: DeviceWatcher,
    pin: Endpoint,
    removed: Arc<AtomicBool>,
}
impl Watch {
    fn start(pin: &Endpoint) -> Result<Self> {
        let watcher = DeviceInformation::CreateWatcherDeviceClass(DeviceClass::AudioRender)?;
        let removed = Arc::new(AtomicBool::new(false));
        let flag = removed.clone();
        let id = HSTRING::from(pin.id());
        // Register the full discovery lifecycle before Start as required
        // by DeviceWatcher. Only removal of this endpoint stops playback.
        watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
            |_, _| Ok(()),
        ))?;
        watcher.Updated(
            &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| Ok(())),
        )?;
        watcher.Removed(
            &TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
                if update.ok()?.Id()? == id {
                    flag.store(true, Ordering::Release);
                }
                Ok(())
            }),
        )?;
        watcher.Start()?;
        Ok(Self {
            watcher,
            pin: pin.clone(),
            removed,
        })
    }
    fn check(&self) -> Result<()> {
        if self.removed.load(Ordering::Acquire) {
            return Err(self.pin.failure("was disconnected").into());
        }
        Ok(())
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
    }
}

#[derive(Default)]
struct Events {
    frame: AtomicBool,
    #[cfg(test)]
    suppress_frame_events: AtomicBool,
    seek_complete: AtomicBool,
    failed: AtomicBool,
    ended: AtomicBool,
}
pub(super) struct Backend {
    player: MediaPlayer,
    session: MediaPlaybackSession,
    events: Arc<Events>,
    awaiting: Cell<Option<Seek>>,
    video: bool,
    surface: Option<Surface>,
    watch: Option<Watch>,
    stream_cancel: Option<Arc<AtomicBool>>,
    _apartment: Apartment,
}

impl Backend {
    pub fn open(
        uri: &str,
        video: bool,
        volume: u8,
        device: Option<&Endpoint>,
        cancelled: &AtomicBool,
    ) -> Result<Self> {
        Self::start(Some(uri), None, video, volume, device, cancelled)
    }
    pub fn stream(
        input: super::stream::Input,
        volume: u8,
        device: Option<&Endpoint>,
    ) -> Result<Self> {
        let flag = input.cancel.clone();
        Self::start(None, Some(input), false, volume, device, &flag)
    }

    fn start(
        uri: Option<&str>,
        input: Option<super::stream::Input>,
        video: bool,
        volume: u8,
        device: Option<&Endpoint>,
        cancelled: &AtomicBool,
    ) -> Result<Self> {
        let apartment = Apartment::enter()?;
        let events = Arc::new(Events::default());
        let player = MediaPlayer::new()?;
        let session = player.PlaybackSession()?;
        player.SetAutoPlay(false)?;
        // Leave AudioDevice unset for the Windows default. Explicit routes
        // must resolve to an enabled render endpoint before loading the URI.
        let watch = device
            .map(|pin| Watch::start(pin).map_err(|_| pin.failure("cannot be monitored by Windows")))
            .transpose()?;
        if let Some(pin) = device {
            let endpoint = output::resolve(pin, devices())?;
            player
                .SetAudioDevice(&endpoint)
                .map_err(|_| pin.failure("could not be assigned by Windows"))?;
            let assigned = player
                .AudioDevice()
                .and_then(|d| d.Id())
                .map_err(|_| pin.failure("could not be verified by Windows"))?;
            if assigned.to_string() != pin.id() {
                return Err(pin.failure("was not selected by Windows").into());
            }
        }
        player.SetVolume(volume as f64 / 100.)?;
        player.SetIsLoopingEnabled(video)?;
        player.SetIsMuted(video)?;
        if video {
            player.SetIsVideoFrameServerEnabled(true)?;
            let flag = events.clone();
            session.SeekCompleted(
                &TypedEventHandler::<MediaPlaybackSession, IInspectable>::new(move |_, _| {
                    // A notification queued before completion can still refer
                    // to the outgoing sample. If WinRT sends no newer event,
                    // tick explicitly requests the held post-seek sample.
                    flag.frame.store(false, Ordering::Release);
                    flag.seek_complete.store(true, Ordering::Release);
                    Ok(())
                }),
            )?;
            let flag = events.clone();
            player.VideoFrameAvailable(&TypedEventHandler::<MediaPlayer, IInspectable>::new(
                move |_, _| {
                    #[cfg(test)]
                    if flag.suppress_frame_events.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    flag.frame.store(true, Ordering::Release);
                    Ok(())
                },
            ))?;
        }
        let flag = events.clone();
        player.MediaFailed(
            &TypedEventHandler::<MediaPlayer, MediaPlayerFailedEventArgs>::new(move |_, _| {
                flag.failed.store(true, Ordering::Release);
                Ok(())
            }),
        )?;
        let flag = events.clone();
        player.MediaEnded(&TypedEventHandler::<MediaPlayer, IInspectable>::new(
            move |_, _| {
                flag.ended.store(true, Ordering::Release);
                Ok(())
            },
        ))?;
        let stream_cancel = input.as_ref().map(|s| s.cancel.clone());
        let source = if let Some(input) = input {
            audio_source(input)?
        } else {
            MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(
                uri.context("Missing media file")?,
            ))?)?
        };
        player.SetSource(&source)?;
        if let Some(watch) = &watch {
            watch.check()?;
        }
        output::before_play(cancelled)?;
        player.Play()?;
        Ok(Self {
            player,
            session,
            events,
            video,
            awaiting: Cell::new(None),
            surface: None,
            watch,
            stream_cancel,
            _apartment: apartment,
        })
    }
    fn set_position(&self, ms: u64) -> Result<()> {
        self.events.ended.store(false, Ordering::Release);
        self.events.frame.store(false, Ordering::Release);
        self.events.seek_complete.store(false, Ordering::Release);
        self.session.SetPosition(TimeSpan {
            Duration: ms.saturating_mul(10000).min(i64::MAX as u64) as i64,
        })?;
        Ok(())
    }

    pub fn control(&self, command: Control) -> Result<()> {
        match command {
            Control::Pause(true) => self.player.Pause()?,
            Control::Pause(false) => {
                if let Some(seek) = self.awaiting.take()
                    && seek.priming
                {
                    self.set_position(seek.target)?;
                }
                self.player.Play()?;
            }
            Control::Volume(v) => self.player.SetVolume(v as f64 / 100.)?,
            Control::Mute(m) => self.player.SetIsMuted(m)?,
            Control::Repeat(r) => self.player.SetIsLoopingEnabled(r)?,
            Control::Seek(ms) => {
                if self.video {
                    self.awaiting.set(Some(Seek::new(ms, Instant::now())));
                }
                self.set_position(ms)?;
            }
        }
        Ok(())
    }
    pub fn position(&self, state: &mut Status) {
        if let Some(seek) = self.awaiting.get() {
            state.position_ms = seek.target;
        } else if let Ok(t) = self.session.Position() {
            state.position_ms = t.Duration.max(0) as u64 / 10000;
        }
        if let Ok(t) = self.session.NaturalDuration() {
            state.duration_ms = t.Duration.max(0) as u64 / 10000;
        }
    }
    pub fn tick(&mut self, state: &mut Status) -> Result<Option<Frame>> {
        if let Some(watch) = &self.watch {
            watch.check()?;
        }
        ensure!(
            !self.events.failed.load(Ordering::Acquire),
            "Windows could not play this file. Check its format and installed codecs."
        );
        if self.events.ended.swap(false, Ordering::AcqRel) && !state.repeat {
            state.ended = true;
        }
        let ready = if let Some(seek) = self.awaiting.get()
            && state.paused
        {
            let completed = self.events.seek_complete.load(Ordering::Acquire);
            let now = Instant::now();
            if seek.priming {
                if let Some(restored) = seek.restore(now, completed) {
                    self.set_position(restored.target)?;
                    self.awaiting.set(Some(restored));
                }
                return Ok(None);
            }
            let available = self.events.frame.swap(false, Ordering::AcqRel);
            if !seek.can_probe(now, completed, available) {
                return Ok(None);
            }
            let position = self.session.Position()?.Duration.max(0) as u64 / 10000;
            position.abs_diff(seek.target) <= 100
        } else {
            self.awaiting.set(None);
            self.events.frame.swap(false, Ordering::AcqRel)
        };
        if !ready {
            return Ok(None);
        }
        let w = self.session.NaturalVideoWidth()?;
        let h = self.session.NaturalVideoHeight()?;
        if w == 0 || h == 0 {
            return Ok(None);
        }
        let scale = (1920. / w as f64).min(1080. / h as f64).min(1.);
        let size = (
            ((w as f64 * scale).round() as u32).clamp(1, 1920),
            ((h as f64 * scale).round() as u32).clamp(1, 1080),
        );
        if self.surface.as_ref().is_none_or(|s| s.size != size) {
            self.surface = Some(Surface::new(size).context("Create video texture")?);
        }
        let copy = self
            .surface
            .as_ref()
            .unwrap()
            .frame(&self.player, state.paused);
        if let Some(seek) = self.awaiting.get() {
            let Some(frame) = super::readback::after_seek(copy, seek.started.elapsed())? else {
                let duration = self
                    .session
                    .NaturalDuration()
                    .map_or(0, |v| v.Duration.max(0) as u64 / 10000);
                if let Some((prime, position)) = seek.retry(Instant::now(), duration) {
                    self.set_position(position)?;
                    self.awaiting.set(Some(prime));
                }
                return Ok(None);
            };
            let position = self.session.Position()?.Duration.max(0) as u64 / 10000;
            if position.abs_diff(seek.target) > 100 {
                return Ok(None);
            }
            self.awaiting.set(None);
            return Ok(Some(frame));
        }
        let frame = copy?;
        // Ignore a late empty notification after a successful held probe.
        if state.paused && !super::readback::written(&frame) {
            return Ok(None);
        }
        Ok(Some(frame))
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        if let Some(flag) = &self.stream_cancel {
            flag.store(true, Ordering::Release);
        }
        let _ = self.player.Close();
    }
}

// WinRT receives already delimited audio samples from a bounded queue.
// The callback captures no COM object, URI, credentials or GPUI state.
fn audio_source(input: super::stream::Input) -> Result<MediaSource> {
    use windows::Media::{
        Core::{
            AudioStreamDescriptor, MediaStreamSample, MediaStreamSource,
            MediaStreamSourceSampleRequestedEventArgs,
        },
        MediaProperties::AudioEncodingProperties,
    };
    use windows::Storage::Streams::DataWriter;
    let properties = AudioEncodingProperties::CreateMp3(input.rate, input.channels, input.bitrate)?;
    let descriptor = AudioStreamDescriptor::Create(&properties)?;
    let source = MediaStreamSource::CreateFromDescriptor(&descriptor)?;
    source.SetCanSeek(false)?;
    source.SetBufferTime(TimeSpan {
        Duration: 2_500_000,
    })?;
    let input = std::sync::Mutex::new(input);
    source.SampleRequested(&TypedEventHandler::<
        MediaStreamSource,
        MediaStreamSourceSampleRequestedEventArgs,
    >::new(move |_, args| {
        let request = args.ok()?.Request()?;
        let Some(packet) = input.lock().ok().and_then(|mut i| i.next()) else {
            return request.SetSample(None::<&MediaStreamSample>);
        };
        let writer = DataWriter::new()?;
        writer.WriteBytes(&packet.data)?;
        let start = (packet.start_ns / 100) as i64;
        let sample = MediaStreamSample::CreateFromBuffer(
            &writer.DetachBuffer()?,
            TimeSpan { Duration: start },
        )?;
        sample.SetDuration(TimeSpan {
            Duration: (packet.end_ns / 100) as i64 - start,
        })?;
        request.SetSample(&sample)
    }))?;
    Ok(MediaSource::CreateFromMediaStreamSource(&source)?)
}

struct Surface {
    size: (u32, u32),
    context: ID3D11DeviceContext,
    target: ID3D11Texture2D,
    target_view: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
    surface: IDirect3DSurface,
}
impl Surface {
    fn new(size: (u32, u32)) -> Result<Self> {
        // All pointers refer to initialized local storage. D3D returns owned
        // interfaces and the surface retains the backing texture.
        unsafe {
            let mut device = None;
            let mut context = None;
            for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                let result = D3D11CreateDevice(
                    None,
                    kind,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                );
                if result.is_ok() {
                    break;
                }
                if kind == D3D_DRIVER_TYPE_WARP {
                    result?;
                }
            }
            let device = device.context("D3D device unavailable")?;
            let context = context.context("D3D context unavailable")?;
            let lock: ID3D11Multithread = context.cast()?;
            let _ = lock.SetMultithreadProtected(true);
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut target = None;
            device.CreateTexture2D(&desc, None, Some(&mut target))?;
            let target = target.context("Missing texture")?;
            let mut view = None;
            device.CreateRenderTargetView(&target, None, Some(&mut view))?;
            let target_view = view.context("Missing readback render target view")?;
            let dxgi: IDXGISurface = target.cast()?;
            let surface = CreateDirect3D11SurfaceFromDXGISurface(&dxgi)?.cast()?;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            Ok(Self {
                size,
                context,
                target,
                target_view,
                staging: staging.context("Missing readback texture")?,
                surface,
            })
        }
    }
    fn frame(&self, player: &MediaPlayer, paused: bool) -> Result<Frame> {
        if paused {
            // CopyFrameToVideoSurface can report success before WinRT has
            // delivered a sample. Clear the reused texture so a no-op cannot
            // pass off pixels from the previous position as a fresh frame.
            // The view owns this target on the same protected D3D context.
            unsafe {
                self.context
                    .ClearRenderTargetView(&self.target_view, &[0.; 4])
            };
        }
        player.CopyFrameToVideoSurface(&self.surface)?;
        let (width, height) = self.size;
        let line = 4 * width as usize;
        let mut bgra = Vec::with_capacity(line * height as usize);
        // The staging texture has the same size and format as target. Map
        // synchronizes the copy. Only visible pixels are read, excluding pitch
        // padding, and no reference survives Unmap.
        unsafe {
            self.context.CopyResource(&self.staging, &self.target);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            if !map.pData.is_null() && map.RowPitch as usize >= line {
                for y in 0..height as usize {
                    let row = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                    bgra.extend_from_slice(std::slice::from_raw_parts(row, line));
                }
            }
            self.context.Unmap(&self.staging, 0);
        }
        ensure!(!bgra.is_empty(), "Invalid video stride");
        Ok(Frame {
            width,
            height,
            bgra,
        })
    }
}

#[cfg(test)]
#[path = "windows_ci.rs"]
mod ci;

#[cfg(test)]
#[test]
fn synthetic_stream_builds_a_native_source_without_a_player_or_device() {
    let _apartment = Apartment::enter().unwrap();
    let source = audio_source(crate::stream::tests::sample_input()).unwrap();
    source.Close().unwrap();
}
