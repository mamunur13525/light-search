use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutBindings {
    pub spotlight: String,
    pub clipboard: String,
    pub actions: String,
    pub settings: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickKey {
    pub id: String,
    pub trigger: String,
    pub label: String,
    pub command: String,
    pub shortcut: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_web_search_url() -> String {
    "https://www.google.com/search?q=%s".to_string()
}

const SETTINGS_VERSION: u32 = 2;

fn default_settings_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KestrelSettings {
    pub shortcuts: ShortcutBindings,
    pub quick_keys: Vec<QuickKey>,
    pub desktop_environment: String,
    pub temperature_unit: String,
    pub default_currency: String,
    pub index_apps: bool,
    pub index_files: bool,
    #[serde(default = "default_true")]
    pub index_emojis: bool,
    /// Show a "Search the web for …" row at the bottom of the results.
    #[serde(default = "default_true")]
    pub web_search: bool,
    /// Search URL template; `%s` is replaced with the escaped query.
    #[serde(default = "default_web_search_url")]
    pub web_search_url: String,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    pub dark_mode: bool,
    /// Bumped whenever a stored default needs fixing for existing installs.
    #[serde(default = "default_settings_version")]
    pub settings_version: u32,
}

fn default_shortcuts() -> ShortcutBindings {
    #[cfg(target_os = "macos")]
    {
        ShortcutBindings {
            // Command+Space is reserved by macOS Spotlight, so use a nearby
            // combination that is free by default.
            spotlight: "Ctrl+Alt+Space".to_string(),
            clipboard: "Super+Shift+V".to_string(),
            actions: "Super+Shift+A".to_string(),
            settings: "Super+Comma".to_string(),
        }
    }
    #[cfg(target_os = "windows")]
    {
        ShortcutBindings {
            spotlight: "Ctrl+Alt+Space".to_string(),
            clipboard: "Ctrl+Shift+V".to_string(),
            actions: "Ctrl+Shift+A".to_string(),
            settings: "Ctrl+Comma".to_string(),
        }
    }
    #[cfg(target_os = "linux")]
    {
        ShortcutBindings {
            spotlight: "Ctrl+Super+Space".to_string(),
            clipboard: "Ctrl+Shift+V".to_string(),
            actions: "Ctrl+Shift+A".to_string(),
            settings: "Ctrl+Comma".to_string(),
        }
    }
}

fn default_quick_keys() -> Vec<QuickKey> {
    #[cfg(target_os = "macos")]
    let keys = [
        ("qk-term", "term", "Launch Terminal", "open -a Terminal", Some("Ctrl+Alt+T")),
        ("qk-files", "files", "Open Home Folder", "open ~", None),
        ("qk-top", "top", "Activity Monitor", "open -a \"Activity Monitor\"", None),
    ];
    #[cfg(target_os = "windows")]
    let keys = [
        ("qk-term", "term", "Launch Terminal", "cmd /C start \"\" cmd", Some("Ctrl+Alt+T")),
        ("qk-files", "files", "Open Home Folder", "explorer.exe %USERPROFILE%", None),
        ("qk-top", "top", "Task Manager", "taskmgr", None),
    ];
    #[cfg(target_os = "linux")]
    let keys = [
        ("qk-term", "term", "Launch Terminal", "alacritty", Some("Ctrl+Alt+T")),
        ("qk-files", "files", "Open Home Directory", "xdg-open ~", None),
        ("qk-top", "top", "System Monitor", "gnome-system-monitor", None),
    ];

    keys.into_iter()
        .map(|(id, trigger, label, command, shortcut)| QuickKey {
            id: id.into(),
            trigger: trigger.into(),
            label: label.into(),
            command: command.into(),
            shortcut: shortcut.map(str::to_string),
        })
        .collect()
}

impl Default for KestrelSettings {
    fn default() -> Self {
        Self {
            shortcuts: default_shortcuts(),
            quick_keys: default_quick_keys(),
            desktop_environment: detect_desktop_environment(),
            temperature_unit: "C".to_string(),
            default_currency: "USD".to_string(),
            index_apps: true,
            index_files: true,
            index_emojis: true,
            web_search: true,
            web_search_url: default_web_search_url(),
            // The window close button should really close Kestrel by default on
            // Linux, where a tray icon keeps it reachable. macOS and Windows
            // have no tray here, so stay resident to keep global hotkeys alive.
            close_to_tray: !cfg!(target_os = "linux"),
            dark_mode: true,
            settings_version: SETTINGS_VERSION,
        }
    }
}

fn settings_file_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join("kestrel");
    let _ = fs::create_dir_all(&dir);
    dir.join("settings.json")
}

pub fn detect_desktop_environment() -> String {
    if cfg!(target_os = "macos") {
        return "macOS".to_string();
    }
    if cfg!(target_os = "windows") {
        return "Windows".to_string();
    }
    let de = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_uppercase();
    if de.contains("KDE") || de.contains("PLASMA") {
        "KDE".to_string()
    } else if de.contains("HYPRLAND") {
        "Hyprland".to_string()
    } else if de.contains("XFCE") {
        "XFCE".to_string()
    } else {
        "GNOME".to_string()
    }
}

pub fn load_settings() -> KestrelSettings {
    let path = settings_file_path();
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(mut parsed) = serde_json::from_str::<KestrelSettings>(&raw) {
            // v1 shipped with `close_to_tray = true` as the default, which made
            // the window's X button merely hide the app. Migrate old configs so
            // closing the Settings window actually quits.
            if parsed.settings_version < SETTINGS_VERSION {
                parsed.close_to_tray = false;
                parsed.settings_version = SETTINGS_VERSION;
                save_settings(&parsed);
            }
            // Always reflect the desktop we are actually running on. A stale
            // value (e.g. Hyprland) would make shortcut syncing target the
            // wrong desktop and silently do nothing.
            parsed.desktop_environment = detect_desktop_environment();
            return parsed;
        }
    }
    let mut settings = KestrelSettings::default();
    settings.desktop_environment = detect_desktop_environment();
    settings
}

