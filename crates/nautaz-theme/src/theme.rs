//! Nautaz brand tokens, sRGB. The manual is the source of truth:
//! `docs/manual-marca/nautaz-manual-marca.md` (v2.1) and
//! `docs/manual-marca/nautaz-tokens.json`.
//!
//! Components consume semantic roles, never the palette names or raw HEX.
//! The brand frame owns these colors; pages rendered inside a viewport keep
//! their own palette.

/// One sRGB color. Values are gamma-encoded bytes, as published by the manual.
pub use nautaz_protocol::{CursorPalette, Rgb};

// Documented palette. Keep these values aligned with the manual and tokens.
pub const ABISAL: Rgb = Rgb::new(0x10, 0x3E, 0x48);
pub const CANAL: Rgb = Rgb::new(0x23, 0x6F, 0x7A);
pub const BRUMA: Rgb = Rgb::new(0xE7, 0xEE, 0xF0);
pub const SAL: Rgb = Rgb::new(0xF6, 0xF8, 0xF7);
pub const TINTA: Rgb = Rgb::new(0x17, 0x2A, 0x30);
pub const ARENA: Rgb = Rgb::new(0xD6, 0xAE, 0x60);
pub const BORDE: Rgb = Rgb::new(0xCB, 0xD7, 0xDB);
pub const ERROR: Rgb = Rgb::new(0xB2, 0x3C, 0x35);
pub const AVISO: Rgb = Rgb::new(0x85, 0x5A, 0x16);
pub const INFO: Rgb = Rgb::new(0x28, 0x5F, 0x99);

/// Agent cursor overlay palette consumed by protocol capture.
pub const AGENT_CURSOR: CursorPalette = CursorPalette {
    fill: CANAL,
    outline: SAL,
};

/// Base 4 px grid and the documented spacing steps.
pub const SPACING: [u8; 6] = [4, 8, 12, 16, 24, 32];
/// Controls use 6 px; panels use 10 px.
pub const RADIUS_CONTROL: u8 = 6;
pub const RADIUS_PANEL: u8 = 10;
/// Design targets for control transitions, not measured runtime performance.
pub const MOTION_MS: [u16; 2] = [100, 160];

/// Semantic roles shared by native components.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub background: Rgb,
    pub surface: Rgb,
    pub surface_muted: Rgb,
    pub text: Rgb,
    pub text_muted: Rgb,
    pub action: Rgb,
    pub on_action: Rgb,
    pub border: Rgb,
    pub focus: Rgb,
    pub danger: Rgb,
    pub accent: Rgb,
}

pub const LIGHT: Theme = Theme {
    background: SAL,
    surface: Rgb::new(0xFF, 0xFF, 0xFF),
    surface_muted: BRUMA,
    text: TINTA,
    text_muted: Rgb::new(0x49, 0x63, 0x6C),
    action: CANAL,
    on_action: SAL,
    border: BORDE,
    focus: CANAL,
    danger: ERROR,
    accent: ARENA,
};

pub const DARK: Theme = Theme {
    background: Rgb::new(0x10, 0x1F, 0x25),
    surface: Rgb::new(0x19, 0x2F, 0x37),
    surface_muted: Rgb::new(0x24, 0x43, 0x4D),
    text: SAL,
    text_muted: Rgb::new(0xB9, 0xCD, 0xD3),
    action: Rgb::new(0x91, 0xCF, 0xD7),
    on_action: Rgb::new(0x10, 0x1F, 0x25),
    border: Rgb::new(0x53, 0x77, 0x82),
    focus: Rgb::new(0x91, 0xCF, 0xD7),
    danger: Rgb::new(0xFF, 0xAA, 0xA2),
    accent: ARENA,
};

/// Roles of the Abisal signature bar. It is the same in light and dark mode,
/// so its controls use these roles instead of the light/dark `Theme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureBar {
    pub background: Rgb,
    pub text: Rgb,
    /// 1 px outline of controls placed on the bar.
    pub control_border: Rgb,
    /// Fill and text of the selected option of a bar control.
    pub selected_fill: Rgb,
    pub selected_text: Rgb,
}

pub const SIGNATURE_BAR: SignatureBar = SignatureBar {
    background: ABISAL,
    text: SAL,
    control_border: SAL,
    selected_fill: SAL,
    selected_text: ABISAL,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.02,
            "expected {expected:.2}:1, got {actual:.2}:1"
        );
    }

    #[test]
    fn manual_reference_contrast_matches() {
        // Values published in the manual's "Contraste y accesibilidad" section.
        close(TINTA.contrast(SAL), 13.96);
        close(ABISAL.contrast(SAL), 10.91);
        close(SAL.contrast(ABISAL), 10.91);
        close(CANAL.contrast(SAL), 5.43);
        close(TINTA.contrast(ARENA), 7.15);
        close(ARENA.contrast(SAL), 1.95);
    }

    #[test]
    fn product_themes_keep_readable_text() {
        for theme in [LIGHT, DARK] {
            assert!(theme.text.contrast(theme.background) >= 4.5);
            assert!(theme.text.contrast(theme.surface) >= 4.5);
            assert!(theme.text_muted.contrast(theme.surface) >= 4.5);
            assert!(theme.on_action.contrast(theme.action) >= 4.5);
            assert!(theme.focus.contrast(theme.background) >= 3.0);
        }
    }

    #[test]
    fn signature_bar_controls_stay_readable() {
        let bar = SIGNATURE_BAR;
        assert!(bar.text.contrast(bar.background) >= 4.5);
        assert!(bar.control_border.contrast(bar.background) >= 3.0);
        assert!(bar.selected_text.contrast(bar.selected_fill) >= 4.5);
        // The selected option must also stand out from the bar itself.
        assert!(bar.selected_fill.contrast(bar.background) >= 3.0);
    }

    #[test]
    fn accent_is_not_a_text_color_on_sal() {
        // Arena on Sal is a documented restricted combination (1.95:1).
        assert!(ARENA.contrast(SAL) < 3.0);
        // As a surface it is readable with Tinta.
        assert!(TINTA.contrast(ARENA) >= 4.5);
    }
}
