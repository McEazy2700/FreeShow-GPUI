//! Windows Graphics Capture is scoped to one HWND. Never fall
//! back to a desktop copy, including when minimized, covered, or closed.
use super::Crop;
use anyhow::{Context, Result, ensure};
use std::{
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HANDLE, HMODULE, HWND, POINT, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                IDXGIDevice,
            },
            Gdi::ClientToScreen,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
        },
        UI::WindowsAndMessaging::{
            GetClientRect, GetPropW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
            IsWindowVisible, RemovePropW, SetPropW,
        },
    },
    core::{IInspectable, Interface, PCWSTR, factory, w},
};

const PROPERTY: PCWSTR = w!("FreeShowGPUI/AudienceShare");
static NEXT: AtomicUsize = AtomicUsize::new(1);
#[derive(Clone, Copy)]
pub(super) struct Target {
    hwnd: isize,
    token: usize,
}
pub(super) struct Binding(Target);
impl Binding {
    pub fn new(hwnd: isize) -> Result<Self> {
        let t = Target {
            hwnd,
            token: NEXT.fetch_add(1, Ordering::Relaxed),
        };
        ensure!(t.token != 0 && t.owner(), "Select an open audience output");
        // The token is an opaque integer, never a dereferenced pointer.
        unsafe {
            ensure!(
                GetPropW(t.window(), PROPERTY).0.is_null(),
                "This output is already shared"
            );
            SetPropW(t.window(), PROPERTY, Some(HANDLE(t.token as *mut _)))?;
        }
        Ok(Self(t))
    }
    pub fn target(&self) -> Target {
        self.0
    }
}
impl Drop for Binding {
    fn drop(&mut self) {
        if self.0.bound() {
            unsafe {
                let _ = RemovePropW(self.0.window(), PROPERTY);
            }
        }
    }
}
impl Target {
    fn window(self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
    fn owner(self) -> bool {
        let mut pid = 0;
        self.hwnd != 0
            && unsafe { GetWindowThreadProcessId(self.window(), Some(&mut pid)) } != 0
            && pid == std::process::id()
    }
    fn bound(self) -> bool {
        self.owner() && unsafe { GetPropW(self.window(), PROPERTY) }.0 as usize == self.token
    }
    pub(super) fn client(self) -> Result<[i32; 2]> {
        let hwnd = self.window();
        ensure!(
            self.bound() && unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() },
            "Audience window was closed, replaced or minimized"
        );
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut rect)?;
        }
        Ok([rect.right, rect.bottom])
    }
    fn crop(self, size: SizeInt32) -> Result<Crop> {
        let source = [size.Width, size.Height];
        let client = self.client()?;
        if source == client {
            return Crop::new(source, [0, 0], client);
        }
        let mut origin = POINT::default();
        let mut visible = RECT::default();
        let mut full = RECT::default();
        let hwnd = self.window();
        // WGC includes the frame around a windowed display. Match the exact
        // capture dimensions before deriving the client inset in pixels.
        unsafe {
            ensure!(
                ClientToScreen(hwnd, &mut origin).as_bool(),
                "Audience output unavailable"
            );
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut visible).cast(),
                size_of::<RECT>() as u32,
            )?;
            GetWindowRect(hwnd, &mut full)?;
        }
        for rect in [visible, full] {
            if [rect.right - rect.left, rect.bottom - rect.top] == source {
                return Crop::new(source, [origin.x - rect.left, origin.y - rect.top], client);
            }
        }
        anyhow::bail!("Cannot identify the audience client area. Use a fullscreen output.")
    }
}

pub(crate) struct Apartment;
impl Apartment {
    pub fn new() -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}

// The outbound sender has an additional, process-owned binding and
// excludes the non-client area. External input never uses these privileges.
pub(super) struct Capture {
    target: Target,
    client: [i32; 2],
    frames: WindowFrames,
}
impl Capture {
    pub fn new(target: Target) -> Result<Self> {
        let client = target.client()?;
        let item = window_item(target.window())?;
        let size = item.Size()?;
        let crop = target.crop(size)?;
        let capture = Self {
            target,
            client,
            frames: WindowFrames::start(item, size, crop)?,
        };
        capture.check()?;
        Ok(capture)
    }
    pub fn crop(&self) -> Crop {
        self.frames.crop
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            self.target.client()? == self.client,
            "Audience window resized. Confirm the output again."
        );
        self.frames.check()
    }
    pub fn read(&mut self, dest: &mut [u8]) -> Result<bool> {
        self.frames.read_rows(self.crop().copy_into(dest)?)
    }
}

pub(crate) fn window_item(hwnd: HWND) -> Result<GraphicsCaptureItem> {
    ensure!(
        GraphicsCaptureSession::IsSupported()?,
        "Window capture unavailable"
    );
    let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
    Ok(unsafe { interop.CreateForWindow(hwnd)? })
}

