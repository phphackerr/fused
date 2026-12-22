use super::*;
use crate::{Rect, TextRendering, TextSmoothing};

const WIDTH: u32 = 128;
const HEIGHT: u32 = 64;

const GRAY: TextRendering = TextRendering {
    smoothing: TextSmoothing::Gray,
    blending: TextBlending::Corrected,
    density: 1.,
};
const SUBPIXEL: TextRendering = TextRendering {
    smoothing: TextSmoothing::Subpixel,
    ..GRAY
};

/// Pixels of a drawing, or `None` on a computer without a suitable GPU.
fn pixels(options: TextRendering, draw: impl FnOnce(&mut Canvas)) -> Option<Pixels> {
    let mut context = RenderContext::new();
    let id = pollster::block_on(context.device(None))?;
    let (device, queue) = (&context.devices[id].device, &context.devices[id].queue);
    let texture = |usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        })
    };
    use wgpu::TextureUsages as Usage;
    let shapes = texture(Usage::STORAGE_BINDING | Usage::TEXTURE_BINDING);
    let output = texture(Usage::RENDER_ATTACHMENT | Usage::COPY_SRC);
    let mut canvas = Canvas::default();
    canvas.begin(1., 0);
    canvas.set_text_rendering(options);
    draw(&mut canvas);
    let mut painter = Painter::new(device, output.format()).unwrap();
    let target = Target {
        shapes: &shapes.create_view(&Default::default()),
        output: &output.create_view(&Default::default()),
        linear: Some(&linear_view(&output)),
        width: WIDTH,
        height: HEIGHT,
    };
    painter.paint(device, queue, &canvas, target).unwrap();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(WIDTH * HEIGHT * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                // A multiple of 256, as wgpu requires.
                bytes_per_row: Some(WIDTH * 4),
                rows_per_image: None,
            },
        },
        output.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buffer.get_mapped_range(..).unwrap().to_vec();
    Some(Pixels {
        data,
        layers: canvas.layers().len(),
    })
}

struct Pixels {
    data: Vec<u8>,
    layers: usize,
}

impl Pixels {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * WIDTH + x) * 4) as usize;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    fn count(&self, area: Rect, test: impl Fn([u8; 3]) -> bool) -> usize {
        let rows = area.y as u32..(area.y + area.height) as u32;
        let columns = area.x as u32..(area.x + area.width) as u32;
        rows.flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| test(self.at(x, y)))
            .count()
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

const ALL: Rect = Rect {
    x: 0.,
    y: 0.,
    width: WIDTH as f32,
    height: HEIGHT as f32,
};

fn write(canvas: &mut Canvas, x: f32, color: u32) {
    let text = canvas.shape("HHHHHHHHHH", 24.);
    canvas.draw_text(&text, x, 10., color);
}

fn is_colored([r, g, b]: [u8; 3]) -> bool {
    r != g || g != b
}

#[test]
fn text_edges_use_the_stripes_of_a_pixel() {
    let draw = |canvas: &mut Canvas| write(canvas, 4., 0xffffff);
    let Some(gray) = pixels(GRAY, draw) else {
        return;
    };
    assert!(gray.count(ALL, |p| p[0] > 200) > 50);
    assert_eq!(gray.count(ALL, is_colored), 0);
    let rgb = pixels(SUBPIXEL, draw).unwrap();
    assert!(rgb.count(ALL, |p| p == [255; 3]) > 50);
    assert!(rgb.count(ALL, is_colored) > 50);
}

#[test]
fn shapes_and_text_keep_their_order() {
    let red = |p| p == [255, 0, 0];
    let Some(image) = pixels(SUBPIXEL, |canvas| {
        canvas.rounded_rect(rect(0., 0., 128., 64.), 0., 0x0000ff);
        write(canvas, 0., 0xffffff);
        // A rectangle above the text does not need another layer.
        canvas.rounded_rect(rect(0., 0., 40., 64.), 0., 0xff0000);
        // A line does.
        canvas.polyline(&[(60., 0.), (60., 64.)], 16., 0xff0000);
    }) else {
        return;
    };
    assert_eq!(image.layers, 2);
    assert_eq!(image.count(rect(0., 0., 40., 64.), red), 40 * 64);
    assert_eq!(image.count(rect(52., 0., 16., 64.), red), 16 * 64);
    let right = rect(70., 0., 58., 64.);
    assert!(image.count(right, |p| p == [255; 3]) > 20);
    assert!(image.count(right, |p| p == [0, 0, 255]) > 200);
}

