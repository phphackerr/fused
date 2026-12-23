//! Native drawing primitives in logical pixels.
mod atlas;
mod canvas;
mod editor;
mod glyph;
mod gpu;
mod image;
mod overlay;
mod rendering;
mod text;

pub use canvas::Canvas;
pub use editor::{Edit, Editor, Motion};
pub use gpu::{RenderError, Renderer, snapshot};
pub use image::Image;
pub use parley::{Alignment, LineHeight};
pub use rendering::{TextBlending, TextRendering, TextSmoothing};
pub use text::{Text, TextFace, Typesetter};
use vello::peniko::Color;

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

/// Colors are packed as 0xTTRRGGBB, where TT is the transparency.
fn rgb(value: u32) -> Color {
    let [transparency, r, g, b] = value.to_be_bytes();
    Color::from_rgba8(r, g, b, 255 - transparency)
}
