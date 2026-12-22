//! Keeps drawn glyphs in one texture so that each is rasterized only once.
use crate::glyph::{Bitmap, Face, STEPS, Scaler, Smoothing};
use std::collections::HashMap;
use vello::wgpu;

const FIRST_SIZE: u32 = 1024;
const LARGEST_SIZE: u32 = 4096;

/// The atlas has no free space. Glyphs placed before are no longer valid.
#[derive(Debug, PartialEq)]
pub struct Reset;

/// Place of a glyph image in the atlas and relative to its origin.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

#[derive(PartialEq, Eq, Hash)]
struct FaceKey {
    font: u64,
    index: u32,
    size: u32,
    coords: Vec<i16>,
    skew: u32,
    embolden: bool,
    smoothing: Smoothing,
}

pub struct Atlas {
    pub texture: wgpu::Texture,
    shelves: Shelves,
    faces: HashMap<FaceKey, usize>,
    scalers: Vec<(Scaler, Smoothing)>,
    /// By face, glyph and horizontal step. Blank glyphs have no slot.
    slots: HashMap<(usize, u32, i32), Option<Slot>>,
}

impl Atlas {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            texture: create_texture(device, FIRST_SIZE),
            shelves: Shelves::new(FIRST_SIZE),
            faces: HashMap::new(),
            scalers: Vec::new(),
            slots: HashMap::new(),
        }
    }

    /// Number of a face for [`Atlas::glyph`]. It is valid until a reset.
    pub fn face(&mut self, face: &Face, smoothing: Smoothing) -> usize {
        let key = FaceKey {
            font: face.font.data.id(),
            index: face.font.index,
            size: face.size.to_bits(),
            coords: face.coords.clone(),
            skew: face.skew.to_bits(),
            embolden: face.embolden,
            smoothing,
        };
        *self.faces.entry(key).or_insert_with(|| {
            self.scalers.push((Scaler::new(face), smoothing));
            self.scalers.len() - 1
        })
    }

    pub fn glyph(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        number: usize,
        face: &Face,
        id: u32,
        step: i32,
    ) -> Result<Option<Slot>, Reset> {
        debug_assert!((0..STEPS).contains(&step));
        if let Some(slot) = self.slots.get(&(number, id, step)) {
            return Ok(*slot);
        }
        let (scaler, smoothing) = &self.scalers[number];
        let slot = match scaler.render(face, id, step, *smoothing) {
            None => None,
            // It cannot fit even into an empty atlas.
            Some(image) if image.width.max(image.height) > LARGEST_SIZE => None,
            Some(image) => match self.shelves.place(image.width, image.height) {
                Some((x, y)) => Some(self.upload(queue, &image, x, y)),
                None => {
                    self.reset(device);
                    return Err(Reset);
                }
            },
        };
        self.slots.insert((number, id, step), slot);
        Ok(slot)
    }

    fn upload(&self, queue: &wgpu::Queue, image: &Bitmap, x: u32, y: u32) -> Slot {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &image.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
        );
        Slot {
            x,
            y,
            width: image.width,
            height: image.height,
            left: image.left,
            top: image.top,
        }
    }

    /// Start again with a larger texture, or an empty one of the largest size.
    fn reset(&mut self, device: &wgpu::Device) {
        let largest = LARGEST_SIZE.min(device.limits().max_texture_dimension_2d);
        let size = (self.shelves.size * 2).min(largest);
        // Draws that are already submitted keep the old texture alive.
        self.texture = create_texture(device, size);
        self.shelves = Shelves::new(size);
        self.faces.clear();
        self.scalers.clear();
        self.slots.clear();
    }
}

fn create_texture(device: &wgpu::Device, size: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glyph atlas"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Packs images into rows of similar height.
struct Shelves {
    size: u32,
    /// Top edge, height, and used width of each row.
    rows: Vec<(u32, u32, u32)>,
}

impl Shelves {
    fn new(size: u32) -> Self {
        Self {
            size,
            rows: Vec::new(),
        }
    }

    fn place(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        // Rounding lets glyphs of nearly the same height share a row.
        let row_height = height.next_multiple_of(4);
        let size = self.size;
        if let Some((y, _, used)) = self
            .rows
            .iter_mut()
            .find(|(_, h, used)| *h == row_height && used.saturating_add(width) <= size)
        {
            let x = *used;
            *used += width;
            return Some((x, *y));
        }
        let y = self.rows.last().map_or(0, |(y, h, _)| y + h);
        if width > size || y + row_height > size {
            return None;
        }
        self.rows.push((y, row_height, width));
        Some((0, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelves_place_images_without_overlap() {
        let mut shelves = Shelves::new(64);
        let mut placed: Vec<(u32, u32, u32, u32)> = Vec::new();
        for i in 0.. {
            let (w, h) = (5 + i % 7, 3 + i % 11);
            let Some((x, y)) = shelves.place(w, h) else {
                break;
            };
            assert!(x + w <= 64 && y + h <= 64);
            for &(px, py, pw, ph) in &placed {
                assert!(x >= px + pw || px >= x + w || y >= py + ph || py >= y + h);
            }
            placed.push((x, y, w, h));
        }
        assert!(placed.len() > 30, "{}", placed.len());
        assert_eq!(shelves.place(65, 1), None);
    }
}
