//! Public facade for the Fused GUI framework.
pub mod prelude {
    pub use fused_core::{
        Application, ButtonState, Canvas, PointerEvent, Rect, Text, WindowError, centered_column,
        run,
    };
}
