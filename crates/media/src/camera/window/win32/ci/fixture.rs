//! A child copy of the ignored test binary owns two synthetic popups. Never
//! query the desktop, set the foreground window or synthesize user input.
use anyhow::{Result, ensure};
use std::{
    io::{self, BufRead, Write},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{
                BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HDC,
                InvalidateRect, PAINTSTRUCT, UpdateWindow,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GW_HWNDPREV,
            GetWindow, GetWindowRect, IsIconic, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW,
            RegisterClassW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, WM_ERASEBKGND, WM_PAINT,
            WNDCLASSW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{HSTRING, w},
};

const WIDTH: i32 = 320;
const HEIGHT: i32 = 200;
static SOURCE: AtomicUsize = AtomicUsize::new(0);
static COVERED: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static PHASE: AtomicUsize = AtomicUsize::new(0);

fn fill(dc: HDC, rect: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        if brush.is_invalid() {
            FAILED.store(true, Relaxed);
            return;
        }
        let ok = FillRect(dc, &rect, brush);
        if !DeleteObject(brush.into()).as_bool() || ok == 0 {
            FAILED.store(true, Relaxed);
        }
    }
}

// No allocations, assertions, indexing on untrusted data, or unwinding over
// this FFI boundary. Paint errors are propagated to the fixture event loop.
unsafe extern "system" fn paint(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(hwnd, &mut ps) };
            if dc.is_invalid() {
                FAILED.store(true, Relaxed);
            } else if hwnd.0 as usize == SOURCE.load(Relaxed) {
                // GDI COLORREF is 0x00BBGGRR. Rotate the colors after the
                // second window is shown, proving the feed actually advanced.
                let colors = if COVERED.load(Relaxed) {
                    [0x00ffff, 0xff0000, 0x00ff00, 0x0000ff]
                } else {
                    [0x0000ff, 0x00ff00, 0xff0000, 0x00ffff]
                };
                for (i, color) in colors.into_iter().enumerate() {
                    let x = (i as i32 % 2) * WIDTH / 2;
                    let y = (i as i32 / 2) * HEIGHT / 2;
                    fill(
                        dc,
                        RECT {
                            left: x,
                            top: y,
                            right: x + WIDTH / 2,
                            bottom: y + HEIGHT / 2,
                        },
                        color,
                    );
                }
                // Force a changing compositor surface even on a static desktop.
                let x = (PHASE.fetch_add(1, Relaxed) % 300) as i32;
                fill(
                    dc,
                    RECT {
                        left: x,
                        right: x + 12,
                        top: HEIGHT - 16,
                        bottom: HEIGHT - 4,
                    },
                    0xffffff,
                );
            } else {
                fill(
                    dc,
                    RECT {
                        left: 0,
                        top: 0,
                        right: WIDTH,
                        bottom: HEIGHT,
                    },
                    0xff00ff,
                );
            }
            if !unsafe { EndPaint(hwnd, &ps) }.as_bool() {
                FAILED.store(true, Relaxed);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
}

fn repaint(window: HWND) -> Result<()> {
    unsafe {
        ensure!(
            InvalidateRect(Some(window), None, false).as_bool(),
            "Invalidate the fixture"
        );
        let _ = UpdateWindow(window);
    }
    ensure!(
        !FAILED.load(Relaxed),
        "Painting the synthetic fixture failed"
    );
    Ok(())
}
fn announce(value: &str) -> Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "\n{}{value}", super::PREFIX)?;
    stdout.flush()?;
    Ok(())
}

fn overlap(source: HWND, cover: HWND) -> Result<()> {
    unsafe {
        let (mut a, mut b) = (RECT::default(), RECT::default());
        GetWindowRect(source, &mut a)?;
        GetWindowRect(cover, &mut b)?;
        ensure!(
            IsWindowVisible(source).as_bool()
                && IsWindowVisible(cover).as_bool()
                && !IsIconic(source).as_bool()
                && !IsIconic(cover).as_bool()
                && a.left == b.left
                && a.top == b.top
                && a.right == b.right
                && b.bottom >= a.top + (a.bottom - a.top) / 2,
            "Synthetic cover did not span the source's top half"
        );
        ensure!(
            GetWindow(source, GW_HWNDPREV)? == cover,
            "Synthetic cover is not above the source"
        );
    }
    Ok(())
}

pub(super) fn run() -> Result<()> {
    let class = w!("FreeShowSyntheticWgcV1");
    let title = HSTRING::from(super::name(std::process::id()));
    let show = SWP_NOACTIVATE | SWP_SHOWWINDOW;
    let (source, cover) = unsafe {
        let module = HINSTANCE(GetModuleHandleW(None)?.0);
        let registration = WNDCLASSW {
            lpszClassName: class,
            hInstance: module,
            lpfnWndProc: Some(paint),
            ..Default::default()
        };
        ensure!(
            RegisterClassW(&registration) != 0,
            "Register synthetic source class"
        );
        let source = CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            &title,
            WS_POPUP,
            40,
            40,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(module),
            None,
        )?;
        SOURCE.store(source.0 as usize, Relaxed);
        let cover = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            w!("FreeShow WGC occluder"),
            WS_POPUP,
            40,
            40,
            WIDTH,
            HEIGHT / 2 + 10,
            None,
            None,
            Some(module),
            None,
        )?;
        SetWindowPos(source, None, 40, 40, WIDTH, HEIGHT, show)?;
        (source, cover)
    };
    let (send, recv) = mpsc::sync_channel(4);
    std::thread::spawn(move || {
        for command in io::stdin().lock().lines().take(3) {
            let Ok(text) = command else {
                break;
            };
            if send.send(text).is_err() {
                break;
            }
        }
    });
    repaint(source)?;
    unsafe {
        DwmFlush()?;
    }
    announce(&format!("READY {}", source.0 as usize))?;
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut covered = false;
    let mut closed = false;
    while Instant::now() < deadline {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        match recv.try_recv() {
            Ok(text) => match text.as_str() {
                "COVER" if !covered => {
                    unsafe {
                        SetWindowPos(cover, None, 40, 40, WIDTH, HEIGHT / 2 + 10, show)?;
                        SetWindowPos(source, Some(cover), 40, 40, WIDTH, HEIGHT, show)?;
                    }
                    repaint(cover)?;
                    unsafe {
                        DwmFlush()?;
                    }
                    overlap(source, cover)?;
                    COVERED.store(true, Relaxed);
                    covered = true;
                    repaint(source)?;
                    unsafe {
                        DwmFlush()?;
                    }
                    announce("COVERED")?;
                }
                "CLOSE" if covered && !closed => {
                    overlap(source, cover)?;
                    unsafe {
                        DestroyWindow(source)?;
                    }
                    closed = true;
                    ensure!(
                        unsafe { IsWindowVisible(cover) }.as_bool(),
                        "Cover disappeared with the source"
                    );
                    announce("CLOSED")?;
                }
                "DONE" if closed => {
                    unsafe {
                        DestroyWindow(cover)?;
                    }
                    return Ok(());
                }
                _ => anyhow::bail!("Unexpected parent request"),
            },
            Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("Parent stopped"),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if !closed {
            repaint(source)?;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    anyhow::bail!("Synthetic fixture timed out")
}
