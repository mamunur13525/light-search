use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct LinuxApp {
    /// Desktop file stem, lower-cased (used by Kestrel for stable ids).
    pub id: String,
    /// Full desktop file id, e.g. `org.gnome.Nautilus.desktop`.
    pub desktop_id: String,
    pub name: String,
    pub generic_name: String,
    pub exec: String,
    /// Exec line from a `new-window` desktop action, when the app provides one.
    pub new_window_exec: Option<String>,
    pub startup_wm_class: String,
    pub dbus_activatable: bool,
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
                "%f" | "%F"
                    | "%u"
                    | "%U"
                    | "%d"
                    | "%D"
                    | "%n"
                    | "%N"
                    | "%i"
                    | "%c"
                    | "%k"
                    | "%v"
                    | "%m"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_desktop_file(path: &Path) -> Option<LinuxApp> {
    let content = fs::read_to_string(path).ok()?;
    let mut section = String::new();
    let mut in_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut generic_name = String::new();
    let mut exec = String::new();
    let mut actions: Vec<String> = Vec::new();
    let mut action_execs: HashMap<String, String> = HashMap::new();
    let mut startup_wm_class = String::new();
    let mut dbus_activatable = false;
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
            section = t[1..t.len() - 1].trim().to_string();
            in_entry = section == "Desktop Entry";
            continue;
        }

        let Some((k, v)) = t.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let value = v.trim();

        if let Some(action) = section.strip_prefix("Desktop Action ") {
            if key == "Exec" {
                action_execs.insert(action.to_string(), clean_exec(value));
            }
            continue;
        }
        if !in_entry {
            continue;
        }

        match key {
            "Type" => entry_type = value.to_string(),
            "Name" if name.is_empty() => name = value.to_string(),
            "GenericName" if generic_name.is_empty() => generic_name = value.to_string(),
            "Exec" => exec = clean_exec(value),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
            "Icon" if icon.is_empty() => icon = value.to_string(),
            "StartupWMClass" => startup_wm_class = value.to_string(),
            "DBusActivatable" => dbus_activatable = value.eq_ignore_ascii_case("true"),
            "Actions" => {
                actions = value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "Categories" => {
                categories = value
                    .split(';')
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.trim().to_string())
                    .collect();
            }
            _ => {}
        }
    }

    if entry_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }

    let new_window_exec = actions
        .iter()
        .find(|action| action.eq_ignore_ascii_case("new-window"))
        .and_then(|action| action_execs.get(action).cloned())
        .or_else(|| {
            actions
                .iter()
                .find(|action| {
                    let lower = action.to_lowercase();
                    lower.contains("new") && lower.contains("window")
                })
                .and_then(|action| action_execs.get(action).cloned())
        })
        .filter(|exec| !exec.trim().is_empty());

    let desktop_id = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&name)
        .to_string();
    let id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&name)
        .to_lowercase();

    Some(LinuxApp {
        id,
        desktop_id,
        name,
        generic_name,
        exec,
        new_window_exec,
        startup_wm_class,
        dbus_activatable,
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

pub fn system_settings(desktop_env: &str, query: &str) -> Vec<SystemSetting> {
    let is_kde = desktop_env.eq_ignore_ascii_case("kde");
    let items = vec![
        (
            "wifi",
            "Wi-Fi & Network",
            "Wireless, Ethernet, and VPN settings",
            "gnome-control-center wifi",
            "systemsettings kcm_networkmanagement",
            vec!["wifi", "network", "vpn"],
        ),
        (
            "bluetooth",
            "Bluetooth",
            "Wireless audio and peripherals",
            "gnome-control-center bluetooth",
            "systemsettings kcm_bluetooth",
            vec!["bluetooth", "devices"],
        ),
        (
            "display",
            "Displays",
            "Resolution, refresh rate, and scaling",
            "gnome-control-center display",
            "systemsettings kcm_kscreen",
            vec!["display", "monitor", "screen"],
        ),
        (
            "sound",
            "Sound & PipeWire",
            "Audio input/output and volume",
            "gnome-control-center sound",
            "systemsettings kcm_pulseaudio",
            vec!["sound", "audio", "volume"],
        ),
        (
            "keyboard",
            "Keyboard & Shortcuts",
            "Layouts and system keybindings",
            "gnome-control-center keyboard",
            "systemsettings kcm_keys",
            vec!["keyboard", "shortcuts"],
        ),
        (
            "power",
            "Power & Battery",
            "Power profiles and suspend timer",
            "gnome-control-center power",
            "systemsettings kcm_powerdevilprofilesconfig",
            vec!["power", "battery", "sleep"],
        ),
        (
            "appearance",
            "Appearance & Theme",
            "Dark mode and desktop wallpaper",
            "gnome-control-center background",
            "systemsettings kcm_lookandfeel",
            vec!["appearance", "theme", "dark"],
        ),
        (
            "privacy",
            "Privacy & Lock",
            "Screen lock and firewall controls",
            "gnome-control-center privacy",
            "systemsettings kcm_screenlocker",
            vec!["privacy", "security", "lock"],
        ),
    ];

    let q = query.trim().to_lowercase();
    items
        .into_iter()
        .map(
            |(id, title, subtitle, gnome_cmd, kde_cmd, kw)| SystemSetting {
                id: id.into(),
                title: title.into(),
                subtitle: subtitle.into(),
                command: if is_kde {
                    kde_cmd.into()
                } else {
                    gnome_cmd.into()
                },
                keywords: kw.into_iter().map(String::from).collect(),
            },
        )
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

/// Names that can identify an application's process or window.  Windows
/// often use the desktop id / StartupWMClass instead of the executable name,
/// so we match against all of them.
fn app_match_tokens(app: &LinuxApp) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = value.trim().to_lowercase();
        if value.len() >= 2 && !tokens.contains(&value) {
            tokens.push(value);
        }
    };

    let bin = extract_bin_name(&app.exec);
    push(&bin);
    for part in bin.split(['-', '_']) {
        if part.len() >= 4 {
            push(part);
        }
    }
    if let Some(stem) = app.desktop_id.strip_suffix(".desktop") {
        push(stem);
        if let Some(last) = stem.rsplit('.').next() {
            push(last);
        }
    }
    push(&app.id);
    push(&app.startup_wm_class);

    tokens
}

fn is_app_process_running(tokens: &[String]) -> bool {
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let pid_str = fname.to_string_lossy();
        if !pid_str.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = fs::read_to_string(entry.path().join("comm")) {
            let comm = comm.trim().to_lowercase();
            if tokens.iter().any(|token| comm == *token) {
                return true;
            }
        }
        if let Ok(cmdline) = fs::read(entry.path().join("cmdline")) {
            let line = String::from_utf8_lossy(&cmdline).to_lowercase();
            if tokens
                .iter()
                .any(|token| token.len() >= 4 && line.contains(token))
            {
                return true;
            }
        }
    }
    false
}

