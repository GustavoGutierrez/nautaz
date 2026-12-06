//! Spec 023 (`expect kind:"screenshot"`): pixel comparison against a stored reference.
//!
//! Pure Rust over RGBA [`CaptureImage`]s: a pixel differs when its perceptual colour
//! distance (YIQ, the metric of pixelmatch, normalized to 0..1) is above `threshold`.
//! No antialias detection and no SSIM (spec 023 P6). PNG decoding/encoding stays in the CEF
//! adapter; this crate gains no image dependency.

use super::*;

use serde::{Deserialize, Serialize};

pub const BASELINE_NAME_MAX_CHARS: usize = 64;

/// A rectangle in image pixels (already clipped to the image).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualDiff {
    pub width: u32,
    pub height: u32,
    pub diff_pixels: u64,
    pub masked_pixels: u64,
}
impl VisualDiff {
    /// Differing pixels over all pixels of the image.
    pub fn ratio(&self) -> f64 {
        let total = self.width as u64 * self.height as u64;
        if total == 0 {
            0.0
        } else {
            self.diff_pixels as f64 / total as f64
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VisualCompare {
    Compared(VisualDiff),
    SizeMismatch {
        actual: (u32, u32),
        baseline: (u32, u32),
    },
}

/// The `<name>.json` sidecar written next to `<name>.png`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BaselineMeta {
    pub width: u32,
    pub height: u32,
    pub dpr: f64,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    pub url: String,
    #[serde(default)]
    pub created_at_ms: u64,
}

/// `[a-z0-9][a-z0-9._-]{0,63}`: a file stem, never a path.
pub fn validate_baseline_name(name: &str) -> Result<(), CommandError> {
    let valid = !name.is_empty()
        && name.len() <= BASELINE_NAME_MAX_CHARS
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        });
    if valid {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "baseline {name:?} must match [a-z0-9][a-z0-9._-]{{0,63}} (a name, not a path)"
        )))
    }
}

/// Largest YIQ squared distance (black vs white), the normalization constant of pixelmatch.
const MAX_YIQ_DELTA: f64 = 35_215.0;

fn blend_over_white(rgba: [u8; 4]) -> [f64; 3] {
    let alpha = rgba[3] as f64 / 255.0;
    let mix = |channel: u8| 255.0 + (channel as f64 - 255.0) * alpha;
    [mix(rgba[0]), mix(rgba[1]), mix(rgba[2])]
}

fn yiq_delta(a: [u8; 4], b: [u8; 4]) -> f64 {
    let [r1, g1, b1] = blend_over_white(a);
    let [r2, g2, b2] = blend_over_white(b);
    let y = |r: f64, g: f64, b: f64| r * 0.298_895_31 + g * 0.586_622_47 + b * 0.114_482_23;
    let i = |r: f64, g: f64, b: f64| r * 0.595_977_99 - g * 0.274_176_10 - b * 0.321_801_89;
    let q = |r: f64, g: f64, b: f64| r * 0.211_470_17 - g * 0.522_617_11 + b * 0.311_146_94;
    let dy = y(r1, g1, b1) - y(r2, g2, b2);
    let di = i(r1, g1, b1) - i(r2, g2, b2);
    let dq = q(r1, g1, b1) - q(r2, g2, b2);
    0.5053 * dy * dy + 0.299 * di * di + 0.1957 * dq * dq
}

fn in_masks(x: u32, y: u32, masks: &[PixelRect]) -> bool {
    masks
        .iter()
        .any(|m| x >= m.x && y >= m.y && x - m.x < m.width && y - m.y < m.height)
}

fn pixel(image: &CaptureImage, index: usize) -> [u8; 4] {
    let at = index * 4;
    [
        image.rgba[at],
        image.rgba[at + 1],
        image.rgba[at + 2],
        image.rgba[at + 3],
    ]
}

