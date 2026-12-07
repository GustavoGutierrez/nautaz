//! Spec 041 R2: which `@font-face` the CSS font matching algorithm selects for a declared
//! weight/style/stretch, whether the face is variable, and whether Chromium synthesizes
//! bold or italic. Pure logic; the Canopy runtime collects the faces (`document.fonts` and
//! the readable `@font-face` rules) and the computed style.
//!
//! Matching follows CSS Fonts 4 §5.2 (font-stretch first, then font-style, then
//! font-weight; a face whose descriptor range contains the requested value matches
//! exactly), the order Blink's `FontSelectionAlgorithm::IsBetterMatchForRequest` uses.
//! Synthesis follows Blink's `CSSSegmentedFontFace::GetFontData`: synthetic bold when the
//! selected face's maximum weight is below `kBoldThreshold` (600) and the request is at
//! least 600; synthetic italic when the face's maximum slope is below `kItalicSlopeValue`
//! (14) and the request is at least 14; both only if `font-synthesis` allows them.
//!
//! `unicode-range` (Google Fonts declares one rule per subset per weight): Blink groups the
//! faces with the same weight/style/stretch descriptors into one `CSSSegmentedFontFace`,
//! picks the group with the algorithm above, and inside the group uses, for each
//! character, the last declared face whose range covers it; a character no face of the
//! group covers falls back to the next family of the stack.

use serde_json::{Value, json};

/// Blink `kBoldThreshold`.
pub const SYNTHETIC_BOLD_THRESHOLD: f64 = 600.0;
/// Blink `kItalicSlopeValue`: the slope of `italic` and of a bare `oblique`.
pub const ITALIC_SLOPE: f64 = 14.0;

/// One candidate face of the family (descriptor ranges, inclusive).
#[derive(Debug, Clone, PartialEq)]
pub struct FontFaceInfo {
    pub weight: (f64, f64),
    pub slope: (f64, f64),
    pub stretch: (f64, f64),
    /// First `src` URL (already redacted by the caller), when the rule was readable.
    pub src: Option<String>,
    /// `document.fonts` status: `unloaded`, `loading`, `loaded` or `error`.
    pub status: Option<String>,
    /// `unicode-range` as inclusive code point ranges; `None` = every code point.
    pub unicode_range: Option<Vec<(u32, u32)>>,
}

/// Highest code point of `unicode-range`.
const MAX_CODE_POINT: u32 = 0x10FFFF;

/// `unicode-range` descriptor: comma-separated `U+XXXX`, `U+XXXX-YYYY` or `U+4??`.
pub fn parse_unicode_range(value: &str) -> Option<Vec<(u32, u32)>> {
    let hex = |digits: &str| -> Option<u32> {
        (!digits.is_empty() && digits.len() <= 6)
            .then(|| u32::from_str_radix(digits, 16).ok())
            .flatten()
            .filter(|cp| *cp <= MAX_CODE_POINT)
    };
    let mut ranges = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        let body = part
            .strip_prefix("U+")
            .or_else(|| part.strip_prefix("u+"))?;
        let range = if let Some((from, to)) = body.split_once('-') {
            (hex(from)?, hex(to)?)
        } else if body.contains('?') {
            let digits = body.trim_end_matches('?');
            if digits.contains('?') || body.len() > 6 {
                return None;
            }
            let wild = (body.len() - digits.len()) as u32;
            let base = if digits.is_empty() { 0 } else { hex(digits)? };
            let lo = base << (4 * wild);
            (lo, (lo | ((1u32 << (4 * wild)) - 1)).min(MAX_CODE_POINT))
        } else {
            let cp = hex(body)?;
            (cp, cp)
        };
        if range.0 > range.1 {
            return None;
        }
        ranges.push(range);
    }
    (!ranges.is_empty()).then_some(ranges)
}

fn covers(face: &FontFaceInfo, code_point: u32) -> bool {
    face.unicode_range.as_ref().is_none_or(|ranges| {
        ranges
            .iter()
            .any(|(lo, hi)| (*lo..=*hi).contains(&code_point))
    })
}

