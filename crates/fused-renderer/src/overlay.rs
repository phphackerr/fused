//! Draws glyphs, and shapes that lie on top of text, with a render pass.
use crate::{
    atlas::{Atlas, Reset, Slot},
    glyph::{Face, STEPS, Smoothing},
};
use std::ops::Range;
use vello::wgpu;

/// Edges in device pixels: left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(transparent)]
pub struct Area(pub [f32; 4]);

impl Area {
    pub const EVERYTHING: Self = Self([-1e9, -1e9, 1e9, 1e9]);
    pub const NOTHING: Self = Self([1e9, 1e9, -1e9, -1e9]);

    pub fn is_empty(self) -> bool {
        self.0[0] >= self.0[2] || self.0[1] >= self.0[3]
    }

    pub fn intersect(self, other: Self) -> Self {
        let ([a, b, c, d], [e, f, g, h]) = (self.0, other.0);
        Self([a.max(e), b.max(f), c.min(g), d.min(h)])
    }

    pub fn union(self, other: Self) -> Self {
        let ([a, b, c, d], [e, f, g, h]) = (self.0, other.0);
        Self([a.min(e), b.min(f), c.max(g), d.max(h)])
    }

    /// Whether the area reaches a rounded corner of `outer`.
    pub fn touches_corner(self, outer: Self, radius: f32) -> bool {
        let ([a, b, c, d], [e, f, g, h]) = (self.0, outer.0);
        let radius = radius.abs();
        let beside = a < e + radius || c > g - radius;
        let above = b < f + radius || d > h - radius;
        radius > 0. && beside && above
    }
}

/// Limits drawing to a rectangle and to one rectangle with round corners.
/// Here and in [`Item::Quad`] a negative radius cuts the corners straight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub area: Area,
    pub round: Area,
    pub radius: f32,
}

/// What to draw after the shapes of a layer.
#[derive(Clone, Debug)]
pub enum Item {
    Glyphs {
        face: Face,
        /// Part of [`Queue::glyphs`].
        glyphs: Range<usize>,
        color: [f32; 4],
        clip: Clip,
    },
    /// A filled rectangle, or its border when `stroke` is not zero.
    Quad {
        area: Area,
        radius: f32,
        stroke: f32,
        color: [f32; 4],
        clip: Clip,
    },
}

/// Glyph number and the position of its origin in device pixels.
#[derive(Clone, Copy, Debug)]
pub struct PlacedGlyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

const FILL: f32 = 0.;
const GLYPH: f32 = 1.;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Instance {
    area: Area,
    clip: Area,
    round: Area,
    color: [f32; 4],
    /// Atlas position of a glyph, or corner radius and stroke width.
    detail: [f32; 2],
    kind: f32,
    round_radius: f32,
}

impl Instance {
    fn new(area: Area, color: [f32; 4], clip: &Clip, detail: [f32; 2], kind: f32) -> Self {
        Self {
            area,
            clip: clip.area,
            round: clip.round,
            color,
            round_radius: clip.radius,
            detail,
            kind,
        }
    }

    fn glyph(slot: &Slot, (x, y): (i32, i32), color: [f32; 4], clip: &Clip) -> Self {
        let (left, top) = ((x + slot.left) as f32, (y + slot.top) as f32);
        let (right, bottom) = (left + slot.width as f32, top + slot.height as f32);
        let place = [slot.x as f32, slot.y as f32];
        Self::new(Area([left, top, right, bottom]), color, clip, place, GLYPH)
    }
}

/// Whole pixel and the part of a pixel, counted in [`STEPS`].
fn split(x: f32) -> (i32, i32) {
    let steps = (x * STEPS as f32).round() as i32;
    (steps.div_euclid(STEPS), steps.rem_euclid(STEPS))
}

/// Settings of one frame.
#[derive(Clone, Copy)]
pub struct Settings {
    pub size: (u32, u32),
    pub smoothing: Smoothing,
    pub density: f32,
    /// The target converts from linear light to sRGB by itself.
    pub linear: bool,
}

pub struct Overlay {
    atlas: Atlas,
    /// One for each color channel, because a glyph covers them differently.
    pipelines: [wgpu::RenderPipeline; 3],
    /// The same for a target that the GPU mixes by the amount of light.
    linear_pipelines: Option<[wgpu::RenderPipeline; 3]>,
    pipeline_layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    viewport: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    instances: Vec<Instance>,
    buffer: wgpu::Buffer,
}

