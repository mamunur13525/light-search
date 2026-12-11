//! Windows application discovery, launching and window focus.
//!
//! The Start menu catalog is read through `Get-StartApps`, which covers both
//! classic Win32 shortcuts and UWP/MSIX apps. launching uses the
//! `shell:AppsFolder\<AppID>` protocol, and focus uses the `WScript.Shell`
//! automation object to activate the existing window by title or process id.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use walkdir::WalkDir;

use super::{spawn_detached, AppEntry, SystemAction, SystemSetting};

fn powershell(script: &str) -> Option<String> {
    let mut command = Command::new("powershell");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ]);
    // Hide the console window that would otherwise flash on every call.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

fn launch_target(app: &AppEntry) -> bool {
    let mut command = if app.desktop_path.to_lowercase().ends_with(".lnk") {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", &app.desktop_path]);
        command
    } else {
        let mut command = Command::new("explorer.exe");
        command.arg(format!("shell:AppsFolder\\{}", app.desktop_id));
        command
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

fn focus_window(name: &str) -> bool {
    let name = name.replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
         $w = New-Object -ComObject WScript.Shell; \
         if ($w.AppActivate('{name}')) {{ exit 0 }}; \
         $p = Get-Process | Where-Object {{ $_.MainWindowTitle -like '*{name}*' }} | Select-Object -First 1; \
         if ($p -and $w.AppActivate($p.Id)) {{ exit 0 }}; \
         exit 1"
    );
    powershell(&script).is_some()
}

#[derive(serde::Deserialize)]
struct StartApp {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "AppID", default)]
    app_id: String,
}

fn apps_from_start_menu() -> Vec<StartApp> {
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
                  Get-StartApps | Select-Object Name,AppID | ConvertTo-Json -Compress";
    let Some(raw) = powershell(script) else {
        return Vec::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value::<StartApp>(item).ok())
            .collect(),
        Ok(value) => serde_json::from_value::<StartApp>(value).ok().into_iter().collect(),
        Err(_) => Vec::new(),
    }
}

fn start_menu_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(program_data) = std::env::var_os("ProgramData") {
        dirs.push(
            PathBuf::from(program_data)
                .join("Microsoft/Windows/Start Menu/Programs"),
        );
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("Microsoft/Windows/Start Menu/Programs"));
    }
    dirs
}

/// Fallback for systems where `Get-StartApps` is unavailable. Each shortcut is
/// still a valid launch target, even if we cannot read its display name.
fn apps_from_shortcuts() -> Vec<StartApp> {
    let mut apps = Vec::new();
    for dir in start_menu_dirs() {
        if !dir.exists() {
            continue;
        }
        for entry in WalkDir::new(&dir).max_depth(5).into_iter().flatten() {
            let path = entry.path();
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("lnk"))
                .unwrap_or(false)
            {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            apps.push(StartApp {
                name: name.to_string(),
                app_id: path.to_string_lossy().to_string(),
            });
        }
    }
    apps
}

pub fn load_all_apps() -> Vec<AppEntry> {
    let mut catalog = apps_from_start_menu();
    if catalog.is_empty() {
        catalog = apps_from_shortcuts();
    } else {
        // Some Start entries have no AppID; keep the shortcut fallback for
        // those rather than dropping them silently.
        let missing: HashSet<String> = catalog
            .iter()
            .filter(|app| app.app_id.trim().is_empty())
            .map(|app| app.name.clone())
            .collect();
        if !missing.is_empty() {
            catalog.extend(
                apps_from_shortcuts()
                    .into_iter()
                    .filter(|app| missing.contains(&app.name)),
            );
        }
    }

    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for item in catalog {
        if item.name.trim().is_empty() || item.app_id.trim().is_empty() {
            continue;
        }
        let target = item.app_id.trim().to_string();
        if !seen.insert(target.clone()) {
            continue;
        }
        let id = item.name.to_lowercase().replace(' ', "-");
        let is_shortcut = target.to_lowercase().ends_with(".lnk");
        apps.push(AppEntry {
            id,
            desktop_id: target.clone(),
            desktop_path: target.clone(),
            name: item.name.trim().to_string(),
            generic_name: "Windows app".to_string(),
            exec: target.clone(),
            exec_args: if is_shortcut {
                vec![
                    "cmd".to_string(),
                    "/C".to_string(),
                    "start".to_string(),
                    String::new(),
                    target.clone(),
                ]
            } else {
                vec!["explorer.exe".to_string(), format!("shell:AppsFolder\\{target}")]
            },
            new_window_exec: None,
            new_window_args: Vec::new(),
            startup_wm_class: item.name.to_lowercase(),
            dbus_activatable: false,
            categories: Vec::new(),
            terminal: false,
            icon: String::new(),
        });
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

pub fn focus_or_launch_app(app: &AppEntry, force_new_window: bool) -> &'static str {
    if !force_new_window && focus_window(&app.name) {
        return "focused";
    }
    if launch_target(app) {
        return if force_new_window {
            "new-window"
        } else {
            "launched"
        };
    }
    "launched"
}

pub fn open_url(url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    let ok = Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok();
    if !ok {
        spawn_detached(&format!("start \"\" \"{}\"", url.replace('"', "")), false);
    }
}

pub fn open_path_xdg(path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    let _ = Command::new("explorer.exe")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn system_settings(_desktop_env: &str, query: &str) -> Vec<SystemSetting> {
    let items = [
        ("wifi", "Wi-Fi & Network", "Wireless, Ethernet and VPN", "ms-settings:network-wifi"),
        ("bluetooth", "Bluetooth", "Wireless audio and peripherals", "ms-settings:bluetooth"),
        ("display", "Displays", "Resolution, scaling and multiple monitors", "ms-settings:display"),
        ("sound", "Sound", "Output, input and volume", "ms-settings:sound"),
        ("keyboard", "Keyboard", "Layouts and input", "ms-settings:keyboard"),
        ("power", "Power & Battery", "Battery saver and sleep timer", "ms-settings:batterysaver"),
        ("appearance", "Personalization", "Theme, colors and wallpaper", "ms-settings:personalization"),
        ("privacy", "Privacy & Security", "Permissions, camera and firewall", "ms-settings:privacy"),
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
        .map(|(id, title, subtitle, uri)| SystemSetting {
            id: id.to_string(),
            title: title.to_string(),
            subtitle: subtitle.to_string(),
            command: format!("explorer.exe {uri}"),
            keywords: Vec::new(),
        })
        .collect()
}

pub fn system_actions(query: &str) -> Vec<SystemAction> {
    let items = [
        ("lock", "Lock Screen", "Lock this device immediately", "rundll32.exe user32.dll,LockWorkStation"),
        ("sleep", "Sleep", "Put this device to sleep", "rundll32.exe powrprof.dll,SetSuspendState 0,1,0"),
        ("task-manager", "Task Manager", "View running processes and startup apps", "taskmgr"),
        ("empty-recycle", "Empty Recycle Bin", "Permanently delete recycled files", "powershell -NoProfile -Command \"Clear-RecycleBin -Force\""),
        ("terminal", "Open Terminal", "Start a new Command Prompt window", "cmd /C start \"\" cmd"),
        ("settings", "Windows Settings", "Open the Settings app", "explorer.exe ms-settings:"),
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
