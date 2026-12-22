use crate::{Canvas, Rect, Text};
use fused_renderer::{Alignment, TextFace, Typesetter};

pub(super) struct Label {
    pub request: Option<std::rc::Rc<dyn Fn()>>,
    pub value: String,
    face: TextFace,
    align: Alignment,
    /// Alignment the stored layout was last broken with.
    broken_align: Alignment,
    color: u32,
    shaped: Option<Text>,
    width: Option<f32>,
    allocated_width: Option<f32>,
}

impl Label {
    pub fn new(value: String, size: f32, color: u32) -> Self {
        Self {
            request: None,
            value,
            face: TextFace::new(size),
            align: Alignment::Start,
            broken_align: Alignment::Start,
            color,
            shaped: None,
            width: None,
            allocated_width: None,
        }
    }

    /// Change the face and drop the cached layout.
    pub fn edit_face(&mut self, edit: impl FnOnce(&mut TextFace)) {
        edit(&mut self.face);
        self.shaped = None;
        self.width = None;
    }

    pub fn set_alignment(&mut self, align: Alignment) {
        self.align = align;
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
            .get_or_insert_with(|| fonts.shape(&self.value, &self.face));
        if width != self.width || self.align != self.broken_align {
            text.set_alignment(self.align);
            text.reflow(width);
            self.width = width;
            self.broken_align = self.align;
        }
        (text.width().ceil(), text.height().ceil())
    }
    pub fn has_allocation(&self) -> bool {
        self.allocated_width.is_some()
    }

    pub fn set_allocation(&mut self, fonts: &mut Typesetter, width: f32) {
        self.allocated_width = Some(width);
        self.measure(fonts, Some(width));
    }

    pub fn refresh_text(&mut self, fonts: &mut Typesetter) {
        if self.shaped.is_none()
            && let Some(width) = self.allocated_width
        {
            self.measure(fonts, Some(width));
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, area: Rect, color: Option<u32>) {
        if let Some(text) = &self.shaped {
            canvas.draw_text(
                text,
                area.x,
                area.y + ((area.height - text.height()) / 2.).max(0.),
                color.unwrap_or(self.color),
            );
        }
    }
}