fn window_matches(value: &str, tokens: &[String]) -> bool {
    let value = value.to_lowercase();
    !value.is_empty()
        && tokens
            .iter()
            .any(|token| value == *token || value.contains(token))
}

fn focus_hyprland(tokens: &[String]) -> bool {
    let Ok(out) = Command::new("hyprctl").args(["clients", "-j"]).output() else {
        return false;
    };
    let Ok(clients) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout) else {
        return false;
    };

    for client in clients {
        let class = client["class"].as_str().unwrap_or("");
        let initial_class = client["initialClass"].as_str().unwrap_or("");
        if !window_matches(class, tokens) && !window_matches(initial_class, tokens) {
            continue;
        }
        if let Some(address) = client["address"].as_str() {
            let Ok(result) = Command::new("hyprctl")
                .args(["dispatch", "focuswindow", &format!("address:{}", address)])
                .output()
            else {
                continue;
            };
            let reply = String::from_utf8_lossy(&result.stdout);
            if result.status.success() && reply.to_lowercase().contains("ok") {
                return true;
            }
        }
    }
    false
}

fn focus_kde(app: &LinuxApp, tokens: &[String], running: bool) -> bool {
    for token in tokens {
        if let Ok(out) = Command::new("kdotool")
            .args(["search", "--class", token])
            .output()
        {
            if let Some(uuid) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let uuid = uuid.trim();
                if !uuid.is_empty()
                    && Command::new("kdotool")
                        .args(["windowactivate", uuid])
                        .status()
                        .map(|status| status.success())
                        .unwrap_or(false)
                {
                    return true;
                }
            }
        }
    }

    // The KWin script cannot report whether it actually found a window, so
    // only use it when we know the app is running.
    if !running || std::env::var_os("KDE_FULL_SESSION").is_none() {
        return false;
    }

    let bin = extract_bin_name(&app.exec).replace('"', "");
    let id = app.id.replace('"', "").to_lowercase();
    let wm_class = app.startup_wm_class.replace('"', "").to_lowercase();
    let script_path = "/tmp/kestrel-focus-window.js";
    let js = format!(
        "var targets = [\"{bin}\", \"{id}\", \"{wm_class}\"];\n\
         var done = false;\n\
         for (var w of workspace.windowList()) {{\n\
           var rc = (w.resourceClass || \"\").toString().toLowerCase();\n\
           var rn = (w.resourceName || \"\").toString().toLowerCase();\n\
           for (var i = 0; i < targets.length; ++i) {{\n\
             var t = targets[i];\n\
             if (t && (rc.indexOf(t) !== -1 || rn.indexOf(t) !== -1)) {{\n\
               workspace.activeWindow = w;\n\
               done = true;\n\
               break;\n\
             }}\n\
           }}\n\
           if (done) break;\n\
         }}\n",
        bin = bin,
        id = id,
        wm_class = wm_class
    );
    if fs::write(script_path, js).is_err() {
        return false;
    }
    let Ok(load_out) = Command::new("qdbus6")
        .args([
            "org.kde.KWin",
            "/Scripting",
            "org.kde.kwin.Scripting.loadScript",
            script_path,
            "kestrel-focus",
        ])
        .output()
    else {
        return false;
    };
    let script_id = String::from_utf8_lossy(&load_out.stdout).trim().to_string();
    if script_id.is_empty() || script_id == "-1" {
        return false;
    }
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
    true
}

