//! Nautaz brand tokens, sRGB. The manual is the source of truth:
//! `docs/manual-marca/nautaz-manual-marca.md` (v2.1) and
//! `docs/manual-marca/nautaz-tokens.json`.
//!
//! Components consume semantic roles, never the palette names or raw HEX.
//! The brand frame owns these colors; pages rendered inside a viewport keep
//! their own palette.

/// One sRGB color. Values are gamma-encoded bytes, as published by the manual.
pub use nautaz_protocol::{CursorPalette, OverlayPalette, Rgb};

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

/// Spec 015: Canopy overlay roles drawn inside pages (rulers, measurements, box model,
/// annotations). Pages keep their own colors; these only paint Nautaz's own overlay, which
/// must stay legible on any page, so measurement and guides use the strongest brand inks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanopyOverlay {
    /// Grids, page rulers, element outlines.
    pub guide: Rgb,
    /// Distances, rulers and measurement lines.
    pub measure: Rgb,
    /// Box model fills (drawn translucent).
    pub margin: Rgb,
    pub padding: Rgb,
    pub content: Rgb,
    /// Default ink of highlights, markers and notes.
    pub annotation: Rgb,
    /// Label chips: Tinta surface with Sal text (13.96:1).
    pub label_background: Rgb,
    pub label_text: Rgb,
}
pub const CANOPY_OVERLAY: CanopyOverlay = CanopyOverlay {
    guide: INFO,
    measure: ERROR,
    margin: ARENA,
    padding: CANAL,
    content: INFO,
    annotation: CANAL,
    label_background: TINTA,
    label_text: SAL,
};

/// Spec 019: marks of the agent's actions drawn on recorded frames only (never on the
/// page, never in screenshots): click ripples and drag paths in Canal, right click and
/// touch in Arena, middle click and wheel in Info, all over a Sal halo; the key/typing
/// caption is a Tinta chip with Sal text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordingOverlay {
    pub palette: OverlayPalette,
    pub caption_background: Rgb,
    pub caption_text: Rgb,
}
pub const RECORDING_OVERLAY: RecordingOverlay = RecordingOverlay {
    palette: OverlayPalette {
        primary: CANAL,
        secondary: ARENA,
        accent: INFO,
        touch: ARENA,
        halo: SAL,
    },
    caption_background: TINTA,
    caption_text: SAL,
};

/// Spec 054: colors of the agent activity glow, a window-only overlay drawn over a page
/// panel while an agent controls that space (never in the OSR frame, so never in a
/// screenshot, recording or evidence frame). These are the defaults of the
/// `agent_activity_glow.colors` preferences; the renderer receives them as uniforms and the
/// shader holds no color of its own. The overlay is a state signal next to the actor chip
/// of the panel header (label + mark), never the only carrier of that state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentGlowTokens {
    /// Body of the halo: Canal.
    pub primary: Rgb,
    /// Luminous rim of the halo: the dark theme's action (#91CFD7).
    pub secondary: Rgb,
    /// Deep tail of the halo, toward the page: Abisal.
    pub ambient: Rgb,
    /// Micro-dot matrix: Bruma.
    pub dots: Rgb,
    /// Micro-dots over a light page, where Bruma would vanish: Canal.
    pub dots_on_light: Rgb,
    /// Highest luminosity (crests of the waves, dots under the rim): Sal.
    pub highlight: Rgb,
}
pub const AGENT_GLOW: AgentGlowTokens = AgentGlowTokens {
    primary: CANAL,
    secondary: DARK.action,
    ambient: ABISAL,
    dots: BRUMA,
    dots_on_light: CANAL,
    highlight: SAL,
};

