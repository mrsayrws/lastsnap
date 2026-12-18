<p align="center">
  <img src="docs/assets/icon.png" width="104" height="104" alt="LastSnap icon">
</p>

<h1 align="center">LastSnap</h1>

<p align="center">
  <strong>The last screenshot app you'll ever need.</strong><br>
  Capture a region, mark it up in Arabic or English, and pull the text straight out of any image — natively, offline, in milliseconds.
</p>

<p align="center">
  <a href="https://github.com/mrsayrws/lastsnap/releases/latest"><img alt="Download for Windows" src="https://img.shields.io/badge/download-v0.1.0%20%C2%B7%20Windows%2010%20%26%2011-18181b?style=flat-square"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-18181b?style=flat-square"></a>
  <a href="https://www.rust-lang.org"><img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-18181b?style=flat-square"></a>
  <a href="https://mrsayrws.github.io/lastsnap/"><img alt="Website" src="https://img.shields.io/badge/website-mrsayrws.github.io-18181b?style=flat-square"></a>
</p>

<p align="center">
  <img src="docs/assets/demo.gif" width="900" alt="LastSnap: the editor with an annotated report, an Arabic OCR panel and the clipboard palette">
</p>

<p align="center"><sub>8-second loop rendered from the real v0.1.0 build · <a href="docs/assets/demo.mp4">watch the 30-second launch film</a></sub></p>

---

## Why LastSnap

LastSnap replaces the pile of tools you use around a screenshot — Snipping Tool, a paint app, an OCR website and a clipboard manager — with one small native Windows app that works entirely on your PC.

| | |
|:--|:--|
| **8.9 MB** app | One native executable written in Rust with eframe/egui. No Electron, Chromium, WebView2 or Python runtime. |
| **0.37 s** Arabic OCR | Measured on a full 1060 × 685 report page — 17 lines of Arabic and English, recognised offline by the OCR engine built into Windows. |
| **14.5 MB** single-file installer | System install into `%ProgramFiles%\LastSnap` for every account (or per-user, no admin prompt), Settings inside the Start menu and Windows Settings, optional migration from Snipping Tool and Photos, and a clean uninstaller. |
| **0** telemetry | No analytics, no auto-updater, no account. Nothing leaves your computer. |

## Highlights

