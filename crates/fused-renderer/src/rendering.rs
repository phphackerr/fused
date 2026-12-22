/// How the edges of letters are smoothed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSmoothing {
    /// Follow the system settings.
    System,
    /// Use the red, green and blue stripes of a pixel. This is the sharpest
    /// choice for ordinary LCD monitors.
    #[default]
    Subpixel,
    /// Never color the edges, for example on OLED or rotated monitors.
    Gray,
}

/// How the edges of letters are mixed with the background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextBlending {
    /// Mix sRGB values and correct them by the color of the text.
    Corrected,
    /// Mix by the amount of light. If the GPU does not support it,
    /// `Corrected` is used.
    #[default]
    Linear,
}

/// Appearance of all text in a window. It can change at any time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextRendering {
    pub smoothing: TextSmoothing,
    pub blending: TextBlending,
    /// 1 keeps the exact shapes of the font, and the default is 1.4. Larger
    /// values make letters look heavier without changing their size. The range
    /// is from 0.5 to 2.
    pub density: f32,
}

impl Default for TextRendering {
    fn default() -> Self {
        Self {
            smoothing: TextSmoothing::default(),
            blending: TextBlending::default(),
            density: 1.4,
        }
    }
}

impl TextRendering {
    pub(crate) fn safe_density(&self) -> f32 {
        if self.density.is_nan() {
            1.
        } else {
            self.density.clamp(0.5, 2.)
        }
    }
}
