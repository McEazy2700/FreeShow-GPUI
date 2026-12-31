"""Check for browser dependencies, shipped web content and runtime loaders."""
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
BROWSER_CRATES = {
    "wry", "tauri", "web-view", "webview", "webview-sys", "webview2",
    "webview2-com", "webview2-com-sys", "webkit2gtk", "webkit2gtk-sys",
    "javascriptcore-rs", "javascriptcore-rs-sys", "cef", "cef-sys", "electron",
    "chromiumoxide", "dioxus-desktop",
}
LOADER_NAMES = (
    "webview2loader.dll", "msedgewebview2.exe", "libcef.dll", "chrome_elf.dll",
    "electron.exe", "webkit2gtk.dll", "libwebkit2gtk", "ffmpeg.exe", "ffplay.exe",
)
WEB_EXTENSIONS = {".html", ".htm", ".css", ".js", ".mjs", ".cjs", ".wasm"}

def inspect(binary):
    deps = subprocess.check_output(
        ["cargo", "tree", "--locked", "--workspace", "-e", "normal",
         "--prefix", "none", "--format", "{p}"], cwd=ROOT, text=True
    )
    crates = {line.split()[0] for line in deps.splitlines() if line.strip()}
    issues = sorted(crates.intersection(BROWSER_CRATES))
    for folder in ("assets", "src", "crates"):
        for path in (ROOT / folder).rglob("*"):
            if path.suffix.lower() in WEB_EXTENSIONS:
                issues.append(str(path.relative_to(ROOT)))
    data = binary.read_bytes().lower()
    for name in LOADER_NAMES:
        if any(name.encode(encoding) in data for encoding in ("ascii", "utf-16le")):
            issues.append(name)
    if issues:
        raise SystemExit("Unexpected web or helper dependency: " + ", ".join(issues))
    print(f"Checked {len(crates)} runtime crates, asset extensions and {len(data)} executable bytes.")

if __name__ == "__main__":
    inspect(Path(sys.argv[1]))
