use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct LinuxApp {
    pub id: String,
    pub name: String,
    pub generic_name: String,
    pub exec: String,
    pub categories: Vec<String>,
    pub terminal: bool,
    pub icon: String,
}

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

fn xdg_app_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/snapd/desktop/applications"),
    ];
    if let Some(data) = dirs::data_dir() {
        dirs.push(data.join("applications"));
        dirs.push(data.join("flatpak/exports/share/applications"));
    }
    dirs
}

fn clean_exec(raw: &str) -> String {
    raw.split_whitespace()
        .filter(|tok| {
            !matches!(
                *tok,
                "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%i" | "%c" | "%k" | "%v" | "%m"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_desktop_file(path: &Path) -> Option<LinuxApp> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut generic_name = String::new();
    let mut exec = String::new();
    let mut categories = Vec::new();
    let mut no_display = false;
    let mut hidden = false;
    let mut terminal = false;
    let mut icon = String::new();

    for line in content.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            in_entry = t == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            match k.trim() {
                "Type" => entry_type = v.trim().to_string(),
                "Name" if name.is_empty() => name = v.trim().to_string(),
                "GenericName" if generic_name.is_empty() => generic_name = v.trim().to_string(),
                "Exec" => exec = clean_exec(v.trim()),
                "NoDisplay" => no_display = v.trim().eq_ignore_ascii_case("true"),
                "Hidden" => hidden = v.trim().eq_ignore_ascii_case("true"),
                "Terminal" => terminal = v.trim().eq_ignore_ascii_case("true"),
                "Icon" if icon.is_empty() => icon = v.trim().to_string(),
                "Categories" => {
                    categories = v
                        .split(';')
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| s.trim().to_string())
                        .collect();
                }
                _ => {}
            }
        }
    }

    if entry_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }

    Some(LinuxApp {
        id: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&name)
            .to_lowercase(),
        name,
        generic_name,
        exec,
        categories,
        terminal,
        icon,
    })
}

