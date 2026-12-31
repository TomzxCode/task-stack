//! Stack window UI, theming, description panel, keyboard/mouse interaction.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use eframe::egui::{self, Color32, FontFamily, FontId, Rect, RichText, Stroke};

use crate::app::AppCoordinator;
use crate::backend::{InsertPosition, StackBackend};
use crate::settings::{self, Settings, WindowGeometry};
use crate::stack::{self, Task};

const ROW_HEIGHT: f32 = 28.0;
const DEFAULT_WIDTH: f32 = 480.0;
const DEFAULT_HEIGHT: f32 = 360.0;
const GEOMETRY_SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

const FIRE_EMOJI_PNG: &[u8] = include_bytes!("../assets/emoji/fire.png");
const SLEEP_EMOJI_PNG: &[u8] = include_bytes!("../assets/emoji/sleep.png");
const NOTE_EMOJI_PNG: &[u8] = include_bytes!("../assets/emoji/note.png");
const EMOJI_SIZE: f32 = 16.0;

fn load_emoji_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
) -> Option<egui::TextureHandle> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba.into_raw());
    Some(ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR))
}

fn draw_emoji(
    painter: &egui::Painter,
    texture: egui::TextureId,
    x: f32,
    center_y: f32,
) {
    let rect = Rect::from_min_size(
        egui::pos2(x, center_y - EMOJI_SIZE / 2.0),
        egui::vec2(EMOJI_SIZE, EMOJI_SIZE),
    );
    painter.image(
        texture,
        rect,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Theme {
    bg: Color32,
    bg_frame: Color32,
    selected_bg: Color32,
    fg: Color32,
    fg_dim: Color32,
    fg_muted: Color32,
    entry_bg: Color32,
    entry_fg: Color32,
    entry_disabled_fg: Color32,
    drag_handle: Color32,
    btn_bg: Color32,
    btn_fg: Color32,
    btn_active_bg: Color32,
    link_fg: Color32,
}

fn color(hex: u32) -> Color32 {
    Color32::from_rgb(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

fn light_theme() -> Theme {
    Theme {
        bg: color(0xffffff),
        bg_frame: color(0xf0f0f0),
        selected_bg: color(0xd0e4ff),
        fg: color(0x111111),
        fg_dim: color(0x444444),
        fg_muted: color(0x888888),
        entry_bg: Color32::WHITE,
        entry_fg: color(0x111111),
        entry_disabled_fg: color(0x888888),
        drag_handle: color(0xaaaaaa),
        btn_bg: color(0x4a90e2),
        btn_fg: Color32::WHITE,
        btn_active_bg: color(0x357abd),
        link_fg: color(0x1a6ed8),
    }
}

fn dark_theme() -> Theme {
    Theme {
        bg: color(0x1e1e1e),
        bg_frame: color(0x2d2d2d),
        selected_bg: color(0x1a3a5c),
        fg: color(0xe0e0e0),
        fg_dim: color(0xb0b0b0),
        fg_muted: color(0x707070),
        entry_bg: color(0x3c3c3c),
        entry_fg: color(0xe0e0e0),
        entry_disabled_fg: color(0x707070),
        drag_handle: color(0x666666),
        btn_bg: color(0x2a6099),
        btn_fg: color(0xe0e0e0),
        btn_active_bg: color(0x1f4d7a),
        link_fg: color(0x6ea8fe),
    }
}

fn os_prefers_dark() -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
        {
            return String::from_utf8_lossy(&out.stdout).trim().eq_ignore_ascii_case("dark");
        }
        false
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Byte ranges of `http(s)://...` URLs in the description text.
fn url_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let prefix = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            0
        };
        if prefix > 0 {
            let mut end = i + prefix;
            for (offset, ch) in rest[prefix..].char_indices() {
                if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | ')' | ']') {
                    break;
                }
                end = i + prefix + offset + ch.len_utf8();
            }
            if end > i + prefix {
                spans.push((i, end));
                i = end;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        i += ch.len_utf8();
    }
    spans
}

fn layout_desc_text(
    ui: &egui::Ui,
    text: &str,
    wrap_width: f32,
    font_size: f32,
    text_color: Color32,
    link_color: Color32,
    placeholder: bool,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let base = egui::text::TextFormat {
        font_id: FontId::proportional(font_size),
        color: text_color,
        ..Default::default()
    };
    let spans = if placeholder {
        Vec::new()
    } else {
        url_spans(text)
    };
    if spans.is_empty() {
        job.append(text, 0.0, base);
    } else {
        let mut cursor = 0;
        for (start, end) in spans {
            if start > cursor {
                job.append(&text[cursor..start], 0.0, base.clone());
            }
            let link_format = egui::text::TextFormat {
                font_id: FontId::proportional(font_size),
                color: link_color,
                underline: Stroke::new(1.0, link_color),
                ..Default::default()
            };
            job.append(&text[start..end], 0.0, link_format);
            cursor = end;
        }
        if cursor < text.len() {
            job.append(&text[cursor..], 0.0, base);
        }
    }
    ui.fonts(|f| f.layout_job(job))
}

fn url_at_position(
    text: &str,
    galley: &egui::Galley,
    galley_pos: egui::Pos2,
    pos: egui::Pos2,
) -> Option<(usize, usize)> {
    let local = pos - galley_pos;
    let cursor = galley.cursor_from_pos(local);
    let byte_idx = text
        .char_indices()
        .nth(cursor.index)
        .map(|(i, _)| i)
        .unwrap_or(text.len());
    url_spans(text)
        .into_iter()
        .find(|&(start, end)| byte_idx >= start && byte_idx < end)
}

fn fuzzy_match(query: &str, text: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let q: Vec<char> = query.to_lowercase().chars().collect();
    let mut i = 0;
    for ch in text.to_lowercase().chars() {
        if ch == q[i] {
            i += 1;
            if i == q.len() {
                return true;
            }
        }
    }
    false
}

fn is_digit_key(key: egui::Key) -> Option<usize> {
    Some(match key {
        egui::Key::Num0 => 0,
        egui::Key::Num1 => 1,
        egui::Key::Num2 => 2,
        egui::Key::Num3 => 3,
        egui::Key::Num4 => 4,
        egui::Key::Num5 => 5,
        egui::Key::Num6 => 6,
        egui::Key::Num7 => 7,
        egui::Key::Num8 => 8,
        egui::Key::Num9 => 9,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubmitPosition {
    First,
    Next,
    Last,
}

pub struct StackWindow {
    coordinator: AppCoordinator,
    backend: Arc<dyn StackBackend>,
    settings: Settings,

    tasks: Vec<Task>,
    selected: BTreeSet<usize>,
    last_selected: BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
    desc_shown_for: Option<usize>,
    desc_placeholder_active: bool,
    desc_text: String,
    desc_focused_last: bool,
    editing_index: Option<usize>,
    drag_start: Option<usize>,
    drag_y0: f32,
    filter_text: String,
    visible_indices: Vec<usize>,
    entry_text: String,
    entry_focused_last: bool,
    focus_entry_requested: bool,
    focus_list_requested: bool,

    row_rects: Vec<(Rect, usize)>,
    list_rect: Rect,

    bold_font_family: Option<FontFamily>,
    fire_icon: Option<egui::TextureHandle>,
    sleep_icon: Option<egui::TextureHandle>,
    note_icon: Option<egui::TextureHandle>,
    topmost_release_at: Option<Instant>,
    show_help: bool,
    visible: bool,
    quitting: bool,
    first_frame: bool,
    theme_dark: bool,

    saved_geometry: Option<WindowGeometry>,
    pending_geometry: Option<WindowGeometry>,
    geometry_changed_at: Option<Instant>,
    initial_position_applied: bool,
}

impl StackWindow {
    pub fn new(
        settings: Settings,
        coordinator: AppCoordinator,
        backend: Arc<dyn StackBackend>,
    ) -> Self {
        let saved_geometry = settings.window;
        let tasks = backend.load();
        StackWindow {
            coordinator,
            backend,
            settings,
            tasks,
            selected: BTreeSet::new(),
            last_selected: BTreeSet::new(),
            anchor: None,
            cursor: None,
            desc_shown_for: None,
            desc_placeholder_active: false,
            desc_text: String::new(),
            desc_focused_last: false,
            editing_index: None,
            drag_start: None,
            drag_y0: 0.0,
            filter_text: String::new(),
            visible_indices: Vec::new(),
            entry_text: String::new(),
            entry_focused_last: false,
            focus_entry_requested: false,
            focus_list_requested: false,
            row_rects: Vec::new(),
            list_rect: Rect::NOTHING,
            bold_font_family: None,
            fire_icon: None,
            sleep_icon: None,
            note_icon: None,
            topmost_release_at: None,
            show_help: false,
            visible: false,
            quitting: false,
            first_frame: true,
            theme_dark: false,
            saved_geometry,
            pending_geometry: None,
            geometry_changed_at: None,
            initial_position_applied: false,
        }
    }

    pub fn init(&mut self, cc: &eframe::CreationContext<'_>) {
        self.coordinator
            .set_egui_context(cc.egui_ctx.clone());
        #[cfg(target_os = "windows")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle() {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    self.coordinator.set_hwnd(win32.hwnd.get());
                }
            }
        }
        self.install_configured_fonts(&cc.egui_ctx);
        self.apply_fonts(&cc.egui_ctx);
        self.apply_theme(&cc.egui_ctx);
    }

    fn install_configured_fonts(&mut self, ctx: &egui::Context) {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let requested = self.settings.font_family.trim();
        let lowered = requested.to_ascii_lowercase();
        let family = match lowered.as_str() {
            "" | "tkdefaultfont" | "system-ui" | "sans-serif" => fontdb::Family::SansSerif,
            "tkfixedfont" | "monospace" => fontdb::Family::Monospace,
            _ => fontdb::Family::Name(requested),
        };
        let normal_id = db
            .query(&fontdb::Query {
                families: std::slice::from_ref(&family),
                weight: fontdb::Weight::NORMAL,
                ..Default::default()
            })
            .or_else(|| {
                db.query(&fontdb::Query {
                    families: &[fontdb::Family::SansSerif],
                    weight: fontdb::Weight::NORMAL,
                    ..Default::default()
                })
            });
        let bold_id = db.query(&fontdb::Query {
            families: std::slice::from_ref(&family),
            weight: fontdb::Weight::BOLD,
            ..Default::default()
        });

        let load = |id: fontdb::ID| -> Option<egui::FontData> {
            db.with_face_data(id, |data, face_index| {
                let mut font = egui::FontData::from_owned(data.to_vec());
                font.index = face_index;
                font
            })
        };

        let mut fonts = egui::FontDefinitions::default();
        let mut changed = false;
        if let Some(id) = normal_id {
            if let Some(data) = load(id) {
                fonts
                    .font_data
                    .insert("task-stack-system".to_string(), Arc::new(data));
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "task-stack-system".to_string());
                changed = true;
            }
        }
        if let Some(id) = bold_id {
            if normal_id != Some(id) {
                if let Some(data) = load(id) {
                    fonts
                        .font_data
                        .insert("task-stack-bold".to_string(), Arc::new(data));
                    let mut fallback = fonts
                        .families
                        .get(&FontFamily::Proportional)
                        .cloned()
                        .unwrap_or_default();
                    fallback.insert(0, "task-stack-bold".to_string());
                    let bold_family = FontFamily::Name("task-stack-bold".into());
                    fonts.families.insert(bold_family.clone(), fallback);
                    self.bold_font_family = Some(bold_family);
                    changed = true;
                }
            }
        }
        if changed {
            ctx.set_fonts(fonts);
        }
    }

    fn ensure_emoji_textures(&mut self, ctx: &egui::Context) {
        if self.fire_icon.is_none() {
            self.fire_icon = load_emoji_texture(ctx, "emoji-fire", FIRE_EMOJI_PNG);
        }
        if self.sleep_icon.is_none() {
            self.sleep_icon = load_emoji_texture(ctx, "emoji-sleep", SLEEP_EMOJI_PNG);
        }
        if self.note_icon.is_none() {
            self.note_icon = load_emoji_texture(ctx, "emoji-note", NOTE_EMOJI_PNG);
        }
    }

    fn task_font(&self, size: f32, bold: bool) -> (FontId, bool) {
        if bold {
            if let Some(family) = &self.bold_font_family {
                return (FontId::new(size, family.clone()), false);
            }
            return (FontId::proportional(size), true);
        }
        (FontId::proportional(size), false)
    }

    fn apply_fonts(&self, ctx: &egui::Context) {
        let size = self.settings.font_size as f32;
        ctx.style_mut(|style| {
            use egui::{FontFamily, TextStyle};
            let proportional = FontFamily::Proportional;
            let monospace = FontFamily::Monospace;
            style.text_styles.insert(
                TextStyle::Body,
                FontId::new(size, proportional.clone()),
            );
            style.text_styles.insert(
                TextStyle::Button,
                FontId::new(size, proportional.clone()),
            );
            style.text_styles.insert(
                TextStyle::Small,
                FontId::new((size - 1.0).max(6.0), proportional.clone()),
            );
            style.text_styles.insert(
                TextStyle::Monospace,
                FontId::new(size, monospace),
            );
            style.text_styles.insert(
                TextStyle::Heading,
                FontId::new(size + 4.0, proportional),
            );
        });
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let dark = match ctx.system_theme() {
            Some(egui::Theme::Dark) => true,
            Some(egui::Theme::Light) => false,
            None => os_prefers_dark(),
        };
        if dark != self.theme_dark || self.first_frame {
            self.theme_dark = dark;
            ctx.set_visuals(if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            });
            self.apply_fonts(ctx);
        }
    }

    fn theme(&self) -> Theme {
        if self.theme_dark {
            dark_theme()
        } else {
            light_theme()
        }
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting
    }

    pub fn refresh(&mut self, tasks: Option<Vec<Task>>) {
        self.tasks = tasks.unwrap_or_else(|| self.backend.load());
        self.selected.clear();
        self.last_selected.clear();
        self.anchor = None;
        self.cursor = None;
        self.desc_shown_for = None;
        self.desc_placeholder_active = false;
        self.desc_text.clear();
        self.desc_focused_last = false;
        self.drag_start = None;
        self.cancel_edit();
        self.filter_text.clear();
        self.entry_text.clear();
        self.visible_indices = (0..self.tasks.len()).collect();
        self.row_rects.clear();
    }

    fn same_snapshot(&self, tasks: &[Task]) -> bool {
        if tasks.len() != self.tasks.len() {
            return false;
        }
        tasks.iter().zip(&self.tasks).all(|(new, old)| {
            new.text == old.text
                && new.description == old.description
                && new.backend_id() == old.backend_id()
                && new.execution_count() == old.execution_count()
                && new.started_at() == old.started_at()
                && new.last_current() == old.last_current()
                && (new.duration() - old.duration()).abs() < 0.001
        })
    }

    /// Apply a snapshot pushed by a remote backend without discarding the
    /// selection or in-progress edits when the selected entry still exists.
    pub fn apply_external_tasks(&mut self, tasks: Vec<Task>) {
        if self.same_snapshot(&tasks) {
            return;
        }
        let old_tasks = std::mem::take(&mut self.tasks);
        let id_at = |tasks: &[Task], idx: usize| -> Option<String> {
            tasks
                .get(idx)
                .and_then(|task| task.backend_id().map(str::to_string))
        };
        let selected_ids: Vec<Option<String>> =
            self.selected.iter().map(|&idx| id_at(&old_tasks, idx)).collect();
        let anchor_id = self.anchor.and_then(|idx| id_at(&old_tasks, idx));
        let cursor_id = self.cursor.and_then(|idx| id_at(&old_tasks, idx));
        let desc_id = self
            .desc_shown_for
            .and_then(|idx| id_at(&old_tasks, idx));
        let editing_id = self
            .editing_index
            .and_then(|idx| id_at(&old_tasks, idx));

        let find_id = |id: &str, tasks: &[Task]| -> Option<usize> {
            tasks
                .iter()
                .position(|task| task.backend_id() == Some(id))
        };

        self.tasks = tasks;

        let mut new_selected = BTreeSet::new();
        let mut selection_ok = true;
        for id in selected_ids {
            match id.and_then(|id| find_id(&id, &self.tasks)) {
                Some(idx) => {
                    new_selected.insert(idx);
                }
                None => {
                    selection_ok = false;
                    break;
                }
            }
        }
        if selection_ok {
            self.selected = new_selected;
        } else {
            self.selected.clear();
        }
        self.anchor = anchor_id.and_then(|id| find_id(&id, &self.tasks));
        self.cursor = cursor_id.and_then(|id| find_id(&id, &self.tasks));
        self.editing_index = editing_id.and_then(|id| find_id(&id, &self.tasks));
        if self.editing_index.is_none() {
            self.entry_text.clear();
        }
        self.desc_shown_for = if self.desc_focused_last {
            desc_id.and_then(|id| find_id(&id, &self.tasks))
        } else {
            None
        };
        self.last_selected.clear();
        self.visible_indices = (0..self.tasks.len()).collect();
        self.row_rects.clear();
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        self.refresh(None);
        self.visible = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        // Briefly assert topmost to raise the window, then release it.
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            egui::WindowLevel::AlwaysOnTop,
        ));
        self.topmost_release_at = Some(Instant::now() + Duration::from_millis(150));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.focus_list_requested = true;
    }

    pub fn hide(&mut self, ctx: &egui::Context) {
        self.save_geometry_now(ctx);
        self.visible = false;
        if self.topmost_release_at.take().is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            ));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    pub fn show_help_dialog(&mut self, ctx: &egui::Context) {
        if !self.visible {
            self.visible = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.show_help = true;
    }

    pub fn request_quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        self.save_geometry_now(ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        self.coordinator.wake_ui();
    }

    fn cancel_edit(&mut self) {
        if self.editing_index.is_some() {
            self.editing_index = None;
            self.entry_text.clear();
        }
    }

    fn sync_selection_to_entry(&mut self) {
        let current = self.selected.clone();
        if current != self.last_selected {
            self.last_selected = current.clone();
            if current.len() == 1 && self.editing_index.is_none() {
                let sole = *current.iter().next().unwrap();
                if sole < self.tasks.len() {
                    self.entry_text = self.tasks[sole].text.clone();
                    self.filter_text.clear();
                }
            } else if self.editing_index.is_none() {
                self.entry_text.clear();
                self.filter_text.clear();
            }
        }
    }

    // ------------------------------------------------------------------
    // Description panel state
    // ------------------------------------------------------------------

    fn save_desc(&mut self) {
        let Some(idx) = self.desc_shown_for else {
            return;
        };
        if idx >= self.tasks.len() {
            return;
        }
        if self.desc_placeholder_active {
            return;
        }
        let content = self
            .desc_text
            .trim_end_matches('\n')
            .to_string();
        self.tasks = self.backend.update_description(idx, &content);
        self.desc_shown_for = None;
    }

    fn ensure_desc_panel(&mut self) {
        if self.selected.len() == 1 {
            let sole = *self.selected.iter().next().unwrap();
            if sole < self.tasks.len() {
                if self.desc_shown_for != Some(sole) {
                    self.desc_shown_for = Some(sole);
                    let description = self.tasks[sole].description.clone();
                    if description.is_empty() {
                        self.desc_text = "Add a description…".to_string();
                        self.desc_placeholder_active = true;
                    } else {
                        self.desc_text = description;
                        self.desc_placeholder_active = false;
                    }
                }
                return;
            }
        }
        self.hide_desc_panel();
    }

    fn hide_desc_panel(&mut self) {
        if self.desc_shown_for.is_none() {
            return;
        }
        self.desc_shown_for = None;
        self.desc_placeholder_active = false;
        self.desc_text.clear();
        self.desc_focused_last = false;
    }

    // ------------------------------------------------------------------
    // Entry submission and editing helpers
    // ------------------------------------------------------------------

    fn submit_entry(&mut self, position: SubmitPosition, ctx: &egui::Context) {
        let text = self.entry_text.trim().to_string();
        let mut edit_idx = self.editing_index;
        if edit_idx.is_none() && self.selected.len() == 1 {
            let sole = *self.selected.iter().next().unwrap();
            if sole < self.tasks.len() {
                edit_idx = Some(sole);
            }
        }
        if let Some(idx) = edit_idx {
            if text.is_empty() {
                self.cancel_edit();
                return;
            }
            let tasks = self.backend.update_text(idx, &text);
            self.editing_index = None;
            self.tasks = tasks;
            if idx < self.tasks.len() {
                self.selected = BTreeSet::from([idx]);
            } else {
                self.selected.clear();
            }
            self.last_selected = self.selected.clone();
            self.anchor = self.selected.iter().next().copied();
            self.cursor = self.anchor;
            self.coordinator.notify_stack_changed();
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("task_list")));
            return;
        }
        if text.is_empty() {
            return;
        }
        self.entry_text.clear();
        self.filter_text.clear();
        let insert_position = match position {
            SubmitPosition::First => InsertPosition::Top,
            SubmitPosition::Next => InsertPosition::Next,
            SubmitPosition::Last => InsertPosition::Last,
        };
        self.tasks = self.backend.push(&text, insert_position);
        self.selected.clear();
        self.last_selected.clear();
        self.anchor = None;
        self.cursor = None;
        self.coordinator.notify_stack_changed();
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("task_list")));
    }

    fn begin_edit(&mut self, idx: usize) {
        if idx >= self.tasks.len() {
            return;
        }
        self.editing_index = Some(idx);
        self.selected = BTreeSet::from([idx]);
        self.anchor = Some(idx);
        self.cursor = Some(idx);
        self.entry_text = self.tasks[idx].text.clone();
        self.focus_entry_requested = true;
    }

    // ------------------------------------------------------------------
    // Input processing
    // ------------------------------------------------------------------

    fn process_keyboard(&mut self, ctx: &egui::Context) {
        if !self.visible {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        let modifiers = ctx.input(|i| i.modifiers);

        if self.show_help {
            for event in &events {
                match event {
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    } => {
                        self.show_help = false;
                        return;
                    }
                    egui::Event::Text(text) if text == "?" => {
                        self.show_help = false;
                        return;
                    }
                    _ => {}
                }
            }
            return;
        }

        if self.entry_focused_last {
            for event in &events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers: mods,
                    ..
                } = event
                {
                    match key {
                        egui::Key::Enter => {
                            if mods.shift {
                                self.submit_entry(SubmitPosition::Next, ctx);
                            } else {
                                self.submit_entry(SubmitPosition::First, ctx);
                            }
                            return;
                        }
                        egui::Key::Home => {
                            self.submit_entry(SubmitPosition::First, ctx);
                            return;
                        }
                        egui::Key::End => {
                            self.submit_entry(SubmitPosition::Last, ctx);
                            return;
                        }
                        egui::Key::Escape => {
                            if !self.entry_text.is_empty() {
                                self.cancel_edit();
                                self.entry_text.clear();
                                self.filter_text.clear();
                                self.selected.clear();
                                self.anchor = None;
                                self.cursor = None;
                                self.last_selected.clear();
                            } else {
                                self.focus_list_requested = true;
                            }
                            return;
                        }
                        _ => {}
                    }
                }
            }
            return;
        }

        if self.desc_focused_last {
            for event in &events {
                if let egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } = event
                {
                    self.save_desc();
                    self.focus_list_requested = true;
                    return;
                }
            }
            return;
        }

        // List/canvas focused.
        for event in &events {
            match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers: mods,
                    ..
                } => {
                    if *key == egui::Key::Enter {
                        if self.selected.len() == 1 {
                            let sole = *self.selected.iter().next().unwrap();
                            self.begin_edit(sole);
                        }
                        return;
                    }
                    if let Some(digit) = is_digit_key(*key) {
                        let visible = if self.visible_indices.is_empty() {
                            (0..self.tasks.len()).collect::<Vec<_>>()
                        } else {
                            self.visible_indices.clone()
                        };
                        if digit < visible.len() {
                            let real_idx = visible[digit];
                            self.save_desc();
                            if mods.shift {
                                if self.anchor.is_none() {
                                    self.anchor = Some(real_idx);
                                }
                                self.cursor = Some(real_idx);
                                let anchor = self.anchor.unwrap();
                                let (lo, hi) = if anchor <= real_idx {
                                    (anchor, real_idx)
                                } else {
                                    (real_idx, anchor)
                                };
                                self.selected = (lo..=hi).collect();
                            } else {
                                self.anchor = Some(real_idx);
                                self.cursor = Some(real_idx);
                                self.selected = BTreeSet::from([real_idx]);
                            }
                            self.focus_list_requested = true;
                        }
                        return;
                    }
                    if *key == egui::Key::ArrowUp || *key == egui::Key::ArrowDown {
                        self.save_desc();
                        let delta: isize = if *key == egui::Key::ArrowUp { -1 } else { 1 };
                        let visible = if self.visible_indices.is_empty() {
                            (0..self.tasks.len()).collect::<Vec<_>>()
                        } else {
                            self.visible_indices.clone()
                        };
                        if visible.is_empty() {
                            return;
                        }
                        if mods.shift {
                            if self.anchor.is_none() {
                                self.anchor = Some(if *key == egui::Key::ArrowDown {
                                    visible[0]
                                } else {
                                    *visible.last().unwrap()
                                });
                                self.cursor = self.anchor;
                            }
                            let cursor_pos = self.cursor.or(self.anchor);
                            let cur_v = cursor_pos
                                .and_then(|p| visible.iter().position(|&v| v == p))
                                .unwrap_or(0);
                            let new_v = (cur_v as isize + delta)
                                .clamp(0, visible.len() as isize - 1)
                                as usize;
                            self.cursor = Some(visible[new_v]);
                            let anchor = self.anchor.unwrap();
                            let cursor = self.cursor.unwrap();
                            let (lo, hi) = if anchor <= cursor {
                                (anchor, cursor)
                            } else {
                                (cursor, anchor)
                            };
                            self.selected = (lo..=hi).collect();
                        } else {
                            let pos = if self.selected.is_empty() {
                                if *key == egui::Key::ArrowDown {
                                    visible[0]
                                } else {
                                    *visible.last().unwrap()
                                }
                            } else {
                                let cur = self
                                    .cursor
                                    .unwrap_or_else(|| *self.selected.iter().next().unwrap());
                                let cur_v = visible
                                    .iter()
                                    .position(|&v| v == cur)
                                    .unwrap_or(0);
                                let new_v = (cur_v as isize + delta)
                                    .clamp(0, visible.len() as isize - 1)
                                    as usize;
                                visible[new_v]
                            };
                            self.anchor = Some(pos);
                            self.cursor = Some(pos);
                            self.selected = BTreeSet::from([pos]);
                        }
                        self.focus_list_requested = true;
                        return;
                    }
                    if !self.selected.is_empty() {
                        let sole = if self.selected.len() == 1 {
                            Some(*self.selected.iter().next().unwrap())
                        } else {
                            None
                        };
                        match key {
                            egui::Key::ArrowLeft | egui::Key::ArrowRight => {
                                if let Some(sole) = sole {
                                    let delta: isize = if *key == egui::Key::ArrowLeft {
                                        -1
                                    } else {
                                        1
                                    };
                                    let new_idx = sole as isize + delta;
                                    if new_idx >= 0 && (new_idx as usize) < self.tasks.len() {
                                        let new_idx = new_idx as usize;
                                        self.save_desc();
                                        self.cancel_edit();
                                        self.tasks = self.backend.reorder(sole, new_idx);
                                        self.selected = BTreeSet::from([new_idx]);
                                        self.anchor = Some(new_idx);
                                        self.cursor = Some(new_idx);
                                        self.last_selected = self.selected.clone();
                                        self.coordinator.notify_stack_changed();
                                    }
                                }
                                return;
                            }
                            egui::Key::Home => {
                                if let Some(sole) = sole {
                                    self.save_desc();
                                    self.cancel_edit();
                                    self.tasks = self.backend.promote(sole);
                                    self.selected.clear();
                                    self.anchor = None;
                                    self.cursor = None;
                                    self.last_selected.clear();
                                    self.coordinator.notify_stack_changed();
                                }
                                return;
                            }
                            egui::Key::End => {
                                if let Some(sole) = sole {
                                    self.save_desc();
                                    self.cancel_edit();
                                    let to = self.tasks.len().saturating_sub(1);
                                    self.tasks = self.backend.reorder(sole, to);
                                    self.selected.clear();
                                    self.anchor = None;
                                    self.cursor = None;
                                    self.last_selected.clear();
                                    self.coordinator.notify_stack_changed();
                                }
                                return;
                            }
                            egui::Key::Backspace | egui::Key::Delete => {
                                self.cancel_edit();
                                let min_deleted = *self.selected.iter().next().unwrap();
                                let indices: HashSet<usize> =
                                    self.selected.iter().copied().collect();
                                let tasks = self.backend.remove_many(&indices);
                                self.tasks = tasks;
                                self.hide_desc_panel();
                                self.last_selected.clear();
                                self.entry_text.clear();
                                if !self.tasks.is_empty() {
                                    let next_sel =
                                        min_deleted.min(self.tasks.len() - 1);
                                    self.selected = BTreeSet::from([next_sel]);
                                    self.anchor = Some(next_sel);
                                    self.cursor = Some(next_sel);
                                } else {
                                    self.selected.clear();
                                    self.anchor = None;
                                    self.cursor = None;
                                }
                                self.coordinator.notify_stack_changed();
                                return;
                            }
                            egui::Key::Escape => {
                                if !self.selected.is_empty() || !self.filter_text.is_empty() {
                                    self.selected.clear();
                                    self.anchor = None;
                                    self.cursor = None;
                                    if self.editing_index.is_none() {
                                        self.entry_text.clear();
                                        self.filter_text.clear();
                                    }
                                    self.focus_list_requested = true;
                                } else {
                                    self.hide(ctx);
                                }
                                return;
                            }
                            _ => {}
                        }
                    } else if *key == egui::Key::Escape {
                        if !self.filter_text.is_empty() {
                            self.entry_text.clear();
                            self.filter_text.clear();
                        } else {
                            self.hide(ctx);
                        }
                        return;
                    }
                }
                egui::Event::Text(text) => {
                    if modifiers.ctrl || modifiers.alt || modifiers.command || modifiers.mac_cmd {
                        continue;
                    }
                    if text == "?" {
                        self.show_help = true;
                        return;
                    }
                    if text.chars().any(|c| c.is_control()) || text.is_empty() {
                        continue;
                    }
                    if self.selected.len() == 1 {
                        let sole = *self.selected.iter().next().unwrap();
                        self.begin_edit(sole);
                        self.entry_text = text.clone();
                        ctx.memory_mut(|m| m.request_focus(egui::Id::new("entry")));
                    } else {
                        self.cancel_edit();
                        self.entry_text = text.clone();
                        self.focus_entry_requested = true;
                        self.filter_text = self.entry_text.clone();
                        self.selected.clear();
                        self.anchor = None;
                        self.cursor = None;
                        self.last_selected.clear();
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------------
    // Pointer / drag handling
    // ------------------------------------------------------------------

    fn row_at_y_clamped(&self, y: f32) -> Option<usize> {
        if self.visible_indices.is_empty() {
            return None;
        }
        let row = ((y - self.list_rect.top()) / ROW_HEIGHT)
            .floor()
            .clamp(0.0, (self.visible_indices.len() - 1) as f32) as usize;
        self.visible_indices.get(row).copied()
    }

    fn row_at_pos(&self, pos: egui::Pos2) -> Option<usize> {
        for (rect, idx) in &self.row_rects {
            if rect.contains(pos) {
                return Some(*idx);
            }
        }
        None
    }

    fn handle_pointer(&mut self, ctx: &egui::Context) {
        if !self.visible || self.show_help {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } => {
                    if self.drag_start.is_some() {
                        self.finish_drag(ctx, Some(pos), modifiers.shift);
                    }
                    self.begin_drag(ctx, pos);
                }
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                } => {
                    self.finish_drag(ctx, Some(pos), modifiers.shift);
                }
                egui::Event::PointerMoved(pos) => {
                    if self.drag_start.is_some() {
                        self.drag_move_to(pos);
                    }
                }
                egui::Event::PointerGone => {
                    if self.drag_start.is_some() {
                        self.finish_drag(ctx, None, false);
                    }
                }
                _ => {}
            }
        }
    }

    fn begin_drag(&mut self, ctx: &egui::Context, pos: egui::Pos2) {
        if self.tasks.is_empty() {
            return;
        }
        let Some(row) = self.row_at_pos(pos) else {
            return;
        };
        self.save_desc();
        self.cancel_edit();
        self.drag_start = Some(row);
        self.drag_y0 = pos.y;
        self.focus_list_requested = true;
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("task_list")));
    }

    fn drag_move_to(&mut self, pos: egui::Pos2) {
        let Some(src) = self.drag_start else {
            return;
        };
        if self.tasks.len() < 2 {
            return;
        }
        let Some(target) = self.row_at_y_clamped(pos.y) else {
            return;
        };
        if target == src {
            return;
        }
        self.cancel_edit();
        let group: HashSet<usize> =
            if self.selected.contains(&src) && self.selected.len() > 1 {
                self.selected.iter().copied().collect()
            } else {
                HashSet::from([src])
            };
        let (tasks, index_map) = self.backend.reorder_group(&group, src, target);
        self.tasks = tasks;
        let remap = |i: usize| index_map.get(&i).copied().unwrap_or(i);
        self.selected = self.selected.iter().map(|&i| remap(i)).collect();
        self.anchor = self.anchor.map(remap);
        self.cursor = self.cursor.map(remap);
        self.desc_shown_for = self.desc_shown_for.map(remap);
        self.last_selected = self.selected.clone();
        self.drag_start = Some(remap(src));
        if self.filter_text.is_empty() {
            self.visible_indices = (0..self.tasks.len()).collect();
        } else {
            self.visible_indices = self
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| fuzzy_match(&self.filter_text, &t.text))
                .map(|(i, _)| i)
                .collect();
        }
        self.coordinator.notify_stack_changed();
    }

    fn finish_drag(&mut self, _ctx: &egui::Context, pos: Option<egui::Pos2>, shift: bool) {
        if self.drag_start.is_none() {
            return;
        }
        if let Some(pos) = pos {
            if self.tasks.is_empty() {
                self.drag_start = None;
                return;
            }
            let released_row = self.row_at_y_clamped(pos.y);
            let start_row = self.row_at_y_clamped(self.drag_y0);
            if released_row == start_row {
                if let Some(row) = released_row {
                    if shift {
                        if self.anchor.is_none() {
                            self.anchor = Some(row);
                        }
                        self.cursor = Some(row);
                        let anchor = self.anchor.unwrap();
                        let (lo, hi) = if anchor <= row {
                            (anchor, row)
                        } else {
                            (row, anchor)
                        };
                        self.selected = (lo..=hi).collect();
                    } else {
                        self.anchor = Some(row);
                        self.cursor = Some(row);
                        self.selected = BTreeSet::from([row]);
                    }
                }
            }
        }
        self.drag_start = None;
    }

    // ------------------------------------------------------------------
    // Geometry persistence
    // ------------------------------------------------------------------

    fn current_geometry(&self, ctx: &egui::Context) -> Option<WindowGeometry> {
        let (inner, outer, minimized) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect, v.outer_rect, v.minimized.unwrap_or(false))
        });
        if minimized {
            return None;
        }
        let (inner, outer) = (inner?, outer?);
        if inner.width() <= 1.0 || inner.height() <= 1.0 {
            return None;
        }
        Some(WindowGeometry {
            width: inner.width().round() as i64,
            height: inner.height().round() as i64,
            x: outer.min.x.round() as i64,
            y: outer.min.y.round() as i64,
        })
    }

    fn save_geometry_now(&mut self, ctx: &egui::Context) {
        let Some(geom) = self.current_geometry(ctx) else {
            return;
        };
        if self.saved_geometry == Some(geom) {
            return;
        }
        self.saved_geometry = Some(geom);
        self.pending_geometry = None;
        self.settings.window = Some(geom);
        settings::save(&self.settings);
    }

    fn track_geometry(&mut self, ctx: &egui::Context) {
        let Some(geom) = self.current_geometry(ctx) else {
            return;
        };
        if Some(geom) == self.saved_geometry {
            self.pending_geometry = None;
            self.geometry_changed_at = None;
            return;
        }
        if self.pending_geometry != Some(geom) {
            self.pending_geometry = Some(geom);
            self.geometry_changed_at = Some(Instant::now());
            return;
        }
        if let Some(changed_at) = self.geometry_changed_at {
            if changed_at.elapsed() >= GEOMETRY_SAVE_DEBOUNCE {
                self.save_geometry_now(ctx);
            }
        }
    }

    // ------------------------------------------------------------------
    // Drawing helpers
    // ------------------------------------------------------------------

    fn measure_font(&self, painter: &egui::Painter, text: &str, font: &FontId) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        painter
            .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    }

    fn measure(&self, painter: &egui::Painter, text: &str, font_size: f32) -> f32 {
        self.measure_font(painter, text, &FontId::proportional(font_size))
    }

    fn measured_col_w(
        &self,
        painter: &egui::Painter,
        texts: &[String],
        minimum: f32,
        pad: f32,
        font_size: f32,
    ) -> f32 {
        let widest = texts
            .iter()
            .map(|s| self.measure(painter, s, font_size))
            .fold(0.0f32, f32::max);
        minimum.max(widest + pad)
    }

    fn truncate(
        &self,
        painter: &egui::Painter,
        text: &str,
        max_px: f32,
        font: FontId,
    ) -> String {
        if self.measure_font(painter, text, &font) <= max_px {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let ellipsis = "…";
        for end in (1..chars.len()).rev() {
            let candidate: String =
                chars[..end].iter().collect::<String>() + ellipsis;
            if self.measure_font(painter, &candidate, &font) <= max_px {
                return candidate;
            }
        }
        ellipsis.to_string()
    }

    fn draw_rows(&mut self, ui: &mut egui::Ui, theme: Theme) {
        let available_width = ui.available_width();
        let font_size = self.settings.font_size as f32;

        if self.filter_text.is_empty() {
            self.visible_indices = (0..self.tasks.len()).collect();
        } else {
            self.visible_indices = self
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| fuzzy_match(&self.filter_text, &t.text))
                .map(|(i, _)| i)
                .collect();
        }

        let row_count = self.visible_indices.len().max(1);
        let desc_reserve = if self.selected.len() == 1 { 104.0 } else { 0.0 };
        let max_list_h = (ui.available_height() - desc_reserve).max(ROW_HEIGHT);
        let list_h = (row_count as f32 * ROW_HEIGHT).min(max_list_h);
        let desired = egui::vec2(available_width, list_h);
        let (_, list_rect) = ui.allocate_space(desired);
        self.list_rect = list_rect;
        let list_response = ui.interact(
            list_rect,
            egui::Id::new("task_list"),
            egui::Sense::click_and_drag(),
        );
        if self.focus_list_requested {
            list_response.request_focus();
            self.focus_list_requested = false;
        }

        let painter = ui.painter_at(list_rect);
        let now = Local::now().fixed_offset();

        let mut dur_texts = Vec::new();
        let mut ts_texts = Vec::new();
        let mut lc_texts = Vec::new();
        let mut exec_texts = Vec::new();
        for &i in &self.visible_indices {
            let task = &self.tasks[i];
            let dur_seconds = if i == 0 {
                task.live_duration(now)
            } else {
                task.duration()
            };
            dur_texts.push(stack::format_duration(Some(dur_seconds)));
            ts_texts.push(stack::format_timestamp(task.started_at(), Some(now)));
            lc_texts.push(stack::format_timestamp(task.last_current(), Some(now)));
            exec_texts.push(if task.events.is_empty() {
                "—".to_string()
            } else {
                format!("×{}", task.execution_count())
            });
        }

        let base_measure = self.measure(&painter, "00m", font_size);
        let dur_min = base_measure + 8.0;
        let ts_min = base_measure + 8.0;
        let lc_min = base_measure + 8.0;
        let idx_col_w = self.measure(&painter, "999", font_size) + 4.0;
        let exec_min = self.measure(&painter, "×9", font_size) + 12.0;

        let dur_col_w =
            self.measured_col_w(&painter, &dur_texts, dur_min, 8.0, font_size);
        let ts_col_w = self.measured_col_w(&painter, &ts_texts, ts_min, 8.0, font_size);
        let lc_col_w = self.measured_col_w(&painter, &lc_texts, lc_min, 8.0, font_size);
        let exec_col_w =
            self.measured_col_w(&painter, &exec_texts, exec_min, 12.0, font_size);

        let fire_icon = self.fire_icon.as_ref().map(egui::TextureHandle::id);
        let sleep_icon = self.sleep_icon.as_ref().map(egui::TextureHandle::id);
        let note_icon = self.note_icon.as_ref().map(egui::TextureHandle::id);

        let width = list_rect.width();
        let right_pad = 8.0;
        let gap = 8.0;
        let dur_x = list_rect.left() + width - right_pad;
        let lc_x = dur_x - dur_col_w - gap;
        let ts_x = lc_x - lc_col_w - gap;
        let exec_x = ts_x - ts_col_w - gap;
        let text_right = exec_x - exec_col_w - gap;

        self.row_rects.clear();
        for (row, &i) in self.visible_indices.iter().enumerate() {
            let task = &self.tasks[i];
            let y0 = list_rect.top() + row as f32 * ROW_HEIGHT;
            let y1 = y0 + ROW_HEIGHT;
            let mid = y0 + ROW_HEIGHT / 2.0;
            let row_bg = if self.selected.contains(&i) {
                theme.selected_bg
            } else {
                theme.bg
            };
            let row_rect = Rect::from_min_max(
                egui::pos2(list_rect.left(), y0),
                egui::pos2(list_rect.right(), y1),
            );
            painter.rect_filled(row_rect, 0.0, row_bg);
            self.row_rects.push((row_rect, i));

            for dy in [8.0, 13.0, 18.0] {
                painter.line_segment(
                    [
                        egui::pos2(list_rect.left() + 8.0, y0 + dy),
                        egui::pos2(list_rect.left() + 18.0, y0 + dy),
                    ],
                    Stroke::new(1.5, theme.drag_handle),
                );
            }

            let is_current = i == 0;
            let (font, simulate_bold) = self.task_font(font_size, is_current);
            let idx_x = list_rect.left() + 22.0;
            let idx_label = i.to_string();
            painter.text(
                egui::pos2(idx_x, mid),
                egui::Align2::LEFT_CENTER,
                idx_label.clone(),
                font.clone(),
                theme.fg_muted,
            );
            if simulate_bold {
                painter.text(
                    egui::pos2(idx_x + 0.5, mid),
                    egui::Align2::LEFT_CENTER,
                    idx_label,
                    font.clone(),
                    theme.fg_muted,
                );
            }
            let indicator_x = idx_x + idx_col_w;
            let indicator_texture = if is_current { fire_icon } else { sleep_icon };
            if let Some(texture) = indicator_texture {
                draw_emoji(&painter, texture, indicator_x, mid);
            } else {
                let (indicator, indicator_color) = if is_current {
                    ("🔥", Color32::from_rgb(255, 105, 30))
                } else {
                    ("💤", Color32::from_rgb(105, 155, 235))
                };
                painter.text(
                    egui::pos2(indicator_x, mid),
                    egui::Align2::LEFT_CENTER,
                    indicator,
                    FontId::proportional((font_size - 1.0).max(8.0)),
                    indicator_color,
                );
            }
            let note_x = indicator_x + 20.0;
            let text_x = if !task.description.is_empty() {
                if let Some(texture) = note_icon {
                    draw_emoji(&painter, texture, note_x, mid);
                } else {
                    painter.text(
                        egui::pos2(note_x, mid),
                        egui::Align2::LEFT_CENTER,
                        "📝",
                        FontId::proportional((font_size - 1.0).max(8.0)),
                        Color32::from_rgb(240, 185, 45),
                    );
                }
                note_x + 22.0
            } else {
                note_x + 2.0
            };
            let text_width = (text_right - text_x).max(0.0);
            let label = self.truncate(&painter, &task.text, text_width, font.clone());
            painter.text(
                egui::pos2(text_x, mid),
                egui::Align2::LEFT_CENTER,
                label.clone(),
                font.clone(),
                theme.fg,
            );
            if simulate_bold {
                painter.text(
                    egui::pos2(text_x + 0.5, mid),
                    egui::Align2::LEFT_CENTER,
                    label,
                    font,
                    theme.fg,
                );
            }

            let (col_fill, dur_seconds) = if is_current {
                (theme.fg_dim, task.live_duration(now))
            } else {
                (theme.fg_muted, task.duration())
            };
            let exec_text = if task.events.is_empty() {
                "—".to_string()
            } else {
                format!("×{}", task.execution_count())
            };
            let ts_text = stack::format_timestamp(task.started_at(), Some(now));
            let lc_text = stack::format_timestamp(task.last_current(), Some(now));
            let dur_text = stack::format_duration(Some(dur_seconds));
            let col_font = FontId::proportional(font_size);
            painter.text(
                egui::pos2(exec_x, mid),
                egui::Align2::RIGHT_CENTER,
                exec_text,
                col_font.clone(),
                col_fill,
            );
            painter.text(
                egui::pos2(ts_x, mid),
                egui::Align2::RIGHT_CENTER,
                ts_text,
                col_font.clone(),
                col_fill,
            );
            painter.text(
                egui::pos2(lc_x, mid),
                egui::Align2::RIGHT_CENTER,
                lc_text,
                col_font.clone(),
                col_fill,
            );
            painter.text(
                egui::pos2(dur_x, mid),
                egui::Align2::RIGHT_CENTER,
                dur_text,
                col_font,
                col_fill,
            );
        }

        if self.tasks.is_empty() {
            painter.text(
                list_rect.center(),
                egui::Align2::CENTER_CENTER,
                "No tasks — type above and press Enter",
                FontId::proportional(font_size),
                theme.fg_muted,
            );
        } else if self.visible_indices.is_empty() {
            painter.text(
                list_rect.center(),
                egui::Align2::CENTER_CENTER,
                "No matching tasks",
                FontId::proportional(font_size),
                theme.fg_muted,
            );
        }
    }

    fn draw_help(&mut self, ctx: &egui::Context, theme: Theme) {
        if !self.show_help {
            return;
        }
        let mut open = true;
        let mut close_clicked = false;
        let rows = [
            ("Typing", "Focus entry and type"),
            ("Enter", "Add task to top  /  Save edit"),
            ("Shift+Enter", "Insert task after current"),
            ("Home", "Add task to top  /  Promote selected to top"),
            ("End", "Add task to bottom  /  Send selected to bottom"),
            ("0-9", "Select task by index"),
            ("Shift+0-9 / Shift+↑↓", "Extend selection (range)"),
            ("Shift+click", "Extend selection to clicked row"),
            ("Up / Down", "Move selection"),
            ("Left / Right", "Move selected task up / down one position"),
            ("Return", "Edit selected task"),
            ("Escape", "Cancel edit  /  Hide window"),
            ("Backspace / Del", "Delete selected task(s)"),
            ("?", "Show this help"),
        ];
        egui::Window::new("Keyboard Shortcuts")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("help_grid")
                    .num_columns(2)
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        for (key, desc) in rows {
                            ui.label(
                                RichText::new(key)
                                    .monospace()
                                    .strong()
                                    .color(theme.fg_dim),
                            );
                            ui.label(RichText::new(desc).color(theme.fg));
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
                let close_button = egui::Button::new(
                    RichText::new("Close").color(theme.btn_fg),
                )
                .fill(theme.btn_bg);
                if ui.add(close_button).clicked() {
                    close_clicked = true;
                }
            });
        if !open || close_clicked {
            self.show_help = false;
        }
    }

    // ------------------------------------------------------------------
    // Main UI frame
    // ------------------------------------------------------------------

    fn release_topmost_if_due(&mut self, ctx: &egui::Context) {
        if let Some(release_at) = self.topmost_release_at {
            if Instant::now() >= release_at {
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    egui::WindowLevel::Normal,
                ));
                self.topmost_release_at = None;
            }
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        self.apply_theme(ctx);
        self.ensure_emoji_textures(ctx);
        let theme = self.theme();
        self.release_topmost_if_due(ctx);

        if self.first_frame {
            self.first_frame = false;
            if self.settings.window.is_none() && !self.initial_position_applied {
                let monitor = ctx.input(|i| i.viewport().monitor_size);
                if let Some(size) = monitor {
                    let x = ((size.x - DEFAULT_WIDTH) / 2.0).max(0.0);
                    let y = ((size.y - DEFAULT_HEIGHT) / 3.0).max(0.0);
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                        egui::pos2(x, y),
                    ));
                }
                self.initial_position_applied = true;
            }
            if !self.visible {
                // eframe shows the window after its first frame to avoid a
                // white flash; hide it again so the app starts in the tray.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        self.process_keyboard(ctx);

        let mut submit_from_lost_focus = None;
        let mut entry_focused_now = false;
        let mut desc_focused_now = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme.bg_frame)
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ctx, |ui| {
                // Entry field.
                let entry_id = egui::Id::new("entry");
                let entry_response = ui.add(
                    egui::TextEdit::singleline(&mut self.entry_text)
                        .id(entry_id)
                        .font(FontId::proportional(self.settings.font_size as f32))
                        .text_color(theme.entry_fg)
                        .background_color(theme.entry_bg)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(6, 4)),
                );
                if self.focus_entry_requested {
                    entry_response.request_focus();
                    self.focus_entry_requested = false;
                }
                if entry_response.changed()
                    && self.editing_index.is_none()
                    && self.selected.is_empty()
                {
                    self.filter_text = self.entry_text.clone();
                }
                if entry_response.lost_focus() {
                    if let Some(shift) = ctx.input(|i| {
                        i.events.iter().find_map(|e| match e {
                            egui::Event::Key {
                                key: egui::Key::Enter,
                                pressed: true,
                                modifiers,
                                ..
                            } => Some(modifiers.shift),
                            _ => None,
                        })
                    }) {
                        submit_from_lost_focus = Some(if shift {
                            SubmitPosition::Next
                        } else {
                            SubmitPosition::First
                        });
                    }
                }
                ui.add_space(4.0);

                // Task list.
                self.draw_rows(ui, theme);

                // Interaction with rows (click selection / drag reorder).
                self.handle_pointer(ctx);

                // Description panel.
                self.ensure_desc_panel();
                if self.selected.len() == 1 {
                    if let Some(idx) = self.desc_shown_for {
                        if idx < self.tasks.len() {
                            ui.add_space(4.0);
                            let desc_id = egui::Id::new("description");
                            let placeholder = self.desc_placeholder_active;
                            let text_color = if placeholder {
                                theme.fg_muted
                            } else {
                                theme.entry_fg
                            };
                            let desc_font_size = self.settings.font_size as f32;
                            let link_color = theme.link_fg;
                            let mut layouter = |ui: &egui::Ui,
                                                buf: &dyn egui::TextBuffer,
                                                wrap_width: f32| {
                                layout_desc_text(
                                    ui,
                                    buf.as_str(),
                                    wrap_width,
                                    desc_font_size,
                                    text_color,
                                    link_color,
                                    placeholder,
                                )
                            };
                            let output = egui::TextEdit::multiline(&mut self.desc_text)
                                .id(desc_id)
                                .font(FontId::proportional(desc_font_size))
                                .text_color(text_color)
                                .background_color(theme.entry_bg)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY)
                                .margin(egui::Margin::symmetric(6, 4))
                                .layouter(&mut layouter)
                                .show(ui);
                            let desc_response = output.response;
                            if desc_response.has_focus() && self.desc_placeholder_active {
                                self.desc_text.clear();
                                self.desc_placeholder_active = false;
                                desc_response.request_focus();
                            }
                            if desc_response.lost_focus() {
                                self.save_desc();
                            }
                            if !placeholder {
                                let (mac_open, ctrl_click, hover_pos, click_pos) = ctx.input(|i| {
                                    let mac_open = if cfg!(target_os = "macos") {
                                        i.modifiers.mac_cmd
                                    } else {
                                        i.modifiers.ctrl
                                    };
                                    (
                                        mac_open,
                                        i.pointer.primary_clicked(),
                                        i.pointer.hover_pos(),
                                        i.pointer.interact_pos(),
                                    )
                                });
                                if mac_open && ctrl_click {
                                    if let Some(click) = click_pos {
                                        if desc_response.rect.contains(click) {
                                            if let Some((start, end)) = url_at_position(
                                                &self.desc_text,
                                                &output.galley,
                                                output.galley_pos,
                                                click,
                                            ) {
                                                let _ = open::that_detached(
                                                    &self.desc_text[start..end],
                                                );
                                            }
                                        }
                                    }
                                }
                                if let Some(pos) = hover_pos {
                                    if desc_response.rect.contains(pos)
                                        && url_at_position(
                                            &self.desc_text,
                                            &output.galley,
                                            output.galley_pos,
                                            pos,
                                        )
                                        .is_some()
                                    {
                                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                }
                            }
                            desc_focused_now = ctx
                                .memory(|m| m.has_focus(egui::Id::new("description")));
                        }
                    }
                }

                entry_focused_now = ctx.memory(|m| m.has_focus(entry_id));
            });

        if let Some(position) = submit_from_lost_focus {
            self.submit_entry(position, ctx);
        }

        if !entry_focused_now && !desc_focused_now && self.entry_focused_last {
            // Entry just lost focus; nothing special beyond the lost_focus above.
        }
        self.entry_focused_last = entry_focused_now;
        self.desc_focused_last = desc_focused_now;

        self.sync_selection_to_entry();
        self.draw_help(ctx, theme);
        self.track_geometry(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_http_urls_like_python_regex() {
        let text = "See https://example.com/path?q=1 and http://a.test/x, ignore ftp://x";
        let spans = url_spans(text);
        let urls: Vec<&str> = spans.iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(
            urls,
            vec!["https://example.com/path?q=1", "http://a.test/x,"]
        );
    }

    #[test]
    fn stops_urls_at_closing_delimiters() {
        let text = "(https://example.com/foo) <https://example.com/bar> 'http://x'";
        let spans = url_spans(text);
        let urls: Vec<&str> = spans.iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(
            urls,
            vec![
                "https://example.com/foo",
                "https://example.com/bar",
                "http://x"
            ]
        );
    }

    #[test]
    fn emoji_assets_are_full_color_pngs() {
        let mut total_colors = 0;
        for bytes in [FIRE_EMOJI_PNG, SLEEP_EMOJI_PNG, NOTE_EMOJI_PNG] {
            let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                .expect("valid png");
            let rgba = image.to_rgba8();
            let mut colors = std::collections::HashSet::new();
            for pixel in rgba.pixels() {
                if pixel[3] > 0 {
                    colors.insert([pixel[0], pixel[1], pixel[2]]);
                }
            }
            assert!(!colors.is_empty(), "emoji should have colored pixels");
            total_colors += colors.len();
        }
        assert!(total_colors > 3, "assets should include multicolor emoji");
    }

    #[test]
    fn fuzzy_match_orders_characters_case_insensitively() {
        assert!(fuzzy_match("wr", "Write README"));
        assert!(fuzzy_match("", "anything"));
        assert!(!fuzzy_match("xyz", "Write README"));
    }

    #[test]
    fn drag_reorders_rows() {
        let dir = tempfile::tempdir().unwrap();
        let old_home = std::env::var_os("HOME");
        std::env::set_var("HOME", dir.path());
        let t0 = stack::parse_timestamp_str("2026-05-01T10:00:00+00:00").unwrap();
        stack::push_at("A", t0);
        stack::push_at("B", t0);
        stack::push_at("C", t0);
        // Stack is [C, B, A].

        let ctx = egui::Context::default();
        let (coordinator, _rx) = AppCoordinator::new();
        let backend = Arc::new(crate::backend::LocalBackend::new());
        let mut window =
            StackWindow::new(settings::Settings::default(), coordinator, backend);
        window.show(&ctx);

        fn frame(ctx: &egui::Context, window: &mut StackWindow, events: Vec<egui::Event>) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(480.0, 360.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| window.ui(ctx));
        }

        frame(&ctx, &mut window, vec![]);
        assert_eq!(window.row_rects.len(), 3);
        let pos0 = window.row_rects[0].0.center();
        let pos1 = window.row_rects[1].0.center();

        frame(
            &ctx,
            &mut window,
            vec![
                egui::Event::PointerMoved(pos0),
                egui::Event::PointerButton {
                    pos: pos0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(&ctx, &mut window, vec![egui::Event::PointerMoved(pos1)]);
        frame(
            &ctx,
            &mut window,
            vec![egui::Event::PointerButton {
                pos: pos1,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );

        let texts: Vec<String> = stack::load().into_iter().map(|t| t.text).collect();
        assert_eq!(texts, vec!["B", "C", "A"]);

        match old_home {
            Some(home) => std::env::set_var("HOME", home),
            None => std::env::remove_var("HOME"),
        }
    }
}
