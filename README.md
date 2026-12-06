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
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/home-en-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/home-en-dark.png" alt="ScreenApp home screen" width="760">
  </picture>
</p>

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/capture.svg" width="40" align="left">&nbsp;<b>Capture anything</b><br>
      &nbsp;Area, full screen across all monitors, active window or animated GIF.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/draw.svg" width="40" align="left">&nbsp;<b>Draw before you capture</b><br>
      &nbsp;Arrow, text, highlighter, blur… with a palette, hex field and eyedropper.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/share.svg" width="40" align="left">&nbsp;<b>Share in one step</b><br>
      &nbsp;Automatic upload, link in your clipboard, preview in the notification.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/explorer.svg" width="40" align="left">&nbsp;<b>Send from Explorer</b><br>
      &nbsp;Right-click any file and pick <i>Send with ScreenApp</i>.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/game.svg" width="40" align="left">&nbsp;<b>Works over games</b><br>
      &nbsp;Frames come straight from the GPU: no more black fullscreen captures.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/history.svg" width="40" align="left">&nbsp;<b>Find it again</b><br>
      &nbsp;History with thumbnails, built-in viewer, zoom, edit and delete.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/keyboard.svg" width="40" align="left">&nbsp;<b>Your shortcuts</b><br>
      &nbsp;Remap everything, Print Screen included. Annotate with keys 1 to 6.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/lock.svg" width="40" align="left">&nbsp;<b>Private by default</b><br>
      &nbsp;Anonymous uploads are link-only, never listed publicly.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/theme.svg" width="40" align="left">&nbsp;<b>Dark or light, EN or FR</b><br>
      &nbsp;Follows Windows by default, switch anytime.
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/icons/update.svg" width="40" align="left">&nbsp;<b>Always up to date</b><br>
      &nbsp;One click in the app installs the new version.
    </td>
  </tr>
</table>

<details>
<summary><b>More details</b></summary>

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

</details>

## Screenshots

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/capture-en-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/capture-en-dark.png" alt="Capture settings" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/shortcuts-en-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/shortcuts-en-dark.png" alt="Keyboard shortcuts" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/upload-en-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/upload-en-dark.png" alt="Upload settings" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/history-en-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/history-en-dark.png" alt="History" width="760">
  </picture>
</p>
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="https://github.com/ireptorr/ScreenApp/releases/latest/download/viewer-en-light.png">
    <img src="https://github.com/ireptorr/ScreenApp/releases/latest/download/viewer-en-dark.png" alt="Built-in viewer" width="760">
  </picture>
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
