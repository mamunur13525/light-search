#!/usr/bin/env bash
set -euo pipefail

echo "==> Building Pure Rust Kestrel (no Node.js, no Tauri, no WebKit)"

# Install Rust if missing
if ! command -v cargo >/dev/null 2>&1; then
  echo "==> Installing Rust toolchain..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  # shellcheck source=/dev/null
  source "$HOME/.cargo/env"
fi

# Minimal Linux X11/Wayland graphics deps for eframe/egui + arboard
if command -v apt-get >/dev/null 2>&1; then
  sudo apt-get update
  sudo apt-get install -y build-essential pkg-config libxkbcommon-dev libxcb-shape0-dev libxcb-xfixes0-dev libgtk-3-dev
elif command -v pacman >/dev/null 2>&1; then
  sudo pacman -S --needed --noconfirm base-devel pkgconf libxkbcommon libxcb gtk3
elif command -v dnf >/dev/null 2>&1; then
  sudo dnf install -y gcc pkgconfig libxkbcommon-devel libxcb-devel gtk3-devel
fi

cargo build --release
echo "==> Built pure Rust binary: target/release/kestrel"

if [ "${1:-}" = "--appimage" ]; then
  echo "==> Packaging pure Rust AppImage..."
  mkdir -p AppDir/usr/bin
  cp target/release/kestrel AppDir/usr/bin/kestrel
  cat > AppDir/kestrel.desktop <<'EOF'
[Desktop Entry]
Name=Kestrel
Exec=kestrel
Icon=kestrel
Type=Application
Categories=Utility;
EOF
  cat > AppDir/AppRun <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/kestrel" "$@"
EOF
  chmod +x AppDir/AppRun

  # Minimal 64x64 SVG icon for AppImage
  cat > AppDir/kestrel.svg <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
  <rect width="64" height="64" rx="14" fill="#0F172A"/>
  <circle cx="28" cy="28" r="12" fill="none" stroke="#38BDF8" stroke-width="4"/>
  <line x1="37" y1="37" x2="48" y2="48" stroke="#38BDF8" stroke-width="4" stroke-linecap="round"/>
</svg>
EOF

  if ! command -v appimagetool >/dev/null 2>&1; then
    curl -L -o appimagetool https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-x86_64.AppImage
    chmod +x appimagetool
    APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 ./appimagetool AppDir Kestrel-x86_64.AppImage
  else
    APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 appimagetool AppDir Kestrel-x86_64.AppImage
  fi
  echo "==> Created Kestrel-x86_64.AppImage"
elif [ "${1:-}" = "--install" ]; then
  echo "==> Stopping any older Kestrel instance..."
  pkill -x kestrel 2>/dev/null || true
  rm -f /tmp/kestrel-spotlight.sock
  echo "==> Installing Kestrel to ~/.local/bin and desktop menu..."
  mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/scalable/apps" "$HOME/.config/autostart"
  install -Dm755 target/release/kestrel "$HOME/.local/bin/kestrel"
  cat > "$HOME/.local/share/icons/hicolor/scalable/apps/kestrel.svg" <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
  <rect width="64" height="64" rx="14" fill="#0F172A"/>
  <circle cx="28" cy="28" r="12" fill="none" stroke="#38BDF8" stroke-width="4"/>
  <line x1="37" y1="37" x2="48" y2="48" stroke="#38BDF8" stroke-width="4" stroke-linecap="round"/>
</svg>
EOF
  cat > "$HOME/.local/share/applications/kestrel.desktop" <<EOF
[Desktop Entry]
Name=Kestrel
Comment=Pure Rust Linux Spotlight Search & Command Launcher
Exec=$HOME/.local/bin/kestrel
Icon=kestrel
Terminal=false
Type=Application
Categories=Utility;System;
StartupNotify=false
EOF
  cat > "$HOME/.config/autostart/kestrel.desktop" <<EOF
[Desktop Entry]
Name=Kestrel
Comment=Pure Rust Linux Spotlight Search & Command Launcher
Exec=$HOME/.local/bin/kestrel --tray
Icon=kestrel
Terminal=false
Type=Application
Categories=Utility;System;
StartupNotify=false
EOF
  update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
  echo "==> Installed! Run 'kestrel' or click Kestrel in your CachyOS application menu."
fi
