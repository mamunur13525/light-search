use eframe::egui;
use ksni::blocking::TrayMethods;
use ksni::{Icon, MenuItem, Status, Tray};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

pub struct KestrelTray {
    pub tx: Option<Sender<String>>,
    pub ctx_holder: Option<Arc<Mutex<Option<egui::Context>>>>,
}

impl KestrelTray {
    fn emit(&self, cmd: &str) {
        crate::log_msg(&format!("Tray emitted '{}'", cmd));
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd.to_string());
            if let Some(ctx_holder) = &self.ctx_holder {
                if let Ok(guard) = ctx_holder.lock() {
                    if let Some(ctx) = guard.as_ref() {
                        ctx.request_repaint();
                    }
                }
            }
        } else {
            match cmd {
                "settings" => crate::spawn_kestrel_process(&["--settings-window"]),
                "clipboard" => crate::spawn_kestrel_process(&["--clipboard-window"]),
                _ => {}
            }
        }
    }
}

fn build_kestrel_tray_icon(foreground: [u8; 3]) -> Icon {
    // Monochrome magnifier drawn in the panel's foreground color: white on
    // dark panels, near-black on light panels. Transparent background.
    let size = 32i32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let lens = (13.0_f32, 13.0_f32);
    let ring_outer = 8.1_f32;
    let ring_inner = 5.5_f32;
    let handle_a = (17.3_f32, 17.3_f32);
    let handle_b = (24.6_f32, 24.6_f32);
    let handle_r = 1.55_f32;

    let hit = |x: f32, y: f32| -> bool {
        let d = ((x - lens.0).powi(2) + (y - lens.1).powi(2)).sqrt();
        if d >= ring_inner && d <= ring_outer {
            return true;
        }
        // Distance from point to the handle line segment.
        let (abx, aby) = (handle_b.0 - handle_a.0, handle_b.1 - handle_a.1);
        let (apx, apy) = (x - handle_a.0, y - handle_a.1);
        let len2 = abx * abx + aby * aby;
        let t = ((apx * abx + apy * aby) / len2).clamp(0.0, 1.0);
        let (cx, cy) = (handle_a.0 + abx * t, handle_a.1 + aby * t);
        ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= handle_r
    };

    for y in 0..size {
        for x in 0..size {
            // 2x2 supersampling for smooth edges.
            let mut covered = 0u32;
            for (ox, oy) in [(0.25_f32, 0.25_f32), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                if hit(x as f32 + ox, y as f32 + oy) {
                    covered += 1;
                }
            }
            if covered == 0 {
                data.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let alpha = (covered * 255 / 4) as u8;
                data.extend_from_slice(&[alpha, foreground[0], foreground[1], foreground[2]]);
            }
        }
    }

    Icon {
        width: size,
        height: size,
        data,
    }
}

/// Whether the desktop panel is dark (so the tray icon must be light).
fn panel_prefers_dark() -> bool {
    if let Ok(value) = std::env::var("KESTREL_TRAY_ICON") {
        match value.to_lowercase().as_str() {
            "white" | "light" | "dark-bg" => return true,
            "black" | "dark" | "light-bg" => return false,
            _ => {}
        }
    }

    let gsettings = |schema: &str, key: &str| -> Option<String> {
        let out = Command::new("gsettings")
            .args(["get", schema, key])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).to_lowercase())
    };
    if let Some(scheme) = gsettings("org.gnome.desktop.interface", "color-scheme") {
        if scheme.contains("dark") {
            return true;
        }
        if scheme.contains("light") {
            return false;
        }
    }
    if let Some(theme) = gsettings("org.gnome.desktop.interface", "gtk-theme") {
        if theme.contains("dark") {
            return true;
        }
        if theme.contains("light") {
            return false;
        }
    }
    if let Ok(theme) = std::env::var("GTK_THEME") {
        let theme = theme.to_lowercase();
        if theme.contains("dark") {
            return true;
        }
    }

    // KDE Plasma stores the window background color in kdeglobals.
    if let Some(home) = dirs::home_dir() {
        if let Ok(text) = std::fs::read_to_string(home.join(".config/kdeglobals")) {
            let mut in_window = false;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_window = line.eq_ignore_ascii_case("[Colors:Window]");
                    continue;
                }
                if in_window {
                    if let Some(value) = line.strip_prefix("BackgroundNormal=") {
                        let parts: Vec<f32> = value
                            .split(',')
                            .filter_map(|p| p.trim().parse::<f32>().ok())
                            .collect();
                        if parts.len() >= 3 {
                            let luma =
                                0.2126 * parts[0] + 0.7152 * parts[1] + 0.0722 * parts[2];
                            return luma < 128.0;
                        }
                    }
                }
            }
        }
        if let Ok(text) = std::fs::read_to_string(home.join(".config/gtk-3.0/settings.ini")) {
            if let Some(theme) = text
                .lines()
                .find_map(|l| l.trim().strip_prefix("gtk-theme-name="))
            {
                return theme.to_lowercase().contains("dark");
            }
        }
    }

    // Most Linux panels are dark by default.
    true
}