#[test]
fn clips_limit_text_and_later_layers() {
    let Some(image) = pixels(SUBPIXEL, |canvas| {
        canvas.clipped(rect(20., 0., 60., 64.), 12., |canvas| {
            write(canvas, 0., 0xffffff);
            canvas.polyline(&[(0., 20.), (128., 20.)], 10., 0x00ff00);
            canvas.rounded_rect(rect(0., 0., 128., 14.), 0., 0xffffff);
        });
        canvas.rounded_rect(rect(100., 40., 10., 10.), 0., 0xff0000);
    }) else {
        return;
    };
    let dark = |p| p == [0; 3];
    assert_eq!(image.count(rect(0., 0., 20., 64.), dark), 20 * 64);
    assert_eq!(image.count(rect(80., 0., 20., 64.), dark), 20 * 64);
    assert_eq!(image.at(50, 20), [0, 255, 0]);
    // The corner of the clip is round.
    assert_eq!(image.at(21, 1), [0; 3]);
    assert_eq!(image.at(50, 1), [255; 3]);
    assert_eq!(image.at(105, 45), [255, 0, 0]);
}

#[test]
fn faded_groups_cover_earlier_text() {
    let Some(image) = pixels(SUBPIXEL, |canvas| {
        write(canvas, 0., 0xffffff);
        canvas.faded(rect(0., 0., 64., 64.), 0.5, |canvas| {
            canvas.rounded_rect(rect(0., 0., 64., 64.), 0., 0);
            write(canvas, 0., 0xffffff);
        });
    }) else {
        return;
    };
    // White text above a half transparent black box above white text.
    let faded = image.count(rect(0., 0., 60., 64.), |p| p[0] > 120 && p[0] < 135);
    assert_eq!(image.at(2, 60), [0; 3]);
    assert!(faded + image.count(rect(0., 0., 60., 64.), |p| p[0] > 240) > 50);
}

#[test]
fn outlines_above_text_leave_the_inside() {
    let Some(image) = pixels(GRAY, |canvas| {
        write(canvas, 0., 0xffffff);
        canvas.outline(rect(0., 0., 128., 60.), 0., 2., 0x00ff00);
    }) else {
        return;
    };
    assert_eq!(image.layers, 1);
    assert_eq!(image.at(1, 30), [0, 255, 0]);
    assert_eq!(image.at(64, 58), [0, 255, 0]);
    assert!(image.count(rect(2., 2., 124., 56.), |p| p == [255; 3]) > 50);
    assert_eq!(image.count(rect(2., 2., 124., 56.), is_colored), 0);
}

/// Sum of all color values.
fn light(image: &Pixels) -> u64 {
    let (colors, _) = image.data.as_chunks::<4>();
    colors.iter().map(|p| u64::from(p[0])).sum()
}

#[test]
fn density_makes_letters_heavier() {
    let draw = |canvas: &mut Canvas| write(canvas, 4.3, 0xffffff);
    let sum = |density| pixels(TextRendering { density, ..GRAY }, draw).map(|p| light(&p));
    let Some(normal) = sum(1.) else {
        return;
    };
    assert!(sum(1.5).unwrap() > normal);
    assert!(sum(0.7).unwrap() < normal);
    // Values outside the range are limited.
    assert_eq!(sum(100.), sum(2.));
    assert_eq!(sum(f32::NAN), Some(normal));
}

#[test]
fn linear_blending_keeps_solid_colors() {
    let linear = TextRendering {
        blending: TextBlending::Linear,
        ..GRAY
    };
    let draw = |canvas: &mut Canvas| {
        canvas.rounded_rect(ALL, 0., 0xffffff);
        write(canvas, 4.3, 0x336699);
        canvas.rounded_rect(rect(0., 0., 20., 64.), 0., 0x804020);
    };
    let Some(image) = pixels(linear, draw) else {
        return;
    };
    assert_eq!(image.at(10, 20), [0x80, 0x40, 0x20]);
    assert!(image.count(ALL, |p| p == [0x33, 0x66, 0x99]) > 50);
    // The edges are mixed differently.
    assert_ne!(light(&image), light(&pixels(GRAY, draw).unwrap()));
}

#[test]
fn default_text_does_not_fade_on_white() {
    let default = TextRendering::default();
    let options = TextRendering {
        smoothing: TextSmoothing::Gray,
        ..default
    };
    let on_black = pixels(options, |canvas| write(canvas, 4.3, 0xffffff));
    let Some(on_black) = on_black else {
        return;
    };
    let on_white = pixels(options, |canvas| {
        canvas.rounded_rect(ALL, 0., 0xffffff);
        write(canvas, 4.3, 0);
    })
    .unwrap();
    let ink = light(&on_black) as f64;
    let dark_ink = f64::from(WIDTH * HEIGHT * 255) - light(&on_white) as f64;
    assert!((0.78..1.05).contains(&(dark_ink / ink)), "{dark_ink} {ink}");
}