pub fn load_all_apps() -> Vec<LinuxApp> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in xdg_app_dirs() {
        if !dir.exists() {
            continue;
        }
        for entry in WalkDir::new(&dir).max_depth(2).into_iter().flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("desktop") {
                if let Some(app) = parse_desktop_file(path) {
                    if seen.insert(app.name.to_lowercase()) {
                        apps.push(app);
                    }
                }
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

pub fn filter_apps(apps: &[LinuxApp], query: &str, limit: usize) -> Vec<LinuxApp> {
    let q = query.trim();
    if q.is_empty() {
        return apps.iter().take(limit).cloned().collect();
    }
    let matcher = SkimMatcherV2::default();
    let mut scored: Vec<(i64, LinuxApp)> = apps
        .iter()
        .filter_map(|app| {
            let hay = format!("{} {} {}", app.name, app.generic_name, app.categories.join(" "));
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
    let ignored = [".git", "node_modules", "target", ".cache", ".cargo", ".rustup", "Trash"];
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

pub fn system_settings(desktop_env: &str, query: &str) -> Vec<SystemSetting> {
    let is_kde = desktop_env.eq_ignore_ascii_case("kde");
    let items = vec![
        ("wifi", "Wi-Fi & Network", "Wireless, Ethernet, and VPN settings", "gnome-control-center wifi", "systemsettings kcm_networkmanagement", vec!["wifi", "network", "vpn"]),
        ("bluetooth", "Bluetooth", "Wireless audio and peripherals", "gnome-control-center bluetooth", "systemsettings kcm_bluetooth", vec!["bluetooth", "devices"]),
        ("display", "Displays", "Resolution, refresh rate, and scaling", "gnome-control-center display", "systemsettings kcm_kscreen", vec!["display", "monitor", "screen"]),
        ("sound", "Sound & PipeWire", "Audio input/output and volume", "gnome-control-center sound", "systemsettings kcm_pulseaudio", vec!["sound", "audio", "volume"]),
        ("keyboard", "Keyboard & Shortcuts", "Layouts and system keybindings", "gnome-control-center keyboard", "systemsettings kcm_keys", vec!["keyboard", "shortcuts"]),
        ("power", "Power & Battery", "Power profiles and suspend timer", "gnome-control-center power", "systemsettings kcm_powerdevilprofilesconfig", vec!["power", "battery", "sleep"]),
        ("appearance", "Appearance & Theme", "Dark mode and desktop wallpaper", "gnome-control-center background", "systemsettings kcm_lookandfeel", vec!["appearance", "theme", "dark"]),
        ("privacy", "Privacy & Lock", "Screen lock and firewall controls", "gnome-control-center privacy", "systemsettings kcm_screenlocker", vec!["privacy", "security", "lock"]),
    ];

    let q = query.trim().to_lowercase();
    items
        .into_iter()
        .map(|(id, title, subtitle, gnome_cmd, kde_cmd, kw)| SystemSetting {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            command: if is_kde { kde_cmd.into() } else { gnome_cmd.into() },
            keywords: kw.into_iter().map(String::from).collect(),
        })
        .filter(|s| {
            q.is_empty()
                || s.title.to_lowercase().contains(&q)
                || s.subtitle.to_lowercase().contains(&q)
                || s.keywords.iter().any(|k| k.contains(&q))
        })
        .collect()
}

pub fn system_actions(query: &str) -> Vec<SystemAction> {
    let all = vec![
        SystemAction {
            id: "toggle-theme".into(),
            title: "Toggle Light / Dark Theme".into(),
            subtitle: "Switch Kestrel UI appearance".into(),
            command: "__internal_toggle_theme".into(),
        },
        SystemAction {
            id: "lock-screen".into(),
            title: "Lock Session".into(),
            subtitle: "Lock Linux session via loginctl".into(),
            command: "loginctl lock-session".into(),
        },
        SystemAction {
            id: "suspend".into(),
            title: "Suspend / Sleep".into(),
            subtitle: "Put workstation into suspend state".into(),
            command: "systemctl suspend".into(),
        },
        SystemAction {
            id: "restart-audio".into(),
            title: "Restart PipeWire Audio".into(),
            subtitle: "Reload PipeWire & WirePlumber services".into(),
            command: "systemctl --user restart pipewire wireplumber".into(),
        },
        SystemAction {
            id: "empty-trash".into(),
            title: "Empty XDG Trash".into(),
            subtitle: "Remove trashed files cleanly via gio".into(),
            command: "gio trash --empty".into(),
        },
        SystemAction {
            id: "open-clipboard".into(),
            title: "Open Clipboard History".into(),
            subtitle: "Search, pin, and paste copied entries".into(),
            command: "__internal_clipboard".into(),
        },
        SystemAction {
            id: "open-settings".into(),
            title: "Open Shortcuts & Settings".into(),
            subtitle: "Customize hotkeys and Quick Keys".into(),
            command: "__internal_settings".into(),
        },
    ];

    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return all;
    }
    all.into_iter()
        .filter(|a| a.title.to_lowercase().contains(&q) || a.subtitle.to_lowercase().contains(&q))
        .collect()
}

pub fn spawn_detached(cmd: &str, in_terminal: bool) {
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

fn extract_bin_name(exec: &str) -> String {
    for tok in exec.split_whitespace() {
        if tok == "env" || tok.contains('=') {
            continue;
        }
        return Path::new(tok)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(tok)
            .to_lowercase();
    }
    String::new()
}

fn is_app_process_running(bin_name: &str, app_id: &str) -> bool {
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    let needle_bin = bin_name.to_lowercase();
    let needle_id = app_id.to_lowercase();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let pid_str = fname.to_string_lossy();
        if !pid_str.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = fs::read_to_string(entry.path().join("comm")) {
            let c = comm.trim().to_lowercase();
            if (!needle_bin.is_empty() && (c == needle_bin || c.starts_with(&needle_bin)))
                || (!needle_id.is_empty() && c == needle_id)
            {
                return true;
            }
        }
        if let Ok(cmdline) = fs::read(entry.path().join("cmdline")) {
            let line = String::from_utf8_lossy(&cmdline).to_lowercase();
            if !needle_bin.is_empty() && line.contains(&needle_bin) {
                return true;
            }
        }
    }
    false
}

fn try_focus_existing_window(app: &LinuxApp) -> bool {
    let bin = extract_bin_name(&app.exec);
    if !is_app_process_running(&bin, &app.id) {
        return false;
    }

    let name_low = app.name.to_lowercase();
    let id_low = app.id.to_lowercase();

    // 1. Hyprland Wayland
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        if let Ok(out) = Command::new("hyprctl").args(["clients", "-j"]).output() {
            if let Ok(clients) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout) {
                for c in clients {
                    let class = c["class"].as_str().unwrap_or("").to_lowercase();
                    let init_class = c["initialClass"].as_str().unwrap_or("").to_lowercase();
                    let title = c["title"].as_str().unwrap_or("").to_lowercase();
                    let matches = (!bin.is_empty() && (class.contains(&bin) || init_class.contains(&bin)))
                        || (!id_low.is_empty() && class.contains(&id_low))
                        || title.contains(&name_low);
                    if matches {
                        if let Some(addr) = c["address"].as_str() {
                            let ok = Command::new("hyprctl")
                                .args(["dispatch", "focuswindow", &format!("address:{}", addr)])
                                .status()
                                .map(|s| s.success())
                                .unwrap_or(false);
                            if ok {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. KDE Plasma (kdotool if installed, or native KWin scripting via qdbus6)
    if !bin.is_empty() {
        if let Ok(out) = Command::new("kdotool").args(["search", "--class", &bin]).output() {
            let uuid = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !uuid.is_empty() {
                if Command::new("kdotool")
                    .args(["windowactivate", &uuid])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                {
                    return true;
                }
            }
        }
    }

    if std::env::var_os("KDE_FULL_SESSION").is_some() {
        let escaped_bin = bin.replace('"', "");
        let escaped_name = name_low.replace('"', "");
        let script_path = "/tmp/kestrel-focus-window.js";
        let flag_path = "/tmp/kestrel-focus-hit";
        let _ = fs::remove_file(flag_path);
        let js = format!(
            "var targetBin = \"{}\";\nvar targetName = \"{}\";\nfor (var w of workspace.windowList()) {{\n  var rc = (w.resourceClass || \"\").toString().toLowerCase();\n  var rn = (w.resourceName || \"\").toString().toLowerCase();\n  var cap = (w.caption || \"\").toString().toLowerCase();\n  if ((targetBin && (rc.indexOf(targetBin) !== -1 || rn.indexOf(targetBin) !== -1)) || (targetName && cap.indexOf(targetName) !== -1)) {{\n    workspace.activeWindow = w;\n    break;\n  }}\n}}\n",
            escaped_bin, escaped_name
        );
        if fs::write(script_path, js).is_ok() {
            if let Ok(load_out) = Command::new("qdbus6")
                .args([
                    "org.kde.KWin",
                    "/Scripting",
                    "org.kde.kwin.Scripting.loadScript",
                    script_path,
                    "kestrel-focus",
                ])
                .output()
            {
                let script_id = String::from_utf8_lossy(&load_out.stdout).trim().to_string();
                if !script_id.is_empty() && script_id != "-1" {
                    let _ = Command::new("qdbus6")
                        .args([
                            "org.kde.KWin",
                            &format!("/Scripting/Script{}", script_id),
                            "org.kde.kwin.Script.run",
                        ])
                        .status();
                    let _ = Command::new("qdbus6")
                        .args([
                            "org.kde.KWin",
                            &format!("/{}", script_id),
                            "org.kde.kwin.Script.run",
                        ])
                        .status();
                    let _ = Command::new("qdbus6")
                        .args([
                            "org.kde.KWin",
                            "/Scripting",
                            "org.kde.kwin.Scripting.unloadScript",
                            "kestrel-focus",
                        ])
                        .status();
                    return true;
                }
            }
        }
    }

    // 3. X11 / XWayland fallback (wmctrl / xdotool)
    if !bin.is_empty()
        && Command::new("wmctrl")
            .args(["-xa", &bin])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    {
        return true;
    }

    if !bin.is_empty() {
        if let Ok(out) = Command::new("xdotool")
            .args(["search", "--onlyvisible", "--class", &bin])
            .output()
        {
            if let Some(win_id) = String::from_utf8_lossy(&out.stdout).lines().next() {
                if Command::new("xdotool")
                    .args(["windowactivate", win_id.trim()])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                {
                    return true;
                }
            }
        }
    }

    false
}

pub fn focus_or_launch_app(app: &LinuxApp, force_new_window: bool) -> &'static str {
    if !force_new_window && try_focus_existing_window(app) {
        return "focused";
    }
    spawn_detached(&app.exec, app.terminal);
    "launched"
}

pub fn open_path_xdg(path: &str) {
    let _ = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
