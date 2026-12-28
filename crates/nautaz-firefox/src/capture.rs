//! The picture of the viewport as Nautaz wants it: exact size, RGBA.

use base64::Engine;

/// `encoded`: the base64 PNG of `browsingContext.captureScreenshot`. Its size is checked
/// before a pixel is decoded.
pub fn rgba(encoded: &str, size: (u32, u32)) -> Result<Vec<u8>, String> {
    let bytes = (size.0 as usize)
        .checked_mul(size.1 as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|bytes| *bytes <= nautaz_protocol::MAX_EXECUTOR_BLOB)
        .ok_or_else(|| format!("a picture of {}x{} is over the limit", size.0, size.1))?;
    let file = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| format!("picture base64: {error}"))?;
    let broken = |error: png::DecodingError| format!("picture PNG: {error}");
    let limits = png::Limits {
        bytes: bytes + (1 << 20),
    };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(file), limits);
    let header = decoder.read_header_info().map_err(broken)?;
    if header.size() != size {
        return Err(format!(
            "Firefox painted {}x{} for a viewport of {}x{}",
            header.width, header.height, size.0, size.1
        ));
    }
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let length = reader
        .output_buffer_size()
        .filter(|length| *length <= bytes)
        .ok_or("picture PNG: more bytes than its size says")?;
    let mut pixels = vec![0; length];
    let frame = reader.next_frame(&mut pixels).map_err(broken)?;
    match frame.color_type {
        png::ColorType::Rgba => Ok(pixels),
        png::ColorType::Rgb => Ok(pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|[r, g, b]| [*r, *g, *b, 255])
            .collect()),
        other => Err(format!("picture PNG: unexpected colors {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(size: (u32, u32), color: png::ColorType, pixels: &[u8]) -> String {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, size.0, size.1);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(pixels).unwrap();
        writer.finish().unwrap();
        base64::engine::general_purpose::STANDARD.encode(file)
    }

    #[test]
    fn m16_a_picture_becomes_rgba() {
        let pixels = [1, 2, 3, 255, 4, 5, 6, 255];
        let picture = encoded((2, 1), png::ColorType::Rgba, &pixels);
        assert_eq!(rgba(&picture, (2, 1)).unwrap(), pixels);
        let picture = encoded((2, 1), png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6]);
        assert_eq!(rgba(&picture, (2, 1)).unwrap(), pixels);
    }

    #[test]
    fn m16_another_size_is_refused_before_decoding() {
        let picture = encoded((2, 1), png::ColorType::Rgba, &[0; 8]);
        assert!(rgba(&picture, (1, 2)).unwrap_err().contains("2x1"));
        // Only the header: a decoder that went on would fail differently.
        let huge = encoded((60000, 1), png::ColorType::Grayscale, &[0; 60000]);
        assert!(
            rgba(&huge[..80], (800, 600))
                .unwrap_err()
                .contains("60000x1")
        );
    }

    #[test]
    fn m16_what_is_not_a_picture_is_an_error() {
        for text in ["", "@@@", "aGVsbG8="] {
            assert!(rgba(text, (1, 1)).is_err(), "{text}");
        }
        let whole = encoded((64, 64), png::ColorType::Rgba, &[7; 64 * 64 * 4]);
        assert!(rgba(&whole[..whole.len() / 2 / 4 * 4], (64, 64)).is_err());
        assert!(rgba("", (100_000, 100_000)).unwrap_err().contains("limit"));
    }
}
