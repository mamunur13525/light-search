# Kestrel — Pure Rust Spotlight Launcher

A 100% pure Rust desktop launcher built with **eframe / egui** — no Tauri, no WebKit, and no Node.js runtime. It runs on **Linux**, **macOS** and **Windows** from the same codebase.

## Features
- **Settings Control Center**: Opening Kestrel launches the Settings window immediately. On Linux a persistent `StatusNotifierItem` tray icon is added; on macOS and Windows Kestrel stays running in the background when the window is closed so global shortcuts keep working.
- **Open Spotlight Anytime**: Click **Open Spotlight Search Bar** inside Settings, use the tray icon on Linux, or press your global shortcut.
- **Universal Search**: Finds applications on each platform (`.desktop` files, Flatpak and Snap on Linux; `.app` bundles on macOS; Start-menu/Win32 and UWP apps on Windows), files in `$HOME`, and system settings panes.
- **Focus Existing Apps / New Windows**: Enter on a running app focuses its existing window; Ctrl/Shift+Enter, Ctrl+Click, right-click or middle-click opens a new window. Uses Hyprland, KDE, Sway, X11 and a bundled Shell helper on GNOME Wayland; LaunchServices on macOS; `WScript.Shell`/`shell:AppsFolder` on Windows.
- **Web Search**: Every non-empty query gets a final “Search the web for …” row that opens your default browser. `?query` searches the web directly, URL-looking queries open directly, and the search URL is configurable in Settings.
- **Actions, Quick Keys & Clipboard**: Background clipboard daemon (`arboard`) + custom Quick Keys + customizable global shortcuts rebindable in Settings.
- **Math & Conversions**: Built-in Rust math evaluator (`18% of 2450`, `sqrt(144)`) + unit conversions (`512 gb to tb`, `32 c to f`) + live currency (`120 usd to eur`).
- **Everyday Lookups**: Live weather (`weather Tokyo`), dictionary (`define ephemeral`), time zones (`time London`), and flight info (`flight BA117`).

## Build & Install

### Linux (CachyOS / Arch / Ubuntu / Fedora)

```bash
chmod +x build-linux.sh
./build-linux.sh --install   # Installs ~/.local/bin/kestrel + app menu entry + autostart
./build-linux.sh --appimage  # Packages Kestrel-x86_64.AppImage
```

### macOS

```bash
cargo build --release
# Optional: copy the binary into an .app bundle or /usr/local/bin
install -m 755 target/release/kestrel /usr/local/bin/kestrel
```

Global shortcuts use the system-wide hotkey listener, so no extra permissions are required. Application discovery reads `/Applications`, `/System/Applications` and `~/Applications`.

### Windows

```powershell
cargo build --release
# Binary: target\release\kestrel.exe
```

Application discovery uses `Get-StartApps` (UWP/MSIX and Win32) with a Start-menu shortcut fallback. Global shortcuts use the built-in hotkey listener.

## Linux Wayland Global Shortcut Integration

Kestrel listens on `/tmp/kestrel-spotlight.sock`, so Wayland compositors (KDE Plasma 6, Hyprland, Sway, GNOME Wayland) can bind keys directly to toggle Kestrel instantaneously:
- `kestrel` — Open the Settings & Control Center window
- `kestrel --spotlight` (or `--toggle`) — Open / toggle the Spotlight search bar
- `kestrel --clipboard` — Open Clipboard History
- `kestrel --actions` — Open Actions & Quick Keys

