//! CSS parsing, scoped selectors, cascade, and computed styles.
mod paint;
pub use paint::{Corner, Gradient, GradientShape, Paint, mix, with_opacity};

/// Lengths use logical pixels. Percent(50.0) means half the parent content box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    #[default]
    Auto,
    Px(f32),
    Percent(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Auto,
    Scroll,
    /// `overflow: clip` — clips like `hidden` but never becomes scrollable.
    Clip,
}

/// How an image fills a box with other proportions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObjectFit {
    /// Stretch to the box.
    #[default]
    Fill,
    /// Show the whole image inside the box.
    Contain,
    /// Fill the box and crop the rest.
    Cover,
}

/// Placement of children along a flex container's axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

/// Space distribution along a flex container's main axis or between lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Distribution {
    #[default]
    Start,
    Center,
    End,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// Horizontal alignment of text inside its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
    Start,
    End,
    Justify,
}

/// One edge of a box, in CSS order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderEdge {
    Top,
    Right,
    Bottom,
    Left,
}

/// Whether a flex container's lines wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    NoWrap,
    Wrap,
    WrapReverse,
}

/// CSS `line-height`: a multiple of the font size or an absolute length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leading {
    Ratio(f32),
    Absolute(f32),
}