impl Tray for KestrelTray {
    fn id(&self) -> String {
        "kestrel-spotlight".into()
    }

    fn status(&self) -> Status {
        Status::Active
    }

    fn title(&self) -> String {
        "Kestrel Spotlight".into()
    }

    fn icon_name(&self) -> String {
        // Symbolic icons are tinted by the panel (white on dark, dark on light).
        "system-search-symbolic".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let foreground = if panel_prefers_dark() {
            [255, 255, 255]
        } else {
            [24, 28, 38]
        };
        vec![build_kestrel_tray_icon(foreground)]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        // Show the Spotlight directly so it works even if the Settings window
        // is hidden and its event loop is idle.
        crate::show_spotlight_window(false);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: "Open Spotlight Search Bar".into(),
                icon_name: "system-search".into(),
                activate: Box::new(|_this: &mut Self| {
                    crate::show_spotlight_window(false);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Clipboard History".into(),
                icon_name: "edit-paste".into(),
                activate: Box::new(|this: &mut Self| this.emit("clipboard")),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Settings & Global Shortcuts".into(),
                icon_name: "preferences-system".into(),
                activate: Box::new(|this: &mut Self| this.emit("settings")),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit Kestrel".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|_| {
                    crate::close_spotlight_window();
                    let _ = std::fs::remove_file("/tmp/kestrel-spotlight.sock");
                    let _ = std::fs::remove_file("/tmp/kestrel-spotlight-window.sock");
                    std::process::exit(0);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn_tray(tx: Sender<String>, ctx_holder: Arc<Mutex<Option<egui::Context>>>) {
    std::thread::spawn(move || loop {
        let tx_c = tx.clone();
        let ctx_c = ctx_holder.clone();
        let spawn_attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let tray = KestrelTray {
                tx: Some(tx_c),
                ctx_holder: Some(ctx_c),
            };
            tray.spawn()
        }));

        match spawn_attempt {
            Ok(Ok(_handle)) => {
                crate::log_msg("System tray icon spawned successfully");
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            }
            Ok(Err(e)) => {
                crate::log_msg(&format!("System tray spawn error (retrying in 3s): {:?}", e));
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            Err(_) => {
                crate::log_msg("System tray spawn panicked (retrying in 3s)");
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }
    });
}

/// Start the tray icon without creating an Egui window or graphics context.
pub fn spawn_light_tray() {
    std::thread::spawn(move || loop {
        let spawn_attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            KestrelTray { tx: None, ctx_holder: None }.spawn()
        }));
        match spawn_attempt {
            Ok(Ok(_handle)) => loop { std::thread::sleep(std::time::Duration::from_secs(3600)); },
            Ok(Err(e)) => {
                crate::log_msg(&format!("Light tray spawn error (retrying in 3s): {:?}", e));
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_secs(3)),
        }
    });
}