/// Per pixel: `None` when masked, else whether it differs.
fn classify(
    actual: &CaptureImage,
    baseline: &CaptureImage,
    threshold: f64,
    masks: &[PixelRect],
    mut visit: impl FnMut(usize, Option<bool>),
) {
    let limit = MAX_YIQ_DELTA * threshold.clamp(0.0, 1.0).powi(2);
    for y in 0..actual.height {
        for x in 0..actual.width {
            let index = (y * actual.width + x) as usize;
            if in_masks(x, y, masks) {
                visit(index, None);
                continue;
            }
            let a = pixel(actual, index);
            let b = pixel(baseline, index);
            visit(index, Some(a != b && yiq_delta(a, b) > limit));
        }
    }
}

/// Normalized perceptual distance (0 = same colour, 1 = the largest YIQ distance; black vs
/// white is ~0.97) of two RGBA
/// pixels, alpha-blended over white first.
pub fn color_distance(a: [u8; 4], b: [u8; 4]) -> f64 {
    (yiq_delta(a, b) / MAX_YIQ_DELTA).sqrt().min(1.0)
}

/// Compare two images; masked pixels never count as different.
pub fn compare_images(
    actual: &CaptureImage,
    baseline: &CaptureImage,
    threshold: f64,
    masks: &[PixelRect],
) -> VisualCompare {
    if (actual.width, actual.height) != (baseline.width, baseline.height) {
        return VisualCompare::SizeMismatch {
            actual: (actual.width, actual.height),
            baseline: (baseline.width, baseline.height),
        };
    }
    let mut diff = VisualDiff {
        width: actual.width,
        height: actual.height,
        diff_pixels: 0,
        masked_pixels: 0,
    };
    classify(actual, baseline, threshold, masks, |_, state| match state {
        None => diff.masked_pixels += 1,
        Some(true) => diff.diff_pixels += 1,
        Some(false) => {}
    });
    VisualCompare::Compared(diff)
}

/// `maxDiffPixels` (default 0) or `maxDiffRatio` decides.
pub fn diff_passes(
    diff: &VisualDiff,
    max_diff_pixels: Option<u64>,
    max_diff_ratio: Option<f64>,
) -> bool {
    match max_diff_ratio {
        Some(ratio) => diff.ratio() <= ratio,
        None => diff.diff_pixels <= max_diff_pixels.unwrap_or(0),
    }
}

/// Diff picture: the actual capture dimmed to grey, differing pixels in red, masks in
/// blue. Both images must have the same size.
pub fn render_diff_image(
    actual: &CaptureImage,
    baseline: &CaptureImage,
    threshold: f64,
    masks: &[PixelRect],
) -> Result<CaptureImage, CommandError> {
    if (actual.width, actual.height) != (baseline.width, baseline.height) {
        return Err(CommandError::invalid_capture_image(format!(
            "diff needs equal sizes: {}x{} vs {}x{}",
            actual.width, actual.height, baseline.width, baseline.height
        )));
    }
    let mut rgba = vec![0u8; actual.rgba.len()];
    classify(actual, baseline, threshold, masks, |index, state| {
        let at = index * 4;
        let [r, g, b, _] = pixel(actual, index);
        // Luma of the actual pixel, faded towards white so the marks stand out.
        let luma = (0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64) as u32;
        let grey = (255 - (255 - luma) / 4) as u8;
        let out = match state {
            Some(true) => [255, 0, 0, 255],
            Some(false) => [grey, grey, grey, 255],
            None => [grey / 2, grey / 2, 255, 255],
        };
        rgba[at..at + 4].copy_from_slice(&out);
    });
    CaptureImage::new(actual.width, actual.height, rgba)
}

/// A viewport rectangle (CSS px) mapped into a capture that starts at `origin`, clipped to
/// the image; `None` when it falls outside.
pub fn mask_in_image(
    rect: (i32, i32, u32, u32),
    origin: (i32, i32),
    image: (u32, u32),
) -> Option<PixelRect> {
    let (x, y, width, height) = rect;
    let left = (x as i64 - origin.0 as i64).max(0);
    let top = (y as i64 - origin.1 as i64).max(0);
    let right = (x as i64 - origin.0 as i64 + width as i64).min(image.0 as i64);
    let bottom = (y as i64 - origin.1 as i64 + height as i64).min(image.1 as i64);
    if right <= left || bottom <= top {
        return None;
    }
    Some(PixelRect {
        x: left as u32,
        y: top as u32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    })
}

