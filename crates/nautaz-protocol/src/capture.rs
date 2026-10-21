use super::*;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CaptureMode {
    #[default]
    Viewport,
    FullPage,
    Element,
    Clip,
}
impl CaptureMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewport => "viewport",
            Self::FullPage => "fullPage",
            Self::Element => "element",
            Self::Clip => "clip",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CaptureClip {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl CaptureClip {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.x < 0 || self.y < 0 {
            return Err(CommandError::invalid_capture_clip(
                "clip x and y must be >= 0",
            ));
        }
        if self.width == 0 || self.height == 0 {
            return Err(CommandError::invalid_capture_clip(
                "clip width and height must be > 0",
            ));
        }
        validate_capture_size(self.width, self.height)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
impl CaptureImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, CommandError> {
        validate_capture_size(width, height)?;
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| CommandError::invalid_capture_image("image size overflow"))?;
        if rgba.len() != expected {
            return Err(CommandError::invalid_capture_image(format!(
                "expected {expected} RGBA bytes for {width}x{height}, got {}",
                rgba.len()
            )));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn crop(&self, clip: &CaptureClip) -> Result<Self, CommandError> {
        clip.validate()?;
        let right = clip.x as i64 + clip.width as i64;
        let bottom = clip.y as i64 + clip.height as i64;
        if right > self.width as i64 || bottom > self.height as i64 {
            return Err(CommandError::capture_clip_out_of_bounds(
                clip,
                self.width,
                self.height,
            ));
        }
        let mut rgba = Vec::with_capacity(clip.width as usize * clip.height as usize * 4);
        for row in 0..clip.height {
            let start = (((clip.y as u32 + row) * self.width + clip.x as u32) * 4) as usize;
            let end = start + clip.width as usize * 4;
            rgba.extend_from_slice(&self.rgba[start..end]);
        }
        Self::new(clip.width, clip.height, rgba)
    }

    /// Composite the Nautaz agent cursor. Returns whether any pixel was painted.
    pub fn overlay_cursor(&mut self, x: i32, y: i32, palette: CursorPalette) -> bool {
        overlay_agent_cursor(&mut self.rgba, self.width, self.height, x, y, palette)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureTile {
    pub x: u32,
    pub y: u32,
    pub image: CaptureImage,
}

pub fn validate_capture_size(width: u32, height: u32) -> Result<(), CommandError> {
    if width == 0
        || height == 0
        || width > MAX_CAPTURE_SIDE
        || height > MAX_CAPTURE_SIDE
        || (width as u64) * (height as u64) > MAX_CAPTURE_PIXELS
    {
        return Err(CommandError::capture_too_large(width, height));
    }
    Ok(())
}

pub fn stitch_capture(
    width: u32,
    height: u32,
    tiles: &[CaptureTile],
) -> Result<CaptureImage, CommandError> {
    if tiles.is_empty() {
        return Err(CommandError::invalid_capture_image(
            "capture stitching requires at least one tile",
        ));
    }
    validate_capture_size(width, height)?;
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for tile in tiles {
        let right = tile.x as u64 + tile.image.width as u64;
        let bottom = tile.y as u64 + tile.image.height as u64;
        if right > width as u64 || bottom > height as u64 {
            return Err(CommandError::new(
                "CAPTURE_TILE_OUT_OF_BOUNDS",
                format!(
                    "Tile {}x{} at ({}, {}) does not fit in {}x{}",
                    tile.image.width, tile.image.height, tile.x, tile.y, width, height
                ),
            ));
        }
        for row in 0..tile.image.height {
            let source = (row * tile.image.width * 4) as usize;
            let destination = (((tile.y + row) * width + tile.x) * 4) as usize;
            let bytes = tile.image.width as usize * 4;
            rgba[destination..destination + bytes]
                .copy_from_slice(&tile.image.rgba[source..source + bytes]);
        }
    }
    CaptureImage::new(width, height, rgba)
}

const AGENT_CURSOR: [(i32, i32); 4] = [(0, 0), (0, 18), (5, 12), (13, 11)];

fn cursor_point_in_polygon(px: f32, py: f32) -> bool {
    let mut inside = false;
    let mut j = AGENT_CURSOR.len() - 1;
    for (i, (xi, yi)) in AGENT_CURSOR.iter().copied().enumerate() {
        let (xj, yj) = AGENT_CURSOR[j];
        if ((yi as f32 > py) != (yj as f32 > py))
            && (px < (xj - xi) as f32 * (py - yi as f32) / (yj - yi) as f32 + xi as f32)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn set_capture_pixel(rgba: &mut [u8], width: u32, height: u32, x: i32, y: i32, color: Rgb) -> bool {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return false;
    }
    let offset = ((y as u32 * width + x as u32) * 4) as usize;
    rgba[offset] = color.r;
    rgba[offset + 1] = color.g;
    rgba[offset + 2] = color.b;
    rgba[offset + 3] = 255;
    true
}

fn draw_capture_line(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    from: (i32, i32),
    to: (i32, i32),
    color: Rgb,
) -> bool {
    let (mut x0, mut y0) = from;
    let (x1, y1) = to;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    let mut painted = false;
    loop {
        painted |= set_capture_pixel(rgba, width, height, x0, y0, color);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x0 += sx;
        }
        if twice <= dx {
            error += dx;
            y0 += sy;
        }
    }
    painted
}

pub fn overlay_agent_cursor(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    palette: CursorPalette,
) -> bool {
    let min_x = AGENT_CURSOR.iter().map(|point| point.0).min().unwrap_or(0);
    let max_x = AGENT_CURSOR.iter().map(|point| point.0).max().unwrap_or(0);
    let min_y = AGENT_CURSOR.iter().map(|point| point.1).min().unwrap_or(0);
    let max_y = AGENT_CURSOR.iter().map(|point| point.1).max().unwrap_or(0);
    let start_x = (x + min_x).max(0);
    let end_x = (x + max_x).min(width as i32 - 1);
    let start_y = (y + min_y).max(0);
    let end_y = (y + max_y).min(height as i32 - 1);
    let mut painted = false;
    for py in start_y..=end_y {
        for px in start_x..=end_x {
            let local_x = px as f32 + 0.5 - x as f32;
            let local_y = py as f32 + 0.5 - y as f32;
            if cursor_point_in_polygon(local_x, local_y) {
                painted |= set_capture_pixel(rgba, width, height, px, py, palette.fill);
            }
        }
    }
    for index in 0..AGENT_CURSOR.len() {
        let from = AGENT_CURSOR[index];
        let to = AGENT_CURSOR[(index + 1) % AGENT_CURSOR.len()];
        painted |= draw_capture_line(
            rgba,
            width,
            height,
            (x + from.0, y + from.1),
            (x + to.0, y + to.1),
            palette.outline,
        );
    }
    painted
}
