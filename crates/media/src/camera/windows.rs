use super::{Device, Frame};
use anyhow::{Context, Result, ensure};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::{
    Devices::Enumeration::{DeviceClass, DeviceInformation},
    Foundation::TypedEventHandler,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, BitmapSize},
    Media::{
        Capture::{
            Frames::{
                MediaFrameArrivedEventArgs, MediaFrameReader, MediaFrameReaderStartStatus,
                MediaFrameSourceKind,
            },
            MediaCapture, MediaCaptureInitializationSettings, MediaCaptureMemoryPreference,
            MediaCaptureSharingMode, MediaStreamType, StreamingCaptureMode,
        },
        MediaProperties::MediaEncodingSubtypes,
    },
    Storage::Streams::{Buffer, DataReader},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self> {
        // Every capture runs on its own worker. The guard outlives WinRT objects.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub(super) fn devices() -> Result<Vec<Device>> {
    let _apartment = Apartment::enter()?;
    let list = DeviceInformation::FindAllAsyncDeviceClass(DeviceClass::VideoCapture)?.get()?;
    let mut all = Vec::new();
    for i in 0..list.Size()?.min(64) {
        let item = list.GetAt(i)?;
        if !item.IsEnabled()? {
            continue;
        }
        all.push(Device {
            window: None,
            name: item.Name()?.to_string(),
            id: item.Id()?.to_string(),
            monitor: None,
        });
    }
    Ok(all)
}

pub(super) struct Backend {
    reader: MediaFrameReader,
    capture: MediaCapture,
    fresh: Arc<AtomicBool>,
    token: i64,
    scratch: Buffer,
    _apartment: Apartment,
}
impl Backend {
    pub fn open(device: &Device) -> Result<Self> {
        let apartment = Apartment::enter()?;
        let settings = MediaCaptureInitializationSettings::new()?;
        settings.SetVideoDeviceId(&HSTRING::from(&device.id))?;
        settings.SetStreamingCaptureMode(StreamingCaptureMode::Video)?;
        settings.SetMemoryPreference(MediaCaptureMemoryPreference::Cpu)?;
        settings.SetSharingMode(MediaCaptureSharingMode::SharedReadOnly)?;
        let capture = MediaCapture::new()?;
        capture
            .InitializeWithSettingsAsync(&settings)?
            .get()
            .context("Cannot open the camera. Check Windows camera privacy settings")?;
        let sources = capture.FrameSources()?.First()?;
        let mut selected = None;
        while sources.HasCurrent()? {
            let src = sources.Current()?.Value()?;
            let info = src.Info()?;
            if info.SourceKind()? == MediaFrameSourceKind::Color {
                let ty = info.MediaStreamType()?;
                if ty == MediaStreamType::VideoPreview {
                    selected = Some(src);
                    break;
                }
                if ty == MediaStreamType::VideoRecord {
                    selected = Some(src);
                }
            }
            sources.MoveNext()?;
        }
        let source = selected.context("The selected camera has no color video stream")?;
        let input = source.CurrentFormat()?.VideoFormat()?;
        let (width, height) = (input.Width()?, input.Height()?);
        ensure!(width > 0 && height > 0, "Invalid camera format");
        let scale = (1280.0 / width as f64).min(720.0 / height as f64).min(1.);
        let size = BitmapSize {
            Width: ((width as f64 * scale) as u32 & !1).max(2),
            Height: ((height as f64 * scale) as u32 & !1).max(2),
        };
        let reader = capture
            .CreateFrameReaderWithSubtypeAndSizeAsync(
                &source,
                &MediaEncodingSubtypes::Bgra8()?,
                size,
            )?
            .get()?;
        let fresh = Arc::new(AtomicBool::new(false));
        let flag = fresh.clone();
        let token = reader.FrameArrived(&TypedEventHandler::<
            MediaFrameReader,
            MediaFrameArrivedEventArgs,
        >::new(move |_, _| {
            flag.store(true, Ordering::Release);
            Ok(())
        }))?;
        let status = reader.StartAsync()?.get()?;
        ensure!(
            status == MediaFrameReaderStartStatus::Success,
            "Camera reader could not start ({status:?})"
        );
        let scratch = Buffer::Create(size.Width * size.Height * 4)?;
        Ok(Self {
            reader,
            capture,
            fresh,
            token,
            scratch,
            _apartment: apartment,
        })
    }
    pub fn poll(&mut self) -> Result<Option<Frame>> {
        if !self.fresh.swap(false, Ordering::AcqRel) {
            return Ok(None);
        }
        // A stale arrival notification can race with the previous latest-frame read.
        let Ok(frame) = self.reader.TryAcquireLatestFrame() else {
            return Ok(None);
        };
        let bitmap = frame.VideoMediaFrame()?.SoftwareBitmap()?;
        let width = bitmap.PixelWidth()? as u32;
        let height = bitmap.PixelHeight()? as u32;
        ensure!(
            (1..=1280).contains(&width)
                && (1..=720).contains(&height)
                && bitmap.BitmapPixelFormat()? == BitmapPixelFormat::Bgra8,
            "Unsupported camera frame"
        );
        let len = width * height * 4;
        ensure!(
            len <= self.scratch.Capacity()?,
            "Camera format changed. Reopen the device."
        );
        self.scratch.SetLength(0)?;
        bitmap.CopyToBuffer(&self.scratch)?;
        ensure!(self.scratch.Length()? == len, "Incomplete camera frame");
        let mut bgra = vec![0; len as usize];
        DataReader::FromBuffer(&self.scratch)?.ReadBytes(&mut bgra)?;
        // For BGRX-backed sources the alpha byte is undefined. GPUI requires
        // an opaque alpha channel or the image can appear wholly transparent.
        if bitmap.BitmapAlphaMode()? == BitmapAlphaMode::Ignore {
            for px in bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
        bitmap.Close()?;
        frame.Close()?;
        Ok(Some(Frame {
            width,
            height,
            bgra,
        }))
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.reader.RemoveFrameArrived(self.token);
        if let Ok(stop) = self.reader.StopAsync() {
            let _ = stop.get();
        }
        let _ = self.reader.Close();
        let _ = self.capture.Close();
    }
}
