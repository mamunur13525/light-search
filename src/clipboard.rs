use arboard::Clipboard;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: String,
    pub content: String,
    pub kind: String,
    pub pinned: bool,
    pub timestamp: i64,
}

pub type SharedClipboard = Arc<Mutex<Vec<ClipboardEntry>>>;

fn store_path() -> PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join("kestrel");
    let _ = fs::create_dir_all(&dir);
    dir.join("clipboard.json")
}

fn classify(text: &str) -> String {
    let t = text.trim();
    if t.starts_with("http://") || t.starts_with("https://") {
        "url".into()
    } else if t.starts_with('#') && (t.len() == 4 || t.len() == 7) {
        "color".into()
    } else if t.contains('\n') || t.contains("cargo ") || t.contains("sudo ") || t.contains("fn ") {
        "code".into()
    } else {
        "text".into()
    }
}

pub fn load_history() -> Vec<ClipboardEntry> {
    fs::read_to_string(store_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_history(items: &[ClipboardEntry]) {
    if let Ok(json) = serde_json::to_string_pretty(items) {
        let _ = fs::write(store_path(), json);
    }
}

pub fn start_watcher(state: SharedClipboard) {
    std::thread::spawn(move || {
        let mut last = String::new();
        loop {
            if let Ok(mut cb) = Clipboard::new() {
                if let Ok(text) = cb.get_text() {
                    if !text.trim().is_empty() && text != last {
                        last = text.clone();
                        if let Ok(mut guard) = state.lock() {
                            if let Some(pos) = guard.iter().position(|x| x.content == text) {
                                let mut item = guard.remove(pos);
                                item.timestamp = Utc::now().timestamp_millis();
                                guard.insert(0, item);
                            } else {
                                guard.insert(
                                    0,
                                    ClipboardEntry {
                                        id: format!("clip-{}", Utc::now().timestamp_micros()),
                                        kind: classify(&text),
                                        content: text,
                                        pinned: false,
                                        timestamp: Utc::now().timestamp_millis(),
                                    },
                                );
                                if guard.len() > 200 {
                                    guard.retain(|x| x.pinned);
                                }
                            }
                            save_history(&guard);
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(450));
        }
    });
}

pub fn copy_text(text: &str) {
    if let Ok(mut cb) = Clipboard::new() {
        let _ = cb.set_text(text.to_string());
    }
}
