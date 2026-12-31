//! Persisted UI settings (window geometry, hotkey, font, icon thresholds).

use std::fs;
use std::path::PathBuf;

use serde_yaml::{Mapping, Value};

pub const DEFAULT_HOTKEY: &str = "ctrl+shift+t";
pub const DEFAULT_FONT_FAMILY: &str = "TkDefaultFont";
pub const DEFAULT_FONT_SIZE: i64 = 11;
pub const DEFAULT_BACKEND: &str = "local";
pub const DEFAULT_AGENTIC_API_URL: &str = "http://127.0.0.1:8600";

/// Default thresholds: (min_count, (r, g, b)). Sorted by callers; the first
/// entry with `count >= min_count` (descending) wins. Count 0 is always grey.
pub const DEFAULT_THRESHOLDS: [(i64, (u8, u8, u8)); 3] =
    [(11, (200, 50, 50)), (6, (220, 180, 0)), (1, (70, 130, 180))];

fn home() -> PathBuf {
    // Match the other platforms and make the location easy to isolate in tests.
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home);
        }
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn settings_file() -> PathBuf {
    home().join(".task-stack.settings.yaml")
}

fn settings_tmp() -> PathBuf {
    home().join(".task-stack.settings.yaml.tmp")
}

fn legacy_json_file() -> PathBuf {
    home().join(".task-stack.settings.json")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowGeometry {
    pub width: i64,
    pub height: i64,
    pub x: i64,
    pub y: i64,
}

impl WindowGeometry {
    pub fn from_map(d: &Mapping) -> Option<Self> {
        let width = int_from_value(d.get(Value::from("width"))?)?;
        let height = int_from_value(d.get(Value::from("height"))?)?;
        let x = int_from_value(d.get(Value::from("x"))?)?;
        let y = int_from_value(d.get(Value::from("y"))?)?;
        Some(WindowGeometry {
            width,
            height,
            x,
            y,
        })
    }

    pub fn from_value(value: &Value) -> Option<Self> {
        Self::from_map(value.as_mapping()?)
    }

    pub fn to_value(&self) -> Value {
        let mut m = Mapping::new();
        m.insert(Value::from("width"), Value::from(self.width));
        m.insert(Value::from("height"), Value::from(self.height));
        m.insert(Value::from("x"), Value::from(self.x));
        m.insert(Value::from("y"), Value::from(self.y));
        Value::Mapping(m)
    }

    pub fn to_geometry_string(&self) -> String {
        let x_sign = if self.x >= 0 { "+" } else { "-" };
        let y_sign = if self.y >= 0 { "+" } else { "-" };
        format!(
            "{}x{}{}{}{}{}",
            self.width,
            self.height,
            x_sign,
            self.x.abs(),
            y_sign,
            self.y.abs()
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IconThreshold {
    pub min_count: i64,
    pub color: (u8, u8, u8),
}

impl IconThreshold {
    pub fn from_value(d: &Value) -> Option<Self> {
        let m = d.as_mapping()?;
        let mc = int_from_value(m.get(Value::from("min_count"))?)?;
        let c = m.get(Value::from("color"))?.as_str()?;
        let hex = c.trim_start_matches('#');
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(IconThreshold {
            min_count: mc,
            color: (r, g, b),
        })
    }

    pub fn to_value(&self) -> Value {
        let mut m = Mapping::new();
        m.insert(Value::from("min_count"), Value::from(self.min_count));
        let (r, g, b) = self.color;
        m.insert(
            Value::from("color"),
            Value::from(format!("#{r:02x}{g:02x}{b:02x}")),
        );
        Value::Mapping(m)
    }
}

fn int_from_value(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else {
                n.as_f64()
                    .filter(|f| f.is_finite())
                    .map(|f| f.trunc() as i64)
            }
        }
        Value::Bool(b) => Some(i64::from(*b)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn default_icon_thresholds() -> Vec<IconThreshold> {
    DEFAULT_THRESHOLDS
        .iter()
        .map(|&(min_count, color)| IconThreshold { min_count, color })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub window: Option<WindowGeometry>,
    pub hotkey: String,
    pub font_family: String,
    pub font_size: i64,
    pub icon_thresholds: Option<Vec<IconThreshold>>,
    pub backend: String,
    pub agentic_api_url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            window: None,
            hotkey: DEFAULT_HOTKEY.to_string(),
            font_family: DEFAULT_FONT_FAMILY.to_string(),
            font_size: DEFAULT_FONT_SIZE,
            icon_thresholds: None,
            backend: DEFAULT_BACKEND.to_string(),
            agentic_api_url: DEFAULT_AGENTIC_API_URL.to_string(),
        }
    }
}

impl Settings {
    /// Thresholds sorted ascending by `min_count`.
    pub fn resolved_icon_thresholds(&self) -> Vec<(i64, (u8, u8, u8))> {
        let mut thresholds = match &self.icon_thresholds {
            Some(ts) if !ts.is_empty() => ts.clone(),
            _ => default_icon_thresholds(),
        };
        thresholds.sort_by_key(|t| t.min_count);
        thresholds
            .into_iter()
            .map(|t| (t.min_count, t.color))
            .collect()
    }

    pub fn from_value(value: &Value) -> Self {
        let Some(d) = value.as_mapping() else {
            return Settings::default();
        };
        let window = d
            .get(Value::from("window"))
            .and_then(WindowGeometry::from_value);
        let hotkey = d
            .get(Value::from("hotkey"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_HOTKEY)
            .to_string();
        let font_family = d
            .get(Value::from("font_family"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_FONT_FAMILY)
            .to_string();
        let font_size = d
            .get(Value::from("font_size"))
            .and_then(|v| match v {
                Value::Number(n) => n
                    .as_i64()
                    .or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f.trunc() as i64)),
                _ => None,
            })
            .filter(|n| (6..=72).contains(n))
            .unwrap_or(DEFAULT_FONT_SIZE);

        let icon_thresholds = d
            .get(Value::from("icon_thresholds"))
            .and_then(Value::as_sequence)
            .map(|seq| {
                seq.iter()
                    .filter_map(IconThreshold::from_value)
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty());

        let backend = d
            .get(Value::from("backend"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_BACKEND)
            .to_string();
        let agentic_api_url = d
            .get(Value::from("agentic_api_url"))
            .or_else(|| d.get(Value::from("agentic_url")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_AGENTIC_API_URL)
            .trim_end_matches('/')
            .to_string();

        Settings {
            window,
            hotkey,
            font_family,
            font_size,
            icon_thresholds,
            backend,
            agentic_api_url,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut m = Mapping::new();
        m.insert(
            Value::from("window"),
            self.window
                .map(|w| w.to_value())
                .unwrap_or(Value::Null),
        );
        m.insert(Value::from("hotkey"), Value::from(self.hotkey.clone()));
        m.insert(
            Value::from("font_family"),
            Value::from(self.font_family.clone()),
        );
        m.insert(Value::from("font_size"), Value::from(self.font_size));
        m.insert(
            Value::from("icon_thresholds"),
            match &self.icon_thresholds {
                Some(ts) if !ts.is_empty() => Value::Sequence(
                    ts.iter().map(IconThreshold::to_value).collect(),
                ),
                _ => Value::Null,
            },
        );
        m.insert(Value::from("backend"), Value::from(self.backend.clone()));
        m.insert(
            Value::from("agentic_api_url"),
            Value::from(self.agentic_api_url.clone()),
        );
        Value::Mapping(m)
    }
}

fn parse_settings_text(text: &str) -> Settings {
    match serde_yaml::from_str::<Value>(text) {
        Ok(value) => Settings::from_value(&value),
        Err(_) => Settings::default(),
    }
}

pub fn load() -> Settings {
    let path = settings_file();
    if path.exists() {
        return match fs::read_to_string(&path) {
            Ok(text) => parse_settings_text(&text),
            Err(_) => Settings::default(),
        };
    }
    // Migrate the legacy JSON settings file once, preserving a backup.
    let legacy = legacy_json_file();
    if let Ok(text) = fs::read_to_string(&legacy) {
        if let Ok(value) = serde_yaml::from_str::<Value>(&text) {
            let parsed = Settings::from_value(&value);
            if save_yaml(&parsed).is_ok() {
                let backup = legacy.with_extension("json.bak");
                let _ = fs::rename(&legacy, backup);
            }
            return parsed;
        }
    }
    Settings::default()
}

fn dump(settings: &Settings) -> String {
    serde_yaml::to_string(&settings.to_value()).unwrap_or_default()
}

fn save_yaml(settings: &Settings) -> std::io::Result<()> {
    let tmp = settings_tmp();
    fs::write(&tmp, dump(settings))?;
    fs::rename(tmp, settings_file())
}

pub fn save(settings: &Settings) {
    let _ = save_yaml(settings);
}
