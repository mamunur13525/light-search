//! macOS application discovery, launching and window focus.
//!
//! Applications are `.app` bundles under `/Applications`,
//! `/System/Applications` and `~/Applications`. `open -a` activates an
//! already-running instance, so Enter focuses the existing window while
//! `open -na` asks for a fresh one.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use walkdir::WalkDir;

use super::{spawn_detached, AppEntry, SystemAction, SystemSetting};

fn app_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Applications/Utilities"),
    ];
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join("Applications"));
    }
    dirs
}

fn spawn_open(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn process_running(name: &str) -> bool {
    // pgrep is exact by default with -x. macOS truncates long process names to
    // 15 characters, so a prefix match is also accepted.
    if Command::new("pgrep")
        .args(["-x", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
    {
        return true;
    }
    let short: String = name.chars().take(15).collect();
    short != name
        && Command::new("pgrep")
            .args(["-x", &short])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
}

pub fn load_all_apps() -> Vec<AppEntry> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();

    for dir in app_dirs() {
        if !dir.exists() {
            continue;
        }
        for entry in WalkDir::new(&dir).max_depth(3).into_iter().flatten() {
            let path = entry.path();
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("app"))
                .unwrap_or(false)
            {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let name = name.to_string();
            let id = name.to_lowercase().replace(' ', "-");
            if !seen.insert(id.clone()) {
                continue;
            }
            let bundle = path.to_string_lossy().to_string();
            apps.push(AppEntry {
                id,
                desktop_id: bundle.clone(),
                desktop_path: bundle.clone(),
                name: name.clone(),
                generic_name: String::new(),
                exec: bundle.clone(),
                exec_args: vec![bundle.clone()],
                new_window_exec: None,
                new_window_args: Vec::new(),
                startup_wm_class: name.to_lowercase(),
                dbus_activatable: false,
                categories: Vec::new(),
                terminal: false,
                icon: String::new(),
            });
        }
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

pub fn focus_or_launch_app(app: &AppEntry, force_new_window: bool) -> &'static str {
    if force_new_window {
        if spawn_open("open", &["-na", &app.desktop_path]) {
            return "new-window";
        }
        return "launched";
    }

    let running = process_running(&app.name);
    if spawn_open("open", &["-a", &app.desktop_path]) {
        return if running { "focused" } else { "launched" };
    }

    // Last resort: the bundle path may not be a valid launch target (for
    // example a symlink that moved). Ask LaunchServices by name.
    let _ = Command::new("open")
        .args(["-a", &app.name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    "launched"
}

pub fn open_url(url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    if !spawn_open("open", &[url]) {
        spawn_detached(&format!("open {}", shell_quote(url)), false);
    }
}

pub fn open_path_xdg(path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    let _ = Command::new("open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn system_settings(_desktop_env: &str, query: &str) -> Vec<SystemSetting> {
    let items = vec![
        (
            "wifi",
            "Wi-Fi & Network",
            "Wireless, Ethernet, and VPN settings",
            "open \"x-apple.systempreferences:com.apple.wifi-settings-extension\"",
            vec!["wifi", "network", "vpn"],
        ),
        (
            "bluetooth",
            "Bluetooth",
            "Wireless audio and peripherals",
            "open \"x-apple.systempreferences:com.apple.BluetoothSettings\"",
            vec!["bluetooth", "devices"],
        ),
        (
            "display",
            "Displays",
            "Resolution, refresh rate, and scaling",
            "open \"x-apple.systempreferences:com.apple.Displays-Settings.extension\"",
            vec!["display", "monitor", "screen"],
        ),
        (
            "sound",
            "Sound",
            "Audio input/output and volume",
            "open \"x-apple.systempreferences:com.apple.Sound-Settings.extension\"",
            vec!["sound", "audio", "volume"],
        ),
        (
            "keyboard",
            "Keyboard & Shortcuts",
            "Layouts and system keybindings",
            "open \"x-apple.systempreferences:com.apple.Keyboard-Settings.extension\"",
            vec!["keyboard", "shortcuts"],
        ),
        (
            "power",
            "Battery & Power",
            "Energy settings and sleep timer",
            "open \"x-apple.systempreferences:com.apple.Battery-Settings.extension\"",
            vec!["power", "battery", "sleep"],
        ),
        (
            "appearance",
            "Appearance",
            "Light/dark mode, accent color and wallpaper",
            "open \"x-apple.systempreferences:com.apple.Appearance-Settings.extension\"",
            vec!["appearance", "theme", "dark", "wallpaper"],
        ),
        (
            "privacy",
            "Privacy & Security",
            "Permissions, FileVault and firewall",
            "open \"x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension\"",
            vec!["privacy", "security", "firewall"],
        ),
    ];

    let q = query.trim().to_lowercase();
    let mut all: Vec<SystemSetting> = items
        .into_iter()
        .map(|(id, title, subtitle, command, keywords)| SystemSetting {
            id: id.to_string(),
            title: title.to_string(),
            subtitle: subtitle.to_string(),
            command: command.to_string(),
            keywords: keywords.into_iter().map(str::to_string).collect(),
        })
        .collect();
    if q.is_empty() {
        return all;
    }
    all.retain(|s| {
        s.title.to_lowercase().contains(&q)
            || s.subtitle.to_lowercase().contains(&q)
            || s.keywords.iter().any(|k| k.contains(&q))
    });
    all
}

pub fn system_actions(query: &str) -> Vec<SystemAction> {
    let items = [
        (
            "lock",
            "Lock Screen",
            "Lock this Mac immediately",
            "\"/System/Library/CoreServices/Menu Extras/User.menu/Contents/Resources/CGSession\" -suspend",
        ),
        (
            "sleep",
            "Sleep",
            "Put this Mac to sleep",
            "pmset sleepnow",
        ),
        (
            "empty-trash",
            "Empty Trash",
            "Permanently delete items in the Trash",
            "osascript -e 'tell application \"Finder\" to empty trash'",
        ),
        (
            "activity",
            "Activity Monitor",
            "View running processes and resource usage",
            "open -a \"Activity Monitor\"",
        ),
        (
            "screenshot",
            "Take Screenshot",
            "Open the macOS screenshot toolbar",
            "open -a Screenshot",
        ),
        (
            "terminal",
            "Open Terminal",
            "Start a new Terminal window",
            "open -a Terminal",
        ),
    ];

    let q = query.trim().to_lowercase();
    items
        .into_iter()
        .filter(|(id, title, subtitle, _)| {
            q.is_empty()
                || title.to_lowercase().contains(&q)
                || subtitle.to_lowercase().contains(&q)
                || id.contains(&q)
        })
        .map(|(id, title, subtitle, command)| SystemAction {
            id: id.to_string(),
            title: title.to_string(),
            subtitle: subtitle.to_string(),
            command: command.to_string(),
        })
        .collect()
}