// Shared D3D11 readback for an already bound item. This owns no raw HWND,
// so there is no lookup by coordinates, title or foreground window.
pub(crate) struct WindowFrames {
    crop: Crop,
    size: SizeInt32,
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    closed_token: i64,
    staging: ID3D11Texture2D,
    context: ID3D11DeviceContext,
    _device: IDirect3DDevice,
}
impl Drop for WindowFrames {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
impl WindowFrames {
    pub(crate) fn full(item: GraphicsCaptureItem) -> Result<Self> {
        let size = item.Size()?;
        ensure!(
            (2..=4096).contains(&size.Width) && (2..=2160).contains(&size.Height),
            "Use a window up to 4096 × 2160 pixels"
        );
        let crop = Crop {
            x: 0,
            y: 0,
            width: size.Width as u32,
            height: size.Height as u32,
        };
        Self::start(item, size, crop)
    }
    pub(crate) fn dimensions(&self) -> [u32; 2] {
        [self.crop.width, self.crop.height]
    }
    pub(crate) fn discard_preview(&self) -> Result<()> {
        self.check()?;
        // Recreate discards every pending frame in the previous pool. Keep the
        // same session and capture item even if Windows has reused an HWND.
        self.pool.Recreate(
            &self._device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            self.size,
        )?;
        self.check()
    }
    fn start(item: GraphicsCaptureItem, size: SizeInt32, crop: Crop) -> Result<Self> {
        let mut gpu = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut gpu),
                None,
                Some(&mut context),
            )?;
        }
        let gpu = gpu.context("No graphics device")?;
        let context = context.context("Missing readback context")?;
        let lock: ID3D11Multithread = context.cast()?;
        unsafe {
            let _ = lock.SetMultithreadProtected(true);
        }
        let dxgi: IDXGIDevice = gpu.cast()?;
        let device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: crop.width,
            Height: crop.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut texture = None;
        unsafe {
            gpu.CreateTexture2D(&desc, None, Some(&mut texture))?;
        }
        let staging = texture.context("Missing frame texture")?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        // Capture can end while the HWND is still valid. Never continue
        // displaying or broadcasting a stale frame afterward.
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        let closed_token = item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                flag.store(true, Ordering::Release);
                Ok(())
            }),
        )?;
        let capture = Self {
            crop,
            size,
            session,
            pool,
            item,
            closed,
            closed_token,
            staging,
            context,
            _device: device,
        };
        capture.session.SetIsCursorCaptureEnabled(false)?;
        // Exclusion is the default on older versions without this property.
        match capture.session.IncludeSecondaryWindows() {
            Ok(_) => {
                capture.session.SetIncludeSecondaryWindows(false)?;
                ensure!(
                    !capture.session.IncludeSecondaryWindows()?,
                    "Secondary window capture must be disabled"
                );
            }
            Err(e) if e.code() == windows::Win32::Foundation::E_NOINTERFACE => {}
            Err(e) => return Err(e.into()),
        }
        capture.check()?;
        capture.session.StartCapture()?;
        Ok(capture)
    }
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(
            !self.closed.load(Ordering::Acquire),
            "Windows ended window capture"
        );
        ensure!(
            self.item.Size()? == self.size,
            "Window resized. Review the source again."
        );
        Ok(())
    }
    pub(crate) fn read_rows(
        &mut self,
        consume: impl FnMut(usize, &[u8]) -> Result<()>,
    ) -> Result<bool> {
        let mut current = None;
        for _ in 0..2 {
            match self.pool.TryGetNextFrame() {
                Ok(next) => {
                    if let Some(old) = current.replace(next) {
                        old.Close()?;
                    }
                }
                // A successful WinRT call with a null interface is an empty
                // queue. Static slides can reuse the previous CPU image.
                Err(e) if e.code().is_ok() => break,
                Err(e) => return Err(e.into()),
            }
        }
        let Some(frame) = current else {
            return Ok(false);
        };
        ensure!(
            frame.ContentSize()? == self.size,
            "Captured frame size changed"
        );
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let source: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            source.GetDesc(&mut desc);
        }
        ensure!(
            desc.Width == self.size.Width as u32
                && desc.Height == self.size.Height as u32
                && desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM
                && desc.SampleDesc.Count == 1,
            "Invalid capture texture"
        );
        let c = self.crop;
        let area = D3D11_BOX {
            left: c.x,
            top: c.y,
            front: 0,
            right: c.x + c.width,
            bottom: c.y + c.height,
            back: 1,
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // Bounds are validated above. D3D11 guarantees RowPitch and the
        // mapped texture are valid until Unmap on this worker's context.
        let copied = unsafe {
            self.context
                .CopySubresourceRegion(&self.staging, 0, 0, 0, 0, &source, 0, Some(&area));
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let result = c.mapped_rows(mapped.pData.cast(), mapped.RowPitch as usize, consume);
            self.context.Unmap(&self.staging, 0);
            result
        };
        frame.Close()?;
        copied?;
        Ok(true)
    }
}
