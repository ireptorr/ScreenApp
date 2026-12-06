<p align="center">
  <img src="docs/assets/banner.svg" alt="ScreenApp: capture, annotate and share in one keystroke" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ireptorr/ScreenApp/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ireptorr/ScreenApp?style=flat-square&label=release&color=FCA942&labelColor=191714"></a>
  <a href="https://github.com/ireptorr/ScreenApp/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/ireptorr/ScreenApp/total?style=flat-square&color=FCA942&labelColor=191714"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-F1EEEA?style=flat-square&labelColor=191714">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-F1EEEA?style=flat-square&labelColor=191714">
</p>

<p align="center">
  <b>English</b> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <a href="https://github.com/ireptorr/ScreenApp/releases/latest"><b>Download for Windows</b></a>
</p>

---

ScreenApp is a screenshot tool for Windows that stays out of your way. Press a key, draw on the screen, select an area: the capture is copied, saved and, if you want, uploaded with the link in your clipboard. The whole app is a single executable under 1 MB that idles at 0 % CPU in the notification area.

<p align="center">
  <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/accueil.png" alt="ScreenApp home screen" width="760">
</p>

## Features

**Capture**
- Area, full screen (all monitors) or active window, each with its own shortcut.
- The drawing toolbar appears as soon as you press the key: annotate first, then select the area to capture.
- Animated GIF recording of any area.
- Works over games: frames are read straight from the GPU (DXGI), so fullscreen DirectX, Vulkan and OpenGL games don't come out black.
- Magnifier with the pixel color under the cursor, and `C` copies it.

**Annotate**
- Rectangle, arrow, pen, text, highlighter and blur.
- Built-in color palette with recent colors, a hue/saturation picker, hex input and an eyedropper.
- Undo with `Ctrl+Z`, size with the mouse wheel.

**Share**
- Automatic upload after each capture, link copied to the clipboard.
- Images: Catbox, Litterbox (deleted after 72 h), ImgBB with your free key (Discord previews), Imgur. Files: Gofile, which keeps the file name. Text: dpaste.com.
- Your own hosts via ShareX-compatible `.sxcu` files.
- Right-click any file in Explorer and pick **Send with ScreenApp**.
- Upload progress right in the tray icon, one notification at the end with a preview.
- Anonymous uploads are link-only: they never appear in any public listing.

**Everything else**
- History with thumbnails, a built-in viewer with zoom and editing.
- Captures saved in monthly folders (`Captures\12-2026\`…), as PNG, JPG or BMP.
- Every shortcut can be remapped, including `Print Screen`, which ScreenApp takes over from Windows.
- English and French, dark and light themes, following Windows by default.
- One-click updates from the app.

## Screenshots

<p align="center">
  <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/capture.png" alt="Capture settings" width="760">
</p>
<p align="center">
  <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/raccourcis.png" alt="Keyboard shortcuts" width="760">
</p>
<p align="center">
  <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/envoi.png" alt="Upload settings" width="760">
</p>

## Install

1. Download **ScreenApp-Setup-x.y.z.exe** from the [latest release](https://github.com/ireptorr/ScreenApp/releases/latest).
2. Run it. No administrator rights needed: ScreenApp installs for your user only, in `%LOCALAPPDATA%\Programs\ScreenApp`.
3. A short guided tour shows you around, then ScreenApp sits in the notification area.

To uninstall, use *Settings > Apps* like any other app. Settings, history and the log live in `%APPDATA%\ScreenApp`.

## Default shortcuts

| Action | Keys |
|---|---|
| Capture an area | <kbd>Print Screen</kbd> |
| Capture the full screen | <kbd>Ctrl</kbd> + <kbd>Print Screen</kbd> |
| Capture the active window | <kbd>Alt</kbd> + <kbd>Print Screen</kbd> |
| Record a GIF (press again to stop) | <kbd>Shift</kbd> + <kbd>Print Screen</kbd> |
| Drawing tools | <kbd>1</kbd> to <kbd>6</kbd>, <kbd>S</kbd> to go back to selecting |
| Capture the whole screen with your drawings | <kbd>Enter</kbd> |
| Cancel | <kbd>Esc</kbd>, right-click, or the shortcut again |

A left click on the tray icon also starts an area capture. Right-click it for everything else.

## Good to know

- A game running **as administrator** won't pass its keys to a normal app: run ScreenApp as administrator too.
- Old **exclusive fullscreen** games (mostly DirectX 9) may minimize when the area selection opens. The image is already frozen, so the capture still works, and full-screen capture never steals focus.
- **Protected content** (streaming services, some anti-cheats) stays black. That is enforced by Windows and the publisher.

## Build from source

```sh
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64 nsis   # Linux cross-compilation
cargo build --release
cd installer && makensis screenapp.nsi        # installer in dist/
```

On Windows with the MSVC toolchain, `cargo build --release` is enough once the `[build]` section of `.cargo/config.toml` is removed. Each push to `main` with a new version in `Cargo.toml` builds the installer, takes screenshots on Windows and publishes the release automatically.

<p align="center"><sub>Made with care, one keystroke at a time.</sub></p>
