//! Native application lifecycle and layout.
mod clipboard;
mod dialog;
mod input;
mod keyboard;
mod layout;
mod task;
mod window;

pub use clipboard::{Clipboard, SystemClipboard};
pub use dialog::FolderDialog;
pub use fused_renderer::{
    Alignment, Canvas, Image, LineHeight, Rect, Text, TextBlending, TextRendering, TextSmoothing,
};
pub use fused_style::{
    BorderEdge, Corner, Distribution, Gradient, GradientShape, Leading, Length, ObjectFit,
    Overflow, Paint, Placement, TextAlign, Wrap, mix, with_opacity,
};
pub use input::{ButtonState, PointerEvent, SecondaryButton};
pub use keyboard::{ImeEvent, Key, KeyEvent, Modifiers};
pub use layout::centered_column;
pub use task::{Task, spawn};
pub use window::{
    Application, Cursor, Snapshot, WindowError, WindowOptions, close_window, hide_window, run,
    run_with, show_window, snapshot, snapshot_at,
};
mod tree;
pub use fused_renderer::{TextFace, Typesetter};
pub use tree::{
    Animation, ButtonStyle, CheckboxStyle, DisabledStyle, Easing, Element, FontOverrides,
    InputStyle, Keyframe, NodeId, SelectStyle, SliderStyle, StateStyle, StateStyles, Transition,
    Ui,
};

/// Uncommitted IME text for a custom editor or terminal.
#[derive(Default)]
pub struct Preedit {
    text: String,
    selection: Option<(usize, usize)>,
}
impl Preedit {
    pub fn update(&mut self, text: String, range: Option<(usize, usize)>) {
        self.selection =
            range.filter(|&(a, b)| text.is_char_boundary(a) && text.is_char_boundary(b));
        self.text = text;
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.selection = None;
    }
    pub fn active(&self) -> bool {
        !self.text.is_empty()
    }
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        caret: Rect,
        face: &fused_renderer::TextFace,
        foreground: u32,
        background: u32,
        accent: u32,
    ) {
        if !self.active() {
            return;
        }
        let text = canvas.shape_face(&self.text, face);
        let width = text.width().max(1.);
        canvas.rounded_rect(
            Rect {
                width,
                height: caret.height,
                ..caret
            },
            0.,
            background,
        );
        if let Some((a, b)) = self.selection {
            let start = canvas.shape_face(&self.text[..a.min(b)], face).width();
            let end = canvas.shape_face(&self.text[..a.max(b)], face).width();
            canvas.rounded_rect(
                Rect {
                    x: caret.x + start,
                    width: (end - start).max(1.),
                    ..caret
                },
                0.,
                accent,
            );
        }
        canvas.draw_text(&text, caret.x, caret.y, foreground);
        canvas.rounded_rect(
            Rect {
                y: caret.y + caret.height - 1.,
                width,
                height: 1.,
                ..caret
            },
            0.,
            accent,
        );
    }
}
