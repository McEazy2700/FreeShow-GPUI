//! Windows monitor capture on the existing capture worker. No compositor
//! hooks, injected code, audio endpoints, file access or background service.
use super::{Format, Frame, Target};
use crate::camera::Device;
use anyhow::{Context, Result, ensure};
use std::{mem::size_of, ptr::NonNull};
use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
            CreateDCW, CreateDIBSection, DIB_RGB_COLORS, DISPLAY_DEVICEW, DeleteDC, DeleteObject,
            EnumDisplayDevicesW, EnumDisplayMonitors, GdiFlush, GetDeviceCaps, GetMonitorInfoW,
            HALFTONE, HBITMAP, HDC, HGDIOBJ, HMONITOR, HORZRES, MONITORINFOEXW, SRCCOPY,
            SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, VERTRES,
        },
    },
    core::{BOOL, PCWSTR},
};

const MAX_MONITORS: usize = 64;
struct Handles {
    values: [HMONITOR; MAX_MONITORS],
    len: usize,
}
unsafe extern "system" fn collect(
    handle: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    context: LPARAM,
) -> BOOL {
    // EnumDisplayMonitors is synchronous and passes back the exact LPARAM
    // from devices(). No allocation, user callbacks or unwinding across FFI.
    let list = unsafe { &mut *(context.0 as *mut Handles) };
    if let Some(slot) = list.values.get_mut(list.len) {
        *slot = handle;
        list.len += 1;
    }
    BOOL(1)
}

fn inspect(handle: HMONITOR) -> Result<Target> {
    ensure!(!handle.is_invalid(), "Invalid monitor handle");
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // MONITORINFOEXW starts with a MONITORINFO. cbSize identifies the
    // complete writable structure, including its fixed UTF-16 device array.
    ensure!(
        unsafe { GetMonitorInfoW(handle, (&raw mut info).cast()) }.as_bool(),
        "Monitor disconnected. Scan and preview the source again."
    );
    ensure!(
        info.szDevice[0] != 0 && info.szDevice.contains(&0),
        "Invalid monitor name"
    );
    let rect = info.monitorInfo.rcMonitor;
    let mut display = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // EDD_GET_DEVICE_INTERFACE_NAME is a documented Win32 flag. A virtual
    // display without a child monitor still has its adapter name and handle.
    const INTERFACE_NAME: u32 = 1;
    let available = unsafe {
        EnumDisplayDevicesW(
            PCWSTR(info.szDevice.as_ptr()),
            0,
            &mut display,
            INTERFACE_NAME,
        )
    }
    .as_bool();
    Ok(Target {
        handle: handle.0 as usize,
        device: info.szDevice,
        interface: if available {
            display.DeviceID
        } else {
            [0; 128]
        },
        rect: [rect.left, rect.top, rect.right, rect.bottom],
    })
}
pub(crate) fn devices() -> Result<Vec<Device>> {
    let mut handles = Handles {
        values: [HMONITOR::default(); MAX_MONITORS],
        len: 0,
    };
    let context = LPARAM((&raw mut handles) as isize);
    ensure!(
        unsafe { EnumDisplayMonitors(None, None, Some(collect), context) }.as_bool(),
        "Windows could not list the monitors"
    );
    let mut devices = Vec::new();
    for &handle in handles.values.iter().take(handles.len) {
        // A separate scan will include displays that finish connecting later.
        let Ok(target) = inspect(handle) else {
            continue;
        };
        let Ok(format) = target.format() else {
            continue;
        };
        let name =
            String::from_utf16_lossy(target.device.split(|&c| c == 0).next().unwrap_or_default());
        let name = name.trim_start_matches(r"\\.\");
        let [width, height] = format.source;
        let [left, top, ..] = target.rect;
        let primary = if left == 0 && top == 0 {
            " • Primary"
        } else {
            ""
        };
        devices.push(Device {
            window: None,
            name: format!("{name} • {width} × {height}{primary}"),
            id: String::new(),
            monitor: Some(target),
        });
    }
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(devices)
}

struct Dc(HDC);
impl Dc {
    fn checked(handle: HDC) -> Result<Self> {
        ensure!(
            !handle.is_invalid(),
            "Windows could not open the selected display"
        );
        Ok(Self(handle))
    }
}
impl Drop for Dc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}
struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