/// Base 4 px grid and the documented spacing steps.
pub const SPACING: [u8; 6] = [4, 8, 12, 16, 24, 32];
/// Controls use 6 px; panels use 10 px.
pub const RADIUS_CONTROL: u8 = 6;
pub const RADIUS_PANEL: u8 = 10;
/// Spec 012: observation panels of the dense workspace use 6 px.
pub const RADIUS_OBSERVATION_PANEL: u8 = 6;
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
    /// Spec 012: warning state (icon + label, never color alone).
    pub warning: Rgb,
    /// Spec 012: informational state (icon + label, never color alone).
    pub info: Rgb,
    /// Spec 012: neutral margin around a fitted page (letterboxing); never tints the page.
    pub letterbox: Rgb,
    /// Spec 012: opposite brand surface (chip behind a favicon that vanishes on `surface_muted`).
    pub inverse_surface: Rgb,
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
    warning: AVISO,
    info: INFO,
    letterbox: BRUMA,
    inverse_surface: ABISAL,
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
    // Arena reads 5:1 on the dark surfaces; it is a brand color, not a new identity.
    warning: ARENA,
    info: Rgb::new(0xA8, 0xC8, 0xF0),
    letterbox: Rgb::new(0x10, 0x1F, 0x25),
    inverse_surface: SAL,
};

/// Spec 032: colors of the «Red simulada» badge of a panel header (icon + label + outline;
/// the state is never carried by color alone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimulatedNetworkBadge {
    pub background: Rgb,
    pub border: Rgb,
    pub icon: Rgb,
    pub text: Rgb,
}

/// Spec 032: the badge uses the theme's warning role for the glyph and the outline over the
/// muted surface, with the regular text color for the label.
pub const fn simulated_network_badge(theme: &Theme) -> SimulatedNetworkBadge {
    SimulatedNetworkBadge {
        background: theme.surface_muted,
        border: theme.warning,
        icon: theme.warning,
        text: theme.text,
    }
}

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
    /// Spec 012: secondary text (breadcrumb, connection detail).
    pub text_muted: Rgb,
    /// Spec 012: status chip on the bar ("Solo observación").
    pub chip_fill: Rgb,
    pub chip_text: Rgb,
}

pub const SIGNATURE_BAR: SignatureBar = SignatureBar {
    background: ABISAL,
    text: SAL,
    control_border: SAL,
    selected_fill: SAL,
    selected_text: ABISAL,
    text_muted: Rgb::new(0xB9, 0xCD, 0xD3),
    chip_fill: CANAL,
    chip_text: SAL,
};

/// Spec 012 density of the observation workspace, in logical pixels. Initial values
/// inside the ranges of spec §5.3; panels adapt to their container from here.
pub mod density {
    /// Global Abisal header.
    pub const HEADER_HEIGHT: f32 = 44.0;
    /// Workspace toolbar (overview, focus, distribution, fit).
    pub const TOOLBAR_HEIGHT: f32 = 36.0;
    /// Collapsed navigation rail.
    pub const RAIL_WIDTH: f32 = 44.0;
    /// Expanded space list: default and the range of its splitter.
    pub const SIDEBAR_WIDTH: f32 = 208.0;
    pub const SIDEBAR_MIN_WIDTH: f32 = 176.0;
    pub const SIDEBAR_MAX_WIDTH: f32 = 320.0;
    /// Rows of an observation panel: identity, URL, technical footer.
    pub const PANEL_TITLE_HEIGHT: f32 = 32.0;
    pub const PANEL_URL_HEIGHT: f32 = 24.0;
    pub const PANEL_FOOTER_HEIGHT: f32 = 22.0;
    /// Gap between docked panels; it is also the splitter hit area.
    pub const PANEL_GAP: f32 = 8.0;
    /// Global status bar.
    pub const STATUS_BAR_HEIGHT: f32 = 24.0;
    /// Orientative minimum of one panel (spec §13).
    pub const MIN_PANEL: (f32, f32) = (280.0, 220.0);
    /// Icon button target inside dense rows.
    pub const ICON_TARGET: f32 = 24.0;
    /// Space list row.
    pub const LIST_ROW_HEIGHT: f32 = 48.0;
}

