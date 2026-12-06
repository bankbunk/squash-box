<div align="center">

<img src="docs/icon.svg" alt="Squash Box" width="76" height="76" />

# Squash Box

**Portable offline Windows video compressor powered by SVT-AV1-Essential v4 and Rust.**

Drop videos or entire folders, shrink huge files by **75–90%** while keeping untouched audio, and optionally replace originals only after a **6-step playability verification**.

[![Download Latest Release](https://img.shields.io/github/v/release/bankbunk/squash-box?label=Download%20Portable&color=10b981&style=for-the-badge)](https://github.com/bankbunk/squash-box/releases/latest)
[![Build Status](https://img.shields.io/github/actions/workflow/status/bankbunk/squash-box/build-release.yml?label=Windows%20Build&style=for-the-badge)](https://github.com/bankbunk/squash-box/actions/workflows/build-release.yml)

</div>

---

## Screenshots

### Active Compression (Single Worker · 6c/12t CPU)
![Squash Box active encoding](docs/screenshots/active-encoding.png)

### Automatic Dual-Worker Mode (16+ Thread CPUs)
![Squash Box dual worker encoding](docs/screenshots/dual-worker.png)

### Drop Zone & Hardware-Aware Settings
<table>
  <tr>
    <td><img src="docs/screenshots/drop-zone.png" alt="Drop zone" /></td>
    <td><img src="docs/screenshots/settings.png" alt="Hardware & settings" /></td>
  </tr>
</table>

---

## Why Squash Box?

Standard desktop tools like HandBrake still ship upstream SVT-AV1 rather than **SVT-AV1-Essential** (`tune=0`, `enable-overlays=1`), and make safe batch replacement, pause/resume, or portable deployment cumbersome.

Squash Box gives you:

- **Maximum compression first** — Bundled **SVT-AV1-Essential 10-bit** (`yuv420p10le`) with untouched original audio passthrough (`-c:a copy`, with smart matched-bitrate AAC fallback only if the container requires it).
- **Zero installation & 100% portable** — Unzip anywhere (SSD, USB drive, or synced folder). All preferences and queue state persist in `settings.json` right beside `SquashBox.exe`.
- **Smart hardware auto-tuning** — Detects your CPU cores/threads and RAM on launch:
  - **≤ 12 logical threads** (e.g. Core i5-10400F): runs **1 worker** at full SVT-AV1 efficiency.
  - **16+ logical threads & ≥ 14 GB RAM** (e.g. Core i9-12900H / Ryzen 7 & 9): automatically runs **2 parallel workers** with per-instance SVT-AV1 thread pinning (`lp=half`) so workers never thrash.
- **6-step verified original deletion (optional, persistent)** — Before touching any original video, Squash Box encodes to a hidden `.squash.tmp` file on the same drive and checks:
  1. FFmpeg exit code `0`
  2. Non-empty output & **Never Inflate** guard (discards output if not smaller than source)
  3. `ffprobe` structural validation of video & audio streams
  4. Duration parity (`±2.5%` / `±2.5s`)
  5. **3-point real frame decode test** (start, middle, and last 3 seconds decoded with `-v error` to prove real playability)
  6. Safe removal via **Windows Recycle Bin** by default (or permanent delete if opted in), with non-destructive fallback if the original is locked or open in another player.
- **True Pause & Resume (`0% CPU`)** — Uses native Windows process suspension (`NtSuspendProcess` / `NtResumeProcess`) so you can freeze encoding mid-video to game or work and resume right where you left off.
- **Background-friendly Windows integration** — Runs FFmpeg at `Below Normal` priority by default (with `Eco` and `Normal` options), uses a **Windows Job Object** so zero orphan `ffmpeg.exe` processes can survive app exit, updates the **Windows Taskbar progress bar**, prevents idle sleep while encoding, and supports optional **Sleep / Shut down PC** (with a 30-second cancel countdown) when a batch completes.
- **Already-AV1 guard** — Automatically skips videos already compressed by Squash Box or already compact AV1 so re-dropping a folder never double-compresses files (with a one-click **Force** override per item).

---

## Built-in Presets

| Preset | Video Encoder | Settings | Audio | Best For |
| :--- | :--- | :--- | :--- | :--- |
| **AV1 Essential** *(Default)* | SVT-AV1-Essential 10-bit | `CRF 46` · `P6` · `tune=0:enable-overlays=1` · ≤1080p Peak 30fps | Copy untouched | Everyday maximum quality-to-size ratio |
| **AV1 Tiny** | SVT-AV1-Essential 10-bit | `CRF 50` · `P5` · `tune=0:enable-overlays=1` · ≤1080p Peak 30fps | Copy untouched | Smallest possible files |
| **HEVC 10-bit** | x265 10-bit (`hvc1`) | `CRF 28` · `medium` · `aq-mode=3` · ≤1080p Peak 30fps | Copy untouched | Older Apple / non-AV1 hardware |
| **Audio Only** | Stripped (`-vn`) | `.m4a` `+faststart` | Copy untouched | Instant audio extraction |

Every preset can be fine-tuned via **Customize** (CRF, speed preset, original resolution/FPS toggle, film grain synthesis, denoise, MKV/MP4 container, subtitles, and metadata).

---

## Download & Quick Start

1. Go to [**Releases → Latest**](https://github.com/bankbunk/squash-box/releases/latest).
2. Download **`SquashBox-vX.Y.Z-win64-portable.zip`**.
3. Unzip anywhere on Windows 10 or Windows 11 (x64).
4. Run **`SquashBox.exe`**.

### Portable Folder Layout

```text
SquashBox/
├── SquashBox.exe           # Main desktop app (Rust + Tauri v2, ~6 MB)
├── SquashBox-Updater.exe   # Standalone in-place updater (~2.5 MB)
├── version.txt             # Installed version tag
├── settings.json           # Auto-created portable preferences
├── queue.json              # Persistent queue state
└── bin/
    ├── ffmpeg.exe          # Bundled SVT-AV1-Essential GPL build
    ├── ffprobe.exe
    └── *.dll               # Self-contained FFmpeg runtime DLLs
```

---

## Updating In Place

Squash Box preserves your `settings.json`, `queue.json`, and `./bin/` folder across every update and verifies **SHA-256 checksums** (`checksums.txt`) before applying changes:

- **Inside the app:** Open **Settings → Updates & System** and click **Check** / **Update Now** (downloads only the ~5–7 MB app archive and restarts automatically).
- **Standalone updater:** Double-click **`SquashBox-Updater.exe`** directly inside your Squash Box folder anytime to pull and apply the latest GitHub Release in place.
- **Updating FFmpeg (SVT-AV1-Essential):** Click **Update FFmpeg** in **Settings → Updates & System**, or run `SquashBox-Updater.exe --ffmpeg` to pull the newest build directly from [`nekotrix/FFmpeg-Builds-SVT-AV1-Essential`](https://github.com/nekotrix/FFmpeg-Builds-SVT-AV1-Essential).

---

## Building From Source

All official Windows releases are compiled transparently on GitHub Actions via [`.github/workflows/build-release.yml`](.github/workflows/build-release.yml).

To build locally on Windows (requires Node.js 22+ and Rust stable):

```powershell
npm ci
npm run build
npx @tauri-apps/cli@2 build --no-bundle
cargo build --release --manifest-path updater/Cargo.toml
```

---

## Credits

- [SVT-AV1-Essential](https://github.com/nekotrix/SVT-AV1-Essential) & [nekotrix FFmpeg Builds](https://github.com/nekotrix/FFmpeg-Builds-SVT-AV1-Essential)
- [FFmpeg](https://ffmpeg.org/) · [Tauri v2](https://v2.tauri.app/) · [Rust](https://www.rust-lang.org/)
