//! Lazy loaders for real application icons and color emoji.
//!
//! Icons are resolved from the freedesktop icon theme directories and cached
//! as egui textures. Color emoji are rasterized straight out of the system's
//! CBDT bitmap font (Noto Color Emoji), because egui's text renderer only
//! supports monochrome glyphs.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use walkdir::WalkDir;

const ICON_PX: u32 = 72;
const EMOJI_PX: u32 = 72;

pub struct IconStore {
    /// Lowercase icon name (without extension) -> best matching file.
    index: HashMap<String, (u32, PathBuf)>,
    index_rx: Receiver<HashMap<String, (u32, PathBuf)>>,
    index_ready: bool,
    app_textures: HashMap<String, Option<TextureHandle>>,
    emoji_textures: HashMap<String, Option<TextureHandle>>,
    emoji_font: Option<Vec<u8>>,
}

impl IconStore {
    pub fn new() -> Self {
        let (tx, index_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(build_icon_index());
        });
        Self {
            index: HashMap::new(),
            index_rx,
            index_ready: false,
            app_textures: HashMap::new(),
            emoji_textures: HashMap::new(),
            emoji_font: None,
        }
    }

    pub fn empty() -> Self {
        let (_tx, index_rx) = mpsc::channel();
        Self {
            index: HashMap::new(),
            index_rx,
            index_ready: false,
            app_textures: HashMap::new(),
            emoji_textures: HashMap::new(),
            emoji_font: None,
        }
    }

    /// Texture for a `.desktop` application. Uses its `Icon=` value first, then
    /// the desktop id / name as a fallback.
    pub fn app_icon(&mut self, ctx: &egui::Context, app: &crate::scanner::LinuxApp) -> Option<TextureHandle> {
        if !self.index_ready {
            if let Ok(index) = self.index_rx.try_recv() {
                self.index = index;
                self.index_ready = true;
            } else {
                return None;
            }
        }
        let key = if app.icon.is_empty() {
            format!("id:{}", app.id)
        } else {
            format!("icon:{}", app.icon)
        };
        if let Some(hit) = self.app_textures.get(&key) {
            return hit.clone();
        }

        let mut candidates: Vec<String> = Vec::new();
        if !app.icon.is_empty() {
            candidates.push(app.icon.clone());
        }
        candidates.push(app.id.clone());
        candidates.push(app.name.to_lowercase().replace(' ', "-"));
        candidates.push(app.name.to_lowercase().replace(' ', ""));

        let mut tex = None;
        for name in candidates {
            let Some(path) = self.resolve(&name) else {
                continue;
            };
            if let Some(image) = decode_icon(&path, ICON_PX) {
                tex = Some(ctx.load_texture(
                    format!("kestrel-icon:{}", path.display()),
                    image,
                    TextureOptions::LINEAR,
                ));
                break;
            }
        }

        self.app_textures.insert(key, tex.clone());
        tex
    }

    /// Color texture for an emoji glyph, rendered from the system color emoji
    /// font. Returns `None` when the font is unavailable (callers fall back to
    /// drawing the glyph with the regular font).
    pub fn emoji_icon(&mut self, ctx: &egui::Context, glyph: &str) -> Option<TextureHandle> {
        if let Some(hit) = self.emoji_textures.get(glyph) {
            return hit.clone();
        }

        let tex = self
            .make_emoji_texture(ctx, glyph)
            .map(|image| {
                ctx.load_texture(
                    format!("kestrel-emoji:{}", glyph),
                    image,
                    TextureOptions::LINEAR,
                )
            });
        self.emoji_textures.insert(glyph.to_string(), tex.clone());
        tex
    }

    fn make_emoji_texture(&mut self, _ctx: &egui::Context, glyph: &str) -> Option<ColorImage> {
        if self.emoji_font.is_none() {
            self.emoji_font = load_emoji_font();
        }
        let data = self.emoji_font.as_ref()?;
        let face = ttf_parser::Face::parse(data, 0).ok()?;
        let first = glyph.chars().next()?;
        let gid = face.glyph_index(first)?;
        let raster = face.glyph_raster_image(gid, EMOJI_PX as u16)?;
        if raster.format != ttf_parser::RasterImageFormat::PNG {
            return None;
        }
        let decoded = image::load_from_memory(raster.data).ok()?;
        let rgba = decoded.thumbnail(EMOJI_PX, EMOJI_PX).to_rgba8();
        Some(ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        ))
    }

    fn resolve(&self, name: &str) -> Option<PathBuf> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return None;
        }
        let direct = Path::new(trimmed);
        if direct.is_absolute() && direct.exists() {
            return Some(direct.to_path_buf());
        }
        let stem = direct
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(trimmed)
            .to_ascii_lowercase();
        self.index.get(&stem).map(|(_, p)| p.clone())
    }
}