/// Spec 044-A: palette of the portable evidence report for one theme (light by default,
/// dark through `prefers-color-scheme`). Status colors reuse the semantic roles: pass =
/// action, fail = danger, review = warning, not evaluated = info; chart magnitude bars use
/// a neutral ink (Abisal in light, muted text in dark), never a status color.
pub fn report_palette(theme: &Theme) -> nautaz_protocol::ReportPalette {
    nautaz_protocol::ReportPalette {
        primary: theme.action,
        on_primary: theme.on_action,
        accent: theme.accent,
        text: theme.text,
        text_muted: theme.text_muted,
        background: theme.background,
        surface: theme.surface,
        surface_muted: theme.surface_muted,
        border: theme.border,
        danger: theme.danger,
        warning: theme.warning,
        info: theme.info,
        series: if *theme == LIGHT {
            ABISAL
        } else {
            theme.text_muted
        },
        pass: theme.action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s044_report_palettes_pass_the_report_contrast_pairs() {
        for theme in [&LIGHT, &DARK] {
            nautaz_protocol::validate_report_palette(&report_palette(theme)).unwrap();
        }
        assert_eq!(report_palette(&LIGHT).series, ABISAL);
    }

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

    #[test]
    fn spec012_status_roles_stay_readable_in_both_themes() {
        for theme in [LIGHT, DARK] {
            for role in [theme.warning, theme.info, theme.danger, theme.action] {
                assert!(role.contrast(theme.surface) >= 4.5, "{role:?} on surface");
                assert!(
                    role.contrast(theme.surface_muted) >= 4.5,
                    "{role:?} on muted"
                );
            }
            // The neutral letterbox around a page differs from the panel surface.
            assert!(theme.letterbox != theme.surface);
            // Selection outline is an essential boundary: 3:1 against the workspace.
            assert!(theme.focus.contrast(theme.background) >= 3.0);
        }
        for theme in [LIGHT, DARK] {
            // The inverse chip is the far side of the muted surface.
            assert!(theme.inverse_surface.contrast(theme.surface_muted) >= 4.5);
        }
        // Light status roles are the brand palette, not new colors.
        assert_eq!(LIGHT.warning, AVISO);
        assert_eq!(LIGHT.info, INFO);
    }

    #[test]
    fn spec012_signature_bar_secondary_text_and_chip_are_readable() {
        let bar = SIGNATURE_BAR;
        assert!(bar.text_muted.contrast(bar.background) >= 4.5);
        assert!(bar.chip_text.contrast(bar.chip_fill) >= 4.5);
    }

    #[test]
    fn spec012_interaction_states_meet_wcag_in_both_themes() {
        for theme in [LIGHT, DARK] {
            // Focus ring (2 px) against every surface it can sit on.
            for bg in [
                theme.background,
                theme.surface,
                theme.surface_muted,
                theme.letterbox,
            ] {
                assert!(theme.focus.contrast(bg) >= 3.0, "focus on {bg:?}");
            }
            // Selected option outline and selected panel border.
            assert!(theme.action.contrast(theme.surface_muted) >= 3.0);
            assert!(theme.action.contrast(theme.surface) >= 3.0);
            // Hovered/selected rows and chips keep body text readable.
            assert!(theme.text.contrast(theme.surface_muted) >= 4.5);
            assert!(theme.text_muted.contrast(theme.surface_muted) >= 4.5);
            // Disabled controls stay legible (muted text on the surface).
            assert!(theme.text_muted.contrast(theme.surface) >= 4.5);
            // Splitter grips and inspector separators: essential UI at 3:1.
            assert!(theme.text_muted.contrast(theme.background) >= 3.0);
            // Console levels and failed requests (icon + label) on rows and hover.
            for role in [theme.danger, theme.warning, theme.info] {
                assert!(role.contrast(theme.surface) >= 4.5, "{role:?}");
                assert!(role.contrast(theme.surface_muted) >= 4.5, "{role:?}");
            }
            // Filled primary button.
            assert!(theme.on_action.contrast(theme.action) >= 4.5);
        }
    }

    #[test]
    fn spec012_density_follows_the_spec_ranges() {
        use density::*;
        assert!((40.0..=44.0).contains(&HEADER_HEIGHT));
        assert!((32.0..=36.0).contains(&TOOLBAR_HEIGHT));
        assert!((176.0..=220.0).contains(&SIDEBAR_WIDTH));
        const { assert!(SIDEBAR_MIN_WIDTH <= SIDEBAR_WIDTH && SIDEBAR_WIDTH <= SIDEBAR_MAX_WIDTH) };
        assert!((40.0..=44.0).contains(&RAIL_WIDTH));
        assert!((30.0..=32.0).contains(&PANEL_TITLE_HEIGHT));
        assert!((24.0..=28.0).contains(&PANEL_URL_HEIGHT));
        assert!((22.0..=24.0).contains(&PANEL_FOOTER_HEIGHT));
        assert!((6.0..=8.0).contains(&PANEL_GAP));
        assert!((22.0..=24.0).contains(&STATUS_BAR_HEIGHT));
        assert_eq!(RADIUS_OBSERVATION_PANEL, 6);
        assert!(MIN_PANEL.0 >= 200.0 && MIN_PANEL.1 >= 160.0);
        // Interactive targets are at least 24 px.
        const { assert!(ICON_TARGET >= 24.0) };
    }

    #[test]
    fn s015_canopy_overlay_inks_are_legible_on_white_pages() {
        let white = Rgb::new(255, 255, 255);
        for ink in [
            CANOPY_OVERLAY.guide,
            CANOPY_OVERLAY.measure,
            CANOPY_OVERLAY.annotation,
        ] {
            assert!(ink.contrast(white) >= 4.5, "{ink:?}");
        }
        assert!(
            CANOPY_OVERLAY
                .label_text
                .contrast(CANOPY_OVERLAY.label_background)
                >= 7.0
        );
    }

    #[test]
    fn s019_recording_overlay_uses_brand_inks_with_legible_caption() {
        let overlay = RECORDING_OVERLAY;
        assert_eq!(overlay.palette.primary, AGENT_CURSOR.fill);
        assert!(overlay.caption_text.contrast(overlay.caption_background) >= 7.0);
        let white = Rgb::new(255, 255, 255);
        for ink in [overlay.palette.primary, overlay.palette.accent] {
            assert!(ink.contrast(white) >= 4.5, "{ink:?}");
        }
    }

    #[test]
    fn s054_agent_glow_tokens_are_brand_colors() {
        let glow = AGENT_GLOW;
        assert_eq!(glow.primary, CANAL);
        assert_eq!(glow.secondary, Rgb::new(0x91, 0xCF, 0xD7));
        assert_eq!(glow.ambient, ABISAL);
        assert_eq!(glow.dots, BRUMA);
        assert_eq!(glow.highlight, SAL);
        // The rim reads brighter than the body, the body brighter than the tail.
        assert!(glow.secondary.relative_luminance() > glow.primary.relative_luminance());
        assert!(glow.primary.relative_luminance() > glow.ambient.relative_luminance());
        // Over a white page the light-page dots stay visible; Bruma would not.
        let white = Rgb::new(255, 255, 255);
        assert_eq!(glow.dots_on_light, CANAL);
        assert!(glow.dots_on_light.contrast(white) >= 4.5);
        assert!(glow.dots.contrast(white) < 1.5);
    }

    #[test]
    fn s032_r7_simulated_network_badge_contrast() {
        for theme in [LIGHT, DARK] {
            let badge = simulated_network_badge(&theme);
            // Semantic roles only: no new color for the badge.
            assert_eq!(badge.background, theme.surface_muted);
            assert_eq!(badge.icon, theme.warning);
            assert_eq!(badge.text, theme.text);
            // WCAG AA: the label is normal text (4.5:1); the glyph and the outline are
            // non-text graphics that carry the state (3:1) on the badge and on the header.
            assert!(badge.text.contrast(badge.background) >= 4.5);
            assert!(badge.icon.contrast(badge.background) >= 3.0);
            assert!(badge.border.contrast(theme.surface) >= 3.0);
            assert!(badge.border.contrast(badge.background) >= 3.0);
        }
    }
}
