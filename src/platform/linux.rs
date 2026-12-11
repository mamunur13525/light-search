use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use walkdir::WalkDir;

use super::{spawn_detached, AppEntry as LinuxApp, SystemAction, SystemSetting};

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

/// Split an `Exec=` line into arguments the way the Desktop Entry
/// specification describes: double quotes group words, single quotes are
/// literal, and a backslash escapes the next character.
fn split_exec(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                if let Some(escaped) = chars.next() {
                    current.push(escaped);
                    started = true;
                }
            }
            '\'' if !in_double => {
                in_single = !in_single;
                started = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                started = true;
            }
            ch if ch.is_whitespace() && !in_single && !in_double => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            ch => {
                current.push(ch);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}

/// Remove desktop-entry field codes (`%f`, `%U`, …) from one argument.
fn strip_field_codes(arg: &str) -> Option<String> {
    let mut out = String::with_capacity(arg.len());
    let mut chars = arg.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.peek().copied() {
            Some('%') => {
                chars.next();
                out.push('%');
            }
            Some(code) if "fFuUdDnNickvm".contains(code) => {
                chars.next();
            }
            _ => out.push('%'),
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Fully parsed argv for an `Exec=` line, ready to pass to `Command`.
fn exec_argv(raw: &str) -> Vec<String> {
    split_exec(raw)
        .iter()
        .filter_map(|arg| strip_field_codes(arg))
        .collect()
}

fn clean_exec(raw: &str) -> String {
    exec_argv(raw).join(" ")
}

fn parse_desktop_file(path: &Path) -> Option<LinuxApp> {
    let content = fs::read_to_string(path).ok()?;
    let mut section = String::new();
    let mut in_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut generic_name = String::new();
    let mut exec_raw = String::new();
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
                action_execs.insert(action.to_string(), value.to_string());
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
            "Exec" => exec_raw = value.to_string(),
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

    if entry_type != "Application"
        || no_display
        || hidden
        || name.is_empty()
        || exec_raw.is_empty()
    {
        return None;
    }

    let exec = clean_exec(&exec_raw);
    let exec_args = exec_argv(&exec_raw);
    if exec_args.is_empty() {
        return None;
    }

    let new_window_raw = actions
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
    let new_window_args = new_window_raw
        .as_deref()
        .map(exec_argv)
        .unwrap_or_default();
    let new_window_exec = new_window_raw.as_deref().map(clean_exec);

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
        desktop_path: path.to_string_lossy().to_string(),
        name,
        generic_name,
        exec,
        exec_args,
        new_window_exec,
        new_window_args,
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


fn exec_program(args: &[String]) -> String {
    let file_name = |value: &str| {
        Path::new(value)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(value)
            .to_lowercase()
    };

    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if arg == "env" || arg.contains('=') {
            index += 1;
            continue;
        }
        let base = file_name(arg);
        // Launchers like `flatpak run org.foo.App` and `snap run foo` hide the
        // real application name in the following argument.
        if base == "flatpak" {
            if let Some(app_id) = args[index + 1..]
                .iter()
                .find(|value| !value.starts_with('-') && value.as_str() != "run")
            {
                return app_id.to_lowercase();
            }
        }
        if base == "snap" {
            if let Some(app_id) = args[index + 2..]
                .iter()
                .find(|value| !value.starts_with('-') && value.as_str() != "run")
            {
                return app_id.to_lowercase();
            }
        }
        return base;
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

    let bin = exec_program(&app.exec_args);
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
            if tokens
                .iter()
                .any(|token| token.len() >= 3 && comm == *token)
            {
                return true;
            }
        }
        if let Ok(cmdline) = fs::read(entry.path().join("cmdline")) {
            for raw in cmdline.split(|byte| *byte == 0) {
                if raw.is_empty() {
                    continue;
                }
                let arg = String::from_utf8_lossy(raw).to_lowercase();
                let base = Path::new(arg.trim_end_matches('/'))
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(arg.as_str());
                if tokens.iter().any(|token| {
                    token.len() >= 3
                        && (base == token || base.starts_with(&format!("{}.", token)))
                }) {
                    return true;
                }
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

    let bin = exec_program(&app.exec_args).replace('"', "");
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

/// Focus an X11 (or XWayland) window directly through libX11. This avoids
/// depending on `wmctrl`/`xdotool` being installed, and it is the only path
/// that works for XWayland windows on GNOME Wayland without the Shell helper.
fn x11_focus_existing(tokens: &[String]) -> bool {
    use std::ffi::CStr;
    use std::ptr;
    use x11_dl::xlib;

    let Ok(xlib) = xlib::Xlib::open() else {
        return false;
    };

    unsafe fn send_message(
        xlib: &x11_dl::xlib::Xlib,
        display: *mut x11_dl::xlib::Display,
        root: x11_dl::xlib::Window,
        window: x11_dl::xlib::Window,
        message_type: x11_dl::xlib::Atom,
        data: [std::os::raw::c_long; 5],
    ) {
        let mut event: x11_dl::xlib::XEvent = std::mem::zeroed();
        {
            let client = &mut event.client_message;
            client.type_ = x11_dl::xlib::ClientMessage;
            client.send_event = x11_dl::xlib::True;
            client.display = display;
            client.window = window;
            client.message_type = message_type;
            client.format = 32;
            for (index, value) in data.iter().enumerate() {
                client.data.set_long(index, *value);
            }
        }
        (xlib.XSendEvent)(
            display,
            root,
            x11_dl::xlib::False,
            x11_dl::xlib::SubstructureRedirectMask | x11_dl::xlib::SubstructureNotifyMask,
            &mut event,
        );
    }

    unsafe {
        let display = (xlib.XOpenDisplay)(ptr::null());
        if display.is_null() {
            return false;
        }
        let root = (xlib.XDefaultRootWindow)(display);
        let atom = |name: &[u8]| (xlib.XInternAtom)(display, name.as_ptr() as *const _, xlib::False);

        let client_list_atom = atom(b"_NET_CLIENT_LIST\0");
        let utf8_atom = atom(b"UTF8_STRING\0");
        let net_wm_name_atom = atom(b"_NET_WM_NAME\0");
        let net_wm_desktop_atom = atom(b"_NET_WM_DESKTOP\0");
        let net_current_desktop_atom = atom(b"_NET_CURRENT_DESKTOP\0");
        let net_active_window_atom = atom(b"_NET_ACTIVE_WINDOW\0");
        let net_wm_state_atom = atom(b"_NET_WM_STATE\0");
        let net_wm_state_hidden_atom = atom(b"_NET_WM_STATE_HIDDEN\0");

        let mut actual_type: xlib::Atom = 0;
        let mut actual_format: std::os::raw::c_int = 0;
        let mut nitems: std::os::raw::c_ulong = 0;
        let mut bytes_after: std::os::raw::c_ulong = 0;
        let mut prop: *mut std::os::raw::c_uchar = ptr::null_mut();

        let status = (xlib.XGetWindowProperty)(
            display,
            root,
            client_list_atom,
            0,
            4096,
            xlib::False,
            xlib::XA_WINDOW,
            &mut actual_type,
            &mut actual_format,
            &mut nitems,
            &mut bytes_after,
            &mut prop,
        );
        if status != 0 || prop.is_null() {
            (xlib.XCloseDisplay)(display);
            return false;
        }
        let windows: Vec<xlib::Window> = if actual_format == 32 {
            std::slice::from_raw_parts(prop as *const xlib::Window, nitems as usize).to_vec()
        } else {
            Vec::new()
        };
        (xlib.XFree)(prop as *mut _);

        let mut focused = false;
        for window in windows {
            let mut class_name = String::new();
            let mut instance_name = String::new();
            let mut hint = xlib::XClassHint {
                res_name: ptr::null_mut(),
                res_class: ptr::null_mut(),
            };
            if (xlib.XGetClassHint)(display, window, &mut hint) != 0 {
                if !hint.res_name.is_null() {
                    instance_name = CStr::from_ptr(hint.res_name).to_string_lossy().to_string();
                    (xlib.XFree)(hint.res_name as *mut _);
                }
                if !hint.res_class.is_null() {
                    class_name = CStr::from_ptr(hint.res_class).to_string_lossy().to_string();
                    (xlib.XFree)(hint.res_class as *mut _);
                }
            }

            let mut title = String::new();
            let mut prop_type: xlib::Atom = 0;
            let mut prop_format: std::os::raw::c_int = 0;
            let mut prop_items: std::os::raw::c_ulong = 0;
            let mut prop_after: std::os::raw::c_ulong = 0;
            let mut name_prop: *mut std::os::raw::c_uchar = ptr::null_mut();
            let name_status = (xlib.XGetWindowProperty)(
                display,
                window,
                net_wm_name_atom,
                0,
                1024,
                xlib::False,
                utf8_atom,
                &mut prop_type,
                &mut prop_format,
                &mut prop_items,
                &mut prop_after,
                &mut name_prop,
            );
            if name_status == 0 && !name_prop.is_null() {
                if prop_format == 8 {
                    let bytes =
                        std::slice::from_raw_parts(name_prop as *const u8, prop_items as usize);
                    title = String::from_utf8_lossy(bytes).to_string();
                }
                (xlib.XFree)(name_prop as *mut _);
            }

            if !window_matches(&class_name, tokens)
                && !window_matches(&instance_name, tokens)
                && !window_matches(&title, tokens)
            {
                continue;
            }

            // Unminimize (remove _NET_WM_STATE_HIDDEN).
            send_message(
                &xlib,
                display,
                root,
                window,
                net_wm_state_atom,
                [
                    0,
                    net_wm_state_hidden_atom as std::os::raw::c_long,
                    0,
                    2,
                    0,
                ],
            );

            // Activate on the window's workspace, then request focus.
            let mut desktop = None;
            let mut desk_type: xlib::Atom = 0;
            let mut desk_format: std::os::raw::c_int = 0;
            let mut desk_items: std::os::raw::c_ulong = 0;
            let mut desk_after: std::os::raw::c_ulong = 0;
            let mut desk_prop: *mut std::os::raw::c_uchar = ptr::null_mut();
            let desk_status = (xlib.XGetWindowProperty)(
                display,
                window,
                net_wm_desktop_atom,
                0,
                1,
                xlib::False,
                xlib::XA_CARDINAL,
                &mut desk_type,
                &mut desk_format,
                &mut desk_items,
                &mut desk_after,
                &mut desk_prop,
            );
            if desk_status == 0 && !desk_prop.is_null() && desk_format == 32 && desk_items > 0 {
                desktop = Some(*(desk_prop as *const std::os::raw::c_ulong) as std::os::raw::c_long);
                (xlib.XFree)(desk_prop as *mut _);
            }
            if let Some(desktop) = desktop {
                let mut current_type: xlib::Atom = 0;
                let mut current_format: std::os::raw::c_int = 0;
                let mut current_items: std::os::raw::c_ulong = 0;
                let mut current_after: std::os::raw::c_ulong = 0;
                let mut current_prop: *mut std::os::raw::c_uchar = ptr::null_mut();
                let current_status = (xlib.XGetWindowProperty)(
                    display,
                    root,
                    net_current_desktop_atom,
                    0,
                    1,
                    xlib::False,
                    xlib::XA_CARDINAL,
                    &mut current_type,
                    &mut current_format,
                    &mut current_items,
                    &mut current_after,
                    &mut current_prop,
                );
                let current = if current_status == 0
                    && !current_prop.is_null()
                    && current_format == 32
                    && current_items > 0
                {
                    let value =
                        *(current_prop as *const std::os::raw::c_ulong) as std::os::raw::c_long;
                    (xlib.XFree)(current_prop as *mut _);
                    Some(value)
                } else {
                    None
                };
                if current != Some(desktop) {
                    send_message(
                        &xlib,
                        display,
                        root,
                        root,
                        net_current_desktop_atom,
                        [desktop, 0, 0, 0, 0],
                    );
                }
            }

            send_message(
                &xlib,
                display,
                root,
                window,
                net_active_window_atom,
                [2, 0, 0, 0, 0],
            );
            (xlib.XRaiseWindow)(display, window);
            (xlib.XMapRaised)(display, window);
            (xlib.XFlush)(display);
            focused = true;
            break;
        }

        (xlib.XCloseDisplay)(display);
        focused
    }
}

fn try_focus_existing_window(app: &LinuxApp) -> bool {
    let tokens = app_match_tokens(app);
    if tokens.is_empty() {
        return false;
    }

    let running = is_app_process_running(&tokens);
    if running && activate_dbus_app(app) {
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

    // 4. X11 / XWayland, directly through libX11
    if x11_focus_existing(&tokens) {
        return true;
    }

    // 5. wmctrl / xdotool, when installed
    if focus_x11(&tokens) {
        return true;
    }

    // 6. Generic wlroots helper, when installed
    focus_generic_wayland(&tokens)
}

/// Activate a DBusActivatable application through the standard desktop
/// application interface so its existing window can be raised.
fn activate_dbus_app(app: &LinuxApp) -> bool {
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
            "call", "--session", "--dest", bus, "--object-path", &path,
            "--method", "org.freedesktop.Application.Activate", "{}",
        ])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn new_startup_id() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!("kestrel-{}-{}", std::process::id(), millis)
}

/// Launch a parsed argv without going through a shell. Quoted paths and
/// arguments survive exactly as the desktop file specified them.
fn spawn_app_argv(args: &[String], in_terminal: bool) -> bool {
    if args.is_empty() {
        return false;
    }

    let mut command = if in_terminal {
        let term = std::env::var("TERMINAL").unwrap_or_else(|_| "x-terminal-emulator".into());
        let mut command = Command::new(term);
        command.arg("-e").args(args);
        command
    } else {
        let mut command = Command::new(&args[0]);
        command.args(&args[1..]);
        command
    };

    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(home) = dirs::home_dir() {
        command.current_dir(home);
    }

    // Tell the compositor this launch came from a user action. Toolkits use
    // this to give the new window focus instead of showing a "window ready"
    // notification or silently sending it to the background.
    let startup_id = new_startup_id();
    command.env("DESKTOP_STARTUP_ID", &startup_id);
    crate::begin_startup_notification(&startup_id, "Kestrel launch");

    command.spawn().is_ok()
}

/// Let GIO launch the desktop file. Besides handling working directories,
/// terminals and field codes correctly, this gives single-instance apps an
/// activation context, so an already-running app can raise its existing
/// window instead of starting a second copy.
fn launch_via_gio(app: &LinuxApp) -> bool {
    if app.desktop_path.is_empty() {
        return false;
    }
    Command::new("gio")
        .args(["launch", &app.desktop_path])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub fn focus_or_launch_app(app: &LinuxApp, force_new_window: bool) -> &'static str {
    if force_new_window {
        let args = if app.new_window_args.is_empty() {
            &app.exec_args
        } else {
            &app.new_window_args
        };
        if !spawn_app_argv(args, app.terminal) {
            let command = app.new_window_exec.as_deref().unwrap_or(&app.exec);
            spawn_detached(command, app.terminal);
        }
        return "new-window";
    }
    if try_focus_existing_window(app) {
        return "focused";
    }
    if launch_via_gio(app) || spawn_app_argv(&app.exec_args, app.terminal) {
        return "launched";
    }
    spawn_detached(&app.exec, app.terminal);
    "launched"
}

/// Open a URL through the desktop portal first. The portal asks the desktop
/// shell to launch the default browser with a proper activation token, which
/// works on Wayland and inside sandboxes. `xdg-open`/`gio` are fallbacks.
fn portal_open_uri(uri: &str) -> bool {
    Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.OpenURI.OpenURI",
            "",
            uri,
            "{}",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn spawn_open(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub fn open_url(url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    if portal_open_uri(url) || spawn_open("xdg-open", &[url]) {
        return;
    }
    spawn_open("gio", &["open", url]);
}

fn file_uri(path: &str) -> String {
    if path.starts_with("file://") {
        return path.to_string();
    }
    let absolute = if path.starts_with('/') {
        path.to_string()
    } else {
        std::fs::canonicalize(path)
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

pub fn open_path_xdg(path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    if path.starts_with("http://") || path.starts_with("https://") {
        open_url(path);
        return;
    }
    if portal_open_uri(&file_uri(path)) || spawn_open("xdg-open", &[path]) {
        return;
    }
    spawn_open("gio", &["open", path]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_quoted_paths_with_spaces() {
        assert_eq!(
            exec_argv("\"/home/My App/app\" %F"),
            vec!["/home/My App/app".to_string()]
        );
    }

    #[test]
    fn strips_embedded_field_codes() {
        assert_eq!(
            exec_argv("/usr/bin/app --file=%f %U"),
            vec!["/usr/bin/app".to_string(), "--file=".to_string()]
        );
    }

    #[test]
    fn keeps_shell_command_arguments_together() {
        assert_eq!(
            exec_argv("/bin/sh -c \"sleep 3 && app --tray\""),
            vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "sleep 3 && app --tray".to_string()
            ]
        );
    }

    #[test]
    fn keeps_env_prefix_arguments() {
        assert_eq!(
            exec_argv("env FOO=bar /opt/app %u"),
            vec![
                "env".to_string(),
                "FOO=bar".to_string(),
                "/opt/app".to_string()
            ]
        );
    }

    #[test]
    fn encodes_spaces_in_file_uris() {
        assert_eq!(file_uri("/tmp/My File.txt"), "file:///tmp/My%20File.txt");
    }

    #[test]
    fn flatpak_uses_the_application_id() {
        assert_eq!(
            exec_program(&[
                "flatpak".to_string(),
                "run".to_string(),
                "--branch=stable".to_string(),
                "org.mozilla.firefox".to_string(),
            ]),
            "org.mozilla.firefox"
        );
    }

    #[test]
    fn appimage_uses_the_bundle_file_name() {
        assert_eq!(
            exec_program(&[
                "/home/me/Applications/orca-linux.AppImage".to_string()
            ]),
            "orca-linux.appimage"
        );
    }
}
