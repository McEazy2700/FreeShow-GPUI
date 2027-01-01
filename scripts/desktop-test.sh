#!/usr/bin/env bash
# Run only inside an isolated Xvfb display. The test sends real key events.
set -euo pipefail
export FREESHOW_TEST_DISPLAY="${DISPLAY:?Run via xvfb-run}"
export XDG_SESSION_TYPE=x11 RUST_MIN_STACK=16777216
unset WAYLAND_DISPLAY
export XDG_RUNTIME_DIR
XDG_RUNTIME_DIR="$(mktemp -d)"
chmod 700 "$XDG_RUNTIME_DIR"
xfwm4 --compositor=off >"$XDG_RUNTIME_DIR/wm.log" 2>&1 &
wm=$!
trap 'kill "$wm" 2>/dev/null || true' EXIT
sleep 2
kill -0 "$wm" || { cat "$XDG_RUNTIME_DIR/wm.log"; exit 1; }
/usr/bin/python3 scripts/slide_buttons.py "$1" target/debug/freeshow-gpui
timeout -k 5s 260s cargo test --locked operator_windows -- --ignored --nocapture --test-threads=1
/usr/bin/python3 scripts/welcome.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/startup.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/panes.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/ink.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/effects.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/effects/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/shortcuts/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/words.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/inline/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/rich/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/catalog/tags/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/rotation/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/timeline/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/charts.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/player.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/video_item/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/video_item/desktop.py "$1" target/debug/freeshow-gpui --trim
cargo test --locked --bin freeshow-gpui video_item::tests::native_trim_transport -- --ignored --exact --nocapture --test-threads=1
/usr/bin/python3 scripts/symbols.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/replace.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/shapes.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/rotation.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/angle.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/position.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/resize.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/layers.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/crop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/indicators.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/spectrum.py "$1" target/debug/freeshow-gpui
# The effects inspector uses a second desktop so its full panel is visible.
xvfb-run -a -s "-screen 0 1920x1280x24 -nolisten tcp" dbus-run-session -- bash scripts/audio-test.sh "$1"
/usr/bin/python3 scripts/visual.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/rehearsal.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/arrangement.py "$1" target/debug/freeshow-gpui
FREESHOW_PLAYBACK_TEST=1 FREESHOW_REMOTE_TEST=1 /usr/bin/python3 scripts/live_api.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/project_home.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/project_rows.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/show_sources.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/import_visual.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/selection.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/context_menu.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/media_browser.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/settings.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/filters.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/filters/visual_blur.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/camera_item.py "$1"
/usr/bin/python3 scripts/stage_chat.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/stage/paired.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/stage/follow.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/weather.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/slide_flags.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/focus_mode/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/captions/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/scripture/spoken/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/captions/timed.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/song_export/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 src/slide_image/desktop.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/remote.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/text_feeds.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/services.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/poll.py "$1" target/debug/freeshow-gpui
/usr/bin/python3 scripts/join.py "$1" target/debug/freeshow-gpui
if [[ -n "${FREESHOW_EXCHANGE:-}" ]]; then
  "${FREESHOW_READERS:-python3}" scripts/chart_exchange.py "$FREESHOW_EXCHANGE/charts.pptx"
  "${FREESHOW_READERS:-python3}" scripts/exports.py "$1" target/debug/freeshow-gpui "$FREESHOW_EXCHANGE/handout.pdf" "$FREESHOW_EXCHANGE/show.pptx"
  /usr/bin/python3 scripts/chart_projection.py "$1" target/debug/freeshow-gpui "$FREESHOW_EXCHANGE/charts.pptx"
fi
