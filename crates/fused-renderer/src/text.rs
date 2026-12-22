use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontStyle, FontWeight, Layout,
    LayoutContext, LineHeight, PositionedLayoutItem, StyleProperty, TextWrapMode,
};
use std::borrow::Cow;
use vello::{
    Glyph, Scene,
    kurbo::Affine,
    peniko::{Color, Fill},
};

/// Resolved text appearance shared by labels and inputs.
#[derive(Clone)]
pub struct TextFace {
    pub size: f32,
    /// CSS `font-weight`: 100 through 900.
    pub weight: f32,
    pub italic: bool,
    /// CSS `font-family` list, e.g. `"Segoe UI", sans-serif`.
    pub family: Option<String>,
    /// CSS `line-height`.
    pub line_height: Option<LineHeight>,
    /// CSS `letter-spacing` in logical pixels.
    pub letter_spacing: f32,
    pub underline: bool,
    pub strikethrough: bool,
    /// `white-space: nowrap`.
    pub nowrap: bool,
}

impl TextFace {
    pub fn new(size: f32) -> Self {
        Self {
            size,
            weight: 400.,
            italic: false,
            family: None,
            line_height: None,
            letter_spacing: 0.,
            underline: false,
            strikethrough: false,
            nowrap: false,
        }
    }
}

#[derive(Default)]
pub struct Typesetter {
    pub(crate) fonts: FontContext,
    pub(crate) layout: LayoutContext<[u8; 4]>,
}

fn properties(face: &TextFace) -> Vec<StyleProperty<'static, [u8; 4]>> {
    let family = match &face.family {
        Some(family) => FontFamily::Source(Cow::Owned(family.clone())),
        None => FontFamily::Source(Cow::Borrowed("system-ui, sans-serif")),
    };
    let mut properties = vec![
        StyleProperty::FontSize(face.size),
        StyleProperty::OverflowWrap(parley::OverflowWrap::Anywhere),
        StyleProperty::FontFamily(family),
        StyleProperty::FontWeight(FontWeight::new(face.weight)),
        StyleProperty::FontStyle(if face.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        }),
        StyleProperty::Underline(face.underline),
        StyleProperty::Strikethrough(face.strikethrough),
    ];
    if let Some(line_height) = face.line_height {
        properties.push(StyleProperty::LineHeight(line_height));
    }
    if face.letter_spacing != 0. {
        properties.push(StyleProperty::LetterSpacing(face.letter_spacing));
    }
    if face.nowrap {
        properties.push(StyleProperty::TextWrapMode(TextWrapMode::NoWrap));
    }
    properties
}

/// Labels and editable text share one style so their glyphs match.
pub(crate) fn style(size: f32) -> Vec<StyleProperty<'static, [u8; 4]>> {
    properties(&TextFace::new(size))
}

impl Typesetter {
    pub fn shape(&mut self, value: &str, face: &TextFace) -> Text {
        let mut builder = self.layout.ranged_builder(&mut self.fonts, value, 1., true);
        for property in properties(face) {
            builder.push_default(property);
        }
        let mut layout = builder.build(value);
        layout.break_all_lines(None);
        Text {
            layout,
            align: Alignment::Start,
        }
    }
}

pub struct Text {
    layout: Layout<[u8; 4]>,
    align: Alignment,
}

impl Text {
    /// Reuse shaped glyphs when only the available line width changes.
    pub fn reflow(&mut self, width: Option<f32>) {
        self.layout
            .set_alignment(self.align, AlignmentOptions::default());
        self.layout.break_all_lines(width.map(|w| w.max(1.)));
    }

    /// `text-align`: applied to each line relative to the width passed to
    /// [`Text::reflow`].
    pub fn set_alignment(&mut self, align: Alignment) {
        self.align = align;
    }

    pub fn line_count(&self) -> usize {
        self.layout.len()
    }

    pub fn width(&self) -> f32 {
        self.layout.width()
    }
    pub fn height(&self) -> f32 {
        self.layout.height()
    }

    pub(crate) fn draw(&self, scene: &mut Scene, transform: Affine, color: Color) {
        draw_layout(&self.layout, scene, transform, color)
    }
}

pub(crate) fn draw_layout(
    layout: &Layout<[u8; 4]>,
    scene: &mut Scene,
    transform: Affine,
    color: Color,
) {
    for line in layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                continue;
            };
            let run = glyphs.run();
            let coords: Vec<i16> = run
                .normalized_coords()
                .iter()
                .map(|coord| coord.to_bits())
                .collect();
            scene
                .draw_glyphs(run.font())
                .font_size(run.font_size())
                .normalized_coords(&coords)
                .glyph_transform(run.synthesis().skew().map(slant))
                .transform(transform)
                .brush(color)
                .draw(
                    Fill::NonZero,
                    glyphs.positioned_glyphs().map(|g| Glyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
                    }),
                );
            let metrics = run.font_metrics();
            let mut rule = |offset: f32, size: f32| {
                let left = f64::from(glyphs.offset());
                let top = f64::from(glyphs.baseline() - offset);
                let line = vello::kurbo::Rect::new(
                    left,
                    top,
                    left + f64::from(glyphs.advance()),
                    top + f64::from(size.max(1.)),
                );
                scene.fill(Fill::NonZero, transform, color, None, &line);
            };
            let style = glyphs.style();
            // Uncommitted IME text is underlined too.
            if let Some(line) = &style.underline {
                rule(
                    line.offset.unwrap_or(metrics.underline_offset),
                    line.size.unwrap_or(metrics.underline_size),
                );
            }
            if let Some(line) = &style.strikethrough {
                rule(
                    line.offset.unwrap_or(metrics.strikethrough_offset),
                    line.size.unwrap_or(metrics.strikethrough_size),
                );
            }
        }
    }
}

/// Slant for a font without an italic face. It applies to glyph outlines,
/// whose y axis points up, so a positive skew leans the top to the right.
fn slant(degrees: f32) -> Affine {
    Affine::skew(f64::from(degrees).to_radians().tan(), 0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_italic_leans_right() {
        let top = slant(14.) * vello::kurbo::Point::new(0., 10.);
        assert!(top.x > 2. && top.x < 3.);
        assert_eq!(top.y, 10.);
    }
}
