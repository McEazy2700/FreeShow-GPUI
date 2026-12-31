//! WinRT owns demux, decode, clock and audio sync. Copy only frames that are
//! requested by the player worker, reusing the same two Direct3D surfaces.
use super::{Control, Frame, Status};
use anyhow::{Context as _, Result, ensure};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::{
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
impl Drop for Apartment {
    fn drop(&mut self) {
        // The worker that initialized this apartment owns all of its objects.
        unsafe { RoUninitialize() }
    }
}
#[derive(Default)]
struct Events {
    frame: AtomicBool,
    failed: AtomicBool,
    ended: AtomicBool,
}
pub(super) struct Backend {
    player: MediaPlayer,
    session: MediaPlaybackSession,
    events: Arc<Events>,
    surface: Option<Surface>,
    _apartment: Apartment,
}

impl Backend {
    pub fn open(uri: &str, video: bool, volume: u8) -> Result<Self> {
        // A dedicated worker is created for each session. Only successful
        // initialization is balanced by the guard, after the COM handles drop.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let apartment = Apartment;
        let events = Arc::new(Events::default());
        let player = MediaPlayer::new()?;
        let session = player.PlaybackSession()?;
        player.SetAutoPlay(false)?;
        player.SetVolume(volume as f64 / 100.)?;
        player.SetIsLoopingEnabled(video)?;
        player.SetIsMuted(video)?;
        if video {
            player.SetIsVideoFrameServerEnabled(true)?;
            let flag = events.clone();
            player.VideoFrameAvailable(&TypedEventHandler::<MediaPlayer, IInspectable>::new(
                move |_, _| {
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
        let source = MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(uri))?)?;
        player.SetSource(&source)?;
        player.Play()?;
        Ok(Self {
            player,
            session,
            events,
            surface: None,
            _apartment: apartment,
        })
    }
    pub fn control(&self, command: Control) -> Result<()> {
        match command {
            Control::Pause(true) => self.player.Pause()?,
            Control::Pause(false) => self.player.Play()?,
            Control::Volume(v) => self.player.SetVolume(v as f64 / 100.)?,
            Control::Mute(m) => self.player.SetIsMuted(m)?,
            Control::Repeat(r) => self.player.SetIsLoopingEnabled(r)?,
            Control::Seek(ms) => {
                self.events.ended.store(false, Ordering::Release);
                self.session.SetPosition(TimeSpan {
                    Duration: ms.saturating_mul(10000).min(i64::MAX as u64) as i64,
                })?;
            }
        }
        Ok(())
    }
    pub fn position(&self, state: &mut Status) {
        if let Ok(t) = self.session.Position() {
            state.position_ms = t.Duration.max(0) as u64 / 10000;
        }
        if let Ok(t) = self.session.NaturalDuration() {
            state.duration_ms = t.Duration.max(0) as u64 / 10000;
        }
    }
    pub fn tick(&mut self, state: &mut Status) -> Result<Option<Frame>> {
        ensure!(
            !self.events.failed.load(Ordering::Acquire),
            "Windows could not play this file. Check its format and installed codecs."
        );
        if self.events.ended.swap(false, Ordering::AcqRel) && !state.repeat {
            state.ended = true;
        }
        if !self.events.frame.swap(false, Ordering::AcqRel) {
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
        Ok(Some(self.surface.as_ref().unwrap().frame(&self.player)?))
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.player.Close();
    }
}

struct Surface {
    size: (u32, u32),
    context: ID3D11DeviceContext,
    target: ID3D11Texture2D,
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
                staging: staging.context("Missing readback texture")?,
                surface,
            })
        }
    }
    fn frame(&self, player: &MediaPlayer) -> Result<Frame> {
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
