//! `input.performActions` for the clicks, text and chords of the contract.

use nautaz_protocol::{KeyChord, KeyModifiers, MouseButton, NamedKey};
use serde_json::{Value, json};

/// Characters sent at a time, so a cancel is noticed between two groups.
pub const TEXT_CHUNK: usize = 256;

/// WebDriver gives the private use characters from here on to the special keys.
const SPECIAL: std::ops::RangeInclusive<char> = '\u{E000}'..='\u{E05D}';
const SHIFT: char = '\u{E008}';
const CONTROL: char = '\u{E009}';
const ALT: char = '\u{E00A}';
const META: char = '\u{E03D}';

fn down(key: char) -> Value {
    json!({"type": "keyDown", "value": key})
}

fn up(key: char) -> Value {
    json!({"type": "keyUp", "value": key})
}

fn keyboard(actions: Vec<Value>) -> Value {
    json!({"type": "key", "id": "keyboard", "actions": actions})
}

fn held(modifiers: KeyModifiers) -> Vec<char> {
    [
        (modifiers.shift, SHIFT),
        (modifiers.control, CONTROL),
        (modifiers.alt, ALT),
        (modifiers.meta, META),
    ]
    .into_iter()
    .filter_map(|(on, key)| on.then_some(key))
    .collect()
}

pub fn click(x: i32, y: i32, button: MouseButton, count: u32, modifiers: KeyModifiers) -> Value {
    let button = match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    let keys = held(modifiers);
    let pause = || json!({"type": "pause"});
    let mut pointer: Vec<Value> = keys.iter().map(|_| pause()).collect();
    pointer.push(json!({"type": "pointerMove", "x": x, "y": y, "origin": "viewport"}));
    for _ in 0..count {
        pointer.push(json!({"type": "pointerDown", "button": button}));
        pointer.push(json!({"type": "pointerUp", "button": button}));
    }
    let mut sources = Vec::new();
    if !keys.is_empty() {
        let mut actions: Vec<Value> = keys.iter().copied().map(down).collect();
        actions.resize_with(pointer.len(), pause);
        actions.extend(keys.iter().rev().copied().map(up));
        sources.push(keyboard(actions));
    }
    sources.push(json!({
        "type": "pointer",
        "id": "mouse",
        "parameters": {"pointerType": "mouse"},
        "actions": pointer,
    }));
    Value::Array(sources)
}

/// `text` in groups of [`TEXT_CHUNK`] characters.
pub fn text(text: &str) -> Result<Vec<Value>, String> {
    if text.chars().any(|c| SPECIAL.contains(&c)) {
        return Err("the text has private use characters Firefox takes for special keys".into());
    }
    let characters: Vec<char> = text.chars().collect();
    Ok(characters.chunks(TEXT_CHUNK).map(typed).collect())
}

/// Two keyboards by turns: one lets its key go while the other presses the next one, which
/// takes half the time of one after the other.
fn typed(characters: &[char]) -> Value {
    let mut turns = [Vec::new(), vec![json!({"type": "pause"})]];
    for (at, character) in characters.iter().enumerate() {
        turns[at % 2].extend([down(*character), up(*character)]);
    }
    let [first, mut second] = turns.map(keyboard);
    second["id"] = "keyboard-2".into();
    json!([first, second])
}

/// A chord as `press` takes it.
pub fn chord(key: &str) -> Result<Value, String> {
    let chord = KeyChord::parse(key).map_err(|error| error.message)?;
    let modifiers = chord.modifiers;
    let main = match chord.key {
        NamedKey::Enter => '\u{E006}',
        NamedKey::Tab => '\u{E004}',
        NamedKey::Escape => '\u{E00C}',
        NamedKey::Backspace => '\u{E003}',
        NamedKey::Delete => '\u{E017}',
        NamedKey::ArrowLeft => '\u{E012}',
        NamedKey::ArrowUp => '\u{E013}',
        NamedKey::ArrowRight => '\u{E014}',
        NamedKey::ArrowDown => '\u{E015}',
        NamedKey::Home => '\u{E011}',
        NamedKey::End => '\u{E010}',
        NamedKey::PageUp => '\u{E00E}',
        NamedKey::PageDown => '\u{E00F}',
        NamedKey::Insert => '\u{E016}',
        NamedKey::Space => ' ',
        NamedKey::Function(number) => char::from_u32(0xE030 + u32::from(number)).unwrap_or(' '),
        // What the key writes, or the plain letter of a shortcut.
        NamedKey::Character(c) => chord.text_character().unwrap_or(if modifiers.shift {
            c.to_ascii_uppercase()
        } else {
            c.to_ascii_lowercase()
        }),
    };
    let keys = held(modifiers);
    let mut actions: Vec<Value> = keys.iter().copied().map(down).collect();
    actions.extend([down(main), up(main)]);
    actions.extend(keys.iter().rev().copied().map(up));
    Ok(json!([keyboard(actions)]))
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
