//! Spec 012: favicons sit on a small rounded chip whose fill keeps them visible.
//!
//! The luminance of each favicon is computed once, when its texture is uploaded
//! (alpha-weighted, so transparent pixels do not count). The chip uses the theme's muted
//! surface unless that gives the icon less than 3:1 (WCAG non-text contrast); then it uses
//! the inverse brand surface (Abisal in light theme, Sal in dark theme).

use nautaz_theme::Rgb;

/// WCAG minimum contrast for non-text graphics.
pub const MIN_ICON_CONTRAST: f32 = 3.0;

/// Alpha-weighted mean relative luminance of RGBA (not premultiplied) pixels; `None` when
/// the image is fully transparent or malformed.
pub fn icon_luminance(rgba: &[u8]) -> Option<f32> {
    if rgba.is_empty() || !rgba.len().is_multiple_of(4) {
        return None;
    }
    let (mut sum, mut weight) = (0.0_f64, 0.0_f64);
    for px in rgba.as_chunks::<4>().0 {
        let alpha = px[3] as f64 / 255.0;
        if alpha > 0.0 {
            sum += Rgb::new(px[0], px[1], px[2]).relative_luminance() as f64 * alpha;
            weight += alpha;
        }
    }
    (weight > 0.0).then_some((sum / weight) as f32)
}

/// WCAG contrast between two relative luminances.
pub fn contrast(a: f32, b: f32) -> f32 {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

/// Chip fill for an icon of luminance `icon`: `preferred` when it reaches 3:1, otherwise
/// `alternate` if that is better. Unknown luminance keeps `preferred`.
pub fn chip_fill(icon: Option<f32>, preferred: Rgb, alternate: Rgb) -> Rgb {
    let Some(icon) = icon else {
        return preferred;
    };
    let with = |bg: Rgb| contrast(icon, bg.relative_luminance());
    if with(preferred) >= MIN_ICON_CONTRAST || with(alternate) <= with(preferred) {
        preferred
    } else {
        alternate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_theme::{DARK, LIGHT};

    fn solid(r: u8, g: u8, b: u8, a: u8) -> Vec<u8> {
        [r, g, b, a].repeat(16)
    }

    #[test]
    fn spec012_luminance_is_alpha_weighted_and_ignores_transparency() {
        assert!((icon_luminance(&solid(255, 255, 255, 255)).unwrap() - 1.0).abs() < 1e-3);
        assert!(icon_luminance(&solid(0, 0, 0, 255)).unwrap() < 1e-3);
        assert_eq!(icon_luminance(&solid(255, 255, 255, 0)), None);
        assert_eq!(icon_luminance(&[1, 2, 3]), None);
        // A white glyph on a transparent canvas is still a white icon.
        let mut glyph = solid(0, 0, 0, 0);
        glyph.extend(solid(255, 255, 255, 255));
        assert!(icon_luminance(&glyph).unwrap() > 0.99);
    }

    #[test]
    fn spec012_white_icon_on_light_theme_gets_the_dark_chip() {
        let white = icon_luminance(&solid(255, 255, 255, 255));
        let chip = chip_fill(white, LIGHT.surface_muted, LIGHT.inverse_surface);
        assert_eq!(chip, LIGHT.inverse_surface);
        assert!(contrast(white.unwrap(), chip.relative_luminance()) >= MIN_ICON_CONTRAST);
    }

    #[test]
    fn spec012_black_icon_on_dark_theme_gets_the_light_chip() {
        let black = icon_luminance(&solid(0, 0, 0, 255));
        let chip = chip_fill(black, DARK.surface_muted, DARK.inverse_surface);
        assert_eq!(chip, DARK.inverse_surface);
        assert!(contrast(black.unwrap(), chip.relative_luminance()) >= MIN_ICON_CONTRAST);
    }

    #[test]
    fn spec012_contrasting_or_colorful_icons_keep_the_muted_chip() {
        let black = icon_luminance(&solid(0, 0, 0, 255));
        assert_eq!(
            chip_fill(black, LIGHT.surface_muted, LIGHT.inverse_surface),
            LIGHT.surface_muted
        );
        let white = icon_luminance(&solid(255, 255, 255, 255));
        assert_eq!(
            chip_fill(white, DARK.surface_muted, DARK.inverse_surface),
            DARK.surface_muted
        );
        // A saturated red reads on the light muted surface.
        let red = icon_luminance(&solid(0xE6, 0x53, 0x3D, 255));
        assert_eq!(
            chip_fill(red, LIGHT.surface_muted, LIGHT.inverse_surface),
            LIGHT.surface_muted
        );
        // Transparent or unknown: the preferred chip.
        assert_eq!(
            chip_fill(None, LIGHT.surface_muted, LIGHT.inverse_surface),
            LIGHT.surface_muted
        );
    }
}
