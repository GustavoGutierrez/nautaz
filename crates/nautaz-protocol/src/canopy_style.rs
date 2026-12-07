//! Spec 041 R1: `canopy style` — which computed CSS properties may be read, how
//! shorthands expand to longhands and how equal sides fold back into the shorthand.
//!
//! Read-only design QA. Only an allowlist of layout and visual properties is read: no
//! `content` (it can carry page text, including text of sensitive fields), no
//! `background-image`/`mask`/`list-style-image` (URLs with tokens) and no custom
//! properties (they can hold anything).

use super::*;

use serde_json::{Map, Value};

pub const DEFAULT_CANOPY_STYLE_LIMIT: u32 = 20;
pub const MAX_CANOPY_STYLE_LIMIT: u32 = 100;
/// Requested names (shorthands or longhands) per call.
pub const MAX_CANOPY_STYLE_PROPERTIES: usize = 40;

/// Pseudo-classes `state` can force (DevTools `CSS.forcePseudoState`) during the read.
pub const CANOPY_STYLE_STATES: [&str; 6] = [
    "hover",
    "focus",
    "active",
    "focus-visible",
    "focus-within",
    "visited",
];

/// Pseudo-elements `pseudo` reads with `getComputedStyle(element, pseudo)`.
pub const CANOPY_STYLE_PSEUDOS: [&str; 6] = [
    "::before",
    "::after",
    "::marker",
    "::placeholder",
    "::first-line",
    "::first-letter",
];

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-right", "bottom-left"];

/// Longhands read as they are (besides the ones the shorthands below expand to).
const LONGHANDS: &[&str] = &[
    "box-shadow",
    "opacity",
    "color",
    "background-color",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "font-stretch",
    "font-variation-settings",
    "font-feature-settings",
    "line-height",
    "letter-spacing",
    "word-spacing",
    "text-align",
    "text-transform",
    "text-overflow",
    "text-indent",
    "white-space",
    "vertical-align",
    "cursor",
    "display",
    "visibility",
    "box-sizing",
    "flex-direction",
    "flex-wrap",
    "flex-grow",
    "flex-shrink",
    "flex-basis",
    "order",
    "align-items",
    "align-self",
    "align-content",
    "justify-content",
    "justify-items",
    "justify-self",
    "row-gap",
    "column-gap",
    "grid-template-columns",
    "grid-template-rows",
    "grid-auto-flow",
    "grid-column-start",
    "grid-column-end",
    "grid-row-start",
    "grid-row-end",
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "aspect-ratio",
    "position",
    "z-index",
    "overflow-x",
    "overflow-y",
    "outline-offset",
    "transition-property",
    "transition-duration",
    "transition-timing-function",
    "transition-delay",
    "transform",
    "filter",
    "backdrop-filter",
    "object-fit",
    "accent-color",
    "caret-color",
    "text-decoration-line",
    "text-decoration-style",
    "text-decoration-color",
    "text-decoration-thickness",
    "fill",
    "stroke",
    "stroke-width",
];

/// Shorthands accepted and the longhands they read (computed values are per longhand).
pub fn style_shorthand(name: &str) -> Option<Vec<String>> {
    let sides = |pattern: &str| -> Vec<String> {
        SIDES
            .iter()
            .map(|side| pattern.replace("{}", side))
            .collect()
    };
    let list = |items: &[&str]| -> Vec<String> { items.iter().map(|s| s.to_string()).collect() };
    Some(match name {
        "margin" => sides("margin-{}"),
        "padding" => sides("padding-{}"),
        "inset" => sides("{}"),
        "border-width" => sides("border-{}-width"),
        "border-style" => sides("border-{}-style"),
        "border-color" => sides("border-{}-color"),
        "border" => {
            let mut out = sides("border-{}-width");
            out.extend(sides("border-{}-style"));
            out.extend(sides("border-{}-color"));
            out
        }
        "border-top" | "border-right" | "border-bottom" | "border-left" => {
            list(&["-width", "-style", "-color"])
                .into_iter()
                .map(|suffix| format!("{name}{suffix}"))
                .collect()
        }
        "border-radius" => CORNERS
            .iter()
            .map(|corner| format!("border-{corner}-radius"))
            .collect(),
        "outline" => list(&["outline-width", "outline-style", "outline-color"]),
        "gap" => list(&["row-gap", "column-gap"]),
        "flex" => list(&["flex-grow", "flex-shrink", "flex-basis"]),
        "overflow" => list(&["overflow-x", "overflow-y"]),
        "background" => list(&["background-color"]),
        "text-decoration" => list(&[
            "text-decoration-line",
            "text-decoration-style",
            "text-decoration-color",
            "text-decoration-thickness",
        ]),
        "transition" => list(&[
            "transition-property",
            "transition-duration",
            "transition-timing-function",
            "transition-delay",
        ]),
        "font" => list(&[
            "font-family",
            "font-size",
            "font-weight",
            "font-style",
            "font-stretch",
            "line-height",
        ]),
        "grid-column" => list(&["grid-column-start", "grid-column-end"]),
        "grid-row" => list(&["grid-row-start", "grid-row-end"]),
        _ => return None,
    })
}