pub(crate) struct Backend {
    target: Target,
    format: Format,
    source: Dc,
    dest: Dc,
    _bitmap: Bitmap,
    previous: HGDIOBJ,
    pixels: NonNull<u8>,
}
impl Drop for Backend {
    fn drop(&mut self) {
        // A bitmap must be deselected before its handle can be released.
        unsafe {
            let _ = SelectObject(self.dest.0, self.previous);
        }
    }
}
impl Backend {
    pub(crate) fn open(target: &Target) -> Result<Self> {
        let handle = HMONITOR(target.handle as *mut _);
        target.check(&inspect(handle)?)?;
        let format = target.format()?;
        let id = PCWSTR(target.device.as_ptr());
        // Pin the DC to this display. Never crop an old rectangle out of
        // the virtual desktop after a layout change or display disconnect.
        let source = Dc::checked(unsafe { CreateDCW(id, id, PCWSTR::null(), None) })?;
        let resolution = unsafe {
            [
                GetDeviceCaps(Some(source.0), HORZRES),
                GetDeviceCaps(Some(source.0), VERTRES),
            ]
        };
        ensure!(
            resolution == format.source,
            "Display resolution changed. Scan the monitors again."
        );
        let dest = Dc::checked(unsafe { CreateCompatibleDC(Some(source.0)) })?;
        if format.size != format.source {
            ensure!(
                unsafe { SetStretchBltMode(dest.0, HALFTONE) } != 0
                    && unsafe { SetBrushOrgEx(dest.0, 0, 0, None) }.as_bool(),
                "Cannot configure display scaling"
            );
        }
        let [width, height] = format.size;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: format.bytes() as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = Bitmap(
            unsafe { CreateDIBSection(Some(source.0), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
                .context("Cannot allocate a monitor capture bitmap")?,
        );
        let pixels = NonNull::new(bits.cast::<u8>()).context("Missing monitor pixels")?;
        // For a 32-bit DIB, each line is already DWORD-aligned. Initialize
        // reserved bytes too, before any part is exposed as a Rust slice.
        unsafe {
            pixels.as_ptr().write_bytes(0, format.bytes());
        }
        let previous = unsafe { SelectObject(dest.0, bitmap.0.into()) };
        ensure!(!previous.is_invalid(), "Cannot select the monitor bitmap");
        Ok(Self {
            target: target.clone(),
            format,
            source,
            dest,
            _bitmap: bitmap,
            previous,
            pixels,
        })
    }
    pub(crate) fn poll(&mut self) -> Result<Option<Frame>> {
        let [w, h] = self.format.size;
        let [sx, sy] = self.format.source;
        let copied = unsafe {
            let rop = SRCCOPY | CAPTUREBLT;
            if self.format.size == self.format.source {
                BitBlt(self.dest.0, 0, 0, w, h, Some(self.source.0), 0, 0, rop).is_ok()
            } else {
                StretchBlt(
                    self.dest.0,
                    0,
                    0,
                    w,
                    h,
                    Some(self.source.0),
                    0,
                    0,
                    sx,
                    sy,
                    rop,
                )
                .as_bool()
            }
        };
        ensure!(
            copied && unsafe { GdiFlush() }.as_bool(),
            "Monitor capture interrupted. Scan and preview again."
        );
        // Never publish a frame from a device whose topology has changed
        // since selection. This includes a replacement on the same connector.
        self.target
            .check(&inspect(HMONITOR(self.target.handle as *mut _))?)?;
        // The DIB is owned by this worker, remains selected and was flushed
        // above. Copy before the next write and before releasing the DC.
        let pixels =
            unsafe { std::slice::from_raw_parts(self.pixels.as_ptr(), self.format.bytes()) };
        self.format.frame(pixels).map(Some)
    }
}