- **One shortcut to capture.** `Ctrl+Shift+S` dims the screen, shows pixel dimensions as you drag, and opens the editor the moment you release. Multi-monitor and high-DPI aware.
- **Annotation that keeps up.** Pen, arrow, rectangle, ellipse, highlight, pixel blur, numbered step badges, crop and shaped text — with colour swatches, stroke controls and 40-step undo/redo.
- **Text right out of the picture.** OCR runs through `Windows.Media.Ocr`, supports every OCR language installed on your PC, picks the best match automatically, can overlay word boxes on the image, and copies the recognised text in one click.
- **Arabic and English, shaped properly.** [Cosmic Text](https://github.com/pop-os/cosmic-text) shapes annotations, inputs and OCR results, so Arabic joins correctly and mixed right-to-left lines read the way they should.
- **A clipboard you'll actually use.** Every text and image clip lands in a searchable, pinnable history. Press `Ctrl+Shift+V` anywhere for a fast Rust palette — or optionally let LastSnap take over `Ctrl+V`.
- **Monochrome, made with care.** Hand-painted icons, a custom title bar, crisp dark and light themes, and an interface that stays black, white and grey so your screenshot is the star.
- **Stays ready after you close it.** Closing the window keeps LastSnap in the tray so `Ctrl+Shift+S` works like a built-in Windows feature. Turn it off any time in Settings.
- **An installer that becomes part of Windows.** A single setup installs for every account into `%ProgramFiles%\LastSnap` with one administrator prompt, adds **LastSnap**, **LastSnap Settings** and **Uninstall LastSnap** to Start menu › LastSnap, and registers LastSnap under Windows Settings → Apps → LastSnap (Modify opens LastSnap Settings). Prefer no prompt? Pick **Just me**. Optionally hand Print Screen to LastSnap, adopt LastSnap as your image viewer, remove Windows Snipping Tool or Photos, and uninstall without leftovers.

## Screenshots

| Editor — dark | Editor — light |
|:---:|:---:|
| ![Editor in dark theme with annotations and an open OCR panel](docs/assets/screens/editor-dark.png) | ![Editor in light theme](docs/assets/screens/editor-light.png) |

| Region capture overlay | Clipboard palette (`Ctrl+Shift+V`) |
|:---:|:---:|
| ![Capture overlay with a selected report window and pixel dimensions](docs/assets/screens/capture-overlay.png) | ![Clipboard palette with recent text and image clips](docs/assets/screens/clipboard-palette.png) |

| Clipboard history | Settings |
|:---:|:---:|
| ![Clipboard history in dark theme](docs/assets/screens/clipboard-dark.png) | ![Settings in dark theme](docs/assets/screens/settings-dark.png) |

| Setup | Home in light theme |
|:---:|:---:|
| ![LastSnap Setup with all-users scope, Program Files location, startup options and optional Windows replacements](docs/assets/screens/installer.png) | ![Home view in light theme](docs/assets/screens/home-light.png) |

## Install

LastSnap v0.1.0 targets 64-bit Windows 10 and Windows 11.

| Download | Size | What it is |
|:--|:--|:--|
| **[LastSnap-Setup-0.1.0.exe](https://github.com/mrsayrws/lastsnap/releases/latest/download/LastSnap-Setup-0.1.0.exe)** | 14.5 MB | Recommended. Installs for every Windows account into `%ProgramFiles%\LastSnap` with one administrator prompt (pick **Just me** to install per-user into `%LOCALAPPDATA%\Programs\LastSnap` with no prompt), adds LastSnap, LastSnap Settings and Uninstall shortcuts to Start menu › LastSnap, registers in Windows Settings → Apps, and starts quietly in the background. |
| [LastSnap.exe](https://github.com/mrsayrws/lastsnap/releases/latest/download/LastSnap.exe) | 8.9 MB | Portable app. Run it from any folder. |
| [SHA256SUMS.txt](https://github.com/mrsayrws/lastsnap/releases/latest/download/SHA256SUMS.txt) | — | SHA-256 checksums for both files. |

> **SmartScreen note:** LastSnap is not code-signed yet, so Windows may show a SmartScreen warning on first launch. Choose **More info → Run anyway**, or verify the SHA-256 checksum first.

The **Install** page in Setup gives you these choices, all optional and explained in plain words:

- **All users on this PC** (default) — installs into `%ProgramFiles%\LastSnap` for every Windows account, with one administrator prompt; or **Just me** — installs into `%LOCALAPPDATA%\Programs\LastSnap` with no prompt at all;
- launch at startup, keep running in the background after closing the window, desktop shortcut;
- **Print Screen key** — Print Screen starts a LastSnap capture while Windows' own snip hotkey is switched off (recommended, and reversible);
- **`Ctrl+V` clipboard palette** — swap plain paste for LastSnap's palette in every app (`Ctrl+Shift+V` always works either way);
- **Use LastSnap for images** — adds LastSnap to “Open with”, registers PNG, JPG/JPEG, BMP, WebP and GIF, and offers to open Windows' Default apps page so you can confirm the choice;
- **Remove Windows Snipping Tool or Photos** — shown only when those Microsoft Store apps are installed, never ticked by default, and never removed silently.

When setup finishes, LastSnap is already running quietly in the background if **Keep running in the background** is on. After that:

- **Start menu › LastSnap** holds **LastSnap**, **LastSnap Settings** and **Uninstall LastSnap** (all-users installs add these for every account).
- **Windows Settings → Apps → LastSnap → Modify** opens LastSnap Settings; **Uninstall** removes the app for the scope it was installed in.
- Closing the LastSnap window hides it to the tray instead of quitting, so `Ctrl+Shift+S` keeps working. Switch that off under Settings → Behavior or from the tray menu.

### Command line

```text
LastSnap.exe                    # open the window
LastSnap.exe --background       # start quietly in the tray
LastSnap.exe --view=home        # open on Home, Clipboard or Settings
LastSnap.exe --view=clipboard
LastSnap.exe --view=settings
LastSnap.exe --open report.png  # open an image straight in the editor
```

If LastSnap is already running, a second launch forwards the request (Settings, Clipboard, an image) to the running copy and brings it to the front.

```text
LastSnap-Setup-0.1.0.exe --silent                       # Program Files if elevated, otherwise per-user
LastSnap-Setup-0.1.0.exe --silent --user                # per-user, no admin prompt
LastSnap-Setup-0.1.0.exe --silent --machine             # all users (asks for administrator permission in the GUI; run elevated for silent)
LastSnap-Setup-0.1.0.exe --silent --dir "D:\Tools\LastSnap"
LastSnap-Setup-0.1.0.exe --uninstall --silent
LastSnap-Setup-0.1.0.exe --uninstall --silent --keep-settings
```

| Installer flag | Effect |
|:--|:--|
| `--silent`, `--quiet` | Unattended install using the recommended defaults. Installs for all users when the process is elevated, otherwise only for the current user. |
| `--machine`, `--all-users` | Install for every Windows account into `%ProgramFiles%\LastSnap`. Without elevation the GUI setup shows a UAC prompt; silent mode exits with code 4. |
| `--user`, `--current-user` | Install only for your Windows account into `%LOCALAPPDATA%\Programs\LastSnap` — no admin prompt. |
| `--dir <path>` | Install into a folder of your choice. |
| `--no-startup` | Do not add LastSnap to Windows startup. |
| `--no-tray` | Do not keep LastSnap running in the background and do not auto-start it after setup. |
| `--no-desktop` | Do not create a desktop shortcut. |
| `--no-printscreen` | Leave Windows' own Print Screen snip shortcut untouched. |
| `--ctrl-v` | Also let LastSnap take over `Ctrl+V` for the clipboard palette. |
| `--no-viewer` | Skip image-viewer registration. |
| `--remove-snip`, `--remove-photos` | Remove Windows Snipping Tool / Photos when present (never done by default). |
| `--uninstall` | Remove LastSnap (same as running **Uninstall LastSnap** from Start menu › LastSnap or `Uninstall.exe`). |
| `--keep-settings` | Keep your settings while uninstalling. |

The uninstaller removes program files, the **LastSnap** Start menu folder, the desktop shortcut, the startup entry, image-viewer registration (including App Paths), the Windows Settings entry and registry keys, restores Windows' own Print Screen snip shortcut, and then deletes itself. An all-users uninstall asks for administrator permission once and also cleans up any leftover per-user copy. Settings in `%APPDATA%\LastSnap` are removed too unless you tick **Keep my LastSnap settings**.

## Keyboard shortcuts

**Global**

| Shortcut | Action |
|:--|:--|
| `Ctrl+Shift+S` | Capture a region |
| `Ctrl+Shift+V` | Open the clipboard palette |
| `Print Screen` | Capture a region (optional takeover, on by default; toggle in Setup or Settings) |

**Capture overlay:** drag with the mouse; the editor opens when you release. `Enter` confirms the selection, `Esc` or right-click cancels.

**Editor tools**

| Key | Tool | Key | Tool |
|:--:|:--|:--:|:--|
| `V` | Select | `H` | Highlight |
| `P` | Pen | `B` | Pixel blur |
| `A` | Arrow | `T` | Text |
| `R` | Rectangle | `N` | Step badge |
| `O` | Ellipse | `C` | Crop |

**Editor commands**

| Shortcut | Action |
|:--|:--|
| `Ctrl+C` | Copy the marked-up image to the clipboard |
| `Ctrl+S` | Save PNG to your save folder |
| `Ctrl+Shift+E` | Save as… to a file you choose (PNG) |
| `Ctrl+Z` | Undo |
| `Ctrl+Shift+Z` / `Ctrl+Y` | Redo |
| `Delete` / `Backspace` | Remove the selected annotation |
| `Enter` | Confirm text or crop |
| `Esc` | Cancel a drawing, deselect, or close the editor |
| Mouse wheel | Zoom the canvas (0.5×–6×) |
| Middle-drag | Pan the canvas |
| `Ctrl+F` | Search your clipboard (in the Clipboard view) |

## Launch film

A 30-second, 1080p30 tour of the app — hook, editor, capture-to-text OCR, annotation, clipboard, numbers and end card — rendered frame by frame from the real v0.1.0 build.

[![LastSnap launch film poster](docs/assets/demo-poster.jpg)](docs/assets/demo.mp4)

- [Watch / download `demo.mp4`](docs/assets/demo.mp4) — 1920 × 1080, 30 fps, H.264, 5.1 MB
- [`docs/assets/demo.gif`](docs/assets/demo.gif) — 960 × 540, 20 fps, 8-second seamless loop used at the top of this page
- [`docs/assets/social.png`](docs/assets/social.png) — 1280 × 640 social card
- Sources for all three are in [`docs/promo/`](docs/promo/) (`launch.html`, `loop.html` and `social.html`; each exposes `window.seek(seconds)` for frame-exact capture)

## Build from source

Requirements: Windows 10/11 x64, the Rust toolchain (stable; built and tested with Rust 1.100) and the Visual Studio Build Tools with the Windows SDK (for the MSVC linker and `rc.exe`).

```powershell
git clone https://github.com/mrsayrws/lastsnap.git
cd lastsnap
cargo build --release
```

This produces two executables:

- `target\release\lastsnap.exe` — the app (shipped as `LastSnap.exe`)
- `target\release\lastsnap-setup.exe` — the installer / uninstaller host

Pack the single-file installer by appending the app to the setup host:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\pack.ps1 `
  -SetupExe target\release\lastsnap-setup.exe `
  -AppExe   target\release\lastsnap.exe `
  -OutExe   dist\LastSnap-Setup-0.1.0.exe
```

`pack.ps1` appends the app payload plus a 24-byte trailer (length + `LASTSNAPPAYLOAD1` magic), so Setup carries everything it needs in one file.

Dev helpers:

```powershell
cargo run --example ocrtest -- capture.png   # time Windows OCR on an image, 1× and 2×, en-US and ar-SA
cargo run --example mkicon                   # regenerate assets/icon.ico and assets/icon.png
```

## Architecture

| Area | How it works |
|:--|:--|
| Interface | `eframe` / `egui` 0.32 with a frameless viewport, custom title bar and hand-painted monochrome icons. |
| Capture & overlay | Win32 GDI `BitBlt` on a DPI-aware path, plus a layered selection overlay that shows pixel dimensions and crops the capture on release. |
| OCR | `Windows.Media.Ocr` on a background thread; the language list comes from the OCR packs installed in Windows. |
| Text shaping | `cosmic-text` for Arabic/English shaping and fallback, with the system fonts loaded at runtime. |
| Clipboard | `arboard` plus native Win32 image clipboard; text and image history is kept in memory only. |
| Hotkeys & hook | `global-hotkey` for `Ctrl+Shift+S` / `Ctrl+Shift+V`; a low-level keyboard hook implements the optional Print Screen and `Ctrl+V` takeovers. |
| Tray & shell | Native Win32 tray icon, `Run` registry entry, and a `LastSnap.Image` ProgID registered for image files. |
| Installer | Its own small eframe app, with the app executable appended to it by `scripts/pack.ps1`. Installs all-users (HKLM, Program Files, common Start menu and Public desktop) or per-user (HKCU, AppData), registering `ModifyPath` so Windows Settings → Apps → Modify opens LastSnap Settings. |

```text
src/
  main.rs            app entry point, single-instance handling
  lib.rs             shared constants (version, website, repository)
  app.rs             window chrome and Home / Clipboard / Settings views
  editor.rs          annotation editor, tools and OCR panel
  document.rs        image document, annotation rendering and PNG export
  text.rs            shaped text rendering for Arabic and English
  ocr.rs             Windows.Media.Ocr wrapper and language discovery
  clipboard.rs       clipboard history, persistence-free store and palette
  platform.rs        Win32 capture, overlay, DPI, hotkeys, hooks and registry
  theme.rs           monochrome palettes, widgets and icons
  tray.rs            system tray icon and menu
  config.rs          JSON settings
  events.rs          background-to-UI event channel
  hook.rs            optional low-level keyboard hook
  widgets.rs         shared custom-painted controls
  bin/lastsnap-setup.rs   installer and uninstaller
docs/                website (GitHub Pages), screenshots, launch film sources
scripts/pack.ps1     single-file installer packer
```

## Configuration

Settings live per Windows account in `%APPDATA%\LastSnap\config.json` and are written whenever you change something in the app or Setup. Even for an all-users install, the startup entry (`HKCU\…\Run`) and settings stay per account so LastSnap Settings keeps working without administrator rights.

| Key | Default | Meaning |
|:--|:--|:--|
| `theme` | `"dark"` | `"dark"` or `"light"`. |
| `launch_at_startup` | `false` | Start quietly in the tray when you sign in to Windows. |
| `close_to_tray` | `true` | Closing the window hides LastSnap instead of quitting it. |
| `printscreen_capture` | `true` | Print Screen starts a LastSnap capture (Windows' snip hotkey is switched off while enabled). |
| `replace_ctrl_v` | `false` | `Ctrl+V` opens the clipboard palette in every app. |
| `ocr_language` | `null` | Windows OCR language tag such as `"ar-SA"`; `null` picks the best installed match automatically. |
| `ocr_auto_copy` | `false` | Copy OCR text as soon as recognition finishes. |
| `auto_save` | `false` | Save captures automatically when the editor opens. |
| `save_dir` | `Pictures\LastSnap` | Folder for saved PNG captures. |
| `history_limit` | `60` | Text clips kept in memory. |
| `image_history_limit` | `16` | Image clips kept in memory. |
| `show_ocr_boxes` | `false` | Draw OCR word boxes over the image. |
| `ui_language` | `"en"` | Interface language (`"en"` or `"ar"`). |

## Privacy

LastSnap makes no network requests: there is no telemetry, no analytics and no auto-updater. OCR runs on your PC through the engine that ships with Windows. Clipboard history, OCR results and undo history live in memory only; the app writes only the PNG files you save and its `config.json`.

## Website & promo

The bilingual (English / Arabic, RTL) website lives in [`docs/`](docs/) and is published with GitHub Pages: **https://mrsayrws.github.io/lastsnap/**. It has no external fonts, scripts or CDNs. The launch film and README loop are self-contained HTML scenes in [`docs/promo/`](docs/promo/) rendered with headless Chromium and ffmpeg.

## Credits & license

Released under the [MIT License](LICENSE) © 2026 LastSnap contributors.

Built on the shoulders of [eframe/egui](https://github.com/emilk/egui), [windows-rs](https://github.com/microsoft/windows-rs), [cosmic-text](https://github.com/pop-os/cosmic-text), [arboard](https://github.com/1Password/arboard), [global-hotkey](https://github.com/tauri-apps/global-hotkey), [image](https://github.com/image-rs/image), [rfd](https://github.com/PolyMeilex/rfd) and the other crates listed in [`Cargo.toml`](Cargo.toml).
