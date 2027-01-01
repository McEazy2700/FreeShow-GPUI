//! Opt-in end-to-end WGC check. The child tells us its own HWND over a pipe.
//! Never enumerate windows, take a desktop image, or use the foreground HWND.
use super::{super::fixture_check::pattern, Target, inspect};
use crate::{
    broadcast::capture::Apartment,
    camera::{Camera, Device},
};
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Graphics::Capture::{GraphicsCaptureItem, GraphicsCaptureSession},
    Win32::{
        Foundation::{E_NOINTERFACE, HMODULE, HWND, REGDB_E_CLASSNOTREG},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice},
            Dxgi::{DXGI_ERROR_NOT_FOUND, DXGI_ERROR_UNSUPPORTED},
        },
        System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop,
        UI::WindowsAndMessaging::GetWindowThreadProcessId,
    },
    core::factory,
};

mod fixture;
const PREFIX: &str = "FREESHOW_WGC_CHILD=";
const ROLE: &str = "FREESHOW_WGC_FIXTURE_CHILD";
const WAIT: Duration = Duration::from_secs(9);
const TEST: &str = "camera::window::win32::ci::synthetic_window";

fn name(pid: u32) -> String {
    format!("FreeShow synthetic source {pid}")
}

// Only fixed, pre-capture platform capability checks may produce UNSUPPORTED.
// A denied capture, a bad frame, timeout or driver failure always fails.
fn unsupported() -> Result<Option<&'static str>> {
    // Do not use DwmIsCompositionEnabled here. Compatibility behavior
    // can report false for a fully working, unmanifested test binary.
    match GraphicsCaptureSession::IsSupported() {
        Ok(true) => {}
        Ok(false) => return Ok(Some("GraphicsCaptureSession.IsSupported returned false")),
        Err(e) if e.code() == REGDB_E_CLASSNOTREG || e.code() == E_NOINTERFACE => {
            return Ok(Some("Windows Graphics Capture is not installed"));
        }
        Err(e) => return Err(e.into()),
    }
    if let Err(e) = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>() {
        if e.code() == E_NOINTERFACE || e.code() == REGDB_E_CLASSNOTREG {
            return Ok(Some("Win32 GraphicsCaptureItem interop is unavailable"));
        }
        return Err(e.into());
    }
    let mut device = None;
    let result = unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    };
    match result {
        Ok(()) => {
            ensure!(device.is_some(), "D3D11 returned a null device");
            Ok(None)
        }
        Err(e) if e.code() == DXGI_ERROR_UNSUPPORTED || e.code() == DXGI_ERROR_NOT_FOUND => {
            Ok(Some("No compatible Direct3D 11 hardware adapter"))
        }
        Err(e) => Err(e.into()),
    }
}
struct Fixture {
    process: Child,
    messages: Receiver<String>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if !matches!(self.process.try_wait(), Ok(Some(_))) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}
