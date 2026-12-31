# Performance monitor

Open **Settings → Performance monitor** to sample this FreeShow process. The graphs update about once per second while the page is open. Wait for two samples before reading CPU, I/O or redraw rates. A dash means the counter is unavailable or there is no previous sample to compare.

- Choose **1 min** or **5 min** to display up to 60 or 300 samples. Each chart scales independently. New readings arrive at the right edge.
- Click a plot to pause at a reading. Drag across it or choose **Older** and **Newer** to inspect a different sample in all four charts. **Resume** starts a new measurement interval so paused time is excluded.
- **Reset** clears the current graph history. It leaves the operating system's process memory peak and first UI build time unchanged.
- Leaving this page stops monitoring and discards the samples. No report is sent or saved. These charts are visible only to the operator.

## Reading the values

| Measurement | What it shows |
| --- | --- |
| Process CPU | Total user and kernel CPU time divided by elapsed time. One fully occupied logical core contributes 100%. Parallel decoding can exceed 100%. |
| Resident memory | Current physical memory mapped into this process. The peak is the highest resident memory reported during this launch. Shared pages can be included. |
| Redraws per second | GPUI view builds for the operator window, all audience windows together and all stage windows together. Static windows may read zero while displaying a slide. These counts do not measure video frame rate, monitor refresh rate or GPU presentation. |
| Process I/O | Process read and write counters, including non-disk transfers and small reads from monitoring itself. The operating systems account for transfers differently. |
| First UI build | Elapsed time from application startup through construction of the first operator view. It excludes presentation by the GPU. |
| Mean and longest UI build | Average and slowest operator view construction times within the selected sample interval. |
| Handles or threads | Current Windows process handle count or Linux process thread count. |

The window counts and activity badges describe current activity even when the graphs are paused. They help identify effects, capture, video playback or audio that might explain changes. CPU and memory are measured for the whole process. The monitor cannot attribute them to an individual output or report GPU utilization.

## Implementation and verification

The monitor uses Windows process APIs or Linux's process CPU clock and `/proc/self` counters. The first UI build timer runs once per launch. Regular samples use the existing application tick, with one background read in flight at a time. Collecting a sample refreshes the operator display only. It never requests animation frames to raise the redraw count.

Run `cargo test performance::` for native counters, interval math, graph limits, pause and restart behavior, inactive monitors and graph selection. The desktop operator exercise opens the monitor during a synthetic service and checks the live slide position while inspecting and resetting the measurements.
