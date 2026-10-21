use super::*;

use serde::{Deserialize, Serialize};

/// CEF `cef_event_flags_t` bits. Documented here so key units do not depend on CEF.
pub const EVENTFLAG_SHIFT_DOWN: u32 = 1 << 1;
pub const EVENTFLAG_CONTROL_DOWN: u32 = 1 << 2;
pub const EVENTFLAG_ALT_DOWN: u32 = 1 << 3;
pub const EVENTFLAG_COMMAND_DOWN: u32 = 1 << 7;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}
impl KeyModifiers {
    /// CEF event flags for `KeyEvent.modifiers`.
    pub fn bits(&self) -> u32 {
        let mut bits = 0;
        if self.shift {
            bits |= EVENTFLAG_SHIFT_DOWN;
        }
        if self.control {
            bits |= EVENTFLAG_CONTROL_DOWN;
        }
        if self.alt {
            bits |= EVENTFLAG_ALT_DOWN;
        }
        if self.meta {
            bits |= EVENTFLAG_COMMAND_DOWN;
        }
        bits
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedKey {
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    ArrowLeft,
    ArrowUp,
    ArrowRight,
    ArrowDown,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Space,
    Function(u8),
    Character(char),
}
impl NamedKey {
    /// Windows virtual-key code (VK_*), sent with `native_key_code = 0`.
    pub fn virtual_key(&self) -> i32 {
        match self {
            Self::Enter => 0x0D,
            Self::Tab => 0x09,
            Self::Escape => 0x1B,
            Self::Backspace => 0x08,
            Self::Delete => 0x2E,
            Self::ArrowLeft => 0x25,
            Self::ArrowUp => 0x26,
            Self::ArrowRight => 0x27,
            Self::ArrowDown => 0x28,
            Self::Home => 0x24,
            Self::End => 0x23,
            Self::PageUp => 0x21,
            Self::PageDown => 0x22,
            Self::Insert => 0x2D,
            Self::Space => 0x20,
            Self::Function(n) => 0x6F + i32::from(*n),
            Self::Character(c) => c.to_ascii_uppercase() as i32 & 0xFF,
        }
    }
    /// Character that a bare press produces, before modifiers.
    pub fn character(&self) -> Option<char> {
        match self {
            Self::Enter => Some('\r'),
            Self::Space => Some(' '),
            Self::Character(c) => Some(*c),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyChord {
    pub key: NamedKey,
    pub modifiers: KeyModifiers,
}
impl KeyChord {
    /// Parse `Enter`, `Tab`, `Ctrl+A`, `Ctrl+Shift+A`, `F12`, printable `A-Z/0-9`.
    pub fn parse(input: &str) -> Result<Self, CommandError> {
        let tokens: Vec<&str> = input.split('+').collect();
        if tokens.is_empty() || tokens.iter().any(|t| t.is_empty()) {
            return Err(CommandError::invalid_key(input));
        }
        let key_token = tokens[tokens.len() - 1];
        let modifier_tokens = &tokens[..tokens.len() - 1];
        let mut modifiers = KeyModifiers::default();
        for token in modifier_tokens {
            match token.to_ascii_lowercase().as_str() {
                "shift" => modifiers.shift = true,
                "ctrl" | "control" => modifiers.control = true,
                "alt" => modifiers.alt = true,
                "meta" | "cmd" | "command" => modifiers.meta = true,
                _ => return Err(CommandError::invalid_key(input)),
            }
        }
        let key = parse_named_key(key_token).ok_or_else(|| CommandError::invalid_key(input))?;
        Ok(Self { key, modifiers })
    }
    /// Character to emit as a `CHAR` event, if this chord is text input.
    /// Control/Alt/Meta chords are shortcuts: they must not insert characters.
    pub fn text_character(&self) -> Option<char> {
        if self.modifiers.control || self.modifiers.alt || self.modifiers.meta {
            return None;
        }
        let base = self.key.character()?;
        if self.modifiers.shift {
            return Some(shifted_character(base));
        }
        Some(base)
    }
}
fn parse_named_key(token: &str) -> Option<NamedKey> {
    let lower = token.to_ascii_lowercase();
    let key = match lower.as_str() {
        "enter" | "return" => NamedKey::Enter,
        "tab" => NamedKey::Tab,
        "escape" | "esc" => NamedKey::Escape,
        "backspace" => NamedKey::Backspace,
        "delete" | "del" => NamedKey::Delete,
        "arrowleft" | "left" => NamedKey::ArrowLeft,
        "arrowup" | "up" => NamedKey::ArrowUp,
        "arrowright" | "right" => NamedKey::ArrowRight,
        "arrowdown" | "down" => NamedKey::ArrowDown,
        "home" => NamedKey::Home,
        "end" => NamedKey::End,
        "pageup" => NamedKey::PageUp,
        "pagedown" => NamedKey::PageDown,
        "insert" => NamedKey::Insert,
        "space" => NamedKey::Space,
        _ => {
            if let Some(number) = lower.strip_prefix('f')
                && let Ok(n) = number.parse::<u8>()
                && (1..=12).contains(&n)
            {
                NamedKey::Function(n)
            } else {
                let mut chars = token.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if c.is_ascii_alphanumeric() => NamedKey::Character(c),
                    _ => return None,
                }
            }
        }
    };
    Some(key)
}
/// US-layout shifted characters for printable `A-Z/0-9` chords.
fn shifted_character(c: char) -> char {
    match c {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        other => other.to_ascii_uppercase(),
    }
}