fn unicode_range_text(ranges: &[(u32, u32)]) -> String {
    ranges
        .iter()
        .map(|(lo, hi)| {
            if lo == hi {
                format!("U+{lo:04X}")
            } else {
                format!("U+{lo:04X}-{hi:04X}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The computed font request of the element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontRequest {
    pub weight: f64,
    pub slope: f64,
    pub stretch: f64,
}

/// `font-weight` descriptor: `400`, `bold`, `normal`, a range `100 900` or `auto`.
pub fn parse_face_weight(value: &str) -> Option<(f64, f64)> {
    let one = |token: &str| -> Option<f64> {
        match token {
            "normal" => Some(400.0),
            "bold" => Some(700.0),
            other => other
                .parse::<f64>()
                .ok()
                .filter(|w| (1.0..=1000.0).contains(w)),
        }
    };
    range(value.trim(), one, (1.0, 1000.0))
}

fn range(value: &str, one: impl Fn(&str) -> Option<f64>, auto: (f64, f64)) -> Option<(f64, f64)> {
    let tokens: Vec<&str> = value.split_whitespace().collect();
    match tokens.as_slice() {
        ["auto"] => Some(auto),
        [single] => one(single).map(|v| (v, v)),
        [a, b] => {
            let (a, b) = (one(a)?, one(b)?);
            Some((a.min(b), a.max(b)))
        }
        _ => None,
    }
}

fn angle(token: &str) -> Option<f64> {
    token
        .strip_suffix("deg")
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| (-90.0..=90.0).contains(value))
}

/// `font-style` descriptor: `normal`, `italic`, `oblique`, `oblique 10deg [20deg]`.
pub fn parse_face_style(value: &str) -> Option<(f64, f64)> {
    let tokens: Vec<&str> = value.split_whitespace().collect();
    match tokens.as_slice() {
        ["normal"] => Some((0.0, 0.0)),
        ["italic"] | ["oblique"] => Some((ITALIC_SLOPE, ITALIC_SLOPE)),
        ["oblique", a] => angle(a).map(|a| (a, a)),
        ["oblique", a, b] => {
            let (a, b) = (angle(a)?, angle(b)?);
            Some((a.min(b), a.max(b)))
        }
        ["auto"] => Some((-90.0, 90.0)),
        _ => None,
    }
}

fn stretch_value(token: &str) -> Option<f64> {
    Some(match token {
        "ultra-condensed" => 50.0,
        "extra-condensed" => 62.5,
        "condensed" => 75.0,
        "semi-condensed" => 87.5,
        "normal" => 100.0,
        "semi-expanded" => 112.5,
        "expanded" => 125.0,
        "extra-expanded" => 150.0,
        "ultra-expanded" => 200.0,
        other => other
            .strip_suffix('%')?
            .parse::<f64>()
            .ok()
            .filter(|value| *value > 0.0)?,
    })
}

/// `font-stretch` descriptor: a keyword, a percentage or a range of percentages.
pub fn parse_face_stretch(value: &str) -> Option<(f64, f64)> {
    range(value.trim(), stretch_value, (50.0, 200.0))
}

/// The request from computed `font-weight`, `font-style` and `font-stretch`.
pub fn font_request(weight: &str, style: &str, stretch: &str) -> FontRequest {
    FontRequest {
        weight: parse_face_weight(weight).map_or(400.0, |(lo, _)| lo),
        slope: parse_face_style(style).map_or(0.0, |(lo, _)| lo),
        stretch: parse_face_stretch(stretch).map_or(100.0, |(lo, _)| lo),
    }
}

/// `(tier, distance)`: lower is better; tier 0 = the range contains the request.
type Key = (u8, f64);

fn weight_key(wanted: f64, (lo, hi): (f64, f64)) -> Key {
    if (lo..=hi).contains(&wanted) {
        return (0, 0.0);
    }
    if (400.0..=500.0).contains(&wanted) {
        if lo > wanted && lo <= 500.0 {
            (1, lo - wanted)
        } else if hi < wanted {
            (2, wanted - hi)
        } else {
            (3, lo - wanted)
        }
    } else if wanted < 400.0 {
        if hi < wanted {
            (1, wanted - hi)
        } else {
            (2, lo - wanted)
        }
    } else if lo > wanted {
        (1, lo - wanted)
    } else {
        (2, wanted - hi)
    }
}

fn slope_key(wanted: f64, (lo, hi): (f64, f64)) -> Key {
    if (lo..=hi).contains(&wanted) {
        return (0, 0.0);
    }
    if wanted < 0.0 {
        // Mirror image of the positive side.
        return slope_key(-wanted, (-hi, -lo));
    }
    if wanted >= ITALIC_SLOPE {
        // Steeper first (ascending), then flatter down to upright, then backward slopes.
        if lo > wanted {
            (1, lo - wanted)
        } else if hi >= 0.0 {
            (2, wanted - hi)
        } else {
            (3, wanted - hi)
        }
    } else if hi < wanted && hi >= 0.0 {
        // Upright or slight oblique: flatter first, then steeper, then backward.
        (1, wanted - hi)
    } else if lo > wanted {
        (2, lo - wanted)
    } else {
        (3, wanted - hi)
    }
}

fn stretch_key(wanted: f64, (lo, hi): (f64, f64)) -> Key {
    if (lo..=hi).contains(&wanted) {
        return (0, 0.0);
    }
    if wanted <= 100.0 {
        if hi < wanted {
            (1, wanted - hi)
        } else {
            (2, lo - wanted)
        }
    } else if lo > wanted {
        (1, lo - wanted)
    } else {
        (2, wanted - hi)
    }
}

fn better(a: Key, b: Key) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
}

/// Index of the face the matching algorithm selects (`None` without faces).
pub fn select_font_face(request: FontRequest, faces: &[FontFaceInfo]) -> Option<usize> {
    faces
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            better(
                stretch_key(request.stretch, a.stretch),
                stretch_key(request.stretch, b.stretch),
            )
            .then(better(
                slope_key(request.slope, a.slope),
                slope_key(request.slope, b.slope),
            ))
            .then(better(
                weight_key(request.weight, a.weight),
                weight_key(request.weight, b.weight),
            ))
        })
        .map(|(index, _)| index)
}

