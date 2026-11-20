//! Spec 010: OSR frames (CEF BGRA) to egui textures.
//!
//! GPU path (default on Vulkan/Metal/DX12): one `Bgra8Unorm` wgpu texture per space,
//! registered as a native egui texture and filled with `queue.write_texture` straight from
//! the CEF buffer: no CPU color conversion and no intermediate copies. The channel order
//! is handled by the texture format; CEF's buffer is already premultiplied, as egui
//! expects. CPU path (GL backend, missing format support or `NAUTAZ_TEXTURE_UPLOAD=cpu`):
//! one single pass BGRA -> `Color32` into an egui managed texture.
//!
//! Only spaces that are drawn this frame call [`Textures::sync`]; spaces hidden by the
//! maximized layout or scrolled out of view are not uploaded until they are visible again.
use eframe::egui::{self, Color32, TextureHandle, TextureId, TextureOptions};
use eframe::egui_wgpu::{RenderState, wgpu};
use std::collections::BTreeMap;

pub const ENV_TEXTURE_UPLOAD: &str = "NAUTAZ_TEXTURE_UPLOAD";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadPath {
    Gpu,
    Cpu,
}

impl UploadPath {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gpu => "gpu",
            Self::Cpu => "cpu",
        }
    }

    /// `NAUTAZ_TEXTURE_UPLOAD=cpu` forces the CPU path; otherwise the GPU path when the
    /// backend is not GL and the format can be sampled and written.
    pub fn select(requested: Option<&str>, render_state: Option<&RenderState>) -> Self {
        if requested == Some("cpu") {
            return Self::Cpu;
        }
        let Some(state) = render_state else {
            return Self::Cpu;
        };
        if state.adapter.get_info().backend == wgpu::Backend::Gl {
            return Self::Cpu;
        }
        let usages = state
            .adapter
            .get_texture_format_features(FORMAT)
            .allowed_usages;
        if usages.contains(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST) {
            Self::Gpu
        } else {
            Self::Cpu
        }
    }
}

/// One OSR frame as the engine keeps it.
pub struct FrameRef<'a> {
    pub width: u32,
    pub height: u32,
    pub generation: u64,
    pub bgra: &'a [u8],
}

enum Slot {
    Gpu {
        texture: wgpu::Texture,
        id: TextureId,
    },
    Cpu(TextureHandle),
}

struct Entry {
    generation: u64,
    size: [u32; 2],
    slot: Slot,
}

pub struct Textures {
    path: UploadPath,
    render_state: Option<RenderState>,
    entries: BTreeMap<String, Entry>,
}

impl Textures {
    pub fn new(render_state: Option<RenderState>) -> Self {
        let requested = std::env::var(ENV_TEXTURE_UPLOAD).ok();
        let path = UploadPath::select(requested.as_deref(), render_state.as_ref());
        Self {
            path,
            render_state,
            entries: BTreeMap::new(),
        }
    }

    pub fn path(&self) -> UploadPath {
        self.path
    }

    /// Drops the textures of spaces that no longer exist.
    pub fn retain(&mut self, ids: &[String]) {
        let gone: Vec<String> = self
            .entries
            .keys()
            .filter(|id| !ids.contains(id))
            .cloned()
            .collect();
        for id in gone {
            if let Some(entry) = self.entries.remove(&id) {
                self.free(entry);
            }
        }
    }

    fn free(&self, entry: Entry) {
        if let (Slot::Gpu { texture, id }, Some(state)) = (entry.slot, &self.render_state) {
            state.renderer.write().free_texture(&id);
            texture.destroy();
        }
    }

    /// Texture of space `space` with `frame` uploaded if it changed. Returns the texture
    /// and the bytes uploaded now (`None` when the texture was already current).
    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        space: &str,
        frame: FrameRef<'_>,
    ) -> (TextureId, Option<usize>) {
        let size = [frame.width, frame.height];
        if let Some(entry) = self.entries.get(space)
            && entry.generation == frame.generation
            && entry.size == size
        {
            return (entry.id(), None);
        }
        let resized = self.entries.get(space).is_some_and(|e| e.size != size);
        if resized && let Some(entry) = self.entries.remove(space) {
            self.free(entry);
        }
        match (self.path, &self.render_state) {
            (UploadPath::Gpu, Some(state)) => {
                if !self.entries.contains_key(space) {
                    let texture = state.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("nautaz-space"),
                        size: wgpu::Extent3d {
                            width: frame.width,
                            height: frame.height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: FORMAT,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                    let id = state.renderer.write().register_native_texture(
                        &state.device,
                        &view,
                        wgpu::FilterMode::Linear,
                    );
                    self.entries.insert(
                        space.to_owned(),
                        Entry {
                            generation: 0,
                            size,
                            slot: Slot::Gpu { texture, id },
                        },
                    );
                }
                let entry = self.entries.get_mut(space).expect("inserted above");
                if let Slot::Gpu { texture, .. } = &entry.slot {
                    state.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        frame.bgra,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(4 * frame.width),
                            rows_per_image: Some(frame.height),
                        },
                        wgpu::Extent3d {
                            width: frame.width,
                            height: frame.height,
                            depth_or_array_layers: 1,
                        },
                    );
                }
                entry.generation = frame.generation;
                (entry.id(), Some(frame.bgra.len()))
            }
            _ => {
                let image = bgra_to_image(frame.width, frame.height, frame.bgra);
                let entry = self
                    .entries
                    .entry(space.to_owned())
                    .or_insert_with(|| Entry {
                        generation: 0,
                        size,
                        slot: Slot::Cpu(ctx.load_texture(
                            space.to_owned(),
                            egui::ColorImage::new([1, 1], vec![Color32::WHITE]),
                            TextureOptions::LINEAR,
                        )),
                    });
                if let Slot::Cpu(handle) = &mut entry.slot {
                    handle.set(image, TextureOptions::LINEAR);
                }
                entry.generation = frame.generation;
                entry.size = size;
                (entry.id(), Some(frame.bgra.len()))
            }
        }
    }
}

impl Entry {
    fn id(&self) -> TextureId {
        match &self.slot {
            Slot::Gpu { id, .. } => *id,
            Slot::Cpu(handle) => handle.id(),
        }
    }
}

/// CPU path: one pass from CEF's premultiplied BGRA to egui's premultiplied `Color32`.
pub fn bgra_to_image(width: u32, height: u32, bgra: &[u8]) -> egui::ColorImage {
    let pixels = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3]))
        .collect();
    egui::ColorImage::new([width as usize, height as usize], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec010_cpu_path_swaps_channels_in_one_pass() {
        // Two premultiplied BGRA pixels: opaque blue-ish and half-transparent red.
        let image = bgra_to_image(2, 1, &[200, 10, 20, 255, 0, 0, 128, 128]);
        assert_eq!(image.size, [2, 1]);
        assert_eq!(
            image.pixels,
            vec![
                Color32::from_rgba_premultiplied(20, 10, 200, 255),
                Color32::from_rgba_premultiplied(128, 0, 0, 128),
            ]
        );
    }

    #[test]
    fn spec010_cpu_is_forced_by_env_and_without_wgpu() {
        assert_eq!(UploadPath::select(Some("cpu"), None), UploadPath::Cpu);
        assert_eq!(UploadPath::select(None, None), UploadPath::Cpu);
        assert_eq!(UploadPath::select(Some("gpu"), None), UploadPath::Cpu);
    }
}
