//! Application discovery, launching, window focus and file indexing.
//!
//! The public surface is identical on Linux, macOS and Windows. Each platform
//! provides `load_all_apps`, `system_settings`, `system_actions`,
//! `focus_or_launch_app`, `open_url` and `open_path_xdg` in its own module;
//! the generic fuzzy filtering and home-directory indexing live here.

use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

#[cfg(target_os = "linux")]
#[path = "platform/linux.rs"]
mod imp;
#[cfg(target_os = "macos")]
#[path = "platform/macos.rs"]
mod imp;
#[cfg(target_os = "windows")]
#[path = "platform/windows.rs"]
mod imp;

pub use imp::*;

/// A launchable application, normalized across platforms.
#[derive(Debug, Clone)]
pub struct AppEntry {
    /// Stable lower-case id used for icons, badges and window matching.
    pub id: String,
    /// Platform id: desktop file name on Linux, bundle path on macOS, AppID on
    /// Windows.
    pub desktop_id: String,
    /// Platform launch target: `.desktop` path on Linux, `.app` path on macOS,
    /// `shell:AppsFolder\…` target on Windows.
    pub desktop_path: String,
    pub name: String,
    pub generic_name: String,
    /// Human-readable launch command, shown when there is no generic name.
    pub exec: String,
    /// Parsed argv used to start the app (when the platform supports it).
    pub exec_args: Vec<String>,
    /// Command that opens a second window, when the platform exposes one.
    pub new_window_exec: Option<String>,
    /// Parsed argv for the new-window command.
    pub new_window_args: Vec<String>,
    /// Window class / process hint used for focus matching.
    pub startup_wm_class: String,
    pub dbus_activatable: bool,
    pub categories: Vec<String>,
    pub terminal: bool,
    pub icon: String,
}

/// Historical name kept so the UI code does not need platform conditionals.
pub type LinuxApp = AppEntry;

#[derive(Debug, Clone)]
pub struct IndexedFile {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub extension: String,
}

#[derive(Debug, Clone)]
pub struct SystemSetting {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub command: String,
    pub keywords: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SystemAction {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub command: String,
}

pub fn filter_apps(apps: &[AppEntry], query: &str, limit: usize) -> Vec<AppEntry> {
    let q = query.trim();
    if q.is_empty() {
        return apps.iter().take(limit).cloned().collect();
    }
    let matcher = SkimMatcherV2::default();
    let mut scored: Vec<(i64, AppEntry)> = apps
        .iter()
        .filter_map(|app| {
            let hay = format!(
                "{} {} {}",
                app.name,
                app.generic_name,
                app.categories.join(" ")
            );
            matcher.fuzzy_match(&hay, q).map(|s| (s, app.clone()))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, a)| a).collect()
}

pub fn index_home_files(limit: usize) -> Vec<IndexedFile> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let ignored = [
        ".git",
        "node_modules",
        "target",
        ".cache",
        ".cargo",
        ".rustup",
        "Trash",
        "AppData",
    ];
    let mut out = Vec::new();
    let walker = WalkDir::new(&home)
        .max_depth(4)
        .into_iter()
        .filter_entry(|e| {
            let s = e.path().to_string_lossy();
            !ignored.iter().any(|ig| s.contains(ig))
        });

    for entry in walker.flatten().take(limit) {
        if entry.depth() == 0 {
            continue;
        }
        let path = entry.path();
        out.push(IndexedFile {
            name: entry.file_name().to_string_lossy().to_string(),
            path: path.to_string_lossy().to_string(),
            is_dir: path.is_dir(),
            size_bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
            extension: path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_string(),
        });
    }
    out
}

pub fn filter_files(files: &[IndexedFile], query: &str, limit: usize) -> Vec<IndexedFile> {
    let q = query.trim();
    if q.is_empty() {
        return files.iter().take(limit).cloned().collect();
    }
    let matcher = SkimMatcherV2::default();
    let mut scored: Vec<(i64, IndexedFile)> = files
        .iter()
        .filter_map(|f| matcher.fuzzy_match(&f.name, q).map(|s| (s, f.clone())))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, f)| f).collect()
}

/// Run a shell-style command in the background. Used for Quick Keys, system
/// actions and the legacy fallback paths.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn spawn_detached(cmd: &str, in_terminal: bool) {
    use std::process::{Command, Stdio};

    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return;
    }
    if in_terminal {
        let term = std::env::var("TERMINAL").unwrap_or_else(|_| "x-terminal-emulator".into());
        let _ = Command::new(term)
            .args(["-e", "sh", "-c", trimmed])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        return;
    }
    let _ = Command::new("sh")
        .arg("-c")
        .arg(format!("nohup {} >/dev/null 2>&1 &", trimmed))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(target_os = "macos")]
pub fn spawn_detached(cmd: &str, in_terminal: bool) {
    use std::process::{Command, Stdio};

    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return;
    }
    if in_terminal {
        // Terminal.app has no `-e` flag; ask it to run the command in a new
        // window through AppleScript instead.
        let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("tell application \"Terminal\" to do script \"{escaped}\"");
        let _ = Command::new("osascript")
            .args(["-e", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        return;
    }
    let _ = Command::new("sh")
        .arg("-c")
        .arg(format!("nohup {} >/dev/null 2>&1 &", trimmed))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(windows)]
pub fn spawn_detached(cmd: &str, in_terminal: bool) {
    use std::process::{Command, Stdio};

    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return;
    }
    if in_terminal {
        // Open a visible console window and keep it open after the command
        // finishes.
        let _ = Command::new("cmd")
            .args(["/C", "start", "", "cmd", "/K", trimmed])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        return;
    }
    let mut command = Command::new("cmd");
    command.args(["/C", trimmed]);
    // Hide the console flash for background commands.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Turn a path into a `file://` URI with the characters browsers care about
/// percent-encoded.
#[allow(dead_code)]
pub(crate) fn file_uri(path: &str) -> String {
    if path.starts_with("file://") {
        return path.to_string();
    }
    let absolute = if Path::new(path).is_absolute() {
        path.to_string()
    } else {
        fs::canonicalize(path)
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_else(|_| path.to_string())
    };
    let mut uri = String::from("file://");
    for byte in absolute.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(byte as char)
            }
            _ => uri.push_str(&format!("%{:02X}", byte)),
        }
    }
    uri
}