fn build_icon_index() -> HashMap<String, (u32, PathBuf)> {
    let mut index: HashMap<String, (u32, PathBuf)> = HashMap::new();
    // The freedesktop icon theme layout only exists on Linux. Other platforms
    // fall back to the colored letter badges in the UI.
    if !cfg!(target_os = "linux") {
        return index;
    }
    let roots = icon_roots();
    let root_count = roots.len() as u32;
    for (root_index, root) in roots.into_iter().enumerate() {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(&root)
            .max_depth(5)
            .follow_links(true)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let ext = ext.to_ascii_lowercase();
            if !matches!(ext.as_str(), "png" | "svg" | "jpg" | "jpeg" | "webp") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let stem = stem.to_ascii_lowercase();
            if stem.is_empty() {
                continue;
            }
            let score = (root_count - root_index as u32) * 10_000 + icon_score(path, &ext);
            let mut insert = |key: &str| {
                let slot = index.entry(key.to_string()).or_insert((0, path.to_path_buf()));
                if score > slot.0 {
                    *slot = (score, path.to_path_buf());
                }
            };
            insert(&stem);
            if let Some(base) = stem.strip_suffix("-symbolic") {
                insert(base);
            }
        }
    }
    index
}

fn icon_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut bases = Vec::new();
    if let Some(home) = dirs::home_dir() {
        bases.push(home.join(".local/share/icons"));
        bases.push(home.join(".icons"));
    }
    bases.push(PathBuf::from("/usr/local/share/icons"));
    bases.push(PathBuf::from("/usr/share/icons"));
    bases.push(PathBuf::from("/var/lib/flatpak/exports/share/icons"));
    if let Some(home) = dirs::home_dir() {
        bases.push(home.join(".local/share/flatpak/exports/share/icons"));
    }

    if let Some(theme) = active_icon_theme() {
        roots.extend(bases.iter().map(|base| base.join(&theme)));
    }
    // Freedesktop themes inherit from hicolor; keep it ahead of unrelated
    // installed themes. The broad roots also cover inherited icon themes
    // whose theme directory is named in an index.theme file.
    roots.extend(bases.iter().map(|base| base.join("hicolor")));
    roots.extend(bases);
    roots.push(PathBuf::from("/usr/share/pixmaps"));
    roots
}

fn active_icon_theme() -> Option<String> {
    if let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .output()
    {
        if output.status.success() {
            let value = String::from_utf8_lossy(&output.stdout);
            let theme = value.trim().trim_matches(['\'', '"']).trim();
            if !theme.is_empty() {
                return Some(theme.to_string());
            }
        }
    }
    let settings = dirs::config_dir()?.join("gtk-3.0/settings.ini");
    let text = std::fs::read_to_string(settings).ok()?;
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("gtk-icon-theme-name=")
            .map(|name| name.trim().trim_matches(['\'', '"']).to_string())
            .filter(|name| !name.is_empty())
    })
}

fn icon_score(path: &Path, ext: &str) -> u32 {
    let file = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let symbolic = file.contains("symbolic");
    if ext == "svg" {
        return if symbolic { 50 } else { 5000 };
    }
    let mut size = 0;
    for part in path.components() {
        if let Some(s) = part.as_os_str().to_str() {
            if let Some((w, _)) = s.split_once('x') {
                if let Ok(v) = w.parse::<u32>() {
                    size = size.max(v);
                }
            }
        }
    }
    if symbolic {
        40 + size
    } else {
        1000 + size
    }
}

fn decode_icon(path: &Path, px: u32) -> Option<ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("svg"))
        .unwrap_or(false);
    let image = if is_svg {
        render_svg(&bytes, px)
    } else {
        let img = image::load_from_memory(&bytes).ok()?;
        let rgba = img.thumbnail(px, px).to_rgba8();
        Some(ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        ))
    };
    image
}

fn render_svg(bytes: &[u8], px: u32) -> Option<ColorImage> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(
        bytes,
        &opt,
        &resvg::usvg::Resolvers::default(),
    )
    .ok()?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let scale = px as f32 / w.max(h);
    let dx = (px as f32 - w * scale) * 0.5;
    let dy = (px as f32 - h * scale) * 0.5;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale)
        .post_translate(dx, dy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(ColorImage::from_rgba_premultiplied(
        [px as usize, px as usize],
        pixmap.data(),
    ))
}

fn load_emoji_font() -> Option<Vec<u8>> {
    let mut candidates = vec![
        PathBuf::from("/usr/share/fonts/noto/NotoColorEmoji.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"),
        PathBuf::from("/usr/share/fonts/noto-emoji/NotoColorEmoji.ttf"),
    ];
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local/share/fonts/NotoColorEmoji.ttf"));
        candidates.push(home.join(".fonts/NotoColorEmoji.ttf"));
    }
    if let Ok(out) = Command::new("fc-match")
        .args(["-f", "%{file}", "emoji"])
        .output()
    {
        if out.status.success() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !path.is_empty() {
                candidates.push(PathBuf::from(path));
            }
        }
    }
    for path in candidates {
        if let Ok(data) = std::fs::read(&path) {
            if !data.is_empty() {
                return Some(data);
            }
        }
    }
    None
}
