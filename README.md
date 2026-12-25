<p align="center">
  <img src="assets/logo.png" width="128" alt="Pixora logo">
</p>

<h1 align="center">Pixora</h1>

<p align="center">
  <b>A fast, lightweight photo viewer for Windows.</b><br>
  Built in Rust with GPUI, made to replace Windows Photos.
</p>

<p align="center">
  <a href="https://github.com/Galaxy-VN/Pixora/releases/latest"><img src="https://img.shields.io/github/v/release/Galaxy-VN/Pixora?style=flat-square&color=f97316&label=release" alt="Latest release"></a>
  <a href="https://github.com/Galaxy-VN/Pixora/releases"><img src="https://img.shields.io/github/downloads/Galaxy-VN/Pixora/total?style=flat-square&color=f97316" alt="Downloads"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Galaxy-VN/Pixora?style=flat-square&color=27272a" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?style=flat-square" alt="Platform: Windows 10 | 11">
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/built%20with-Rust-000000?style=flat-square&logo=rust&logoColor=white" alt="Built with Rust"></a>
  <a href="https://www.gpui.rs"><img src="https://img.shields.io/badge/UI-GPUI-27272a?style=flat-square" alt="UI: GPUI"></a>
  <a href="https://github.com/zed-industries/awesome-gpui"><img src="https://img.shields.io/badge/listed%20in-awesome--gpui-27272a?style=flat-square" alt="Listed in awesome-gpui"></a>
</p>

<p align="center">
  <a href="https://github.com/Galaxy-VN/Pixora/releases/latest"><img src="https://img.shields.io/badge/Download-Pixora%20for%20Windows-f97316?style=for-the-badge" alt="Download Pixora for Windows"></a>
</p>

<p align="center">
  <a href="assets/pixora-film.mp4" title="Watch the film with sound (30s, 1080p60)">
    <img src="assets/pixora-film.webp" width="860" alt="Pixora film: photos fly into the gallery in 3D, zoom into a photo, cull keepers into a 3D deck, play a falling cherry-blossom demo in the video player, save a frame, then a full 3D orbit of photos spins and disappears to leave only the Pixora mark.">
  </a>
</p>

<p align="center">
  <sub><a href="assets/pixora-film.mp4">▶ Watch the 30-second film with sound (1080p60 MP4)</a></sub>
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#keyboard-shortcuts-viewer">Shortcuts</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#license">License</a>
</p>

## Features