/// Whether `name` is an allowed longhand (directly or through a shorthand).
pub fn style_longhand_allowed(name: &str) -> bool {
    LONGHANDS.contains(&name)
        || STYLE_SHORTHANDS
            .iter()
            .filter_map(|shorthand| style_shorthand(shorthand))
            .any(|longhands| longhands.iter().any(|longhand| longhand == name))
}

/// Shorthands `properties` accepts.
pub const STYLE_SHORTHANDS: [&str; 22] = [
    "margin",
    "padding",
    "inset",
    "border",
    "border-width",
    "border-style",
    "border-color",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-radius",
    "outline",
    "gap",
    "flex",
    "overflow",
    "background",
    "text-decoration",
    "transition",
    "font",
    "grid-column",
    "grid-row",
];

/// Why a property is refused (`None` = simply unknown).
fn excluded_reason(name: &str) -> Option<&'static str> {
    if name.starts_with("--") {
        return Some("custom properties can hold anything");
    }
    match name {
        "content" | "quotes" | "counter-reset" | "counter-increment" => {
            Some("it can carry page text")
        }
        "background-image"
        | "mask"
        | "mask-image"
        | "list-style-image"
        | "border-image"
        | "border-image-source"
        | "cursor-image"
        | "src" => Some("it can carry URLs"),
        _ => None,
    }
}

/// Names read when `properties` is omitted: box, spacing, border, radius, shadow, colors
/// and the main font properties.
pub const DEFAULT_CANOPY_STYLE_PROPERTIES: [&str; 18] = [
    "display",
    "position",
    "box-sizing",
    "width",
    "height",
    "margin",
    "padding",
    "border",
    "border-radius",
    "box-shadow",
    "outline",
    "color",
    "background-color",
    "opacity",
    "font",
    "letter-spacing",
    "text-align",
    "cursor",
];

/// Validated property request: the names as asked (normalized) and the longhands to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleProperties {
    pub requested: Vec<String>,
    pub longhands: Vec<String>,
}

/// Validate `properties` against the allowlist. Unknown or excluded names are
/// `INVALID_ARGUMENT` saying why and listing what may be asked.
pub fn style_properties(requested: Option<&[String]>) -> Result<StyleProperties, CommandError> {
    let names: Vec<String> = match requested {
        None => DEFAULT_CANOPY_STYLE_PROPERTIES
            .iter()
            .map(|name| name.to_string())
            .collect(),
        Some([]) => {
            return Err(CommandError::invalid_argument(
                "properties cannot be empty; omit it for the default set",
            ));
        }
        Some(values) if values.len() > MAX_CANOPY_STYLE_PROPERTIES => {
            return Err(CommandError::invalid_argument(format!(
                "properties takes at most {MAX_CANOPY_STYLE_PROPERTIES} names"
            )));
        }
        Some(values) => values
            .iter()
            .map(|value| value.trim().to_ascii_lowercase())
            .collect(),
    };
    let mut out = StyleProperties {
        requested: Vec::new(),
        longhands: Vec::new(),
    };
    for name in names {
        let longhands = if let Some(longhands) = style_shorthand(&name) {
            longhands
        } else if LONGHANDS.contains(&name.as_str()) || style_longhand_allowed(&name) {
            vec![name.clone()]
        } else {
            let why = excluded_reason(&name)
                .map(|reason| format!("`{name}` is not read ({reason})"))
                .unwrap_or_else(|| format!("unknown or not allowed property `{name}`"));
            return Err(CommandError::invalid_argument(format!(
                "canopy style: {why}; allowed: the shorthands {} and the longhands they expand to, \
                 plus {} (see capabilities.canopy.style)",
                STYLE_SHORTHANDS.join(", "),
                LONGHANDS.join(", ")
            )));
        };
        if !out.requested.contains(&name) {
            out.requested.push(name);
        }
        for longhand in longhands {
            if !out.longhands.contains(&longhand) {
                out.longhands.push(longhand);
            }
        }
    }
    Ok(out)
}

/// Fold the computed longhands back: a requested shorthand whose longhands are all equal
/// is reported once under the shorthand (`border-radius: 4px`); otherwise its longhands
/// are listed. Longhands asked directly are always listed.
pub fn collapse_style(requested: &[String], values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for name in requested {
        match style_shorthand(name) {
            Some(longhands) => {
                let read: Vec<(&String, &Value)> = longhands
                    .iter()
                    .filter_map(|longhand| values.get(longhand).map(|value| (longhand, value)))
                    .collect();
                let uniform = longhands.len() > 1
                    && read.len() == longhands.len()
                    && read.windows(2).all(|pair| pair[0].1 == pair[1].1);
                if uniform {
                    out.insert(name.clone(), read[0].1.clone());
                } else {
                    for (longhand, value) in read {
                        out.insert(longhand.clone(), value.clone());
                    }
                }
            }
            None => {
                if let Some(value) = values.get(name) {
                    out.insert(name.clone(), value.clone());
                }
            }
        }
    }
    out
}

