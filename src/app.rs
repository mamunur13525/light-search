use crate::clipboard::{self, ClipboardEntry, SharedClipboard};
use crate::emoji::{search_emojis, EmojiEntry};
use crate::gnome::{self, HelperStatus};
use crate::icons::IconStore;
use crate::lookups::{self, LookupResult};
use crate::math::{evaluate_math, parse_unit_conversion};
use crate::scanner::{
    filter_apps, filter_files, focus_or_launch_app, index_home_files, load_all_apps, open_path_xdg,
    spawn_detached, system_actions, system_settings, IndexedFile, LinuxApp,
};
use crate::settings::{
    is_wayland_session, load_settings, parse_hotkey_string, save_settings, sync_desktop_shortcuts,
    KestrelSettings, QuickKey,
};
use eframe::egui::{
    self, Color32, FontId, Key, Pos2, RichText, Rounding, Stroke, Vec2, ViewportCommand,
};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

const SPOT_W: f32 = 680.0;
const SPOT_OUTER: f32 = 14.0;
const SEARCH_H: f32 = 56.0;
const ROW_H: f32 = 44.0;
const ICON_SZ: f32 = 30.0;
const ICON_GAP: f32 = 12.0;
const SECTION_H: f32 = 22.0;

fn card_frame(bg: Color32, border: Color32) -> egui::Frame {
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(10.0_f32))
        .inner_margin(egui::Margin::symmetric(12.0_f32, 9.0_f32))
}

fn ellipsize(text: &str, max_chars: usize) -> String {
    let clean = text.replace('\n', " ");
    if clean.chars().count() <= max_chars || max_chars == 0 {
        return clean;
    }
    let mut out: String = clean.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Percent-encode a search term for use in a query string.
fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", byte)),
        }
    }
    out
}

