//! The OS enumerates visible window metadata only on request. No GDI
//! screen copy, process attachment or desktop fallback is used here.
use super::{Format, Identity, Target, Visibility};
use crate::{
    broadcast::capture::{Apartment, WindowFrames, window_item},
    camera::{Device, Sample},
};
use anyhow::{Context, Result, ensure};
use std::{mem::size_of, time::Instant};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::{
            EnumWindows, GA_ROOTOWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
            GetClientRect, GetDesktopWindow, GetShellWindow, GetWindowDisplayAffinity,
            GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic,
            IsWindow, IsWindowVisible, WS_CHILD, WS_DISABLED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        },
    },
    core::BOOL,
};

const LOST: &str = "The window closed, moved to another desktop, or became unavailable.";
struct Handles {
    items: [HWND; 1024],
    count: usize,
}
unsafe extern "system" fn collect(hwnd: HWND, context: LPARAM) -> BOOL {
    // Synchronous enumeration. Do not allocate or run UI code across FFI.
    let list = unsafe { &mut *(context.0 as *mut Handles) };
    if let Some(slot) = list.items.get_mut(list.count) {
        *slot = hwnd;
        list.count += 1;
    }
    BOOL(1)
}
fn inspect(hwnd: HWND) -> Result<Identity> {
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    ensure!(
        thread != 0 && process != 0 && process != std::process::id(),
        LOST
    );
    let mut title = [0u16; 514];
    let mut class = [0u16; 258];
    let mut rect = RECT::default();
    let mut cloaked = 0u32;
    let mut affinity = 0;
    let (title_len, class_len) = unsafe {
        ensure!(
            IsWindow(Some(hwnd)).as_bool()
                && hwnd != GetDesktopWindow()
                && hwnd != GetShellWindow(),
            LOST
        );
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ext = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        ensure!(style != 0, LOST);
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )?;
        // Older Windows releases only support querying affinity on some
        // window types. WGC independently enforces system capture policy.
        let protected = GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok() && affinity != 0;
        Visibility {
            top_level: GetAncestor(hwnd, GA_ROOTOWNER) == hwnd
                && style & WS_CHILD.0 == 0
                && ext & (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) == 0,
            visible: IsWindowVisible(hwnd).as_bool(),
            minimized: IsIconic(hwnd).as_bool(),
            cloaked: cloaked != 0,
            blocked: protected || style & WS_DISABLED.0 != 0 || IsHungAppWindow(hwnd).as_bool(),
        }
        .check()?;
        GetClientRect(hwnd, &mut rect)?;
        (
            GetWindowTextW(hwnd, &mut title),
            GetClassNameW(hwnd, &mut class),
        )
    };
    ensure!(
        (1..=512).contains(&title_len) && (1..=256).contains(&class_len),
        LOST
    );
    let target = Identity {
        hwnd: hwnd.0 as usize,
        process,
        thread,
        class: String::from_utf16(&class[..class_len as usize])?,
        title: String::from_utf16(&title[..title_len as usize])?,
        client: [rect.right, rect.bottom],
    };
    target.validate(std::process::id())?;
    Ok(target)
}
pub(in crate::camera) fn devices() -> Result<Vec<Device>> {
    let mut handles = Handles {
        items: [HWND::default(); 1024],
        count: 0,
    };
    unsafe {
        EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize))?;
    }
    let mut list = Vec::new();
    let seen = Instant::now();
    for &hwnd in handles.items.iter().take(handles.count) {
        let Ok(identity) = inspect(hwnd) else {
            continue;
        };
        let [width, height] = identity.client;
        let name = format!(
            "{} • {width} × {height} • PID {}",
            identity.title, identity.process
        );
        list.push(Device {
            name,
            id: String::new(),
            monitor: None,
            window: Some(Target { identity, seen }),
        });
        if list.len() == 128 {
            break;
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}
pub(in crate::camera) struct Backend {
    target: Target,
    capture: WindowFrames,
    format: Format,
    delivered: bool,
    _apartment: Apartment,
}
impl Backend {
    pub(in crate::camera) fn open(target: &Target) -> Result<Self> {
        let apartment = Apartment::new()?;
        let hwnd = HWND(target.identity.hwnd as *mut _);
        target.review(Instant::now(), &inspect(hwnd)?)?;
        let item = window_item(hwnd).context("Windows could not bind this application window")?;
        target.check(&inspect(hwnd)?)?;
        let capture = WindowFrames::full(item)
            .context("Start application window capture on Windows 10 2004 or later")?;
        target.check(&inspect(hwnd)?)?;
        let format = Format::new(capture.dimensions())?;
        Ok(Self {
            target: target.clone(),
            capture,
            format,
            delivered: false,
            _apartment: apartment,
        })
    }
    fn check(&self) -> Result<()> {
        self.capture.check()?;
        self.target
            .check(&inspect(HWND(self.target.identity.hwnd as *mut _))?)
    }
    pub(in crate::camera) fn poll(&mut self, take: bool) -> Result<Sample> {
        self.check()?;
        if take {
            self.capture.discard_preview()?;
            self.delivered = false;
        }
        let mut bgra = Vec::new();
        if !self
            .capture
            .read_rows(|y, row| self.format.append(&mut bgra, y, row))?
        {
            // Windows may not send another image of unchanged content.
            // Never reuse the pre-Take frame as an initial on-air frame.
            return Ok(if self.delivered {
                Sample::Still
            } else {
                Sample::Waiting
            });
        }
        let frame = self.format.finish(bgra)?;
        self.check()?;
        self.delivered = true;
        Ok(Sample::Frame(frame))
    }
}

#[cfg(test)]
mod ci;