/// `(bold, italic)` Chromium synthesizes for `face` (each gated by `font-synthesis`).
pub fn font_synthesis(
    request: FontRequest,
    face: &FontFaceInfo,
    allow_bold: bool,
    allow_italic: bool,
) -> (bool, bool) {
    (
        allow_bold
            && face.weight.1 < SYNTHETIC_BOLD_THRESHOLD
            && request.weight >= SYNTHETIC_BOLD_THRESHOLD,
        allow_italic && face.slope.1 < ITALIC_SLOPE && request.slope >= ITALIC_SLOPE,
    )
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn range_text(range: (f64, f64), unit: &str) -> String {
    if range.0 == range.1 {
        format!("{}{unit}", number(range.0))
    } else {
        format!("{}{unit} {}{unit}", number(range.0), number(range.1))
    }
}

fn style_text(slope: (f64, f64)) -> String {
    match slope {
        (lo, hi) if lo == 0.0 && hi == 0.0 => "normal".into(),
        (lo, hi) if lo == ITALIC_SLOPE && hi == ITALIC_SLOPE => "italic".into(),
        range => format!("oblique {}", range_text(range, "deg")),
    }
}

fn face_json(face: &FontFaceInfo) -> Value {
    json!({
        "weight": range_text(face.weight, ""),
        "style": style_text(face.slope),
        "stretch": range_text(face.stretch, "%"),
        "variable": face.weight.0 < face.weight.1,
        "src": face.src,
        "status": face.status,
        "unicodeRange": face.unicode_range.as_deref().map(unicode_range_text),
    })
}

fn same_descriptors(a: &FontFaceInfo, b: &FontFaceInfo) -> bool {
    a.weight == b.weight && a.slope == b.slope && a.stretch == b.stretch
}

fn is_loaded(face: &FontFaceInfo) -> bool {
    face.status.as_deref() == Some("loaded")
}

/// The face Blink uses for most of `text` inside the descriptor group of `best`, and every
/// face of the group the text uses (declaration order). With no text, the best loaded face
/// of the group (or `best`).
fn faces_for_text(
    faces: &[FontFaceInfo],
    best: usize,
    text: &[u32],
) -> (Option<usize>, Vec<usize>) {
    let group: Vec<usize> = (0..faces.len())
        .filter(|&i| same_descriptors(&faces[i], &faces[best]))
        .collect();
    if text.is_empty() {
        let loaded = group.iter().rev().copied().find(|&i| is_loaded(&faces[i]));
        return (Some(loaded.unwrap_or(best)), Vec::new());
    }
    let mut uses = vec![0usize; faces.len()];
    for &cp in text {
        // The last declared face that covers the character renders it.
        if let Some(&i) = group.iter().rev().find(|&&i| covers(&faces[i], cp)) {
            uses[i] += 1;
        }
    }
    let used: Vec<usize> = group.iter().copied().filter(|&i| uses[i] > 0).collect();
    let selected = used
        .iter()
        .copied()
        .max_by_key(|&i| (uses[i], is_loaded(&faces[i]), i));
    (selected, used)
}

/// Report of `canopy font` `matching`: faces, the selected one, `variable`,
/// `synthesized`, `mismatch` and a short `note`.
pub fn font_match_report(
    family: Option<&str>,
    request: FontRequest,
    faces: &[FontFaceInfo],
    allow_bold: bool,
    allow_italic: bool,
) -> Value {
    font_match_report_for_text(family, request, faces, &[], allow_bold, allow_italic)
}

/// [`font_match_report`] for the code points of the element's text (bounded by the
/// caller): `unicode-range` decides which face of the chosen descriptor group renders it.
/// Adds `selectedFaces` (every face the text uses) when `text` is not empty.
pub fn font_match_report_for_text(
    family: Option<&str>,
    request: FontRequest,
    faces: &[FontFaceInfo],
    text: &[u32],
    allow_bold: bool,
    allow_italic: bool,
) -> Value {
    let request_json = json!({
        "weight": request.weight,
        "style": style_text((request.slope, request.slope)),
        "stretch": format!("{}%", number(request.stretch)),
    });
    let Some(best) = select_font_face(request, faces) else {
        return json!({
            "family": family,
            "request": request_json,
            "faces": [],
            "selected": null,
            "variable": false,
            "synthesized": {"bold": false, "italic": false},
            "mismatch": false,
            "note": format!(
                "no @font-face for {}: a system font (the platform picks the face and may synthesize)",
                family.unwrap_or("the family")
            ),
        });
    };
    let (selected_index, used) = faces_for_text(faces, best, text);
    let faces_json = |selected: Option<usize>| -> Vec<Value> {
        faces
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let mut value = face_json(f);
                value["selected"] = json!(Some(i) == selected);
                value
            })
            .collect()
    };
    let Some(index) = selected_index else {
        return json!({
            "family": family,
            "request": request_json,
            "faces": faces_json(None),
            "selected": null,
            "selectedFaces": [],
            "variable": false,
            "synthesized": {"bold": false, "italic": false},
            "mismatch": true,
            "note": format!(
                "no {} face of {} covers the text (unicode-range): the next family of the stack renders it",
                range_text(faces[best].weight, ""),
                family.unwrap_or("the family")
            ),
        });
    };
    let face = &faces[index];
    let (bold, italic) = font_synthesis(request, face, allow_bold, allow_italic);
    let weight_covered = (face.weight.0..=face.weight.1).contains(&request.weight);
    let slope_covered = (face.slope.0..=face.slope.1).contains(&request.slope);
    let variable = face.weight.0 < face.weight.1 && weight_covered;
    let mut notes: Vec<String> = Vec::new();
    if variable {
        notes.push(format!(
            "variable face {} covers weight {}",
            range_text(face.weight, ""),
            number(request.weight)
        ));
    } else if !weight_covered {
        notes.push(format!(
            "declared weight {} has no face; the nearest available face is {}",
            number(request.weight),
            range_text(face.weight, "")
        ));
    }
    if bold {
        notes.push(format!(
            "Chromium synthesizes bold (face {} < 600)",
            range_text(face.weight, "")
        ));
    }
    if !slope_covered {
        if italic {
            notes.push("no italic or oblique face: Chromium synthesizes italic (slanted)".into());
        } else {
            notes.push(format!(
                "declared {} matched a {} face",
                style_text((request.slope, request.slope)),
                style_text(face.slope)
            ));
        }
    }
    let mismatch = !weight_covered || !slope_covered || bold || italic;
    if notes.is_empty() {
        notes.push("the declared weight and style have their own face".into());
    }
    let mut selected = face_json(face);
    selected["index"] = json!(index);
    let uncovered = text
        .iter()
        .filter(|&&cp| {
            !faces
                .iter()
                .any(|f| same_descriptors(f, face) && covers(f, cp))
        })
        .count();
    if uncovered > 0 {
        notes.push(format!(
            "{uncovered} character(s) outside every unicode-range of this face fall back to the next family"
        ));
    }
    let mut report = json!({
        "family": family,
        "request": request_json,
        "faces": faces_json(Some(index)),
        "selected": selected,
        "variable": variable,
        "synthesized": {"bold": bold, "italic": italic},
        "mismatch": mismatch,
        "note": notes.join("; "),
    });
    if !text.is_empty() {
        report["selectedFaces"] = json!(used);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(weight: &str, style: &str) -> FontFaceInfo {
        FontFaceInfo {
            weight: parse_face_weight(weight).unwrap(),
            slope: parse_face_style(style).unwrap(),
            stretch: (100.0, 100.0),
            src: Some(format!("https://example.test/f-{weight}.woff2")),
            status: Some("loaded".into()),
            unicode_range: None,
        }
    }

    fn subset(weight: &str, range: &str, status: &str) -> FontFaceInfo {
        FontFaceInfo {
            unicode_range: Some(parse_unicode_range(range).unwrap()),
            status: Some(status.into()),
            ..face(weight, "normal")
        }
    }

    fn code_points(text: &str) -> Vec<u32> {
        text.chars().map(u32::from).collect()
    }

    #[test]
    fn s041_unicode_range_parses_ranges_singles_and_wildcards() {
        assert_eq!(
            parse_unicode_range("U+0000-00FF, U+0131, U+4??"),
            Some(vec![(0x0, 0xFF), (0x131, 0x131), (0x400, 0x4FF)])
        );
        assert_eq!(
            parse_unicode_range("u+0400-045f"),
            Some(vec![(0x400, 0x45F)])
        );
        assert_eq!(parse_unicode_range("U+0-10FFFF"), Some(vec![(0, 0x10FFFF)]));
        assert_eq!(parse_unicode_range("latin"), None);
        assert_eq!(parse_unicode_range("U+00FF-0000"), None);
        assert_eq!(parse_unicode_range(""), None);
    }

    #[test]
    fn s041_unicode_range_subsets_select_the_face_that_covers_the_text() {
        // Google Fonts: one rule per subset per weight, declared cyrillic first.
        const CYRILLIC: &str = "U+0301, U+0400-045F, U+0490-0491, U+04B0-04B1, U+2116";
        const LATIN: &str = "U+0000-00FF, U+0131, U+0152-0153, U+2000-206F";
        let faces = [
            subset("400", CYRILLIC, "unloaded"),
            subset("400", LATIN, "loaded"),
            subset("600", CYRILLIC, "unloaded"),
            subset("600", LATIN, "loaded"),
        ];
        let report = font_match_report_for_text(
            Some("Manrope"),
            request(600.0, "normal"),
            &faces,
            &code_points("Universes"),
            true,
            true,
        );
        assert_eq!(report["selected"]["index"], 3, "{report}");
        assert_eq!(report["selected"]["status"], "loaded");
        assert_eq!(report["selectedFaces"], json!([3]));
        assert_eq!(report["mismatch"], false);
        assert_eq!(report["faces"][2]["selected"], false);
        assert_eq!(report["faces"][3]["selected"], true);
        assert!(
            report["faces"][3]["unicodeRange"]
                .as_str()
                .unwrap()
                .contains("U+0000-00FF")
        );

        // Mixed text uses both subsets; the selection is the face of most characters.
        let mixed = font_match_report_for_text(
            Some("Manrope"),
            request(600.0, "normal"),
            &faces,
            &code_points("Мир ab"),
            true,
            true,
        );
        assert_eq!(mixed["selectedFaces"], json!([2, 3]), "{mixed}");
        assert_eq!(mixed["selected"]["index"], 3);

        // No face of the chosen weight covers the text: nothing is selected from the family.
        let greek = font_match_report_for_text(
            Some("Manrope"),
            request(600.0, "normal"),
            &faces,
            &code_points("αβγ"),
            true,
            true,
        );
        assert_eq!(greek["selected"], Value::Null, "{greek}");
        assert_eq!(greek["selectedFaces"], json!([]));
        assert!(
            greek["note"].as_str().unwrap().contains("unicode-range"),
            "{greek}"
        );

        // Without text, an unloaded subset is never preferred over a loaded one.
        let no_text = font_match_report_for_text(
            Some("Manrope"),
            request(600.0, "normal"),
            &faces,
            &[],
            true,
            true,
        );
        assert_eq!(no_text["selected"]["index"], 3, "{no_text}");

        // Weight still decides first: 600 is never served by a 400 face that covers the text.
        let only_cyrillic_600 = [
            subset("400", LATIN, "loaded"),
            subset("600", CYRILLIC, "unloaded"),
        ];
        let fallback = font_match_report_for_text(
            Some("Manrope"),
            request(600.0, "normal"),
            &only_cyrillic_600,
            &code_points("Universes"),
            true,
            true,
        );
        assert_eq!(fallback["selected"], Value::Null, "{fallback}");
    }

    fn request(weight: f64, style: &str) -> FontRequest {
        font_request(&weight.to_string(), style, "100%")
    }

    #[test]
    fn s041_r2_descriptors_parse_keywords_numbers_and_ranges() {
        assert_eq!(parse_face_weight("400"), Some((400.0, 400.0)));
        assert_eq!(parse_face_weight("bold"), Some((700.0, 700.0)));
        assert_eq!(parse_face_weight("normal"), Some((400.0, 400.0)));
        assert_eq!(parse_face_weight("100 900"), Some((100.0, 900.0)));
        assert_eq!(parse_face_weight("900 100"), Some((100.0, 900.0)));
        assert_eq!(parse_face_weight("auto"), Some((1.0, 1000.0)));
        assert_eq!(parse_face_weight("heavy"), None);
        assert_eq!(parse_face_style("normal"), Some((0.0, 0.0)));
        assert_eq!(
            parse_face_style("italic"),
            Some((ITALIC_SLOPE, ITALIC_SLOPE))
        );
        assert_eq!(
            parse_face_style("oblique"),
            Some((ITALIC_SLOPE, ITALIC_SLOPE))
        );
        assert_eq!(parse_face_style("oblique 10deg"), Some((10.0, 10.0)));
        assert_eq!(parse_face_style("oblique 0deg 20deg"), Some((0.0, 20.0)));
        assert_eq!(parse_face_stretch("normal"), Some((100.0, 100.0)));
        assert_eq!(parse_face_stretch("condensed"), Some((75.0, 75.0)));
        assert_eq!(parse_face_stretch("75% 125%"), Some((75.0, 125.0)));
        let r = font_request("600", "oblique 10deg", "87.5%");
        assert_eq!((r.weight, r.slope, r.stretch), (600.0, 10.0, 87.5));
        assert_eq!(font_request("400", "italic", "100%").slope, ITALIC_SLOPE);
        assert_eq!(font_request("700", "normal", "normal").stretch, 100.0);
    }

    #[test]
    fn s041_r2_weight_matching_follows_css_fonts_4() {
        let faces = [face("400", "normal"), face("700", "normal")];
        // Declared 600 with 400 and 700 only: >= 600 ascending first → 700.
        assert_eq!(select_font_face(request(600.0, "normal"), &faces), Some(1));
        // Below 400: lighter descending, then heavier ascending → 400.
        assert_eq!(select_font_face(request(300.0, "normal"), &faces), Some(0));
        // 400..=500: heavier up to 500 first, then lighter → 400 (no face in 450..=500).
        assert_eq!(select_font_face(request(450.0, "normal"), &faces), Some(0));
        let mid = [
            face("400", "normal"),
            face("500", "normal"),
            face("700", "normal"),
        ];
        assert_eq!(select_font_face(request(450.0, "normal"), &mid), Some(1));
        // Above 500: heavier first, then lighter descending.
        assert_eq!(select_font_face(request(800.0, "normal"), &faces), Some(1));
        let light = [face("300", "normal"), face("400", "normal")];
        assert_eq!(select_font_face(request(800.0, "normal"), &light), Some(1));
        assert_eq!(select_font_face(request(400.0, "normal"), &[]), None);
    }

    #[test]
    fn s041_r2_style_then_stretch_order_and_italic_preference() {
        let faces = [face("400", "normal"), face("400", "italic")];
        assert_eq!(select_font_face(request(400.0, "italic"), &faces), Some(1));
        assert_eq!(select_font_face(request(400.0, "normal"), &faces), Some(0));
        // Style beats weight: an upright 700 does not win over an italic 400 for italic 700.
        let mixed = [face("700", "normal"), face("400", "italic")];
        assert_eq!(select_font_face(request(700.0, "italic"), &mixed), Some(1));
        // Stretch beats style and weight.
        let mut condensed = face("600", "normal");
        condensed.stretch = (75.0, 75.0);
        let stretched = [condensed, face("400", "normal")];
        assert_eq!(
            select_font_face(request(600.0, "normal"), &stretched),
            Some(1)
        );
    }

    #[test]
    fn s041_r2_chromium_synthesis_rules() {
        let regular = face("400", "normal");
        assert_eq!(
            font_synthesis(request(600.0, "normal"), &regular, true, true),
            (true, false),
            "600 >= kBoldThreshold and the face is below it"
        );
        assert_eq!(
            font_synthesis(request(500.0, "normal"), &regular, true, true),
            (false, false)
        );
        let semibold = face("600", "normal");
        assert_eq!(
            font_synthesis(request(700.0, "normal"), &semibold, true, true),
            (false, false)
        );
        assert_eq!(
            font_synthesis(request(400.0, "italic"), &regular, true, true),
            (false, true)
        );
        assert_eq!(
            font_synthesis(request(700.0, "italic"), &regular, false, false),
            (false, false)
        );
        let variable = face("100 900", "normal");
        assert_eq!(
            font_synthesis(request(600.0, "normal"), &variable, true, true),
            (false, false)
        );
    }

    #[test]
    fn s041_r2_report_makes_the_mismatch_obvious() {
        let faces = [face("400", "normal"), face("700", "normal")];
        let report = font_match_report(
            Some("Fixture Sans"),
            request(600.0, "normal"),
            &faces,
            true,
            true,
        );
        assert_eq!(report["family"], "Fixture Sans");
        assert_eq!(report["selected"]["weight"], "700");
        assert_eq!(report["selected"]["index"], 1);
        assert_eq!(report["mismatch"], true);
        assert_eq!(report["variable"], false);
        assert_eq!(
            report["synthesized"],
            json!({"bold": false, "italic": false})
        );
        let note = report["note"].as_str().unwrap();
        assert!(note.contains("600") && note.contains("700"), "{note}");
        assert_eq!(report["faces"].as_array().unwrap().len(), 2);
        assert_eq!(report["faces"][1]["selected"], true);
        assert_eq!(report["request"]["weight"], 600.0);

        let italic = font_match_report(
            Some("Fixture Sans"),
            request(400.0, "italic"),
            &faces,
            true,
            true,
        );
        assert_eq!(italic["synthesized"]["italic"], true);
        assert_eq!(italic["mismatch"], true);
        assert!(
            italic["note"].as_str().unwrap().contains("italic"),
            "{italic}"
        );

        let bold = font_match_report(
            Some("X"),
            request(700.0, "normal"),
            &[face("400", "normal")],
            true,
            true,
        );
        assert_eq!(bold["synthesized"]["bold"], true);
        assert!(bold["note"].as_str().unwrap().contains("synthe"), "{bold}");

        let variable = font_match_report(
            Some("V"),
            request(600.0, "normal"),
            &[face("100 900", "normal")],
            true,
            true,
        );
        assert_eq!(variable["variable"], true);
        assert_eq!(variable["mismatch"], false);
        assert_eq!(variable["selected"]["weight"], "100 900");
        assert!(
            variable["note"].as_str().unwrap().contains("variable"),
            "{variable}"
        );

        let exact = font_match_report(Some("E"), request(700.0, "normal"), &faces, true, true);
        assert_eq!(exact["mismatch"], false);

        let system = font_match_report(Some("Arial"), request(600.0, "normal"), &[], true, true);
        assert_eq!(system["selected"], Value::Null);
        assert_eq!(system["mismatch"], false);
        assert!(
            system["note"].as_str().unwrap().contains("@font-face"),
            "{system}"
        );
    }
}