- **Gallery**: browse a folder as a thumbnail grid, open subfolders, and filter by All, Picked, Rejected, Unflagged, or Duplicates. Format, Camera, Lens and Year filters combine with the flag filter.
- **Sidebar**: pinned folders, recent folders (a folder joins after you open it 3 times; existing entries keep their place), Places (Pictures, Videos, Desktop, Downloads and drives), smart albums (Picked, 4 stars and up, 5 stars), virtual albums saved in `albums.json`, a folder tree of the open folder, and the Format/Camera/Lens/Year filters with counts. Drag its edge to resize it or hide it from the toolbar; with no folder argument, Pixora opens your Pictures folder.
- **Viewer**: shows photos at native size without upscaling blur. Mouse-wheel or two-finger touchpad pinch zoom anchored at the cursor (up to 800%), an editable zoom box with presets and a slider, a Fit percentage that follows the window size, drag to pan (the photo never slides past its own edges), fullscreen, and EXIF orientation support.
- **Info panel**: file size, dimensions, camera, lens, exposure, ISO, GPS, and a brightness histogram.
- **Culling**: pick (`P`), reject (`X`), and rate 1–5 stars, then move every rejected photo into a `_rejected` subfolder in one click. Ctrl+click, Shift+click, or Ctrl+A selects several photos for batch culling, conversion, metadata removal or recycling.
- **Remove metadata**: writes a `name_clean.ext` copy without EXIF, GPS, XMP, IPTC or comments. JPEG, PNG and WebP keep their pixels unless an EXIF rotation has to be baked in.
- **Set as desktop background**: right-click a photo (or use the viewer's **…** menu) to make it your wallpaper. Any supported format works, including WebP, HEIC and RAW, and EXIF rotation is applied.
- **Video**: MP4, M4V, WebM, MKV and MOV play in the viewer with seek, frame step, volume, loop, and a button that saves the current frame as a PNG. A video opens fitted to the window, enlarging small clips, and the zoom buttons and slider are hidden while it plays. `←` and `→` jump 5 seconds, and quick presses add up. A recording with several audio tracks (for example microphone and desktop audio) plays all of them together, and the **Audio tracks** button next to the volume slider sets each track's volume separately. While a video is open, the toolbar, bottom controls, seek row and info panel hide after 3 seconds without input or when you click the empty space around the video, the mouse pointer hides with them (also in fullscreen), and the video grows to fill the viewer; move the mouse, scroll, press a key or click again to bring them back; `←`/`→` and `↑`/`↓` show only a brief indicator and leave the controls hidden. Clicking the video itself plays or pauses it, and the master volume is remembered between sessions. The controls stay visible while trimming.
- **Trim video**: pick a start and end (`[` and `]` set them at the playhead) and export a `name_trimmed.mp4` copy. Each audio track stays a separate track, or tick **Remove audio** to drop them. Progress shows in a toast.
- **Windows integration**: shows up in *Open with* and *Default apps*, uses a translucent Acrylic window, and adds a **Pixora ▸** Explorer menu for converting photos or removing metadata without opening the app. It handles a whole selection at once, in one background process, with a single error summary if anything fails.
- **Automatic updates**: Pixora checks GitHub Releases at startup and hourly while it is open, downloads a newer release in the background with progress shown on **Restart to update**, verifies it against the SHA-256 published with the release, and installs it in place on exit or from **Restart to update**. **Settings → Check for updates** checks immediately, even with automatic updates off. All-users installs ask for administrator approval before replacing the program. If you are on 0.12.0 or older, install 0.13.0 manually once: older builds check only at startup and can miss releases.

**Supported formats:** JPEG (`.jpg`, `.jpeg`, `.jfif`), PNG, GIF (animated), WebP (animated), AVIF (view only), BMP, TIFF, ICO, TGA, QOI, plus MP4, M4V, WebM, MKV and MOV video. Animations have play/pause (Space) and frame stepping (`,` and `.`). Editing is available for JPEG, PNG, WebP, BMP, and TIFF. HEIC/HEIF and camera RAW are view and convert-from only (not editable).

## Install

1. Download `Pixora-x.y.z-setup.exe` from [Releases](https://github.com/Galaxy-VN/Pixora/releases).
2. Run it and choose:
   - **Install for me only**: no administrator rights needed; installs to `%LOCALAPPDATA%\Programs\Pixora`.
   - **Install for all users**: Windows asks for administrator permission (UAC); installs to `C:\Program Files\Pixora` for every account.
3. To make Pixora the default viewer, open **Settings → Apps → Default apps → Pixora** and choose it for the file types you want. Windows does not allow apps to set themselves as the default.

Silent install: `Pixora-x.y.z-setup.exe /VERYSILENT /CURRENTUSER` (just you) or `/VERYSILENT /ALLUSERS` (all users, run from an elevated prompt).

> The installer is not code-signed yet, so Windows SmartScreen may warn on first run. Choose **More info → Run anyway**.

### Uninstall

Open **Settings → Apps → Installed apps → Pixora → Uninstall**. This removes the program, its shortcuts, and its *Open with* registration.

Ratings, flags, albums, pinned/recent folders and settings are kept in `%LOCALAPPDATA%\Pixora\`. Delete that folder as well if you want to remove them.

### Portable use

`pixora.exe` from a release also runs without installing. To add it to *Open with*, run `pixora.exe --register`, and run `pixora.exe --unregister` to remove it. Add `--system` (from an administrator prompt) to register it for all users.

## Keyboard shortcuts (viewer)

| Key | Action |
|---|---|
| `←` / `→` | Previous / next photo; in a video, back / forward 5 seconds |
| `Ctrl`+`←` / `→`, `PageUp` / `PageDown` | Previous / next file |
| `Esc` | Back to gallery (exits fullscreen first) |
| `F11` | Fullscreen |
| `+` or `=` / `-` | Zoom in / out |
| `0` | Fit to window |
| `I` | Toggle info panel |
| `E` | Edit |
| `P` / `X` / `U` | Pick / reject / clear flag (pick and reject move to the next photo) |
| `Space` | Play / pause (animations and video) |
| `↑` / `↓` | Video volume up / down |
| `[` / `]` | Video trim: set start / end at the playhead |
| `1`–`5`, `` ` `` | Set star rating; `` ` `` clears it |

You can also use the mouse wheel or a touchpad pinch to zoom, drag to pan, double-click to toggle zoom (100% or 2× of Fit), and, on a video, click it to play or pause or click the space around it to show or hide the controls.

In the gallery: `Ctrl+A` selects all visible photos, `Esc` clears the selection, `P` / `X` / `U` pick, reject or unflag the selection, `1`–`5` and `` ` `` rate it, and `Delete` recycles it.

## Build from source

Requirements: Windows 10/11 x64 and the latest stable [Rust](https://rustup.rs) toolchain (MSVC).

```powershell
cargo build --release          # target\release\pixora.exe
cargo test
```

Build the installer (requires [Inno Setup 6.3+](https://jrsoftware.org/isinfo.php), for example `winget install JRSoftware.InnoSetup`):

```powershell
powershell -ExecutionPolicy Bypass -File installer\build.ps1   # dist\Pixora-<version>-setup.exe
```

The version comes from `Cargo.toml`. To regenerate the app icon after changing the design, run `python assets\make_logo.py` (requires Pillow and NumPy).

## License

MIT — see [LICENSE](LICENSE).

Pixora's builds include [rawler](https://github.com/dnglab/dnglab) (LGPL-2.1) for camera RAW decoding; its source is available there, and Pixora can be rebuilt against a modified copy from this repository.
