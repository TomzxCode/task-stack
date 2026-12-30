//! Parse a user-friendly hotkey spec and convert it to a global hotkey.
//!
//! Format is a `+`-separated list of tokens, e.g. `ctrl+shift+t`, `alt+f1`,
//! `cmd+space`, or `super+/`.

use std::collections::BTreeSet;
use std::fmt;

use global_hotkey::hotkey::{Code, HotKey, Modifiers};

const PUNCTUATION: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Modifier {
    Ctrl,
    Shift,
    Alt,
    Cmd,
}

impl Modifier {
    pub fn pretty(self) -> &'static str {
        match self {
            Modifier::Ctrl => "Ctrl",
            Modifier::Shift => "Shift",
            Modifier::Alt => "Alt",
            Modifier::Cmd => "Cmd",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NamedKey {
    Space,
    Tab,
    Enter,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    Backspace,
}

impl NamedKey {
    fn from_token(token: &str) -> Option<Self> {
        Some(match token {
            "space" => NamedKey::Space,
            "tab" => NamedKey::Tab,
            "enter" | "return" => NamedKey::Enter,
            "esc" | "escape" => NamedKey::Escape,
            "up" => NamedKey::Up,
            "down" => NamedKey::Down,
            "left" => NamedKey::Left,
            "right" => NamedKey::Right,
            "home" => NamedKey::Home,
            "end" => NamedKey::End,
            "page_up" | "pageup" => NamedKey::PageUp,
            "page_down" | "pagedown" => NamedKey::PageDown,
            "insert" => NamedKey::Insert,
            "delete" => NamedKey::Delete,
            "backspace" => NamedKey::Backspace,
            _ => return None,
        })
    }

    pub fn code(self) -> Code {
        match self {
            NamedKey::Space => Code::Space,
            NamedKey::Tab => Code::Tab,
            NamedKey::Enter => Code::Enter,
            NamedKey::Escape => Code::Escape,
            NamedKey::Up => Code::ArrowUp,
            NamedKey::Down => Code::ArrowDown,
            NamedKey::Left => Code::ArrowLeft,
            NamedKey::Right => Code::ArrowRight,
            NamedKey::Home => Code::Home,
            NamedKey::End => Code::End,
            NamedKey::PageUp => Code::PageUp,
            NamedKey::PageDown => Code::PageDown,
            NamedKey::Insert => Code::Insert,
            NamedKey::Delete => Code::Delete,
            NamedKey::Backspace => Code::Backspace,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Named(NamedKey),
    Function(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeySpec {
    pub modifiers: BTreeSet<Modifier>,
    pub key: Key,
    pub pretty: String,
}

impl HotkeySpec {
    pub fn has_modifier(&self, modifier: Modifier) -> bool {
        self.modifiers.contains(&modifier)
    }

    /// Apple virtual key code used as a fallback when Ctrl masks character
    /// translation on macOS.
    pub fn apple_vk(&self) -> Option<u32> {
        let Key::Char(ch) = self.key else {
            return None;
        };
        let vk = match ch {
            'a' => 0x00,
            's' => 0x01,
            'd' => 0x02,
            'f' => 0x03,
            'h' => 0x04,
            'g' => 0x05,
            'z' => 0x06,
            'x' => 0x07,
            'c' => 0x08,
            'v' => 0x09,
            'b' => 0x0B,
            'q' => 0x0C,
            'w' => 0x0D,
            'e' => 0x0E,
            'r' => 0x0F,
            'y' => 0x10,
            't' => 0x11,
            '1' => 0x12,
            '2' => 0x13,
            '3' => 0x14,
            '4' => 0x15,
            '6' => 0x16,
            '5' => 0x17,
            '=' => 0x18,
            '9' => 0x19,
            '7' => 0x1A,
            '-' => 0x1B,
            '8' => 0x1C,
            '0' => 0x1D,
            ']' => 0x1E,
            'o' => 0x1F,
            'u' => 0x20,
            '[' => 0x21,
            'i' => 0x22,
            'p' => 0x23,
            'l' => 0x25,
            'j' => 0x26,
            '\'' => 0x27,
            'k' => 0x28,
            ';' => 0x29,
            '\\' => 0x2A,
            ',' => 0x2B,
            '/' => 0x2C,
            'n' => 0x2D,
            'm' => 0x2E,
            '.' => 0x2F,
            '`' => 0x32,
            _ => return None,
        };
        Some(vk)
    }

    pub fn matches_char(&self, ch: char) -> bool {
        match self.key {
            Key::Char(expected) => ch.to_ascii_lowercase() == expected,
            _ => false,
        }
    }

    pub fn matches_named(&self, named: NamedKey) -> bool {
        self.key == Key::Named(named)
    }

    /// Convert to the platform hotkeys used by `global-hotkey`. This includes
    /// numpad aliases for character keys so both main-keyboard and numpad
    /// inputs trigger the same shortcut.
    pub fn to_global_hotkeys(&self) -> Vec<HotKey> {
        let mut base_mods = Modifiers::empty();
        for modifier in &self.modifiers {
            match modifier {
                Modifier::Ctrl => base_mods |= Modifiers::CONTROL,
                Modifier::Shift => base_mods |= Modifiers::SHIFT,
                Modifier::Alt => base_mods |= Modifiers::ALT,
                Modifier::Cmd => base_mods |= Modifiers::SUPER,
            }
        }
        let mut result = Vec::new();
        for (code, extra_shift) in key_to_codes(self.key) {
            let mut mods = base_mods;
            if extra_shift {
                mods |= Modifiers::SHIFT;
            }
            let hotkey = HotKey::new(Some(mods), code);
            if !result.contains(&hotkey) {
                result.push(hotkey);
            }
        }
        result
    }

    pub fn to_global_hotkey(&self) -> Option<HotKey> {
        self.to_global_hotkeys().into_iter().next()
    }
}

fn numpad_code_for_char(ch: char) -> Option<Code> {
    Some(match ch {
        '0' => Code::Numpad0,
        '1' => Code::Numpad1,
        '2' => Code::Numpad2,
        '3' => Code::Numpad3,
        '4' => Code::Numpad4,
        '5' => Code::Numpad5,
        '6' => Code::Numpad6,
        '7' => Code::Numpad7,
        '8' => Code::Numpad8,
        '9' => Code::Numpad9,
        '.' => Code::NumpadDecimal,
        '/' => Code::NumpadDivide,
        '*' => Code::NumpadMultiply,
        '-' => Code::NumpadSubtract,
        '+' => Code::NumpadAdd,
        _ => return None,
    })
}

fn key_to_codes(key: Key) -> Vec<(Code, bool)> {
    let Some(primary) = key_to_code(key) else {
        return Vec::new();
    };
    let mut codes = vec![primary];
    match key {
        Key::Named(NamedKey::Enter) => {
            codes.push((Code::NumpadEnter, false));
        }
        Key::Char(ch) => {
            if let Some(code) = numpad_code_for_char(ch) {
                codes.push((code, false));
            }
        }
        _ => {}
    }
    codes
}

fn key_to_code(key: Key) -> Option<(Code, bool)> {
    Some(match key {
        Key::Named(named) => (named.code(), false),
        Key::Function(n) => {
            let code = match n {
                1 => Code::F1,
                2 => Code::F2,
                3 => Code::F3,
                4 => Code::F4,
                5 => Code::F5,
                6 => Code::F6,
                7 => Code::F7,
                8 => Code::F8,
                9 => Code::F9,
                10 => Code::F10,
                11 => Code::F11,
                12 => Code::F12,
                13 => Code::F13,
                14 => Code::F14,
                15 => Code::F15,
                16 => Code::F16,
                17 => Code::F17,
                18 => Code::F18,
                19 => Code::F19,
                20 => Code::F20,
                21 => Code::F21,
                22 => Code::F22,
                23 => Code::F23,
                24 => Code::F24,
                _ => return None,
            };
            (code, false)
        }
        Key::Char(ch) => match ch {
            'a' => (Code::KeyA, false),
            'b' => (Code::KeyB, false),
            'c' => (Code::KeyC, false),
            'd' => (Code::KeyD, false),
            'e' => (Code::KeyE, false),
            'f' => (Code::KeyF, false),
            'g' => (Code::KeyG, false),
            'h' => (Code::KeyH, false),
            'i' => (Code::KeyI, false),
            'j' => (Code::KeyJ, false),
            'k' => (Code::KeyK, false),
            'l' => (Code::KeyL, false),
            'm' => (Code::KeyM, false),
            'n' => (Code::KeyN, false),
            'o' => (Code::KeyO, false),
            'p' => (Code::KeyP, false),
            'q' => (Code::KeyQ, false),
            'r' => (Code::KeyR, false),
            's' => (Code::KeyS, false),
            't' => (Code::KeyT, false),
            'u' => (Code::KeyU, false),
            'v' => (Code::KeyV, false),
            'w' => (Code::KeyW, false),
            'x' => (Code::KeyX, false),
            'y' => (Code::KeyY, false),
            'z' => (Code::KeyZ, false),
            '0' => (Code::Digit0, false),
            '1' => (Code::Digit1, false),
            '2' => (Code::Digit2, false),
            '3' => (Code::Digit3, false),
            '4' => (Code::Digit4, false),
            '5' => (Code::Digit5, false),
            '6' => (Code::Digit6, false),
            '7' => (Code::Digit7, false),
            '8' => (Code::Digit8, false),
            '9' => (Code::Digit9, false),
            ' ' => (Code::Space, false),
            '`' => (Code::Backquote, false),
            '-' => (Code::Minus, false),
            '=' => (Code::Equal, false),
            '[' => (Code::BracketLeft, false),
            ']' => (Code::BracketRight, false),
            '\\' => (Code::Backslash, false),
            ';' => (Code::Semicolon, false),
            '\'' => (Code::Quote, false),
            ',' => (Code::Comma, false),
            '.' => (Code::Period, false),
            '/' => (Code::Slash, false),
            // Shifted punctuation maps to the physical key plus Shift.
            '!' => (Code::Digit1, true),
            '@' => (Code::Digit2, true),
            '#' => (Code::Digit3, true),
            '$' => (Code::Digit4, true),
            '%' => (Code::Digit5, true),
            '^' => (Code::Digit6, true),
            '&' => (Code::Digit7, true),
            '*' => (Code::Digit8, true),
            '(' => (Code::Digit9, true),
            ')' => (Code::Digit0, true),
            '_' => (Code::Minus, true),
            '+' => (Code::Equal, true),
            '{' => (Code::BracketLeft, true),
            '}' => (Code::BracketRight, true),
            '|' => (Code::Backslash, true),
            ':' => (Code::Semicolon, true),
            '"' => (Code::Quote, true),
            '<' => (Code::Comma, true),
            '>' => (Code::Period, true),
            '?' => (Code::Slash, true),
            '~' => (Code::Backquote, true),
            _ => return None,
        },
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyParseError(pub String);

impl fmt::Display for HotkeyParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HotkeyParseError {}

fn modifier_alias(token: &str) -> Option<Modifier> {
    Some(match token {
        "ctrl" | "control" => Modifier::Ctrl,
        "shift" => Modifier::Shift,
        "alt" | "option" | "opt" => Modifier::Alt,
        "cmd" | "command" | "super" | "win" | "meta" => Modifier::Cmd,
        _ => return None,
    })
}

fn title_case(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut new_word = true;
    for ch in token.chars() {
        if new_word && ch.is_alphabetic() {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
        new_word = !ch.is_alphabetic() && !ch.is_numeric();
    }
    out
}

pub fn parse(spec: &str) -> Result<HotkeySpec, HotkeyParseError> {
    if spec.trim().is_empty() {
        return Err(HotkeyParseError("empty hotkey spec".to_string()));
    }

    let parts: Vec<String> = spec
        .split('+')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(HotkeyParseError(format!(
            "could not parse hotkey: {spec:?}"
        )));
    }

    let mut modifiers = BTreeSet::new();
    let mut key_token: Option<String> = None;
    let mut pretty_parts: Vec<String> = Vec::new();

    for token in parts {
        if let Some(modifier) = modifier_alias(&token) {
            modifiers.insert(modifier);
            pretty_parts.push(modifier.pretty().to_string());
            continue;
        }
        if let Some(existing) = &key_token {
            return Err(HotkeyParseError(format!(
                "hotkey {spec:?} has more than one non-modifier key (saw {existing:?} and {token:?})"
            )));
        }
        pretty_parts.push(if token.chars().count() == 1 {
            token.clone()
        } else {
            title_case(&token)
        });
        key_token = Some(token);
    }

    let Some(key_token) = key_token else {
        return Err(HotkeyParseError(format!(
            "hotkey {spec:?} is missing a non-modifier key"
        )));
    };

    if modifiers.is_empty() {
        return Err(HotkeyParseError(format!(
            "hotkey {spec:?} must include at least one modifier"
        )));
    }

    let pretty = pretty_parts.join("+");

    if let Some(named) = NamedKey::from_token(&key_token) {
        return Ok(HotkeySpec {
            modifiers,
            key: Key::Named(named),
            pretty,
        });
    }

    if key_token.len() > 1 && key_token.starts_with('f') && key_token[1..].chars().all(|c| c.is_ascii_digit()) {
        if let Ok(n) = key_token[1..].parse::<u8>() {
            if (1..=24).contains(&n) {
                return Ok(HotkeySpec {
                    modifiers,
                    key: Key::Function(n),
                    pretty,
                });
            }
        }
    }

    if key_token.chars().count() == 1 {
        let ch = key_token.chars().next().unwrap();
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || PUNCTUATION.contains(ch) {
            return Ok(HotkeySpec {
                modifiers,
                key: Key::Char(ch),
                pretty,
            });
        }
    }

    Err(HotkeyParseError(format!(
        "unrecognized key token {key_token:?} in hotkey {spec:?}"
    )))
}

pub fn parse_or_default(spec: &str, default: &str) -> HotkeySpec {
    parse(spec).unwrap_or_else(|_| parse(default).expect("default hotkey must parse"))
}
