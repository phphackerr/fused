//! Public facade for the Fused GUI framework.
pub mod prelude {
    pub use fused_core::{
        Animation, Application, ButtonState, ButtonStyle, Canvas, CheckboxStyle, Clipboard, Corner,
        Cursor, DisabledStyle, Distribution, Easing, Element, FolderDialog, FontOverrides,
        Gradient, GradientShape, Image, ImeEvent, InputStyle, Key, KeyEvent, Keyframe, Leading,
        Length, LineHeight, Modifiers, NodeId, ObjectFit, Overflow, Paint, Placement, PointerEvent,
        Preedit, Rect, SecondaryButton, SelectStyle, SliderStyle, Snapshot, StateStyle,
        StateStyles, SystemClipboard, Task, Text, TextAlign, TextBlending, TextFace, TextRendering,
        TextSmoothing, Transition, Typesetter, Ui, WindowError, WindowOptions, Wrap,
        centered_column, close_window, hide_window, mix, run, run_with, show_window, snapshot,
        snapshot_at, spawn, with_opacity,
    };
    pub use fused_reactive::{Guard, Memo, Signal, Subscription, batch};
}