pub fn save_settings(settings: &KestrelSettings) {
    let path = settings_file_path();
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(path, json);
    }
}

/// True when the current session is Wayland (including XWayland).
///
/// On Wayland, X11 `XGrabKey`-style global hotkeys are unreliable, so Kestrel
/// registers its shortcuts through the desktop environment instead.
pub fn is_wayland_session() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    std::env::var("XDG_SESSION_TYPE")
        .map(|v| v.eq_ignore_ascii_case("wayland"))
        .unwrap_or(false)
        || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

pub fn exe_path_string() -> String {
    // When running from an AppImage, `current_exe()` points inside the
    // temporary squashfs mount (/tmp/.mount_xxx/usr/bin/kestrel), which
    // disappears as soon as the app exits. $APPIMAGE is the stable path that
    // desktop shortcuts must use.
    #[cfg(target_os = "linux")]
    {
        if let Ok(appimage) = std::env::var("APPIMAGE") {
            if !appimage.trim().is_empty() && std::path::Path::new(&appimage).exists() {
                return appimage;
            }
        }
        if let Some(home) = dirs::home_dir() {
            let installed = home.join(".local/bin/kestrel");
            if installed.exists() {
                return installed.to_string_lossy().to_string();
            }
        }
    }
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "kestrel".to_string())
}

