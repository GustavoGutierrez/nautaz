//! Neutral sRGB color and cursor palette used by capture math.
//!
//! Brand values live in the UI theme; this module only defines the value type
//! so the protocol crate never depends on UI modules.

/// One sRGB color. Values are gamma-encoded bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// WCAG 2.2 relative luminance, sRGB.
    pub fn relative_luminance(self) -> f32 {
        fn channel(value: u8) -> f32 {
            let c = value as f32 / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// WCAG 2.2 contrast ratio between two opaque colors.
    pub fn contrast(self, other: Self) -> f32 {
        let a = self.relative_luminance();
        let b = other.relative_luminance();
        let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }
}

/// Fill and outline colors for the agent cursor overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorPalette {
    pub fill: Rgb,
    pub outline: Rgb,
}
