# Kestrel — Pure Rust Linux Spotlight Launcher

100% pure Rust desktop software built with **eframe / egui** and **ksni** system tray — no Tauri, no WebKit, and no Node.js runtime.

## Features
- **Settings Control Center & Tray Icon**: Opening Kestrel launches the Settings window immediately and places a persistent icon in your system tray (`StatusNotifierItem`). Closing the window minimizes Kestrel to the tray.
- **Open Spotlight Anytime**: Click **Open Spotlight Search Bar** inside Settings, click the tray icon, or press your global shortcut (`kestrel --spotlight` on Wayland).
- **Universal Search**: Scans `.desktop` apps (`/usr/share/applications`, `~/.local/share/applications`, Flatpak, Snap), `$HOME` files by name, and GNOME/KDE System Settings.
- **Focus Existing Apps / New Windows**: Enter on a running app focuses its existing window; Ctrl/Shift+Enter, Ctrl+Click, right-click or middle-click opens a new window. Works with Hyprland, KDE, Sway, X11 and (via a tiny bundled Shell helper) GNOME Wayland.
- **Web Search**: Every non-empty query gets a final “Search the web for …” row that opens your default browser. `?query` searches the web directly, URL-looking queries open directly, and the search URL is configurable in Settings.
- **Actions, Quick Keys & Clipboard**: Background clipboard daemon (`arboard`) + custom Quick Keys + customizable global shortcuts (`Alt+Space`, `Ctrl+Shift+V`, `Ctrl+Shift+A`, `Ctrl+Comma`) rebindable in Settings.
- **Math & Conversions**: Built-in Rust math evaluator (`18% of 2450`, `sqrt(144)`) + unit conversions (`512 gb to tb`, `32 c to f`) + live currency (`120 usd to eur`).
- **Everyday Lookups**: Live weather (`weather Tokyo`), dictionary (`define ephemeral`), time zones (`time London`), and flight info (`flight BA117`).

## Build & Install on Linux (CachyOS / Arch / Ubuntu / Fedora)

```bash
chmod +x build-linux.sh
./build-linux.sh --install   # Installs ~/.local/bin/kestrel + app menu entry + autostart
./build-linux.sh --appimage  # Packages Kestrel-x86_64.AppImage
```

## Wayland Global Shortcut Integration

Kestrel listens on `/tmp/kestrel-spotlight.sock`, so Wayland compositors (KDE Plasma 6, Hyprland, Sway, GNOME Wayland) can bind keys directly to toggle Kestrel instantaneously:
- `kestrel` — Open the Settings & Control Center window
- `kestrel --spotlight` (or `--toggle`) — Open / toggle the Spotlight search bar
- `kestrel --clipboard` — Open Clipboard History
- `kestrel --actions` — Open Actions & Quick Keys

On GNOME Wayland, Kestrel installs a tiny companion Shell extension (`kestrel-focus@kestrel.local`) so Enter can focus an already-open app. GNOME only scans extensions at session start, so log out and back in once after the first launch. It can be disabled or reinstalled from **Settings → GNOME Window Focus Helper**.