impl Fixture {
    fn spawn() -> Result<Self> {
        let mut process = Command::new(std::env::current_exe()?)
            .args([
                TEST,
                "--ignored",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ROLE, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let output = process.stdout.take().context("No child output pipe")?;
        let (tx, messages) = mpsc::sync_channel(4);
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else {
                    break;
                };
                if let Some(value) = line.strip_prefix(PREFIX)
                    && tx.send(value.to_owned()).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self { process, messages })
    }
    fn write(&mut self, command: &str) -> Result<()> {
        let stream = self
            .process
            .stdin
            .as_mut()
            .context("No child control pipe")?;
        writeln!(stream, "{command}")?;
        stream.flush()?;
        Ok(())
    }
    fn expect(&mut self, message: &str) -> Result<()> {
        let deadline = Instant::now()
            + if message == "RECORDED" {
                Duration::from_secs(25)
            } else {
                WAIT
            };
        loop {
            let received = self
                .messages
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .with_context(|| {
                    // Windows closes inherited handles just before process
                    // termination is signaled. Give try_wait time to see it.
                    thread::sleep(Duration::from_millis(300));
                    format!(
                        "Waiting for {message}, fixture status {:?}",
                        self.process.try_wait()
                    )
                })?;
            if let Some(detail) = received.strip_prefix("STEP ") {
                eprintln!("Recording fixture {detail}");
                continue;
            }
            ensure!(
                received == message,
                "Expected fixture {message}, received {received}"
            );
            return Ok(());
        }
    }
    fn source(&mut self) -> Result<Device> {
        let line = self
            .messages
            .recv_timeout(WAIT)
            .context("Waiting for the fixture HWND")?;
        let value = line
            .strip_prefix("READY ")
            .context("Invalid child handshake")?
            .parse::<usize>()?;
        let hwnd = HWND(value as *mut _);
        let mut pid = 0;
        let owner = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        ensure!(
            value != 0
                && owner != 0
                && pid == self.process.id()
                && self.process.try_wait()?.is_none(),
            "The source must belong to the running test child"
        );
        let identity = inspect(hwnd)?;
        ensure!(
            identity.process == pid
                && identity.title == name(pid)
                && identity.class == "FreeShowSyntheticWgcV1"
                && identity.client == [320, 200],
            "Fixture identity mismatch"
        );
        Ok(Device {
            name: name(pid),
            id: String::new(),
            monitor: None,
            window: Some(Target {
                identity,
                seen: Instant::now(),
            }),
        })
    }
    fn finish(mut self) -> Result<()> {
        self.write("DONE")?;
        let until = Instant::now() + WAIT;
        while Instant::now() < until {
            if let Some(status) = self.process.try_wait()? {
                ensure!(status.success(), "Synthetic source process failed");
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
        anyhow::bail!("Synthetic source process did not exit")
    }
}

fn check_image(camera: &Camera, covered: bool) -> Result<()> {
    let until = Instant::now() + WAIT;
    let mut frames = 0;
    let mut consecutive = 0;
    while Instant::now() < until {
        if let Some(frame) = camera.poll()? {
            frames += 1;
            if pattern(&frame, covered)? {
                consecutive += 1;
                if consecutive == 3 {
                    return Ok(());
                }
            } else {
                consecutive = 0;
            }
        }
        thread::sleep(Duration::from_millis(12));
    }
    anyhow::bail!("Missing four-color pattern in {frames} WGC frames, cover active = {covered}")
}

#[test]
#[ignore = "requires a Windows graphics session and creates two synthetic test windows"]
fn synthetic_window() -> Result<()> {
    if std::env::var(ROLE).as_deref() == Ok("1") {
        return fixture::run();
    }
    let _apartment = Apartment::new()?;
    if let Some(reason) = unsupported()? {
        ensure!(
            std::env::var("FREESHOW_WGC_ALLOW_UNSUPPORTED").as_deref() == Ok("1"),
            "WGC test requires a graphics-capable Windows runner. {reason}"
        );
        println!("\nFREESHOW_WGC_TEST=UNSUPPORTED {reason}");
        println!("::warning::WGC hardware test not executed. {reason}");
        return Ok(());
    }
    let mut fixture = Fixture::spawn()?;
    let source = fixture.source()?;
    let camera = Camera::open(&source)?;
    check_image(&camera, false).context("Verify the synthetic private preview")?;
    fixture.write("COVER")?;
    fixture.expect("COVERED")?;
    camera.discard_preview()?;
    check_image(&camera, true).context("Verify a new source image behind the cover")?;

    // Close just the source. The occluder stays visible, and must never
    // become the new capture target. The worker must fail before its timeout.
    ensure!(
        !camera.worker.is_finished(),
        "Source ended before the close request"
    );
    fixture.write("RECORD")?;
    fixture.expect("RECORDED")?;
    println!("FREESHOW_CAPTURE_MP4=PASS");
    fixture.write("CLOSE")?;
    fixture.expect("CLOSED")?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !camera.worker.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(12));
    }
    ensure!(
        camera.worker.is_finished(),
        "The WGC worker remained active after closing the source"
    );
    ensure!(
        fixture.process.try_wait()?.is_none(),
        "The fixture exited before checking source loss"
    );
    let mailbox = camera
        .mailbox
        .lock()
        .map_err(|_| anyhow::anyhow!("Capture worker panicked"))?;
    ensure!(
        mailbox.fault.is_some() && mailbox.latest.is_none(),
        "Missing loss report or stale pixels remained queued"
    );
    drop(mailbox);
    ensure!(
        camera.poll().is_err(),
        "A lost source must not yield frames"
    );
    drop(camera);
    fixture.finish()?;
    println!("\nFREESHOW_WGC_TEST=PASS");
    Ok(())
}