/// The baseline was captured with another device pixel ratio.
pub fn environment_mismatch(meta: &BaselineMeta, current_dpr: f64) -> bool {
    (meta.dpr - current_dpr).abs() > 1e-6
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> CaptureImage {
        CaptureImage::new(
            width,
            height,
            rgba.iter()
                .copied()
                .cycle()
                .take((width * height * 4) as usize)
                .collect(),
        )
        .unwrap()
    }

    fn paint(image: &mut CaptureImage, x: u32, y: u32, rgba: [u8; 4]) {
        let at = ((y * image.width + x) * 4) as usize;
        image.rgba[at..at + 4].copy_from_slice(&rgba);
    }

    fn compared(result: VisualCompare) -> VisualDiff {
        match result {
            VisualCompare::Compared(diff) => diff,
            other => panic!("expected a comparison, got {other:?}"),
        }
    }

    #[test]
    fn s023_r16_identical_images_have_zero_diff() {
        let image = solid(8, 4, [10, 120, 200, 255]);
        let diff = compared(compare_images(&image, &image.clone(), 0.1, &[]));
        assert_eq!(diff.diff_pixels, 0);
        assert_eq!(diff.ratio(), 0.0);
        assert_eq!((diff.width, diff.height), (8, 4));
        assert!(diff_passes(&diff, None, None));
        assert_eq!(color_distance([1, 2, 3, 255], [1, 2, 3, 255]), 0.0);
    }

    #[test]
    fn s023_r16_threshold_ignores_small_color_changes_and_counts_large_ones() {
        let black_white = color_distance([0, 0, 0, 255], [255, 255, 255, 255]);
        // pixelmatch normalizes by the largest YIQ delta (saturated chroma), so black vs
        // white is ~0.97, not 1.
        assert!(black_white > 0.95 && black_white <= 1.0, "{black_white}");
        let near = color_distance([100, 100, 100, 255], [103, 101, 100, 255]);
        assert!(near < 0.05, "{near}");
        // Transparent pixels blend over white.
        assert!(color_distance([0, 0, 0, 0], [255, 255, 255, 255]) < 1e-9);
        let baseline = solid(4, 4, [100, 100, 100, 255]);
        let mut actual = baseline.clone();
        paint(&mut actual, 0, 0, [103, 101, 100, 255]);
        paint(&mut actual, 1, 0, [220, 30, 30, 255]);
        paint(&mut actual, 2, 0, [0, 0, 0, 255]);
        let diff = compared(compare_images(&actual, &baseline, 0.1, &[]));
        assert_eq!(diff.diff_pixels, 2);
        let strict = compared(compare_images(&actual, &baseline, 0.0, &[]));
        assert_eq!(strict.diff_pixels, 3);
        let loose = compared(compare_images(&actual, &baseline, 1.0, &[]));
        assert_eq!(loose.diff_pixels, 0);
    }

    #[test]
    fn s023_r16_max_diff_pixels_and_ratio_decide_pass() {
        let diff = VisualDiff {
            width: 10,
            height: 10,
            diff_pixels: 3,
            masked_pixels: 0,
        };
        assert!((diff.ratio() - 0.03).abs() < 1e-12);
        assert!(
            !diff_passes(&diff, None, None),
            "default maxDiffPixels is 0"
        );
        assert!(!diff_passes(&diff, Some(2), None));
        assert!(diff_passes(&diff, Some(3), None));
        assert!(!diff_passes(&diff, None, Some(0.02)));
        assert!(diff_passes(&diff, None, Some(0.03)));
    }

    #[test]
    fn s023_r16_mask_excludes_pixels() {
        let baseline = solid(10, 10, [255, 255, 255, 255]);
        let mut actual = baseline.clone();
        for x in 2..5 {
            paint(&mut actual, x, 3, [0, 0, 0, 255]);
        }
        paint(&mut actual, 9, 9, [0, 0, 0, 255]);
        let mask = PixelRect {
            x: 2,
            y: 3,
            width: 3,
            height: 1,
        };
        let diff = compared(compare_images(&actual, &baseline, 0.1, &[mask]));
        assert_eq!(diff.diff_pixels, 1);
        assert_eq!(diff.masked_pixels, 3);
        // Viewport masks map into an element capture and clip to it.
        assert_eq!(
            mask_in_image((105, 52, 20, 10), (100, 50), (10, 10)),
            Some(PixelRect {
                x: 5,
                y: 2,
                width: 5,
                height: 8
            })
        );
        assert_eq!(
            mask_in_image((90, 40, 15, 15), (100, 50), (10, 10)),
            Some(PixelRect {
                x: 0,
                y: 0,
                width: 5,
                height: 5
            })
        );
        assert_eq!(mask_in_image((0, 0, 50, 40), (100, 50), (10, 10)), None);
        assert_eq!(mask_in_image((100, 50, 0, 4), (100, 50), (10, 10)), None);
    }

    #[test]
    fn s023_r16_size_mismatch_reason() {
        let a = solid(10, 5, [0, 0, 0, 255]);
        let b = solid(10, 6, [0, 0, 0, 255]);
        assert_eq!(
            compare_images(&a, &b, 0.1, &[]),
            VisualCompare::SizeMismatch {
                actual: (10, 5),
                baseline: (10, 6)
            }
        );
        assert!(render_diff_image(&a, &b, 0.1, &[]).is_err());
    }

    #[test]
    fn s023_r16_diff_image_marks_changed_pixels() {
        let baseline = solid(3, 1, [200, 200, 200, 255]);
        let mut actual = baseline.clone();
        paint(&mut actual, 1, 0, [0, 0, 0, 255]);
        let mask = PixelRect {
            x: 2,
            y: 0,
            width: 1,
            height: 1,
        };
        let diff = render_diff_image(&actual, &baseline, 0.1, &[mask]).unwrap();
        assert_eq!((diff.width, diff.height), (3, 1));
        let pixel = |x: usize| &diff.rgba[x * 4..x * 4 + 4];
        assert_eq!(pixel(1), [255, 0, 0, 255]);
        let same = pixel(0);
        assert_eq!(same[0], same[1]);
        assert_eq!(same[1], same[2]);
        assert!(same[0] > 200, "unchanged pixels are a light grey");
        let masked = pixel(2);
        assert!(masked[2] > masked[0], "masked pixels are tinted blue");
    }

    #[test]
    fn s023_r17_baseline_name_rejects_paths_and_bad_chars() {
        for good in ["home", "checkout-resumen", "a", "v1.2_final", "0abc"] {
            assert!(validate_baseline_name(good).is_ok(), "{good}");
        }
        let long = "a".repeat(65);
        for bad in [
            "",
            "../x",
            "a/b",
            "a\\b",
            ".hidden",
            "-x",
            "_x",
            "Home",
            "a b",
            "ñ",
            long.as_str(),
        ] {
            assert!(validate_baseline_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_baseline_name(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn s023_r17_environment_mismatch_on_dpr() {
        let meta = BaselineMeta {
            width: 100,
            height: 50,
            dpr: 1.0,
            mode: "viewport".into(),
            user_agent: None,
            url: "http://x/".into(),
            created_at_ms: 0,
        };
        assert!(!environment_mismatch(&meta, 1.0));
        assert!(environment_mismatch(&meta, 2.0));
        let wire = serde_json::to_value(&meta).unwrap();
        assert_eq!(wire["dpr"], 1.0);
        assert!(wire.get("userAgent").is_none());
        let back: BaselineMeta = serde_json::from_value(wire).unwrap();
        assert_eq!(back, meta);
    }
}
