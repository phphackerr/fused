//! Public facade for the Fused GUI framework.
pub mod prelude {
    pub use fused_core::{
        Application, ButtonState, ButtonStyle, Canvas, CheckboxStyle, Clipboard, Cursor,
        DisabledStyle, Distribution, Element, FontOverrides, ImeEvent, InputStyle, Key, KeyEvent,
        Leading, Length, LineHeight, Modifiers, NodeId, ObjectFit, Overflow, Placement,
        PointerEvent, Preedit, Rect, SecondaryButton, SelectStyle, SliderStyle, SystemClipboard,
        Task, Text, TextAlign, TextBlending, TextFace, TextRendering, TextSmoothing, Typesetter,
        Ui, WindowError, Wrap, centered_column, run, spawn,
    };
    pub use fused_reactive::{Guard, Memo, Signal, Subscription, batch};
}