/// Recognise complete URLs and bare domains/IPs so the bottom result can open
/// them directly instead of feeding them to a search engine.
fn url_from_query(query: &str) -> Option<String> {
    let query = query.trim();
    if query.is_empty() || query.chars().any(char::is_whitespace) {
        return None;
    }
    if query.starts_with("http://") || query.starts_with("https://") {
        return Some(query.to_string());
    }
    if query.starts_with("localhost") || query.starts_with("127.") {
        return Some(format!("http://{}", query));
    }
    if let Some(rest) = query.strip_prefix("www.") {
        return Some(format!("https://{}", rest));
    }

    let host = query.split('/').next().unwrap_or("");
    let tld = host.rsplit('.').next().unwrap_or("");
    if host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && tld.len() >= 2
        && tld.chars().all(|ch| ch.is_ascii_alphabetic())
    {
        return Some(format!("https://{}", query));
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Spotlight,
    Clipboard,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShortcutTarget {
    Spotlight,
    Clipboard,
    Actions,
    Settings,
    NewQuickKey,
}

#[derive(Debug, Clone)]
struct ShortcutDraft {
    target: ShortcutTarget,
    ctrl: bool,
    super_key: bool,
    alt: bool,
    shift: bool,
    key_name: String,
    qk_trigger: String,
    qk_label: String,
    qk_command: String,
}

impl ShortcutDraft {
    fn from_combo(target: ShortcutTarget, combo: &str) -> Self {
        let mut ctrl = false;
        let mut super_key = false;
        let mut alt = false;
        let mut shift = false;
        let mut key_name = "Space".to_string();

        let parts: Vec<&str> = combo
            .split('+')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if let Some((last, mods)) = parts.split_last() {
            for m in mods {
                match m.to_lowercase().as_str() {
                    "ctrl" | "control" => ctrl = true,
                    "super" | "meta" => super_key = true,
                    "alt" => alt = true,
                    "shift" => shift = true,
                    _ => {}
                }
            }
            key_name = (*last).to_string();
        }

        Self {
            target,
            ctrl,
            super_key,
            alt,
            shift,
            key_name,
            qk_trigger: String::new(),
            qk_label: String::new(),
            qk_command: String::new(),
        }
    }

    fn to_combo(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.super_key {
            parts.push("Super".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        parts.push(self.key_name.clone());
        parts.join("+")
    }
}

#[derive(Debug, Clone)]
enum ResultRow {
    QuickKey {
        label: String,
        trigger: String,
        command: String,
    },
    App(LinuxApp),
    Emoji(&'static EmojiEntry),
    File(IndexedFile),
    Setting {
        id: String,
        title: String,
        subtitle: String,
        command: String,
    },
    Action {
        id: String,
        title: String,
        subtitle: String,
        command: String,
    },
    Web {
        title: String,
        subtitle: String,
        url: String,
    },
    Clip(ClipboardEntry),
}

/// A labelled group of results ("Applications", "Emoji", ...).
#[derive(Debug, Clone)]
struct ResultSection {
    label: &'static str,
    rows: Vec<ResultRow>,
}

impl ResultSection {
    fn push(sections: &mut Vec<ResultSection>, label: &'static str, rows: Vec<ResultRow>) {
        if !rows.is_empty() {
            sections.push(ResultSection { label, rows });
        }
    }
}

pub struct KestrelApp {
    /// View shown in the main (Settings/Clipboard) window.
    view: ActiveView,
    actions_only: bool,
    query: String,
    selected: usize,
    /// Whether the main window is currently visible.
    visible: bool,
    /// True when this process is the standalone Spotlight window.
    spotlight_only: bool,
    utility_window: bool,
    positioned_once: bool,
    focus_search: bool,
    focus_attempts: u32,
    allow_exit: bool,
    last_spotlight_height: f32,
    blur_applied: bool,
    shot_ticks: u32,
    icons: IconStore,
    settings: KestrelSettings,
    clipboard: SharedClipboard,
    apps: Vec<LinuxApp>,
    files: Vec<IndexedFile>,
    catalog_rx: Option<Receiver<(Vec<LinuxApp>, Vec<IndexedFile>)>>,
    ipc_rx: Receiver<String>,
    hotkey_rx: Receiver<u32>,
    hotkey_manager: Option<GlobalHotKeyManager>,
    registered_hotkeys: Vec<(HotKey, &'static str)>,
    shortcut_draft: Option<ShortcutDraft>,
    lookup_tx: Sender<(String, LookupResult)>,
    lookup_rx: Receiver<(String, LookupResult)>,
    last_lookup_query: String,
    active_lookup: Option<LookupResult>,
    toast: Option<String>,
    clipboard_filter: String,
    gnome_helper: HelperStatus,
}

impl KestrelApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        ipc_rx: Receiver<String>,
        ctx_holder: Arc<Mutex<Option<egui::Context>>>,
        initial_mode: &str,
    ) -> Self {
        if let Ok(mut guard) = ctx_holder.lock() {
            *guard = Some(cc.egui_ctx.clone());
        }

        let spotlight_only = matches!(initial_mode, "spotlight" | "actions");
        let utility_window = matches!(initial_mode, "settings-window" | "clipboard-window");
        let tray_only = initial_mode == "tray";

        let settings = load_settings();
        let clipboard = Arc::new(Mutex::new(clipboard::load_history()));
        if !spotlight_only && !tray_only {
            clipboard::start_watcher(clipboard.clone());
        }

        let (apps, files, catalog_rx) = if spotlight_only {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let apps = load_all_apps();
                let files = index_home_files(5000);
                let _ = tx.send((apps, files));
            });
            (Vec::new(), Vec::new(), Some(rx))
        } else if tray_only {
            (Vec::new(), Vec::new(), None)
        } else {
            (load_all_apps(), index_home_files(5000), None)
        };
        let (lookup_tx, lookup_rx) = mpsc::channel();

        let hotkey_manager = if !spotlight_only
            && !utility_window
            && std::env::var_os("DISPLAY").is_some()
            && !is_wayland_session()
        {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                GlobalHotKeyManager::new().ok()
            }))
            .ok()
            .flatten()
        } else {
            None
        };

        let (hotkey_tx, hotkey_rx) = mpsc::channel::<u32>();
        if hotkey_manager.is_some() {
            let ctx_hk = ctx_holder.clone();
            std::thread::spawn(move || {
                let rx = GlobalHotKeyEvent::receiver();
                while let Ok(ev) = rx.recv() {
                    if ev.state() == HotKeyState::Pressed {
                        let _ = hotkey_tx.send(ev.id);
                        if let Ok(guard) = ctx_hk.lock() {
                            if let Some(ctx) = guard.as_ref() {
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            });
        }

        let (initial_view, actions_only, initial_visible) = if spotlight_only {
            (ActiveView::Spotlight, initial_mode == "actions", true)
        } else {
            match initial_mode {
                "clipboard" | "clipboard-window" => (ActiveView::Clipboard, false, true),
                "tray" => (ActiveView::Settings, false, false),
                _ => (ActiveView::Settings, false, true),
            }
        };

        // Sync desktop compositor shortcut on startup asynchronously (KDE/GNOME/Hyprland)
        if !spotlight_only && !utility_window {
            let settings_for_sync = settings.clone();
            std::thread::spawn(move || {
                let _ = sync_desktop_shortcuts(&settings_for_sync);
            });
        }

        // On GNOME, install the tiny companion Shell extension that lets us
        // focus an already-open window.  It becomes live on the next login.
        let (gnome_helper, gnome_helper_installed) =
            if settings.desktop_environment == "GNOME" && settings.gnome_helper {
                gnome::ensure_helper()
            } else if settings.desktop_environment == "GNOME" {
                (gnome::status(), false)
            } else {
                (HelperStatus::Unsupported, false)
            };

        let mut app = Self {
            view: initial_view,
            actions_only,
            query: String::new(),
            selected: 0,
            visible: initial_visible,
            spotlight_only,
            utility_window,
            positioned_once: false,
            focus_search: spotlight_only,
            focus_attempts: 0,
            allow_exit: false,
            last_spotlight_height: 84.0,
            blur_applied: false,
            shot_ticks: 0,
            icons: if tray_only {
                IconStore::empty()
            } else {
                IconStore::new()
            },
            settings,
            clipboard,
            apps,
            files,
            catalog_rx,
            ipc_rx,
            hotkey_rx,
            hotkey_manager,
            registered_hotkeys: Vec::new(),
            shortcut_draft: None,
            lookup_tx,
            lookup_rx,
            last_lookup_query: String::new(),
            active_lookup: None,
            toast: None,
            clipboard_filter: String::new(),
            gnome_helper,
        };
        if gnome_helper_installed {
            app.toast = Some(
                "GNOME focus helper installed — log out and back in once to activate it".into(),
            );
        }
        app.apply_theme(&cc.egui_ctx);
        app.reregister_hotkeys();
        crate::log_msg(&format!(
            "KestrelApp initialized (mode={}, visible={}, hotkeys={})",
            initial_mode,
            app.visible,
            app.registered_hotkeys.len()
        ));
        app
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        if self.settings.dark_mode {
            ctx.set_visuals(egui::Visuals::dark());
        } else {
            ctx.set_visuals(egui::Visuals::light());
        }
    }

    fn reregister_hotkeys(&mut self) {
        if let Some(manager) = &self.hotkey_manager {
            for (old_hk, _) in self.registered_hotkeys.drain(..) {
                let _ = manager.unregister(old_hk);
            }
            let slots = [
                (self.settings.shortcuts.spotlight.clone(), "toggle"),
                (self.settings.shortcuts.clipboard.clone(), "clipboard"),
                (self.settings.shortcuts.actions.clone(), "actions"),
                (self.settings.shortcuts.settings.clone(), "settings"),
            ];
            for (combo, mode) in slots {
                if let Some(hk) = parse_hotkey_string(&combo) {
                    if manager.register(hk).is_ok() {
                        self.registered_hotkeys.push((hk, mode));
                    }
                }
            }
        }
    }

    fn position_center(&self, ctx: &egui::Context, w: f32, h: f32) -> bool {
        if let Some(mon) = ctx.input(|i| i.viewport().monitor_size) {
            let x = ((mon.x - w) * 0.5).max(0.0);
            let y = if self.view == ActiveView::Spotlight {
                ((mon.y - h) * 0.25).max(24.0)
            } else {
                ((mon.y - h) * 0.5).max(24.0)
            };
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(Pos2::new(x, y)));
            return true;
        }
        false
    }

    /// Show/bring the main Settings or Clipboard window to the front.
    fn show_main_window(&mut self, ctx: &egui::Context, view: ActiveView) {
        self.view = view;
        self.visible = true;
        self.actions_only = false;
        ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(720.0, 560.0)));
        self.position_center(ctx, 720.0, 560.0);
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_main_window(&mut self, ctx: &egui::Context) {
        self.visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    /// Close the standalone Spotlight window (and therefore the process).
    fn close_spotlight(&mut self, ctx: &egui::Context) {
        if self.allow_exit {
            return;
        }
        crate::log_msg("Closing Spotlight window");
        self.allow_exit = true;
        self.query.clear();
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    fn handle_mode_signal(&mut self, ctx: &egui::Context, mode: &str) {
        if self.spotlight_only {
            // The Spotlight owns a tiny private socket used to focus or close it.
            match mode {
                "close" | "toggle" => self.close_spotlight(ctx),
                "show" => {
                    self.focus_search = true;
                    self.focus_attempts = 0;
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                _ => {}
            }
            return;
        }

        match mode {
            "tray" => {}
            "clipboard" => {
                self.show_main_window(ctx, ActiveView::Clipboard);
            }
            "settings" => {
                self.show_main_window(ctx, ActiveView::Settings);
            }
            // Tray/App-menu requests should always show the search bar, even if
            // it is already open; the shortcut can toggle it via "toggle".
            "actions" => {
                crate::show_spotlight_window(true);
            }
            "spotlight" => {
                crate::show_spotlight_window(false);
            }
            // "toggle" comes from the X11 global hotkey.
            _ => {
                if !crate::toggle_spotlight_window() {
                    crate::spawn_spotlight_process(false);
                }
            }
        }
    }

    fn trigger_async_lookup(&mut self) {
        let clean = self
            .query
            .trim()
            .trim_start_matches(['>', '@', '/'])
            .trim()
            .to_string();
        if clean == self.last_lookup_query {
            return;
        }
        self.last_lookup_query = clean.clone();
        self.active_lookup = None;

        if clean.is_empty() {
            return;
        }

        if let Some(tz_res) = lookups::resolve_timezone(&clean) {
            self.active_lookup = Some(tz_res);
            return;
        }
        if let Some(fl_res) = lookups::lookup_flight(&clean) {
            self.active_lookup = Some(fl_res);
            return;
        }

        let lower = clean.to_lowercase();
        if let Some(city) = lower
            .strip_prefix("weather ")
            .or_else(|| lower.strip_prefix("w "))
        {
            let city_owned = city.trim().to_string();
            if !city_owned.is_empty() {
                let tx = self.lookup_tx.clone();
                let key = clean.clone();
                std::thread::spawn(move || {
                    let res = lookups::fetch_weather_sync(&city_owned);
                    let _ = tx.send((key, res));
                });
            }
            return;
        }

        if let Some(word) = lower
            .strip_prefix("define ")
            .or_else(|| lower.strip_prefix("def "))
        {
            let word_owned = word.trim().to_string();
            if !word_owned.is_empty() {
                let tx = self.lookup_tx.clone();
                let key = clean.clone();
                std::thread::spawn(move || {
                    let res = lookups::fetch_dictionary_sync(&word_owned);
                    let _ = tx.send((key, res));
                });
            }
            return;
        }

        if let Some((amt, from, to)) =
            lookups::parse_currency_query(&clean, &self.settings.default_currency)
        {
            let tx = self.lookup_tx.clone();
            let key = clean;
            std::thread::spawn(move || {
                let res = lookups::fetch_currency_sync(amt, &from, &to);
                let _ = tx.send((key, res));
            });
        }
    }

    fn build_results(&self) -> Vec<ResultSection> {
        let raw = self.query.trim();
        if raw.is_empty() {
            return Vec::new();
        }

        let only_actions = self.actions_only || raw.starts_with('>');
        let only_clipboard = raw.starts_with('@');
        let only_files = raw.starts_with('/');
        let only_web = raw.starts_with('?');
        let q = raw.trim_start_matches(['>', '@', '/', '?']).trim();
        let q_low = q.to_lowercase();
        let mut sections: Vec<ResultSection> = Vec::new();

        if only_web {
            if let Some(row) = self.web_row(q, true) {
                ResultSection::push(&mut sections, "Web", vec![row]);
            }
            return sections;
        }

        if only_clipboard {
            let mut rows = Vec::new();
            if let Ok(list) = self.clipboard.lock() {
                for entry in list
                    .iter()
                    .filter(|c| q_low.is_empty() || c.content.to_lowercase().contains(&q_low))
                    .take(12)
                {
                    rows.push(ResultRow::Clip(entry.clone()));
                }
            }
            ResultSection::push(&mut sections, "Clipboard", rows);
            return sections;
        }

        if only_files {
            let mut rows = Vec::new();
            if self.settings.index_files {
                for f in filter_files(&self.files, q, 14) {
                    rows.push(ResultRow::File(f));
                }
            }
            ResultSection::push(&mut sections, "Files", rows);
            return sections;
        }

        if only_actions {
            let mut quick = Vec::new();
            for qk in &self.settings.quick_keys {
                if q_low.is_empty()
                    || qk.trigger.to_lowercase().contains(&q_low)
                    || qk.label.to_lowercase().contains(&q_low)
                {
                    quick.push(ResultRow::QuickKey {
                        label: qk.label.clone(),
                        trigger: qk.trigger.clone(),
                        command: qk.command.clone(),
                    });
                }
            }
            ResultSection::push(&mut sections, "Quick Keys", quick);

            let actions = system_actions(q)
                .into_iter()
                .map(|a| ResultRow::Action {
                    id: a.id,
                    title: a.title,
                    subtitle: a.subtitle,
                    command: a.command,
                })
                .collect();
            ResultSection::push(&mut sections, "Actions", actions);
            return sections;
        }

        // Applications first: this is what people type most often.
        if self.settings.index_apps {
            let apps = filter_apps(&self.apps, q, 8)
                .into_iter()
                .map(ResultRow::App)
                .collect();
            ResultSection::push(&mut sections, "Applications", apps);
        }

        let settings = system_settings(&self.settings.desktop_environment, q)
            .into_iter()
            .take(4)
            .map(|s| ResultRow::Setting {
                id: s.id,
                title: s.title,
                subtitle: s.subtitle,
                command: s.command,
            })
            .collect();
        ResultSection::push(&mut sections, "Settings", settings);

        if self.settings.index_emojis {
            let emoji = search_emojis(q, 5)
                .into_iter()
                .map(ResultRow::Emoji)
                .collect();
            ResultSection::push(&mut sections, "Emoji", emoji);
        }

        let mut quick = Vec::new();
        for qk in &self.settings.quick_keys {
            if qk.trigger.to_lowercase().contains(&q_low)
                || qk.label.to_lowercase().contains(&q_low)
            {
                quick.push(ResultRow::QuickKey {
                    label: qk.label.clone(),
                    trigger: qk.trigger.clone(),
                    command: qk.command.clone(),
                });
            }
        }
        ResultSection::push(&mut sections, "Quick Keys", quick);

        let actions = system_actions(q)
            .into_iter()
            .take(4)
            .map(|a| ResultRow::Action {
                id: a.id,
                title: a.title,
                subtitle: a.subtitle,
                command: a.command,
            })
            .collect();
        ResultSection::push(&mut sections, "Actions", actions);

        if self.settings.index_files {
            let files = filter_files(&self.files, q, 5)
                .into_iter()
                .map(ResultRow::File)
                .collect();
            ResultSection::push(&mut sections, "Files", files);
        }

        if q_low.len() >= 2 {
            let mut clips = Vec::new();
            if let Ok(list) = self.clipboard.lock() {
                for entry in list
                    .iter()
                    .filter(|c| c.content.to_lowercase().contains(&q_low))
                    .take(4)
                {
                    clips.push(ResultRow::Clip(entry.clone()));
                }
            }
            ResultSection::push(&mut sections, "Clipboard", clips);
        }

        // Keep the list snappy: at most 18 rows in total, with the "search the
        // web" row always kept as the final result.
        let web = self.web_row(q, false);
        let mut budget = if web.is_some() { 17usize } else { 18usize };
        for section in &mut sections {
            section.rows.truncate(budget);
            budget = budget.saturating_sub(section.rows.len());
        }
        sections.retain(|s| !s.rows.is_empty());
        if let Some(row) = web {
            ResultSection::push(&mut sections, "Web", vec![row]);
        }
        sections
    }

    /// The bottom "search the web" result.  A URL-looking query opens the URL
    /// directly; everything else goes through the configured search engine.
    fn web_row(&self, query: &str, force: bool) -> Option<ResultRow> {
        if !force && !self.settings.web_search {
            return None;
        }
        let query = query.trim();
        if query.is_empty() {
            return None;
        }

        if let Some(url) = url_from_query(query) {
            return Some(ResultRow::Web {
                title: format!("Open “{}”", query),
                subtitle: "Open in your default browser".to_string(),
                url,
            });
        }

        let template = self.settings.web_search_url.trim();
        if template.is_empty() {
            return None;
        }
        let url = template.replace("%s", &percent_encode(query));
        let engine = template
            .split("//")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or("your browser");
        Some(ResultRow::Web {
            title: format!("Search the web for “{}”", query),
            subtitle: format!("Open in your default browser · {}", engine),
            url,
        })
    }

    fn dismiss_spotlight(&mut self, ctx: &egui::Context) {
        if self.spotlight_only {
            self.close_spotlight(ctx);
        } else {
            self.hide_main_window(ctx);
        }
    }

    fn activate_row(&mut self, ctx: &egui::Context, row: &ResultRow, force_new_window: bool) {
        match row {
            ResultRow::QuickKey { label, command, .. } => {
                spawn_detached(command, false);
                self.toast = Some(format!("Launched {}", label));
                self.dismiss_spotlight(ctx);
            }
            ResultRow::App(app) => {
                let verb = focus_or_launch_app(app, force_new_window);
                let action = match verb {
                    "focused" => "Focused",
                    "new-window" => "Opened a new window of",
                    _ => "Launched",
                };
                self.toast = Some(format!("{} {}", action, app.name));
                self.dismiss_spotlight(ctx);
            }
            ResultRow::Emoji(em) => {
                clipboard::copy_text(em.glyph);
                self.toast = Some(format!("Copied {}", em.glyph));
                self.dismiss_spotlight(ctx);
            }
            ResultRow::File(file) => {
                open_path_xdg(&file.path);
                self.toast = Some(format!("Opened {}", file.name));
                self.dismiss_spotlight(ctx);
            }
            ResultRow::Setting { title, command, .. } => {
                spawn_detached(command, false);
                self.toast = Some(format!("Opened {}", title));
                self.dismiss_spotlight(ctx);
            }
            ResultRow::Action { command, title, .. } => {
                if command == "__internal_toggle_theme" {
                    self.settings.dark_mode = !self.settings.dark_mode;
                    save_settings(&self.settings);
                    self.apply_theme(ctx);
                    self.toast = Some("Toggled theme".into());
                } else if command == "__internal_clipboard" {
                    crate::spawn_kestrel_process(&["--clipboard"]);
                    self.close_spotlight(ctx);
                } else if command == "__internal_settings" {
                    crate::spawn_kestrel_process(&[]);
                    self.close_spotlight(ctx);
                } else {
                    spawn_detached(command, false);
                    self.toast = Some(format!("Executed {}", title));
                    self.dismiss_spotlight(ctx);
                }
            }
            ResultRow::Web { url, .. } => {
                open_path_xdg(url);
                self.toast = Some("Opened in your browser".into());
                self.dismiss_spotlight(ctx);
            }
            ResultRow::Clip(entry) => {
                clipboard::copy_text(&entry.content);
                self.toast = Some("Copied to clipboard".into());
                self.dismiss_spotlight(ctx);
            }
        }
    }

    fn save_shortcut_draft(&mut self) {
        let Some(draft) = self.shortcut_draft.take() else {
            return;
        };
        let combo = draft.to_combo();
        match draft.target {
            ShortcutTarget::Spotlight => self.settings.shortcuts.spotlight = combo.clone(),
            ShortcutTarget::Clipboard => self.settings.shortcuts.clipboard = combo.clone(),
            ShortcutTarget::Actions => self.settings.shortcuts.actions = combo.clone(),
            ShortcutTarget::Settings => self.settings.shortcuts.settings = combo.clone(),
            ShortcutTarget::NewQuickKey => {
                if draft.qk_trigger.trim().is_empty() || draft.qk_command.trim().is_empty() {
                    self.toast = Some("Enter trigger & command".into());
                    return;
                }
                self.settings.quick_keys.push(QuickKey {
                    id: format!("qk-{}", chrono::Utc::now().timestamp_millis()),
                    trigger: draft.qk_trigger.trim().to_string(),
                    label: if draft.qk_label.trim().is_empty() {
                        draft.qk_trigger.trim().to_string()
                    } else {
                        draft.qk_label.trim().to_string()
                    },
                    command: draft.qk_command.trim().to_string(),
                    shortcut: Some(combo.clone()),
                });
            }
        }
        save_settings(&self.settings);
        self.reregister_hotkeys();
        let sync_msg = sync_desktop_shortcuts(&self.settings);
        self.toast = Some(sync_msg.unwrap_or_else(|| format!("Shortcut updated: {}", combo)));
    }
}

fn badge_for_app(id: &str) -> (&'static str, Color32) {
    if id.contains("firefox") || id.contains("chrome") || id.contains("brave") {
        ("WEB", Color32::from_rgb(234, 88, 12))
    } else if id.contains("alacritty") || id.contains("kitty") || id.contains("terminal") {
        ("TERM", Color32::from_rgb(16, 185, 129))
    } else if id.contains("code") || id.contains("nvim") || id.contains("vim") {
        ("CODE", Color32::from_rgb(14, 165, 233))
    } else if id.contains("nautilus") || id.contains("dolphin") || id.contains("thunar") {
        ("DIR", Color32::from_rgb(245, 158, 11))
    } else if id.contains("spotify") || id.contains("vlc") || id.contains("obs") {
        ("MED", Color32::from_rgb(139, 92, 246))
    } else {
        ("APP", Color32::from_rgb(14, 165, 233))
    }
}

fn badge_for_setting(id: &str) -> (&'static str, Color32) {
    match id {
        "wifi" => ("WIFI", Color32::from_rgb(14, 165, 233)),
        "bluetooth" => ("BT", Color32::from_rgb(59, 130, 246)),
        "display" => ("DISP", Color32::from_rgb(99, 102, 241)),
        "sound" => ("SND", Color32::from_rgb(16, 185, 129)),
        "keyboard" => ("KEYS", Color32::from_rgb(100, 116, 139)),
        "power" => ("PWR", Color32::from_rgb(245, 158, 11)),
        "appearance" => ("UI", Color32::from_rgb(168, 85, 247)),
        "privacy" => ("LOCK", Color32::from_rgb(16, 185, 129)),
        _ => ("SET", Color32::from_rgb(99, 102, 241)),
    }
}

fn badge_for_action(id: &str) -> (&'static str, Color32) {
    match id {
        "toggle-theme" => ("THM", Color32::from_rgb(99, 102, 241)),
        "lock-screen" => ("LOCK", Color32::from_rgb(245, 158, 11)),
        "suspend" => ("SLP", Color32::from_rgb(244, 63, 94)),
        "restart-audio" => ("AUD", Color32::from_rgb(16, 185, 129)),
        "empty-trash" => ("TRSH", Color32::from_rgb(244, 63, 94)),
        "open-clipboard" => ("CLIP", Color32::from_rgb(14, 165, 233)),
        "open-settings" => ("PREF", Color32::from_rgb(100, 116, 139)),
        _ => ("ACT", Color32::from_rgb(16, 185, 129)),
    }
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn egui_key_to_name(key: Key) -> Option<String> {
    let s = match key {
        Key::Space => "Space".to_string(),
        Key::Comma => "Comma".to_string(),
        Key::Period => "Period".to_string(),
        Key::Slash => "Slash".to_string(),
        Key::Semicolon => "Semicolon".to_string(),
        Key::Minus => "Minus".to_string(),
        Key::Equals => "Equals".to_string(),
        Key::Tab => "Tab".to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Num0 => "0".to_string(),
        Key::Num1 => "1".to_string(),
        Key::Num2 => "2".to_string(),
        Key::Num3 => "3".to_string(),
        Key::Num4 => "4".to_string(),
        Key::Num5 => "5".to_string(),
        Key::Num6 => "6".to_string(),
        Key::Num7 => "7".to_string(),
        Key::Num8 => "8".to_string(),
        Key::Num9 => "9".to_string(),
        Key::Escape => return None,
        _ => {
            let dbg = format!("{:?}", key);
            if dbg.contains("Super")
                || dbg.contains("Shift")
                || dbg.contains("Control")
                || dbg.contains("Alt")
            {
                return None;
            }
            dbg
        }
    };
    Some(s)
}

impl eframe::App for KestrelApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.spotlight_only {
            [0.0, 0.0, 0.0, 0.0]
        } else if self.settings.dark_mode {
            [0.067_f32, 0.078_f32, 0.11_f32, 1.0_f32]
        } else {
            [0.98_f32, 0.985_f32, 0.992_f32, 1.0_f32]
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let loaded_catalog = self.catalog_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some((apps, files)) = loaded_catalog {
            self.apps = apps;
            self.files = files;
            self.catalog_rx = None;
        }

        // Ask for keyboard focus when the Spotlight opens. The window may not be
        // mapped yet on the first frame, in which case winit silently skips the
        // activation request, so retry briefly until the window reports focus.
        if self.spotlight_only && self.focus_search {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            if ctx.input(|i| i.viewport().focused == Some(true)) || self.focus_attempts >= 40 {
                self.focus_search = false;
            } else {
                self.focus_attempts += 1;
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }

        // Enable compositor backdrop blur once the native window exists.
        #[cfg(target_os = "linux")]
        if self.spotlight_only && !self.blur_applied {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = frame.window_handle() {
                let xid = match handle.as_raw() {
                    RawWindowHandle::Xlib(h) => Some(h.window as u64),
                    RawWindowHandle::Xcb(h) => Some(h.window.get() as u64),
                    _ => None,
                };
                if let Some(xid) = xid {
                    crate::enable_blur_behind(xid);
                    self.blur_applied = true;
                }
            }
        }

        // DEBUG: dump the egui framebuffer to a PNG for visual verification.
        if let Some(path) = std::env::var_os("KESTREL_SHOT") {
            let mut captured = None;
            ctx.input(|i| {
                for event in &i.events {
                    if let egui::Event::Screenshot { image, .. } = event {
                        captured = Some(image.clone());
                    }
                }
            });
            if let Some(image) = captured {
                let [w, h] = image.size;
                let mut buf = Vec::with_capacity(w * h * 4);
                for px in &image.pixels {
                    buf.extend_from_slice(&[px.r(), px.g(), px.b(), px.a()]);
                }
                if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                    let res = img.save(&path);
                    crate::log_msg(&format!("DEBUG screenshot {}x{} save={:?}", w, h, res));
                }
            }
            self.shot_ticks += 1;
            if self.shot_ticks % 30 == 0 {
                crate::log_msg("DEBUG requesting screenshot");
                ctx.send_viewport_cmd(ViewportCommand::Screenshot);
            }
            ctx.request_repaint();
        }

        // Window close button behavior. `close_to_tray` is now opt-in; by
        // default closing the Settings window really quits Kestrel.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit {
            if self.spotlight_only {
                self.allow_exit = true;
            } else if self.utility_window {
                self.allow_exit = true;
            } else if self.settings.close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_main_window(ctx);
            } else {
                self.allow_exit = true;
                crate::log_msg("Main window close requested: exiting Kestrel");
                if !self.utility_window {
                    crate::close_spotlight_window();
                    let _ = std::fs::remove_file("/tmp/kestrel-spotlight.sock");
                }
            }
        }

        if !self.positioned_once && self.visible {
            let (w, h) = if self.view == ActiveView::Spotlight {
                (SPOT_W, 84.0)
            } else {
                (720.0, 560.0)
            };
            // monitor_size is not always known on the very first frame.
            if self.position_center(ctx, w, h) {
                self.positioned_once = true;
            }
        }

        // Poll tray & Unix IPC commands
        while let Ok(cmd) = self.ipc_rx.try_recv() {
            self.handle_mode_signal(ctx, &cmd);
        }

        // Poll X11/XWayland global hotkeys forwarded by background listener
        while let Ok(hk_id) = self.hotkey_rx.try_recv() {
            if let Some((_, mode)) = self
                .registered_hotkeys
                .iter()
                .find(|(hk, _)| hk.id() == hk_id)
            {
                let mode_str = *mode;
                self.handle_mode_signal(ctx, mode_str);
            }
        }

        // Poll async lookup results
        while let Ok((q_key, res)) = self.lookup_rx.try_recv() {
            if q_key == self.last_lookup_query {
                self.active_lookup = Some(res);
            }
        }

        // Live key capture while shortcut editor is open
        if let Some(draft) = self.shortcut_draft.as_mut() {
            let captured = ctx.input(|i| {
                let super_down = i.modifiers.mac_cmd;
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = ev
                    {
                        if let Some(kname) = egui_key_to_name(*key) {
                            if modifiers.ctrl || modifiers.alt || modifiers.shift || super_down {
                                return Some((
                                    modifiers.ctrl,
                                    super_down,
                                    modifiers.alt,
                                    modifiers.shift,
                                    kname,
                                ));
                            }
                        }
                    }
                }
                None
            });
            if let Some((c, s, a, sh, kname)) = captured {
                draft.ctrl = c;
                if s {
                    draft.super_key = true;
                }
                draft.alt = a;
                draft.shift = sh;
                draft.key_name = kname;
            }
        }

        let is_spotlight = self.view == ActiveView::Spotlight;
        let frame = if is_spotlight {
            // Frosted-glass card: a translucent surface with a soft shadow. The
            // window itself is ARGB, so the rounded corners stay transparent.
            let bg = if self.settings.dark_mode {
                Color32::from_rgba_unmultiplied(15, 18, 26, 208)
            } else {
                Color32::from_rgba_unmultiplied(250, 251, 253, 218)
            };
            let border = if self.settings.dark_mode {
                Color32::from_rgba_unmultiplied(255, 255, 255, 26)
            } else {
                Color32::from_rgba_unmultiplied(15, 23, 42, 24)
            };
            egui::Frame::none()
                .outer_margin(egui::Margin::same(SPOT_OUTER))
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .rounding(Rounding::same(16.0_f32))
                .shadow(egui::epaint::Shadow {
                    offset: Vec2::new(0.0, 7.0),
                    blur: 22.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(if self.settings.dark_mode {
                        110
                    } else {
                        55
                    }),
                })
                .inner_margin(egui::Margin::symmetric(12.0, 0.0))
        } else {
            let bg = if self.settings.dark_mode {
                Color32::from_rgb(17, 20, 28)
            } else {
                Color32::from_rgb(250, 251, 253)
            };
            let border = if self.settings.dark_mode {
                Color32::from_rgb(44, 52, 70)
            } else {
                Color32::from_rgb(218, 224, 234)
            };
            egui::Frame::none()
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .rounding(Rounding::same(0.0_f32))
                .inner_margin(egui::Margin::same(18.0_f32))
        };

        if self.visible {
            egui::CentralPanel::default()
                .frame(frame)
                .show(ctx, |ui| match self.view {
                    ActiveView::Spotlight => self.render_spotlight_ui(ctx, ui),
                    ActiveView::Clipboard => self.render_clipboard(ctx, ui),
                    ActiveView::Settings => self.render_settings(ctx, ui),
                });
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

impl KestrelApp {
    fn render_spotlight_ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let dark = self.settings.dark_mode;
        let accent = Color32::from_rgb(56, 189, 248);
        let text_color = ui.visuals().strong_text_color();
        let weak_color = ui.visuals().weak_text_color();
        let card_bg = if dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 12)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 10)
        };
        let card_border = if dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 20)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 22)
        };

        ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);

        // ---- search bar --------------------------------------------------
        let row_w = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(row_w, SEARCH_H),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(4.0);
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::splat(ICON_SZ), egui::Sense::hover());
                let center = icon_rect.center() - Vec2::new(1.0, 1.0);
                let painter = ui.painter();
                painter.circle_stroke(center, 7.2, Stroke::new(2.2_f32, accent));
                painter.line_segment(
                    [center + Vec2::new(5.4, 5.4), center + Vec2::new(10.6, 10.6)],
                    Stroke::new(2.6_f32, accent),
                );
                ui.add_space(ICON_GAP);

                let input = egui::TextEdit::singleline(&mut self.query)
                    .frame(false)
                    .hint_text(if self.actions_only {
                        "Search actions & quick keys…"
                    } else {
                        "Search apps, settings, emoji…"
                    })
                    .font(FontId::proportional(19.0))
                    .desired_width((ui.available_width() - 10.0).max(60.0))
                    .margin(egui::Margin::symmetric(0.0, 8.0));
                let resp = ui.add(input);
                if self.focus_search || ctx.memory(|m| m.focused().is_none()) {
                    resp.request_focus();
                }
                if resp.changed() {
                    self.selected = 0;
                    self.trigger_async_lookup();
                }
            },
        );

        // ---- keyboard ----------------------------------------------------
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.query.is_empty() {
                self.dismiss_spotlight(ctx);
                return;
            }
            self.query.clear();
            self.active_lookup = None;
            self.last_lookup_query.clear();
        }

        let has_query = !self.query.trim().is_empty();
        if !has_query {
            self.resize_spotlight(ctx, SEARCH_H);
            return;
        }

        ui.add_space(2.0);
        let sep_y = ui.cursor().min.y;
        let sep_rect = egui::Rect::from_min_max(
            Pos2::new(ui.max_rect().left(), sep_y),
            Pos2::new(ui.max_rect().right(), sep_y + 1.0),
        );
        ui.painter().rect_filled(sep_rect, 0.0, card_border);
        ui.add_space(7.0);

        let clean = self.query.trim().trim_start_matches(['>', '@', '/']).trim();
        let mut extra_card_h = 0.0_f32;

        // ---- instant answers ---------------------------------------------
        if let Some(math_res) = evaluate_math(clean) {
            extra_card_h += 52.0;
            Self::section_label(ui, "Calculator", weak_color);
            card_frame(card_bg, card_border).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("=")
                            .monospace()
                            .strong()
                            .color(accent)
                            .size(16.0),
                    );
                    ui.label(RichText::new(format!("{} =", math_res.expression)).weak());
                    ui.label(
                        RichText::new(&math_res.formatted)
                            .strong()
                            .monospace()
                            .size(18.0),
                    );
                    if math_res.value >= 0.0
                        && math_res.value.fract() == 0.0
                        && math_res.value <= u32::MAX as f64
                    {
                        ui.label(
                            RichText::new(format!("0x{:X}", math_res.value as u32))
                                .weak()
                                .monospace()
                                .size(12.0),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Copy").clicked() {
                            clipboard::copy_text(&math_res.formatted);
                            self.toast = Some(format!("Copied {}", math_res.formatted));
                        }
                    });
                });
            });
            ui.add_space(4.0);
        } else if let Some(unit) = parse_unit_conversion(clean) {
            extra_card_h += 52.0;
            Self::section_label(ui, "Converter", weak_color);
            card_frame(card_bg, card_border).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("=")
                            .monospace()
                            .strong()
                            .color(accent)
                            .size(16.0),
                    );
                    ui.label(
                        RichText::new(format!("{} {} -> {} =", unit.amount, unit.from, unit.to))
                            .weak(),
                    );
                    ui.label(
                        RichText::new(&unit.formatted)
                            .strong()
                            .monospace()
                            .size(18.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Copy").clicked() {
                            clipboard::copy_text(&unit.formatted);
                            self.toast = Some(format!("Copied {}", unit.formatted));
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }

        if let Some(lookup) = &self.active_lookup {
            extra_card_h += 68.0;
            Self::section_label(ui, "Answer", weak_color);
            card_frame(card_bg, card_border).show(ui, |ui| match lookup {
                LookupResult::Currency {
                    amount,
                    from,
                    to,
                    converted,
                    rate,
                } => {
                    ui.label(
                        RichText::new(format!("{:.2} {} = {:.2} {}", amount, from, converted, to))
                            .strong()
                            .size(16.0),
                    );
                    ui.label(
                        RichText::new(format!("1 {} = {:.4} {}", from, rate, to))
                            .weak()
                            .size(11.5),
                    );
                }
                LookupResult::Weather {
                    city,
                    country,
                    temp_c,
                    feels_c,
                    humidity,
                    wind_kmh,
                    description,
                } => {
                    let display_temp = if self.settings.temperature_unit == "F" {
                        format!("{:.1}°F", temp_c * 9.0 / 5.0 + 32.0)
                    } else {
                        format!("{:.1}°C", temp_c)
                    };
                    let display_feels = if self.settings.temperature_unit == "F" {
                        format!("{:.1}°F", feels_c * 9.0 / 5.0 + 32.0)
                    } else {
                        format!("{:.1}°C", feels_c)
                    };
                    ui.label(
                        RichText::new(format!(
                            "{}, {} — {} ({})",
                            city, country, display_temp, description
                        ))
                        .strong()
                        .size(15.5),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Feels like {} · Humidity {}% · Wind {:.0} km/h",
                            display_feels, humidity, wind_kmh
                        ))
                        .weak()
                        .size(11.5),
                    );
                }
                LookupResult::Dictionary {
                    word,
                    phonetic,
                    part_of_speech,
                    definition,
                    example,
                } => {
                    ui.label(
                        RichText::new(format!("{}  {}  [{}]", word, phonetic, part_of_speech))
                            .strong()
                            .size(15.5),
                    );
                    ui.label(RichText::new(definition).size(12.5));
                    if !example.is_empty() {
                        ui.label(
                            RichText::new(format!("\"{}\"", example))
                                .italics()
                                .weak()
                                .size(11.5),
                        );
                    }
                }
                LookupResult::Timezone {
                    city,
                    tz_name,
                    local_time,
                    date_str,
                    offset_str,
                } => {
                    ui.label(
                        RichText::new(format!("{} — {} ({})", city, local_time, offset_str))
                            .strong()
                            .size(15.5),
                    );
                    ui.label(
                        RichText::new(format!("{} · {}", tz_name, date_str))
                            .weak()
                            .size(11.5),
                    );
                }
                LookupResult::Flight {
                    code,
                    airline,
                    origin,
                    destination,
                    aircraft,
                    status,
                    departure_utc,
                    arrival_utc,
                } => {
                    ui.label(
                        RichText::new(format!(
                            "{} ({}) · {} → {} · {}",
                            code, airline, origin, destination, status
                        ))
                        .strong()
                        .size(15.5),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{} · Dep {} · Arr {}",
                            aircraft, departure_utc, arrival_utc
                        ))
                        .weak()
                        .size(11.5),
                    );
                }
                LookupResult::Error(msg) => {
                    ui.label(
                        RichText::new(msg)
                            .color(Color32::from_rgb(244, 63, 94))
                            .size(12.5),
                    );
                }
            });
            ui.add_space(4.0);
        }

        // ---- grouped results ---------------------------------------------
        let sections = self.build_results();
        let total_rows: usize = sections.iter().map(|s| s.rows.len()).sum();
        let ctrl_held = ctx.input(|i| i.modifiers.ctrl);
        let shift_held = ctx.input(|i| i.modifiers.shift);
        let new_window_mod = ctrl_held || shift_held;

        if total_rows > 0 {
            self.selected = self.selected.min(total_rows - 1);
            if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
                self.selected = (self.selected + 1) % total_rows;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
                self.selected = (self.selected + total_rows - 1) % total_rows;
            }
            if ctx.input(|i| i.key_pressed(Key::Enter)) {
                if let Some(target) = sections
                    .iter()
                    .flat_map(|s| s.rows.iter())
                    .nth(self.selected)
                    .cloned()
                {
                    self.activate_row(ctx, &target, new_window_mod);
                    return;
                }
            }
        }

        let shown_rows = total_rows.min(7);
        let list_h = if total_rows > 0 {
            shown_rows as f32 * ROW_H + sections.len() as f32 * SECTION_H
        } else {
            0.0
        };
        let footer_h = if total_rows > 0 { 28.0 } else { 0.0 };
        self.resize_spotlight(ctx, SEARCH_H + 10.0 + extra_card_h + list_h + footer_h);

        if total_rows == 0 && extra_card_h == 0.0 {
            ui.add_space(6.0);
            ui.label(RichText::new("No matching results").weak().size(13.0));
            return;
        }

        if total_rows > 0 {
            let max_h = 7.0 * ROW_H + sections.len() as f32 * SECTION_H;
            let mut clicked: Option<(usize, ResultRow, bool)> = None;
            egui::ScrollArea::vertical()
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut flat = 0usize;
                    for section in &sections {
                        Self::section_label(ui, section.label, weak_color);
                        for row in &section.rows {
                            let is_selected = flat == self.selected;
                            let response = self.draw_result_row(
                                ctx,
                                ui,
                                row,
                                is_selected,
                                text_color,
                                weak_color,
                                accent,
                            );
                            if response.clicked() {
                                clicked = Some((flat, row.clone(), new_window_mod));
                            } else if response.secondary_clicked() || response.middle_clicked() {
                                // Right-click / middle-click opens a new window.
                                clicked = Some((flat, row.clone(), true));
                            }
                            flat += 1;
                        }
                    }
                });

            if let Some((idx, row, force_new_window)) = clicked {
                self.selected = idx;
                self.activate_row(ctx, &row, force_new_window);
                return;
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(ICON_SZ + ICON_GAP + 4.0);
                ui.label(
                    RichText::new(
                        "Enter Open · Ctrl/Shift+Enter or Ctrl+Click New Window · Esc Close",
                    )
                    .weak()
                    .size(10.5),
                );
            });
        }
    }

    fn section_label(ui: &mut egui::Ui, label: &str, color: Color32) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(ICON_SZ + ICON_GAP + 4.0);
            ui.label(
                RichText::new(label.to_uppercase())
                    .font(FontId::monospace(9.5))
                    .color(color),
            );
        });
        ui.add_space(1.0);
    }

    fn resize_spotlight(&mut self, ctx: &egui::Context, content_h: f32) {
        let height = (SPOT_OUTER * 2.0 + content_h).clamp(84.0, 640.0);
        if (self.last_spotlight_height - height).abs() > 2.0 {
            self.last_spotlight_height = height;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(SPOT_W, height)));
        }
    }

    fn draw_result_row(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        row: &ResultRow,
        selected: bool,
        text_color: Color32,
        weak_color: Color32,
        accent: Color32,
    ) -> egui::Response {
        let full_w = ui.available_width();
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(full_w, ROW_H), egui::Sense::click());
        let hovered = response.hovered();

        let dark = self.settings.dark_mode;
        let row_bg = if selected {
            Color32::from_rgba_unmultiplied(56, 189, 248, if dark { 46 } else { 34 })
        } else if hovered {
            Color32::from_rgba_unmultiplied(148, 163, 184, if dark { 30 } else { 20 })
        } else {
            Color32::TRANSPARENT
        };
        let inner = rect.shrink2(Vec2::new(2.0, 2.0));
        let painter = ui.painter();
        if row_bg != Color32::TRANSPARENT {
            painter.rect_filled(inner, Rounding::same(9.0), row_bg);
        }
        if selected {
            let bar = egui::Rect::from_min_size(
                Pos2::new(inner.left() + 2.0, inner.center().y - 9.0),
                Vec2::new(2.5, 18.0),
            );
            painter.rect_filled(bar, Rounding::same(2.0), accent);
        }

        let icon_rect = egui::Rect::from_center_size(
            Pos2::new(inner.left() + 2.0 + ICON_SZ * 0.5, inner.center().y),
            Vec2::splat(ICON_SZ),
        );

        let (title, subtitle, tag, tag_color, image, tag_font) = match row {
            ResultRow::QuickKey {
                label,
                trigger,
                command,
            } => (
                label.clone(),
                format!("{} · {}", trigger, command),
                "⌘".to_string(),
                Color32::from_rgb(168, 85, 247),
                None,
                FontId::proportional(15.0),
            ),
            ResultRow::App(app) => {
                let texture = self.icons.app_icon(ctx, app);
                let (_, color) = badge_for_app(&app.id);
                (
                    app.name.clone(),
                    if app.generic_name.is_empty() {
                        app.exec.clone()
                    } else {
                        app.generic_name.clone()
                    },
                    app.name
                        .chars()
                        .next()
                        .unwrap_or('K')
                        .to_uppercase()
                        .to_string(),
                    color,
                    texture,
                    FontId::proportional(13.0),
                )
            }
            ResultRow::Emoji(em) => {
                let texture = self.icons.emoji_icon(ctx, em.glyph);
                (
                    em.name.to_string(),
                    format!("Copy emoji · {}", em.keywords),
                    em.glyph.to_string(),
                    Color32::from_rgb(30, 41, 59),
                    texture,
                    FontId::proportional(16.0),
                )
            }
            ResultRow::File(f) => {
                let (tag, color, font) = if f.is_dir {
                    (
                        "▸".to_string(),
                        Color32::from_rgb(245, 158, 11),
                        FontId::proportional(16.0),
                    )
                } else {
                    (
                        "▤".to_string(),
                        Color32::from_rgb(56, 189, 248),
                        FontId::proportional(14.0),
                    )
                };
                let sub = if f.is_dir {
                    f.path.clone()
                } else {
                    format!("{} · {}", f.path, format_size(f.size_bytes))
                };
                (f.name.clone(), sub, tag, color, None, font)
            }
            ResultRow::Setting {
                id,
                title,
                subtitle,
                ..
            } => {
                let (_, color) = badge_for_setting(id);
                (
                    title.clone(),
                    subtitle.clone(),
                    "⚙".to_string(),
                    color,
                    None,
                    FontId::proportional(15.0),
                )
            }
            ResultRow::Action {
                id,
                title,
                subtitle,
                ..
            } => {
                let (_, color) = badge_for_action(id);
                (
                    title.clone(),
                    subtitle.clone(),
                    "▶".to_string(),
                    color,
                    None,
                    FontId::proportional(13.0),
                )
            }
            ResultRow::Web {
                title, subtitle, ..
            } => (
                title.clone(),
                subtitle.clone(),
                "WEB".to_string(),
                Color32::from_rgb(234, 88, 12),
                None,
                FontId::proportional(11.0),
            ),
            ResultRow::Clip(c) => (
                c.content.clone(),
                format!("Clipboard · {}", c.kind),
                "⧉".to_string(),
                Color32::from_rgb(100, 116, 139),
                None,
                FontId::proportional(14.0),
            ),
        };

        if let Some(texture) = image {
            let draw_rect = icon_rect.shrink(1.5);
            painter.image(
                texture.id(),
                draw_rect,
                egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(icon_rect, Rounding::same(8.0), tag_color);
            painter.text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                &tag,
                tag_font,
                Color32::WHITE,
            );
        }

        let text_x = icon_rect.right() + ICON_GAP;
        let max_w = (inner.right() - text_x - 6.0).max(24.0);
        let title = ellipsize(&title, (max_w / 7.0) as usize);
        let subtitle = ellipsize(&subtitle, (max_w / 5.7) as usize);
        let painter = painter.with_clip_rect(inner);
        painter.text(
            Pos2::new(text_x, inner.center().y - 8.0),
            egui::Align2::LEFT_CENTER,
            title,
            FontId::proportional(13.5),
            text_color,
        );
        painter.text(
            Pos2::new(text_x, inner.center().y + 8.5),
            egui::Align2::LEFT_CENTER,
            subtitle,
            FontId::proportional(10.8),
            weak_color,
        );

        response
    }

    fn render_clipboard(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Clipboard History").strong().size(16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Settings").clicked() {
                    self.show_main_window(ctx, ActiveView::Settings);
                }
            });
        });
        ui.separator();
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.clipboard_filter)
                    .hint_text("Search clipboard history...")
                    .desired_width(480.0),
            );
            if ui.button("Clear Unpinned").clicked() {
                if let Ok(mut guard) = self.clipboard.lock() {
                    guard.retain(|x| x.pinned);
                    clipboard::save_history(&guard);
                }
                self.toast = Some("Cleared unpinned entries".into());
            }
        });
        ui.add_space(8.0);

        let q = self.clipboard_filter.trim().to_lowercase();
        let snapshot: Vec<ClipboardEntry> =
            self.clipboard.lock().map(|g| g.clone()).unwrap_or_default();

        egui::ScrollArea::vertical()
            .max_height(430.0)
            .show(ui, |ui| {
                for item in snapshot
                    .iter()
                    .filter(|c| q.is_empty() || c.content.to_lowercase().contains(&q))
                {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&item.content).monospace().size(13.0));
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        item.kind,
                                        if item.pinned { "Pinned" } else { "Recent" }
                                    ))
                                    .weak()
                                    .size(11.0),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Copy").clicked() {
                                        clipboard::copy_text(&item.content);
                                        self.toast = Some("Copied entry".into());
                                    }
                                    if ui
                                        .button(if item.pinned { "Unpin" } else { "Pin" })
                                        .clicked()
                                    {
                                        if let Ok(mut g) = self.clipboard.lock() {
                                            if let Some(found) =
                                                g.iter_mut().find(|x| x.id == item.id)
                                            {
                                                found.pinned = !found.pinned;
                                            }
                                            clipboard::save_history(&g);
                                        }
                                    }
                                },
                            );
                        });
                    });
                }
            });
    }

    fn render_settings(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        // Simple clean Settings header — NO Spotlight search UI inside Settings
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Kestrel Settings")
                    .strong()
                    .size(18.0)
                    .color(Color32::from_rgb(56, 189, 248)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let quit_btn = egui::Button::new(
                    RichText::new("Quit").color(Color32::from_rgb(248, 113, 113)),
                );
                if ui.add(quit_btn).clicked() {
                    self.allow_exit = true;
                    crate::close_spotlight_window();
                    let _ = std::fs::remove_file("/tmp/kestrel-spotlight.sock");
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }

                let search_btn =
                    egui::Button::new(RichText::new("Open Search Bar").color(Color32::WHITE))
                        .fill(Color32::from_rgb(14, 165, 233));
                if ui.add(search_btn).clicked() {
                    crate::show_spotlight_window(false);
                }

                if let Some(msg) = &self.toast {
                    ui.label(
                        RichText::new(msg)
                            .color(Color32::from_rgb(56, 189, 248))
                            .size(12.0),
                    );
                }
            });
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .max_height(480.0)
            .show(ui, |ui| {
                // 1. Window & Tray Behavior
                ui.group(|ui| {
                    ui.label(RichText::new("Window & Tray").strong().size(14.5));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("When closing window:");
                        if ui
                            .selectable_label(self.settings.close_to_tray, "Keep Tray Icon Active")
                            .clicked()
                        {
                            self.settings.close_to_tray = true;
                            save_settings(&self.settings);
                        }
                        if ui
                            .selectable_label(!self.settings.close_to_tray, "Quit Kestrel")
                            .clicked()
                        {
                            self.settings.close_to_tray = false;
                            save_settings(&self.settings);
                        }
                    });
                    if ui
                        .checkbox(&mut self.settings.dark_mode, "Dark Mode")
                        .changed()
                    {
                        save_settings(&self.settings);
                        self.apply_theme(ctx);
                    }
                });

                ui.add_space(10.0);

                // 2. Global Shortcuts (Replace / Add easily)
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Global Shortcuts").strong().size(14.5));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("+ Add Shortcut").clicked() {
                                    self.shortcut_draft = Some(ShortcutDraft::from_combo(
                                        ShortcutTarget::NewQuickKey,
                                        "Ctrl+Alt+K",
                                    ));
                                }
                            },
                        );
                    });
                    ui.add_space(4.0);

                    let slots = [
                        (
                            "Spotlight Search Bar",
                            ShortcutTarget::Spotlight,
                            self.settings.shortcuts.spotlight.clone(),
                        ),
                        (
                            "Clipboard History",
                            ShortcutTarget::Clipboard,
                            self.settings.shortcuts.clipboard.clone(),
                        ),
                        (
                            "Actions",
                            ShortcutTarget::Actions,
                            self.settings.shortcuts.actions.clone(),
                        ),
                        (
                            "Settings Window",
                            ShortcutTarget::Settings,
                            self.settings.shortcuts.settings.clone(),
                        ),
                    ];

                    for (label, target, current) in slots {
                        ui.horizontal(|ui| {
                            ui.label(label);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Replace").clicked() {
                                        self.shortcut_draft =
                                            Some(ShortcutDraft::from_combo(target, &current));
                                    }
                                    ui.label(
                                        RichText::new(current)
                                            .monospace()
                                            .strong()
                                            .color(Color32::from_rgb(56, 189, 248)),
                                    );
                                },
                            );
                        });
                    }

                    // Inline Replace / Add Shortcut Editor
                    if self.shortcut_draft.is_some() {
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        let mut should_save = false;
                        let mut should_cancel = false;

                        if let Some(draft) = self.shortcut_draft.as_mut() {
                            let heading = match draft.target {
                                ShortcutTarget::Spotlight => "Replace Spotlight Shortcut",
                                ShortcutTarget::Clipboard => "Replace Clipboard Shortcut",
                                ShortcutTarget::Actions => "Replace Actions Shortcut",
                                ShortcutTarget::Settings => "Replace Settings Shortcut",
                                ShortcutTarget::NewQuickKey => "Add New Quick Shortcut",
                            };
                            ui.label(RichText::new(heading).strong().size(13.0));

                            if draft.target == ShortcutTarget::NewQuickKey {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut draft.qk_trigger)
                                            .hint_text("trigger (e.g. term)")
                                            .desired_width(130.0),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut draft.qk_label)
                                            .hint_text("name")
                                            .desired_width(140.0),
                                    );
                                    ui.add(
                                        egui::TextEdit::singleline(&mut draft.qk_command)
                                            .hint_text("command (e.g. alacritty)")
                                            .desired_width(220.0),
                                    );
                                });
                            }

                            ui.horizontal(|ui| {
                                ui.checkbox(&mut draft.ctrl, "Ctrl");
                                ui.checkbox(&mut draft.super_key, "Super");
                                ui.checkbox(&mut draft.alt, "Alt");
                                ui.checkbox(&mut draft.shift, "Shift");
                                ui.add_space(8.0);
                                ui.label("Key:");
                                for k in ["Space", "K", "V", "A", "S", "T", "Enter"] {
                                    if ui.selectable_label(draft.key_name == k, k).clicked() {
                                        draft.key_name = k.to_string();
                                    }
                                }
                            });

                            ui.horizontal(|ui| {
                                ui.label("New shortcut:");
                                ui.label(
                                    RichText::new(draft.to_combo())
                                        .monospace()
                                        .strong()
                                        .color(Color32::from_rgb(56, 189, 248)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Cancel").clicked() {
                                            should_cancel = true;
                                        }
                                        if draft.target == ShortcutTarget::Spotlight
                                            && ui.button("Reset Default").clicked()
                                        {
                                            draft.ctrl = true;
                                            draft.super_key = true;
                                            draft.alt = false;
                                            draft.shift = false;
                                            draft.key_name = "Space".to_string();
                                        }
                                        let save_lbl = if draft.target == ShortcutTarget::NewQuickKey
                                        {
                                            "Add Shortcut"
                                        } else {
                                            "Replace & Apply"
                                        };
                                        let btn = egui::Button::new(
                                            RichText::new(save_lbl).color(Color32::WHITE),
                                        )
                                        .fill(Color32::from_rgb(14, 165, 233));
                                        if ui.add(btn).clicked() {
                                            should_save = true;
                                        }
                                    },
                                );
                            });
                        }

                        if should_cancel {
                            self.shortcut_draft = None;
                        } else if should_save {
                            self.save_shortcut_draft();
                        }
                    }
                });

                ui.add_space(10.0);

                // 3. Search Sources & Quick Keys
                ui.group(|ui| {
                    ui.label(RichText::new("Search & Desktop").strong().size(14.5));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut self.settings.index_apps, "Apps")
                            .changed()
                            || ui
                                .checkbox(&mut self.settings.index_files, "Files")
                                .changed()
                            || ui
                                .checkbox(&mut self.settings.index_emojis, "Emojis")
                                .changed()
                        {
                            save_settings(&self.settings);
                        }
                        ui.add_space(12.0);
                        ui.label("Desktop:");
                        for de in ["KDE", "GNOME", "Hyprland", "XFCE"] {
                            if ui
                                .selectable_label(self.settings.desktop_environment == de, de)
                                .clicked()
                            {
                                self.settings.desktop_environment = de.to_string();
                                save_settings(&self.settings);
                                if de == "GNOME" {
                                    self.gnome_helper = gnome::status();
                                }
                                let sync_msg = sync_desktop_shortcuts(&self.settings);
                                if let Some(m) = sync_msg {
                                    self.toast = Some(m);
                                }
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut self.settings.web_search, "Web search result")
                            .changed()
                        {
                            save_settings(&self.settings);
                        }
                        ui.add_space(10.0);
                        ui.label("Search URL:");
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.settings.web_search_url)
                                .desired_width(330.0),
                        );
                        let apply = ui.button("Apply").clicked();
                        if response.lost_focus() || apply {
                            save_settings(&self.settings);
                        }
                    });
                    ui.label(
                        RichText::new(
                            "Shown as the last result. Use %s for the query, e.g. https://www.google.com/search?q=%s",
                        )
                        .weak()
                        .size(10.5),
                    );

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Quick Keys").strong().size(12.5));
                    });

                    if !self.settings.quick_keys.is_empty() {
                        ui.add_space(6.0);
                        let mut remove_idx = None;
                        for (idx, qk) in self.settings.quick_keys.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&qk.trigger)
                                        .monospace()
                                        .color(Color32::from_rgb(56, 189, 248)),
                                );
                                ui.label(&qk.label);
                                ui.label(RichText::new(&qk.command).monospace().weak());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Remove").clicked() {
                                            remove_idx = Some(idx);
                                        }
                                    },
                                );
                            });
                        }
                        if let Some(i) = remove_idx {
                            self.settings.quick_keys.remove(i);
                            save_settings(&self.settings);
                        }
                    }
                });

                if self.settings.desktop_environment == "GNOME" {
                    ui.add_space(10.0);
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(gnome::helper_name()).strong().size(14.5),
                            );
                            let color = match self.gnome_helper {
                                HelperStatus::InstalledEnabled => {
                                    Color32::from_rgb(16, 185, 129)
                                }
                                HelperStatus::InstalledDisabled
                                | HelperStatus::InstalledPending => {
                                    Color32::from_rgb(245, 158, 11)
                                }
                                _ => Color32::from_rgb(148, 163, 184),
                            };
                            ui.label(
                                RichText::new(self.gnome_helper.label())
                                    .color(color)
                                    .size(11.5),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Install / Repair").clicked() {
                                        let (status, wrote) = gnome::ensure_helper();
                                        self.gnome_helper = status;
                                        self.toast = Some(if wrote {
                                            "GNOME focus helper installed — log out and back in once".into()
                                        } else if status.is_enabled() {
                                            "GNOME focus helper is ready".into()
                                        } else {
                                            "GNOME focus helper installed — log out and back in once".into()
                                        });
                                    }
                                },
                            );
                        });
                        ui.label(
                            RichText::new(
                                "Required on GNOME Wayland so Enter can focus an already-open app instead of launching a duplicate. After installing, log out and back in once.",
                            )
                            .weak()
                            .size(10.5),
                        );
                        if ui
                            .checkbox(
                                &mut self.settings.gnome_helper,
                                "Install / enable automatically on startup",
                            )
                            .changed()
                        {
                            save_settings(&self.settings);
                            if self.settings.gnome_helper {
                                let (status, _) = gnome::ensure_helper();
                                self.gnome_helper = status;
                            }
                        }
                    });
                }
            });
    }
}