impl Overlay {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let atlas = Atlas::new(device);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let viewport = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("overlay viewport"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("overlay.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("overlay"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = create_pipelines(device, &pipeline_layout, &shader, format);
        let bindings = bind(device, &layout, &viewport, &atlas);
        Self {
            atlas,
            pipelines,
            linear_pipelines: None,
            pipeline_layout,
            shader,
            format,
            layout,
            viewport,
            bindings,
            instances: Vec::new(),
            buffer: instance_buffer(device, 1024),
        }
    }

    /// Upload everything a frame needs. Returns the instances of each layer.
    pub fn prepare<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        settings: Settings,
        layers: impl Iterator<Item = &'a [Item]> + Clone,
        glyphs: &[PlacedGlyph],
    ) -> Vec<Range<u32>> {
        // The atlas grows a few times at most. If the glyphs of one frame do
        // not fit even then, the frame has no text rather than wrong text.
        let mut ranges = Vec::new();
        for _ in 0..4 {
            match self.collect(device, queue, settings.smoothing, layers.clone(), glyphs) {
                Ok(done) => {
                    ranges = done;
                    break;
                }
                Err(Reset) => {
                    self.instances.clear();
                    self.bindings = bind(device, &self.layout, &self.viewport, &self.atlas);
                }
            }
        }
        ranges.resize(layers.count(), 0..0);
        let (width, height) = settings.size;
        let linear = if settings.linear { 1. } else { 0. };
        let uniform = [width as f32, height as f32, settings.density, linear];
        queue.write_buffer(&self.viewport, 0, bytemuck::cast_slice(&uniform));
        if settings.linear && self.linear_pipelines.is_none() {
            self.linear_pipelines = Some(create_pipelines(
                device,
                &self.pipeline_layout,
                &self.shader,
                self.format.add_srgb_suffix(),
            ));
        }
        if self.instances.len() as u64 * size_of::<Instance>() as u64 > self.buffer.size() {
            self.buffer = instance_buffer(device, self.instances.len().next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.instances));
        ranges
    }

    fn collect<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        smoothing: Smoothing,
        layers: impl Iterator<Item = &'a [Item]>,
        glyphs: &[PlacedGlyph],
    ) -> Result<Vec<Range<u32>>, Reset> {
        self.instances.clear();
        let mut ranges = Vec::new();
        for items in layers {
            let start = self.instances.len() as u32;
            for item in items {
                match item {
                    Item::Glyphs {
                        face,
                        glyphs: range,
                        color,
                        clip,
                    } => {
                        let number = self.atlas.face(face, smoothing);
                        for glyph in &glyphs[range.clone()] {
                            let (x, step) = split(glyph.x);
                            let slot = self
                                .atlas
                                .glyph(device, queue, number, face, glyph.id, step)?;
                            if let Some(slot) = slot {
                                // Hinted strokes stay sharp only on whole rows.
                                let origin = (x, glyph.y.round() as i32);
                                self.instances
                                    .push(Instance::glyph(&slot, origin, *color, clip));
                            }
                        }
                    }
                    Item::Quad {
                        area,
                        radius,
                        stroke,
                        color,
                        clip,
                    } => self.instances.push(Instance::new(
                        *area,
                        *color,
                        clip,
                        [*radius, *stroke],
                        FILL,
                    )),
                }
            }
            ranges.push(start..self.instances.len() as u32);
        }
        Ok(ranges)
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        linear: bool,
        instances: Range<u32>,
    ) {
        if instances.is_empty() {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        let pipelines = match &self.linear_pipelines {
            Some(pipelines) if linear => pipelines,
            _ => &self.pipelines,
        };
        for pipeline in pipelines {
            pass.set_pipeline(pipeline);
            pass.draw(0..4, instances.clone());
        }
    }
}

/// One pipeline for each color channel.
fn create_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> [wgpu::RenderPipeline; 3] {
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
    ];
    let channels = [
        ("red", wgpu::ColorWrites::RED),
        ("green", wgpu::ColorWrites::GREEN),
        ("blue", wgpu::ColorWrites::BLUE),
    ];
    channels.map(|(entry_point, write_mask)| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    })
}

fn instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("overlay instances"),
        size: (count * size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    viewport: &wgpu::Buffer,
    atlas: &Atlas,
) -> wgpu::BindGroup {
    let view = atlas.texture.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("overlay"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: viewport.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_split_into_pixels_and_steps() {
        assert_eq!(split(3.), (3, 0));
        assert_eq!(split(3.26), (3, 1));
        assert_eq!(split(3.9), (4, 0));
        assert_eq!(split(-0.25), (-1, 3));
    }

    #[test]
    fn only_the_corners_of_a_round_clip_matter() {
        let outer = Area([0., 0., 100., 100.]);
        assert!(!Area([0., 20., 100., 40.]).touches_corner(outer, 10.));
        assert!(!Area([20., 0., 80., 100.]).touches_corner(outer, 10.));
        assert!(Area([0., 0., 100., 100.]).touches_corner(outer, 10.));
        assert!(!Area([0., 0., 100., 100.]).touches_corner(outer, 0.));
        assert!(Area([0., 0., 5., 5.]).touches_corner(outer, -10.));
    }
}
