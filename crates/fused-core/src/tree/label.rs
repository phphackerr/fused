use crate::{Canvas, Rect, Text};
use fused_renderer::Typesetter;

pub(super) struct Label {
    pub request: Option<std::rc::Rc<dyn Fn()>>,
    pub value: String,
    size: f32,
    color: u32,
    shaped: Option<Text>,
    width: Option<f32>,
}

impl Label {
    pub fn new(value: String, size: f32, color: u32) -> Self {
        Self {
            request: None,
            value,
            size,
            color,
            shaped: None,
            width: None,
        }
    }
    pub fn set(&mut self, value: String) -> Option<std::rc::Rc<dyn Fn()>> {
        if self.value == value {
            return None;
        }
        self.value = value;
        self.shaped = None;
        self.width = None;
        self.request.clone()
    }
    pub fn line_count(&self) -> Option<usize> {
        self.shaped.as_ref().map(Text::line_count)
    }
    pub fn measure(&mut self, fonts: &mut Typesetter, width: Option<f32>) -> (f32, f32) {
        let text = self
            .shaped
            .get_or_insert_with(|| fonts.shape(&self.value, self.size));
        if width != self.width {
            text.reflow(width);
            self.width = width;
        }
        (text.width().ceil(), text.height().ceil())
    }
    pub fn draw(&self, canvas: &mut Canvas, area: Rect) {
        if let Some(text) = &self.shaped {
            canvas.draw_text(
                text,
                area.x + ((area.width - text.width()) / 2.).max(0.),
                area.y + ((area.height - text.height()) / 2.).max(0.),
                self.color,
            );
        }
    }
}
