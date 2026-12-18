use crate::{Canvas, Rect, Text};

pub(super) struct Label {
    pub request: Option<std::rc::Rc<dyn Fn()>>,
    pub value: String,
    size: f32,
    color: u32,
    shaped: Option<Text>,
}

impl Label {
    pub fn new(value: String, size: f32, color: u32) -> Self {
        Self {
            request: None,
            value,
            size,
            color,
            shaped: None,
        }
    }
    pub fn set(&mut self, value: String) -> Option<std::rc::Rc<dyn Fn()>> {
        if self.value != value {
            self.value = value;
            self.shaped = None;
            return self.request.clone();
        }
        None
    }
    pub fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        let text = self
            .shaped
            .get_or_insert_with(|| canvas.shape(&self.value, self.size));
        canvas.draw_text(
            text,
            area.x + (area.width - text.width()) / 2.,
            area.y + (area.height - text.height()) / 2.,
            self.color,
        );
    }
}
