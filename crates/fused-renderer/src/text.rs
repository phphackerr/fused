use parley::{FontContext, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use vello::{
    Glyph, Scene,
    kurbo::{Affine, Rect},
    peniko::{Color, Fill},
};

#[derive(Default)]
pub struct Typesetter {
    pub(crate) fonts: FontContext,
    pub(crate) layout: LayoutContext<[u8; 4]>,
}

pub struct Text(Layout<[u8; 4]>);

/// Labels and editable text share one style so their glyphs match.
pub(crate) fn style(size: f32) -> [StyleProperty<'static, [u8; 4]>; 3] {
    [
        StyleProperty::FontSize(size),
        StyleProperty::OverflowWrap(parley::OverflowWrap::Anywhere),
        StyleProperty::FontStack(parley::FontStack::Source("system-ui, sans-serif".into())),
    ]
}

impl Typesetter {
    pub fn shape(&mut self, value: &str, size: f32) -> Text {
        let mut builder = self.layout.ranged_builder(&mut self.fonts, value, 1., true);
        for property in style(size) {
            builder.push_default(property);
        }
        let mut layout = builder.build(value);
        layout.break_all_lines(None);
        Text(layout)
    }
}

impl Text {
    /// Reuse shaped glyphs when only the available line width changes.
    pub fn reflow(&mut self, width: Option<f32>) {
        self.0.break_all_lines(width.map(|w| w.max(1.)));
    }

    pub fn line_count(&self) -> usize {
        self.0.len()
    }

    pub fn width(&self) -> f32 {
        self.0.width()
    }
    pub fn height(&self) -> f32 {
        self.0.height()
    }

    pub(crate) fn draw(&self, scene: &mut Scene, transform: Affine, color: Color) {
        draw_layout(&self.0, scene, transform, color)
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
            let mut x = glyphs.offset();
            scene
                .draw_glyphs(run.font())
                .font_size(run.font_size())
                .normalized_coords(run.normalized_coords())
                .transform(transform)
                .brush(color)
                .draw(
                    Fill::NonZero,
                    glyphs.glyphs().map(|g| {
                        let glyph = Glyph {
                            id: g.id,
                            x: x + g.x,
                            y: glyphs.baseline() - g.y,
                        };
                        x += g.advance;
                        glyph
                    }),
                );
            // Uncommitted IME text is underlined.
            if glyphs.style().underline.is_some() {
                let metrics = run.metrics();
                let left = f64::from(glyphs.offset());
                let top = f64::from(glyphs.baseline() - metrics.underline_offset);
                let line = Rect::new(
                    left,
                    top,
                    left + f64::from(glyphs.advance()),
                    top + f64::from(metrics.underline_size.max(1.)),
                );
                scene.fill(Fill::NonZero, transform, color, None, &line);
            }
        }
    }
}
