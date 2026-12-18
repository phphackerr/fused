//! Public facade for the Fused GUI framework.
pub mod prelude {
    pub use fused_core::{
        Application, ButtonState, ButtonStyle, Canvas, Element, Length, NodeId, Overflow,
        PointerEvent, Rect, Text, Ui, WindowError, centered_column, run,
    };
    pub use fused_reactive::{Memo, Signal, Subscription, batch};
}
