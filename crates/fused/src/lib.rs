//! Public facade for the Fused GUI framework.
pub mod prelude {
    pub use fused_core::{
        Application, ButtonState, ButtonStyle, Canvas, CheckboxStyle, Clipboard, Cursor,
        DisabledStyle, Distribution, Element, FolderDialog, FontOverrides, Image, ImeEvent,
        InputStyle, Key, KeyEvent, Leading, Length, LineHeight, Modifiers, NodeId, ObjectFit,
        Overflow, Placement, PointerEvent, Preedit, Rect, SecondaryButton, SelectStyle,
        SliderStyle, Snapshot, SystemClipboard, Task, Text, TextAlign, TextBlending, TextFace,
        TextRendering, TextSmoothing, Typesetter, Ui, WindowError, WindowOptions, Wrap,
        centered_column, close_window, hide_window, run, run_with, show_window, snapshot, spawn,
    };
    pub use fused_reactive::{Guard, Memo, Signal, Subscription, batch};
}
