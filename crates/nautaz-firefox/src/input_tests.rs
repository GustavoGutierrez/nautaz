use super::*;

const NONE: KeyModifiers = KeyModifiers {
    shift: false,
    control: false,
    alt: false,
    meta: false,
};

/// `+x` for a key that goes down, `-x` for one that goes up.
fn strokes(actions: &Value) -> Vec<String> {
    assert_eq!(actions[0]["type"], "key");
    actions[0]["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| {
            let sign = match action["type"].as_str().unwrap() {
                "keyDown" => "+",
                "keyUp" => "-",
                other => panic!("{other}"),
            };
            format!("{sign}{}", action["value"].as_str().unwrap())
        })
        .collect()
}

#[test]
fn m16_a_click_moves_presses_and_releases() {
    let actions = click(10, 20, MouseButton::Left, 1, NONE);
    assert_eq!(
        actions,
        json!([{
            "type": "pointer", "id": "mouse", "parameters": {"pointerType": "mouse"},
            "actions": [
                {"type": "pointerMove", "x": 10, "y": 20, "origin": "viewport"},
                {"type": "pointerDown", "button": 0},
                {"type": "pointerUp", "button": 0},
            ],
        }])
    );
}

#[test]
fn m16_buttons_and_counts() {
    let kinds = |button, count| {
        let actions = click(1, 1, button, count, NONE);
        let list = actions[0]["actions"].as_array().unwrap().clone();
        (list.len(), list[1]["button"].clone())
    };
    assert_eq!(kinds(MouseButton::Middle, 1), (3, json!(1)));
    assert_eq!(kinds(MouseButton::Right, 1), (3, json!(2)));
    assert_eq!(kinds(MouseButton::Left, 3), (7, json!(0)));
}

#[test]
fn m16_modifiers_are_held_around_the_whole_click() {
    let modifiers = KeyModifiers {
        shift: true,
        control: true,
        ..NONE
    };
    let actions = click(1, 1, MouseButton::Left, 2, modifiers);
    let kinds = |source: usize| -> Vec<String> {
        actions[source]["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| action["type"].as_str().unwrap().to_owned())
            .collect()
    };
    // Both sources advance together, one action per tick.
    assert_eq!(
        kinds(0),
        [
            "keyDown", "keyDown", "pause", "pause", "pause", "pause", "pause", "keyUp", "keyUp"
        ]
    );
    assert_eq!(
        kinds(1),
        [
            "pause",
            "pause",
            "pointerMove",
            "pointerDown",
            "pointerUp",
            "pointerDown",
            "pointerUp"
        ]
    );
}

/// Key events of two alternating sources, tick by tick.
fn typed(actions: &Value) -> Vec<String> {
    let sources: Vec<Value> = actions
        .as_array()
        .unwrap()
        .iter()
        .map(|source| json!([source]))
        .collect();
    let lists: Vec<Vec<Value>> = sources
        .iter()
        .map(|source| source[0]["actions"].as_array().unwrap().clone())
        .collect();
    let mut told = Vec::new();
    for tick in 0..lists.iter().map(Vec::len).max().unwrap() {
        let downs = told.len();
        for action in lists.iter().filter_map(|list| list.get(tick)) {
            match action["type"].as_str().unwrap() {
                "keyDown" => told.push(format!("+{}", action["value"].as_str().unwrap())),
                "keyUp" => told.push(format!("-{}", action["value"].as_str().unwrap())),
                "pause" => {}
                other => panic!("{other}"),
            }
        }
        let new = told[downs..].iter().filter(|key| key.starts_with('+'));
        assert!(
            new.count() <= 1,
            "the order of two keys of one tick is not certain"
        );
    }
    told
}

#[test]
fn m16_text_is_typed_character_by_character() {
    let groups = text("aÑa😀").unwrap();
    assert_eq!(groups.len(), 1);
    let told = typed(&groups[0]);
    let of = |sign: char| -> Vec<&str> {
        told.iter()
            .filter_map(|key| key.strip_prefix(sign))
            .collect()
    };
    assert_eq!(of('+'), ["a", "Ñ", "a", "😀"]);
    assert_eq!(told.len(), 8, "every key goes up again: {told:?}");
    for source in groups[0].as_array().unwrap() {
        assert!(
            source["actions"].as_array().unwrap().len() <= 5,
            "one tick per character"
        );
    }
    let long = text(&"x".repeat(TEXT_CHUNK * 2 + 1)).unwrap();
    assert_eq!(long.len(), 3);
    assert_eq!(typed(&long[2]), ["+x", "-x"]);
    assert!(text("").unwrap().is_empty());
}

#[test]
fn m16_text_never_becomes_a_special_key() {
    // U+E009 is Control for WebDriver, not a character.
    for special in ["\u{E009}a", "a\u{E007}", "\u{E05D}"] {
        assert!(text(special).unwrap_err().contains("private use"));
    }
    text("\u{E05E}\u{F8FF}").unwrap();
}

#[test]
fn m16_chords_hold_their_modifiers() {
    let pressed = |key: &str| strokes(&chord(key).unwrap());
    assert_eq!(
        pressed("Ctrl+A"),
        ["+\u{E009}", "+a", "-a", "-\u{E009}"],
        "a shortcut is the plain letter"
    );
    assert_eq!(
        pressed("Ctrl+Shift+z"),
        [
            "+\u{E008}",
            "+\u{E009}",
            "+Z",
            "-Z",
            "-\u{E009}",
            "-\u{E008}"
        ]
    );
    assert_eq!(pressed("a"), ["+a", "-a"]);
    assert_eq!(pressed("B"), ["+B", "-B"]);
    assert_eq!(pressed("Shift+1"), ["+\u{E008}", "+!", "-!", "-\u{E008}"]);
    assert_eq!(
        pressed("Alt+Meta+F5"),
        [
            "+\u{E00A}",
            "+\u{E03D}",
            "+\u{E035}",
            "-\u{E035}",
            "-\u{E03D}",
            "-\u{E00A}"
        ]
    );
}

#[test]
fn m16_every_named_key_has_its_code() {
    for (name, code) in [
        ("Enter", '\u{E006}'),
        ("Tab", '\u{E004}'),
        ("Escape", '\u{E00C}'),
        ("Backspace", '\u{E003}'),
        ("Delete", '\u{E017}'),
        ("Left", '\u{E012}'),
        ("Up", '\u{E013}'),
        ("Right", '\u{E014}'),
        ("Down", '\u{E015}'),
        ("Home", '\u{E011}'),
        ("End", '\u{E010}'),
        ("PageUp", '\u{E00E}'),
        ("PageDown", '\u{E00F}'),
        ("Insert", '\u{E016}'),
        ("Space", ' '),
        ("F1", '\u{E031}'),
        ("F12", '\u{E03C}'),
    ] {
        assert_eq!(
            strokes(&chord(name).unwrap()),
            [format!("+{code}"), format!("-{code}")],
            "{name}"
        );
    }
    assert!(chord("Hyper+x").is_err());
}
