//! Optional GNOME Shell helper used to focus an already-running application.
//!
//! On Wayland a normal client is not allowed to raise another client's
//! window. GNOME exposes no D-Bus method for this either, so Kestrel ships a
//! tiny companion GNOME Shell extension (`kestrel-focus@kestrel.local`) that
//! runs inside the compositor and exports `org.kestrel.Focus.FocusWindow`.
//!
//! The extension is installed and enabled automatically on GNOME. GNOME only
//! scans the extensions directory at session start, so on the very first run
//! the user has to log out and back in once before the helper becomes live.

use crate::scanner::LinuxApp;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

pub const EXTENSION_UUID: &str = "kestrel-focus@kestrel.local";
const EXTENSION_NAME: &str = "Kestrel Focus Helper";
const BUS_NAME: &str = "org.kestrel.Focus";
const OBJECT_PATH: &str = "/org/kestrel/Focus";

const METADATA_JSON: &str =
    include_str!("../assets/gnome-extension/kestrel-focus@kestrel.local/metadata.json");
const EXTENSION_JS: &str =
    include_str!("../assets/gnome-extension/kestrel-focus@kestrel.local/extension.js");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperStatus {
    /// Not a GNOME session (or `gsettings` is unavailable).
    Unsupported,
    /// Helper files are not installed yet.
    NotInstalled,
    /// Helper files exist, but the extension is not in enabled-extensions.
    InstalledDisabled,
    /// Enabled for the next GNOME Shell start, but not running in this session.
    InstalledPending,
    /// The helper is installed, enabled and currently answering on D-Bus.
    InstalledEnabled,
}

impl HelperStatus {
    pub fn label(self) -> &'static str {
        match self {
            HelperStatus::Unsupported => "Not needed on this desktop",
            HelperStatus::NotInstalled => "Not installed",
            HelperStatus::InstalledDisabled => "Installed · enable pending",
            HelperStatus::InstalledPending => "Installed · log out/in to activate",
            HelperStatus::InstalledEnabled => "Installed & active",
        }
    }

    pub fn is_enabled(self) -> bool {
        matches!(self, HelperStatus::InstalledEnabled)
    }
}

fn extension_dir() -> Option<PathBuf> {
    Some(
        dirs::data_dir()?
            .join("gnome-shell")
            .join("extensions")
            .join(EXTENSION_UUID),
    )
}

fn write_if_changed(path: &PathBuf, content: &str) -> Result<bool, std::io::Error> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == content {
            return Ok(false);
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    Ok(true)
}

fn enabled_extensions() -> Option<Vec<String>> {
    let output = Command::new("gsettings")
        .args(["get", "org.gnome.shell", "enabled-extensions"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(parse_string_list(&String::from_utf8_lossy(&output.stdout)))
}

fn parse_string_list(raw: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\'' {
            continue;
        }
        let mut item = String::new();
        while let Some(next) = chars.next() {
            match next {
                '\'' => break,
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        item.push(escaped);
                    }
                }
                other => item.push(other),
            }
        }
        items.push(item);
    }
    items
}

fn set_enabled_extensions(items: &[String]) -> bool {
    let list = items
        .iter()
        .map(|item| format!("'{}'", item.replace('\\', "\\\\").replace('\'', "\\'")))
        .collect::<Vec<_>>()
        .join(", ");
    Command::new("gsettings")
        .args([
            "set",
            "org.gnome.shell",
            "enabled-extensions",
            &format!("[{}]", list),
        ])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn is_enabled(items: &[String]) -> bool {
    items.iter().any(|item| item == EXTENSION_UUID)
}

fn gsettings_available() -> bool {
    Command::new("gsettings")
        .args(["get", "org.gnome.shell", "enabled-extensions"])
        .output()
        .map(|output| {
            output.status.success()
                && (String::from_utf8_lossy(&output.stdout).contains('[')
                    || String::from_utf8_lossy(&output.stdout).contains('\''))
        })
        .unwrap_or(false)
}

fn bus_owned() -> bool {
    Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.NameHasOwner",
            BUS_NAME,
        ])
        .output()
        .map(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("(true")
        })
        .unwrap_or(false)
}

pub fn status() -> HelperStatus {
    if !gsettings_available() {
        return HelperStatus::Unsupported;
    }
    let Some(dir) = extension_dir() else {
        return HelperStatus::Unsupported;
    };
    if !dir.join("metadata.json").exists() || !dir.join("extension.js").exists() {
        return HelperStatus::NotInstalled;
    }
    match enabled_extensions() {
        Some(items) if is_enabled(&items) && bus_owned() => HelperStatus::InstalledEnabled,
        Some(items) if is_enabled(&items) => HelperStatus::InstalledPending,
        _ => HelperStatus::InstalledDisabled,
    }
}

/// Install the helper (if needed) and make sure it is enabled for the next
/// GNOME Shell start. Returns the resulting status and whether any file was
/// written during this call.
pub fn ensure_helper() -> (HelperStatus, bool) {
    if !gsettings_available() {
        return (HelperStatus::Unsupported, false);
    }
    let Some(dir) = extension_dir() else {
        return (HelperStatus::Unsupported, false);
    };

    let mut wrote = false;
    wrote |= write_if_changed(&dir.join("metadata.json"), METADATA_JSON).unwrap_or(false);
    wrote |= write_if_changed(&dir.join("extension.js"), EXTENSION_JS).unwrap_or(false);
    if wrote {
        crate::log_msg(&format!(
            "Installed GNOME focus helper at {}",
            dir.display()
        ));
    }

    let mut items = enabled_extensions().unwrap_or_default();
    if !is_enabled(&items) {
        items.push(EXTENSION_UUID.to_string());
        let _ = set_enabled_extensions(&items);
    }

    // If the shell already knows about the extension this enables it live.
    // For a brand-new install it fails harmlessly; enabled-extensions above
    // takes care of the next login.
    let _ = Command::new("gnome-extensions")
        .args(["enable", EXTENSION_UUID])
        .output();

    (status(), wrote)
}

/// Ask the companion Shell extension to focus a window belonging to `app`.
/// Returns false when the extension is not running or no matching window was
/// found.
pub fn focus_window(app: &LinuxApp) -> bool {
    let app_id = if app.desktop_id.is_empty() {
        &app.id
    } else {
        &app.desktop_id
    };
    let output = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            BUS_NAME,
            "--object-path",
            OBJECT_PATH,
            "--method",
            &format!("{}.FocusWindow", BUS_NAME),
            app_id,
            &app.startup_wm_class,
            &app.name,
        ])
        .output();

    match output {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            stdout.contains("(true") || stdout.trim() == "()"
        }
        _ => false,
    }
}

/// For DBusActivatable GTK/GApplication apps, the standard activation method
/// raises the existing window. This complements the Shell helper and works
/// without any extension.
pub fn activate_dbus_app(app: &LinuxApp) -> bool {
    if !app.dbus_activatable {
        return false;
    }
    let bus = app.desktop_id.trim_end_matches(".desktop");
    if bus.is_empty() || !bus.contains('.') {
        return false;
    }
    let path = format!("/{}", bus.replace('.', "/"));
    Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            bus,
            "--object-path",
            &path,
            "--method",
            "org.freedesktop.Application.Activate",
            "{}",
        ])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Human-readable name used in Settings.
pub fn helper_name() -> &'static str {
    EXTENSION_NAME
}
