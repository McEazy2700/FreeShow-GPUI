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
            Dwm::{DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute},
            Gdi::{
                BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HDC,
                InvalidateRect, PAINTSTRUCT, UpdateWindow,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GA_ROOTOWNER,
            GWL_EXSTYLE, GetAncestor, GetWindowLongW, GetWindowRect, HWND_TOPMOST, IsIconic,
            IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SWP_NOACTIVATE,
            SWP_SHOWWINDOW, SetWindowPos, WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_EX_APPWINDOW,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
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
        // Topmost windows are above every ordinary top-level window. Verify
        // separate z-order bands, not adjacency: WGC's own border and other
        // compositor windows can legally sit between the two popups.
        for (hwnd, expected) in [
            (source, WS_EX_APPWINDOW),
            (cover, WS_EX_TOOLWINDOW | WS_EX_TOPMOST),
        ] {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let mask = WS_EX_APPWINDOW | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            ensure!(
                GetAncestor(hwnd, GA_ROOTOWNER) == hwnd && style & mask.0 == expected.0,
                "Unexpected synthetic popup stacking band: style {style:#x}, expected {:#x}",
                expected.0
            );
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )?;
            ensure!(cloaked == 0, "Synthetic popup is cloaked");
        }
    }
    Ok(())
}

pub(super) fn run() -> Result<()> {
    // Model the desktop host. Keep COM alive between closing the recording
    // worker and creating the player on a fresh thread.
    let _runtime = crate::broadcast::MediaRuntime::new()?;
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
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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
        for command in io::stdin().lock().lines().take(4) {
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
    let deadline = Instant::now() + Duration::from_secs(100);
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
                        // Leave the source in the ordinary band. Positioning it
                        // relative to a topmost HWND can promote it to that band.
                        SetWindowPos(
                            cover,
                            Some(HWND_TOPMOST),
                            40,
                            40,
                            WIDTH,
                            HEIGHT / 2 + 10,
                            show,
                        )?;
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
                    overlap(source, cover)?;
                    announce("COVERED")?;
                }
                "RECORD" if covered && !closed => {
                    // Include repeated teardown and re-creation of workers.
                    for _ in 0..3 {
                        if let Err(e) = record(source, cover) {
                            announce(&format!("ERROR {e:#}"))?;
                            return Err(e);
                        }
                    }
                    announce("RECORDED")?;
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
            if covered {
                overlap(source, cover)?;
            }
            repaint(source)?;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    anyhow::bail!("Synthetic fixture timed out")
}

// Exercise the same HWND binding, GPU readback, H.264 sink and WinRT
// playback as the operator. The covered source belongs to this process.
fn record(source: HWND, cover: HWND) -> Result<()> {
    use crate::{Player, broadcast::record::Recording};
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("covered output.mp4");
    announce("STEP starting capture")?;
    let mut recording = Recording::start(source.0 as isize, path.clone(), 15)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut playback = None::<Player>;
    while Instant::now() < deadline {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        overlap(source, cover)?;
        repaint(source)?;
        if let Some(player) = &playback {
            if let Some(frame) = player.poll()?
                && super::pattern(&frame, true)?
            {
                ensure!(
                    frame.width == WIDTH as u32 && frame.height == HEIGHT as u32,
                    "MP4 did not retain the source dimensions"
                );
                announce("STEP verified decoded pixels")?;
                return Ok(());
            }
        } else if let Some(done) = recording.finished() {
            let saved = done?;
            ensure!(
                saved.path == path && saved.interrupted.is_none() && saved.frames >= 15,
                "Invalid capture outcome {saved:?}"
            );
            ensure!(
                Recording::start(source.0 as isize, path.clone(), 15).is_err(),
                "Existing MP4 is not a valid destination"
            );
            announce("STEP opening MP4 for pixel verification")?;
            playback = Some(Player::open(&saved.path, true)?);
            announce("STEP waiting for decoded pixels")?;
        } else if !recording.stopping() {
            ensure!(!path.exists(), "Partial MP4 appeared before Stop");
            if recording.status().sent >= 15 {
                announce("STEP finalizing MP4")?;
                recording.stop();
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    anyhow::bail!("Captured MP4 did not reproduce covered output pixels")
}
