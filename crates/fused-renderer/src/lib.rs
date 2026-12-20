//! Native drawing primitives in logical pixels.
mod editor;
mod gpu;
mod image;
mod text;

pub use editor::{Edit, Editor, Motion};
pub use gpu::{RenderError, Renderer};
pub use image::Image;
pub use parley::{Alignment, LineHeight};
pub use text::{Text, TextFace, Typesetter};
use vello::{
    Scene,
    kurbo::{Affine, BezPath, Cap, Join, RoundedRect, Stroke},
    peniko::{BlendMode, Color, Extend, Fill, ImageBrushRef, ImageSampler},
};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(self, (x, y): (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

/// Colors are packed as 0xRRGGBB.
fn rgb(value: u32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Color::from_rgb8(r, g, b)
}

pub struct Canvas {
    scene: Scene,
    transform: Affine,
    text: text::Typesetter,
    background: Color,
}

impl Canvas {
    pub fn translated(&mut self, x: f32, y: f32, draw: impl FnOnce(&mut Self)) {
        let transform = self.transform;
        self.transform *= Affine::translate((f64::from(x), f64::from(y)));
        draw(self);
        self.transform = transform;
    }
    pub fn begin(&mut self, scale: f64, background: u32) {
        self.scene.reset();
        self.transform = Affine::scale(scale);
        self.background = rgb(background);
    }

    pub fn rounded_rect(&mut self, bounds: Rect, radius: f32, color: u32) {
        let Rect {
            x,
            y,
            width,
            height,
        } = bounds;
        let shape = RoundedRect::new(
            x.into(),
            y.into(),
            (x + width).into(),
            (y + height).into(),
            radius as f64,
        );
        self.scene
            .fill(Fill::NonZero, self.transform, rgb(color), None, &shape);
    }

    /// Stroke just inside the bounds.
    pub fn outline(&mut self, bounds: Rect, radius: f32, width: f32, color: u32) {
        let inset = width / 2.;
        let shape = RoundedRect::new(
            (bounds.x + inset).into(),
            (bounds.y + inset).into(),
            (bounds.x + bounds.width - inset).into(),
            (bounds.y + bounds.height - inset).into(),
            (radius - inset).max(0.) as f64,
        );
        self.scene.stroke(
            &Stroke::new(width.into()),
            self.transform,
            rgb(color),
            None,
            &shape,
        );
    }

    pub fn draw_editor(&mut self, editor: &Editor, x: f32, y: f32, color: u32) {
        if let Some(layout) = editor.layout() {
            text::draw_layout(
                layout,
                &mut self.scene,
                self.transform * Affine::translate((x.into(), y.into())),
                rgb(color),
            );
        }
    }

    pub fn shape_face(&mut self, value: &str, face: &TextFace) -> Text {
        self.text.shape(value, face)
    }
    pub fn shape(&mut self, value: &str, size: f32) -> Text {
        self.text.shape(value, &text::TextFace::new(size))
    }

    /// Clip a subtree in the same logical coordinate space as its contents.
    pub fn clipped(&mut self, bounds: Rect, radius: f32, draw: impl FnOnce(&mut Self)) {
        if bounds.width <= 0. || bounds.height <= 0. {
            return;
        }
        let shape = RoundedRect::new(
            bounds.x.into(),
            bounds.y.into(),
            (bounds.x + bounds.width).into(),
            (bounds.y + bounds.height).into(),
            radius as f64,
        );
        self.scene
            .push_clip_layer(Fill::NonZero, self.transform, &shape);
        draw(self);
        self.scene.pop_layer();
    }

    /// Draw a subtree as one group with reduced opacity.
    pub fn faded(&mut self, bounds: Rect, opacity: f32, draw: impl FnOnce(&mut Self)) {
        let shape = vello::kurbo::Rect::new(
            bounds.x.into(),
            bounds.y.into(),
            (bounds.x + bounds.width).into(),
            (bounds.y + bounds.height).into(),
        );
        self.scene.push_layer(
            Fill::NonZero,
            BlendMode::default(),
            opacity.clamp(0., 1.),
            self.transform,
            &shape,
        );
        draw(self);
        self.scene.pop_layer();
    }

    /// Stretch an image over an area.
    pub fn draw_image(&mut self, image: &Image, area: Rect) {
        if area.width <= 0. || area.height <= 0. {
            return;
        }
        let (width, height) = (f64::from(area.width), f64::from(area.height));
        let scale = self.transform.as_coeffs()[0];
        let level = image.level(width * scale, height * scale);
        let fit = Affine::scale_non_uniform(
            width / f64::from(level.width),
            height / f64::from(level.height),
        );
        let place = Affine::translate((f64::from(area.x), f64::from(area.y)));
        // Edges blend with the nearest pixel, not with the opposite side.
        let brush = ImageBrushRef {
            image: level,
            sampler: ImageSampler::new().with_extend(Extend::Pad),
        };
        self.scene.draw_image(brush, self.transform * place * fit);
    }

    /// Stroke connected lines with round ends.
    pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, color: u32) {
        let mut path = BezPath::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            let point = (f64::from(x), f64::from(y));
            if i == 0 {
                path.move_to(point)
            } else {
                path.line_to(point)
            }
        }
        let stroke = Stroke::new(width.into())
            .with_caps(Cap::Round)
            .with_join(Join::Round);
        self.scene
            .stroke(&stroke, self.transform, rgb(color), None, &path);
    }

    pub fn draw_text(&mut self, text: &Text, x: f32, y: f32, color: u32) {
        text.draw(
            &mut self.scene,
            self.transform * Affine::translate((x.into(), y.into())),
            rgb(color),
        );
    }
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            scene: Scene::new(),
            transform: Affine::IDENTITY,
            text: Default::default(),
            background: rgb(0),
        }
    }
}