/// `capabilities.canopy.style`.
pub fn canopy_style_capability() -> Value {
    serde_json::json!({
        "states": CANOPY_STYLE_STATES,
        "pseudos": CANOPY_STYLE_PSEUDOS,
        "shorthands": STYLE_SHORTHANDS,
        "longhands": LONGHANDS,
        "defaultProperties": DEFAULT_CANOPY_STYLE_PROPERTIES,
        "excluded": "content, background-image and other URL-bearing properties, custom properties",
        "limit": {"default": DEFAULT_CANOPY_STYLE_LIMIT, "max": MAX_CANOPY_STYLE_LIMIT},
        "maxProperties": MAX_CANOPY_STYLE_PROPERTIES,
        "forcedState": "DevTools CSS.forcePseudoState only for the read, always cleared after",
        "values": "getComputedStyle (resolved values); equal sides fold into the shorthand",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn s041_r1_allowlist_expands_shorthands_and_rejects_the_rest() {
        let props =
            style_properties(Some(&names(&["border-radius", "Border", "padding-top"]))).unwrap();
        assert_eq!(
            props.requested,
            names(&["border-radius", "border", "padding-top"])
        );
        assert_eq!(props.longhands.len(), 4 + 12 + 1);
        assert!(
            props
                .longhands
                .contains(&"border-top-left-radius".to_string())
        );
        assert!(props.longhands.contains(&"border-left-color".to_string()));
        let dup = style_properties(Some(&names(&["padding", "padding-left"]))).unwrap();
        assert_eq!(dup.longhands.len(), 4, "longhands are read once");
        for (bad, why) in [
            ("content", "page text"),
            ("background-image", "URL"),
            ("--brand", "custom"),
            ("colour", "unknown"),
        ] {
            let error = style_properties(Some(&names(&[bad]))).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{bad}");
            assert!(error.message.contains(bad), "{}", error.message);
            assert!(
                error.message.contains("allowed"),
                "{why}: {}",
                error.message
            );
        }
        assert!(style_properties(Some(&[])).is_err(), "empty list");
        let many: Vec<String> = (0..=MAX_CANOPY_STYLE_PROPERTIES)
            .map(|_| "color".to_string())
            .collect();
        assert!(style_properties(Some(&many)).is_err(), "too many");
        let default = style_properties(None).unwrap();
        assert_eq!(
            default.requested.len(),
            DEFAULT_CANOPY_STYLE_PROPERTIES.len()
        );
        assert!(
            default
                .longhands
                .contains(&"border-bottom-right-radius".to_string())
        );
        assert!(default.longhands.contains(&"font-weight".to_string()));
        assert!(style_longhand_allowed("box-shadow"));
        assert!(style_longhand_allowed("border-top-width"));
        assert!(!style_longhand_allowed("content"));
    }

    #[test]
    fn s041_r1_equal_sides_fold_into_the_shorthand() {
        let values: Map<String, Value> = serde_json::from_value(json!({
            "border-top-left-radius": "4px", "border-top-right-radius": "4px",
            "border-bottom-right-radius": "4px", "border-bottom-left-radius": "4px",
            "padding-top": "8px", "padding-right": "16px", "padding-bottom": "8px",
            "padding-left": "16px", "color": "rgb(0, 0, 0)"
        }))
        .unwrap();
        let out = collapse_style(&names(&["border-radius", "padding", "color"]), &values);
        assert_eq!(out["border-radius"], "4px");
        assert!(out.get("border-top-left-radius").is_none());
        assert!(out.get("padding").is_none());
        assert_eq!(out["padding-right"], "16px");
        assert_eq!(out["color"], "rgb(0, 0, 0)");
        let keys: Vec<&String> = out.keys().collect();
        assert_eq!(keys.len(), 1 + 4 + 1);
        let direct = collapse_style(&names(&["padding-top"]), &values);
        assert_eq!(direct["padding-top"], "8px");
    }

    #[test]
    fn s041_r1_capability_lists_states_pseudos_and_limits() {
        let cap = canopy_style_capability();
        assert_eq!(
            cap["states"].as_array().unwrap().len(),
            CANOPY_STYLE_STATES.len()
        );
        assert_eq!(cap["pseudos"][0], "::before");
        assert_eq!(cap["limit"]["max"], MAX_CANOPY_STYLE_LIMIT);
        assert!(
            cap["shorthands"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == "border-radius")
        );
        assert!(
            cap["longhands"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == "box-shadow")
        );
        assert!(
            cap["forcedState"]
                .as_str()
                .unwrap()
                .contains("forcePseudoState")
        );
    }
}
