# Windows application capture integration test

Run this opt-in test in an interactive Windows 10 version 2004 or newer session with Desktop Window Manager, Windows Graphics Capture (WGC) and Direct3D 11 hardware acceleration. Two small synthetic windows appear briefly. The normal workspace test suite leaves this test ignored.

```powershell
cargo test --locked --release -p freeshow-media --lib camera::window::win32::ci::synthetic_window -- --ignored --exact --nocapture --test-threads=1
```

A successful capture produces the line `FREESHOW_WGC_TEST=PASS` and exit code 0. Require both. A test filter that matches no tests can return exit code 0 without exercising WGC.

## What runs

1. The test checks WGC, Win32 interop and creation of a hardware D3D11 device with BGRA support. It then launches a child copy of the same test executable through private pipes.
2. The child creates a 320 × 200 GDI window showing four colors and a moving marker. It sends the handle to the parent. The parent checks that the handle belongs to the running child and verifies the class, unique title and client size. Only this handle goes into the production camera capture worker.
3. The parent checks four independent 5 × 5 color patches in three consecutive BGRA preview frames. The child then covers the upper half with an independent topmost magenta popup and changes the original pattern underneath. It verifies both popups remain visible, uncloaked, overlapping and in separate stacking bands before revealing the changed pattern to the parent, throughout the covered phase and before closing the source. The source stays in the ordinary band so other compositor windows can sit between them without changing which popup is above the other.
4. The parent runs the same preview discard used by **Take live**. It requires three consecutive frames with the changed pattern. A magenta sample in any checked patch fails immediately.
5. The child closes only the source. The covering window and child process remain active. Within three seconds the capture worker must exit, report a fault, discard queued pixels and return an error when polled. The parent then requests a clean child exit.

The test never enumerates real windows, selects the foreground window, captures a monitor, stores images or uses input automation. Its only captured pixels come from its own child. An independent, portable test checks the pattern validator using synthetic buffers, including stale, occluded, channel-swapped and truncated images.

## Conditional CI runners

By default an unsupported graphics environment fails the test. A CI runner with optional GPU support can explicitly set `FREESHOW_WGC_ALLOW_UNSUPPORTED=1` for this step only. In that mode the test emits a warning and a single `FREESHOW_WGC_TEST=UNSUPPORTED <reason>` line, exits successfully and leaves hardware capture **unverified**. Preserve that distinction in CI summaries.

Only the following preflight outcomes qualify for that exception.

- `GraphicsCaptureSession.IsSupported` returns false.
- WGC session or Win32 capture-item interop activation returns `REGDB_E_CLASSNOTREG` or `E_NOINTERFACE`.
- Hardware D3D11 device creation returns `DXGI_ERROR_UNSUPPORTED` or `DXGI_ERROR_NOT_FOUND`.

Access denial, unexpected HRESULTs, missing fixture messages, geometry or color mismatches, timeouts, device loss and failed shutdown remain test failures. Reject a missing or duplicated result line even on a conditional runner. A graphics-capable runner should use strict mode.

See the [application capture operating guide](../../src/live/WINDOWS.md) for the separate manual rehearsal.