fn focus_sway(tokens: &[String]) -> bool {
    let Ok(out) = Command::new("swaymsg")
        .args(["-t", "get_tree", "-r"])
        .output()
    else {
        return false;
    };
    let Ok(tree) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return false;
    };

    fn find(node: &serde_json::Value, tokens: &[String]) -> Option<i64> {
        let app_id = node["app_id"].as_str().unwrap_or("");
        let class = node["window_properties"]["class"].as_str().unwrap_or("");
        let instance = node["window_properties"]["instance"].as_str().unwrap_or("");
        if window_matches(app_id, tokens)
            || window_matches(class, tokens)
            || window_matches(instance, tokens)
        {
            if let Some(id) = node["id"].as_i64() {
                if node["type"].as_str() != Some("workspace") {
                    return Some(id);
                }
            }
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node[key].as_array() {
                for child in children {
                    if let Some(id) = find(child, tokens) {
                        return Some(id);
                    }
                }
            }
        }
        None
    }

    let Some(id) = find(&tree, tokens) else {
        return false;
    };
    Command::new("swaymsg")
        .args([&format!("[con_id={}] focus", id)])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn focus_x11(tokens: &[String]) -> bool {
    for token in tokens {
        if Command::new("wmctrl")
            .args(["-xa", token])
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
        {
            return true;
        }
    }

    for token in tokens {
        let Ok(out) = Command::new("xdotool")
            .args(["search", "--onlyvisible", "--class", token])
            .output()
        else {
            continue;
        };
        if let Some(win_id) = String::from_utf8_lossy(&out.stdout).lines().next() {
            if Command::new("xdotool")
                .args(["windowactivate", win_id.trim()])
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

fn focus_generic_wayland(tokens: &[String]) -> bool {
    for token in tokens {
        if Command::new("wlrctl")
            .args(["window", "focus", token])
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

fn try_focus_existing_window(app: &LinuxApp) -> bool {
    // The Shell extension matches by desktop id, so it is safe to try even
    // when the process name is hard to detect (Flatpak, Electron, ...).
    if crate::gnome::focus_window(app) {
        return true;
    }

    let tokens = app_match_tokens(app);
    if tokens.is_empty() {
        return false;
    }

    let running = is_app_process_running(&tokens);
    if running && crate::gnome::activate_dbus_app(app) {
        return true;
    }

    // 1. Hyprland
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() && focus_hyprland(&tokens) {
        return true;
    }

    // 2. KDE Plasma (kdotool or KWin script)
    if (std::env::var_os("KDE_FULL_SESSION").is_some()
        || std::env::var_os("KDE_SESSION_VERSION").is_some())
        && focus_kde(app, &tokens, running)
    {
        return true;
    }

    // 3. Sway / wlroots
    if std::env::var_os("SWAYSOCK").is_some() && focus_sway(&tokens) {
        return true;
    }

    // 4. X11 / XWayland
    if focus_x11(&tokens) {
        return true;
    }

    // 5. Generic wlroots helper, when installed
    focus_generic_wayland(&tokens)
}

pub fn focus_or_launch_app(app: &LinuxApp, force_new_window: bool) -> &'static str {
    if force_new_window {
        let command = app.new_window_exec.as_deref().unwrap_or(&app.exec);
        spawn_detached(command, app.terminal);
        return "new-window";
    }
    if try_focus_existing_window(app) {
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