fn to_kde_shortcut(combo: &str) -> String {
    combo
        .split('+')
        .map(|part| match part.trim().to_lowercase().as_str() {
            "super" | "meta" => "Meta".to_string(),
            "ctrl" | "control" => "Ctrl".to_string(),
            "alt" => "Alt".to_string(),
            "shift" => "Shift".to_string(),
            "space" => "Space".to_string(),
            "comma" => ",".to_string(),
            "period" => ".".to_string(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            }
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("+")
}

fn to_gnome_shortcut(combo: &str) -> String {
    let parts: Vec<String> = combo
        .split('+')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return "<Control><Super>space".to_string();
    }
    let mut out = String::new();
    for p in &parts[..parts.len().saturating_sub(1)] {
        match p.to_lowercase().as_str() {
            "ctrl" | "control" => out.push_str("<Control>"),
            "super" | "meta" => out.push_str("<Super>"),
            "alt" => out.push_str("<Alt>"),
            "shift" => out.push_str("<Shift>"),
            _ => {}
        }
    }
    let key = parts
        .last()
        .map(|k| match k.to_lowercase().as_str() {
            "space" => "space".to_string(),
            "comma" => "comma".to_string(),
            "period" => "period".to_string(),
            other => other.to_string(),
        })
        .unwrap_or_else(|| "space".to_string());
    out.push_str(&key);
    out
}

fn to_hyprland_bind(combo: &str, exe: &str) -> String {
    let parts: Vec<&str> = combo.split('+').map(|s| s.trim()).collect();
    let mut mods = Vec::new();
    for p in &parts[..parts.len().saturating_sub(1)] {
        match p.to_lowercase().as_str() {
            "ctrl" | "control" => mods.push("CTRL"),
            "super" | "meta" => mods.push("SUPER"),
            "alt" => mods.push("ALT"),
            "shift" => mods.push("SHIFT"),
            _ => {}
        }
    }
    let key = parts
        .last()
        .map(|k| k.to_lowercase())
        .unwrap_or_else(|| "space".to_string());
    format!(
        "bind = {}, {}, exec, {} --spotlight # kestrel-spotlight-bind",
        mods.join(" "),
        key,
        exe
    )
}

fn command_exists(bin: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {} >/dev/null 2>&1", bin)])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Registers the active shortcuts cleanly with KDE Plasma 6, GNOME, or
/// Hyprland so they work reliably on native Wayland. On X11 Kestrel uses its
/// own global-hotkey listener instead, so we avoid registering both (which
/// would toggle the window twice).
pub fn sync_desktop_shortcuts(settings: &KestrelSettings) -> Option<String> {
    if !cfg!(target_os = "linux") {
        // macOS and Windows use the built-in global-hotkey listener.
        return None;
    }
    let exe = exe_path_string();
    let combo = settings.shortcuts.spotlight.trim();
    if combo.is_empty() {
        return None;
    }

    if !is_wayland_session() {
        crate::log_msg("X11 session: using built-in global hotkeys, skipping DE shortcut sync");
        return None;
    }

    let desktop = detect_desktop_environment();
    crate::log_msg(&format!(
        "Syncing desktop shortcuts for {} ({:?})",
        desktop,
        std::env::var("XDG_SESSION_TYPE").ok()
    ));

    if desktop == "KDE" && command_exists("kwriteconfig6") {
        if let Some(data_dir) = dirs::data_dir() {
            let apps_dir = data_dir.join("applications");
            let _ = fs::create_dir_all(&apps_dir);
            let entries = [
                (
                    "kestrel-spotlight.desktop",
                    "Kestrel Spotlight Search",
                    format!("{} --spotlight", exe),
                    combo,
                ),
                (
                    "kestrel-clipboard.desktop",
                    "Kestrel Clipboard History",
                    format!("{} --clipboard", exe),
                    settings.shortcuts.clipboard.as_str(),
                ),
                (
                    "kestrel-actions.desktop",
                    "Kestrel Actions",
                    format!("{} --actions", exe),
                    settings.shortcuts.actions.as_str(),
                ),
            ];
            for (desktop_file, title, exec_cmd, shortcut_str) in entries {
                let desktop_path = apps_dir.join(desktop_file);
                let content = format!(
                    "[Desktop Entry]\nType=Application\nName={}\nExec={}\nIcon=kestrel\nNoDisplay=true\nStartupNotify=false\n",
                    title, exec_cmd
                );
                let _ = fs::write(&desktop_path, content);

                let kde_key = to_kde_shortcut(shortcut_str);
                let val = format!("{},none,{}", kde_key, title);
                let _ = Command::new("kwriteconfig6")
                    .args([
                        "--file",
                        "kglobalshortcutsrc",
                        "--group",
                        desktop_file,
                        "--key",
                        "_launch",
                        &val,
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = Command::new("kwriteconfig6")
                    .args([
                        "--file",
                        "kglobalshortcutsrc",
                        "--group",
                        desktop_file,
                        "--key",
                        "_k_friendly_name",
                        title,
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            if command_exists("qdbus6") {
                let _ = Command::new("qdbus6")
                    .args(["org.kde.KWin", "/KWin", "reconfigure"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            return Some(format!("Synced {} to KDE Plasma shortcuts", combo));
        }
    }

    if desktop == "Hyprland" {
        if let Some(cfg_dir) = dirs::config_dir() {
            let hypr_conf = cfg_dir.join("hypr/hyprland.conf");
            if hypr_conf.exists() {
                if let Ok(content) = fs::read_to_string(&hypr_conf) {
                    let bind_line = to_hyprland_bind(combo, &exe);
                    let mut lines: Vec<String> = content
                        .lines()
                        .filter(|l| !l.contains("kestrel-spotlight-bind"))
                        .map(String::from)
                        .collect();
                    lines.push(bind_line);
                    let _ = fs::write(&hypr_conf, lines.join("\n") + "\n");
                    if command_exists("hyprctl") {
                        let _ = Command::new("hyprctl")
                            .arg("reload")
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                    }
                    return Some(format!("Synced {} to Hyprland", combo));
                }
            }
        }
    }

    if desktop == "GNOME" && command_exists("gsettings") {
        // gsettings expects a GVariant string literal as the argument. Wrap the
        // whole command in single quotes and the executable in double quotes so
        // paths containing spaces keep working after gnome-shell parses it.
        let cli = |extra: &str| {
            if extra.is_empty() {
                format!("'\"{}\"'", exe)
            } else {
                format!("'\"{}\" {}'", exe, extra)
            }
        };
        let entries: [(&str, &str, String, &str); 4] = [
            (
                "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/kestrel-spotlight/",
                "Kestrel Spotlight",
                cli("--spotlight"),
                combo,
            ),
            (
                "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/kestrel-clipboard/",
                "Kestrel Clipboard",
                cli("--clipboard"),
                settings.shortcuts.clipboard.as_str(),
            ),
            (
                "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/kestrel-actions/",
                "Kestrel Actions",
                cli("--actions"),
                settings.shortcuts.actions.as_str(),
            ),
            (
                "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/kestrel-settings/",
                "Kestrel Settings",
                cli(""),
                settings.shortcuts.settings.as_str(),
            ),
        ];

        // Read the current list and keep every non-Kestrel entry, then
        // (re)append our four entries. This also repairs stale AppImage paths
        // that point into /tmp/.mount_*.
        let mut paths: Vec<String> = Vec::new();
        if let Ok(out) = Command::new("gsettings")
            .args([
                "get",
                "org.gnome.settings-daemon.plugins.media-keys",
                "custom-keybindings",
            ])
            .output()
        {
            let existing = String::from_utf8_lossy(&out.stdout);
            for part in existing.split('\'').skip(1).step_by(2) {
                if !part.trim().is_empty() && !part.contains("kestrel") {
                    paths.push(part.trim().to_string());
                }
            }
        }
        for (path, ..) in &entries {
            paths.push((*path).to_string());
        }
        let list = format!(
            "[{}]",
            paths
                .iter()
                .map(|p| format!("'{}'", p))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let _ = Command::new("gsettings")
            .args([
                "set",
                "org.gnome.settings-daemon.plugins.media-keys",
                "custom-keybindings",
                &list,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        for (path, name, cmd, binding_combo) in &entries {
            let schema = format!(
                "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:{}",
                path
            );
            let binding = to_gnome_shortcut(binding_combo);
            for (key, value) in [
                ("name", name.to_string()),
                ("command", cmd.clone()),
                ("binding", binding),
            ] {
                let _ = Command::new("gsettings")
                    .args(["set", &schema, key, &value])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        crate::log_msg(&format!("Registered GNOME custom keybinding for {}", combo));
        return Some(format!("Synced {} to GNOME Shortcuts", combo));
    }

    None
}

pub fn parse_hotkey_string(combo: &str) -> Option<global_hotkey::hotkey::HotKey> {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};

    let parts: Vec<String> = combo
        .split('+')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }

    let mut mods = Modifiers::empty();
    for p in &parts[..parts.len() - 1] {
        match p.as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "super" | "meta" => mods |= Modifiers::SUPER,
            _ => {}
        }
    }

    let key_part = parts.last()?.as_str();
    let code = match key_part {
        "space" => Code::Space,
        "," | "comma" => Code::Comma,
        "." | "period" => Code::Period,
        "/" | "slash" => Code::Slash,
        ";" | "semicolon" => Code::Semicolon,
        "-" | "minus" => Code::Minus,
        "=" | "equals" => Code::Equal,
        "tab" => Code::Tab,
        "enter" | "return" => Code::Enter,
        "a" => Code::KeyA,
        "b" => Code::KeyB,
        "c" => Code::KeyC,
        "d" => Code::KeyD,
        "e" => Code::KeyE,
        "f" => Code::KeyF,
        "g" => Code::KeyG,
        "h" => Code::KeyH,
        "i" => Code::KeyI,
        "j" => Code::KeyJ,
        "k" => Code::KeyK,
        "l" => Code::KeyL,
        "m" => Code::KeyM,
        "n" => Code::KeyN,
        "o" => Code::KeyO,
        "p" => Code::KeyP,
        "q" => Code::KeyQ,
        "r" => Code::KeyR,
        "s" => Code::KeyS,
        "t" => Code::KeyT,
        "u" => Code::KeyU,
        "v" => Code::KeyV,
        "w" => Code::KeyW,
        "x" => Code::KeyX,
        "y" => Code::KeyY,
        "z" => Code::KeyZ,
        "0" | "num0" => Code::Digit0,
        "1" | "num1" => Code::Digit1,
        "2" | "num2" => Code::Digit2,
        "3" | "num3" => Code::Digit3,
        "4" | "num4" => Code::Digit4,
        "5" | "num5" => Code::Digit5,
        "6" | "num6" => Code::Digit6,
        "7" | "num7" => Code::Digit7,
        "8" | "num8" => Code::Digit8,
        "9" | "num9" => Code::Digit9,
        "f1" => Code::F1,
        "f2" => Code::F2,
        "f3" => Code::F3,
        "f4" => Code::F4,
        "f5" => Code::F5,
        "f6" => Code::F6,
        "f7" => Code::F7,
        "f8" => Code::F8,
        "f9" => Code::F9,
        "f10" => Code::F10,
        "f11" => Code::F11,
        "f12" => Code::F12,
        _ => return None,
    };

    Some(HotKey::new(
        if mods.is_empty() { None } else { Some(mods) },
        code,
    ))
}
