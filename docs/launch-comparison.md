# First launch on Linux x64

The [raw results](launch-comparison.json) come from four launches of each application in alternating order. The reference is the official FreeShow 1.6.8 Debian package. The native build is the optimized Linux executable from [preview 28](https://github.com/McEazy2700/FreeShow-GPUI/tree/v0.1.0-preview.28). Each run used a new temporary home, no user data, no external network, an isolated 1366 × 850 X11 desktop, Xfwm4 and software rendering. The order reversed after each pair.

| Pair | First app | Native window (ms) | Original window (ms) | Native PSS (KiB) | Original PSS (KiB) |
|---|---|---:|---:|---:|---:|
| 1 | Native | 837 | 9956 | 130309 | 505256 |
| 2 | Original | 536 | 5167 | 130625 | 526674 |
| 3 | Native | 407 | 6250 | 130453 | 523805 |
| 4 | Original | 609 | 10606 | 131085 | 504471 |
| Median | | 572.5 | 8103 | 130539 | 514530.5 |

Time runs from process launch until X11 reports the first visible FreeShow window at least 800 × 500, sampled about every 50 ms. This includes startup and may precede a usable interface. The port opened at 1260 × 760 and the original at 1366 × 826. Ten seconds after detection, the script summed proportional set size (PSS) over the full process tree. This apportions shared pages among their users. The native process ran alone and the reference used ten processes. Both applications were closed after sampling.

Background compilation shared the machine during this test. The installed package, feature coverage, initial content and graphics stacks differ. Repeat with a real show, identical output dimensions and physical GPUs before drawing conclusions about a particular venue.

## Reproduce

Use two existing Linux binaries, an isolated Xvfb display with Xfwm4, a private network namespace, xwininfo, ImageMagick and Python 3. Set `FREESHOW_TEST_DISPLAY` to the isolated display name. Use a new output directory.

```sh
python3 scripts/compare_launch.py OUT /absolute/path/to/freeshow /absolute/path/to/freeshow-gpui 4
```

The [script](../scripts/compare_launch.py) records launch data and desktop images in OUT. Only the numeric results are checked in.

| File | SHA-256 |
|---|---|
| Original Debian package | `74c24c999e1e85cc118a562250673d5d749277aaa76d6dae571eb3aff8e08ec2` |
| Linux GPUI executable | `ab055846f652e2781bcb730da02c470bbec3ed6e36eb8b13dc58911e04347798` |
