use crate::{
    Editor, Image, Rect, Text, TextFace, TextRendering,
    glyph::{self, Face},
    overlay::{Area, Clip, Item, PlacedGlyph},
    rgb,
    text::Typesetter,
};
use fused_style::{Corner, Gradient, GradientShape, Paint};
use parley::{Layout, PositionedLayoutItem};
use std::collections::HashMap;
use vello::{
    FontEmbolden, Glyph, Scene,
    kurbo::{Affine, BezPath, Cap, Diagonal2, Join, RoundedRect, Shape, Stroke},
    peniko::{self, BlendMode, Brush, Color, Extend, Fill, ImageBrushRef, ImageSampler},
};

/// Larger glyphs are drawn as shapes to keep them out of the atlas.
const LARGEST_GLYPH: f32 = 128.;

/// Shapes, and the text drawn on top of them.
#[derive(Default)]
pub(crate) struct Layer {
    scene: Scene,
    items: Vec<Item>,
    /// Places that the items cover.
    covered: Vec<Area>,
    extent: Option<Area>,
}

impl Layer {
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    fn reset(&mut self) {
        self.scene.reset();
        self.items.clear();
        self.covered.clear();
        self.extent = None;
    }

    fn cover(&mut self, area: Area) {
        self.covered.push(area);
        self.extent = Some(self.extent.map_or(area, |all| all.union(area)));
    }

    fn covers(&self, area: Area) -> bool {
        let overlaps = |other: Area| !other.intersect(area).is_empty();
        self.extent.is_some_and(overlaps) && self.covered.iter().any(|&other| overlaps(other))
    }
}

struct OpenClip {
    /// In device pixels.
    area: Area,
    /// Negative if the corners are cut straight.
    radius: f32,
    shape: BezPath,
    transform: Affine,
}

/// Records drawing commands of one frame.
///
/// Text is drawn by a separate pass after the shapes. A shape that covers
/// earlier text joins that pass if it is a rectangle, or starts a new layer.
pub struct Canvas {
    layers: Vec<Layer>,
    /// Layers of the current frame. The rest keep their memory for later.
    used: usize,
    glyphs: Vec<PlacedGlyph>,
    clips: Vec<OpenClip>,
    /// Open groups with opacity. Everything in a group belongs to its scene.
    groups: usize,
    transform: Affine,
    text: Typesetter,
    /// Whether a font has color glyphs, by data and index.
    color_fonts: HashMap<(u64, u32), bool>,
    background: Color,
    text_rendering: TextRendering,
    time: Option<f64>,
    /// Seconds until the next frame, if there has to be one.
    next: Option<f32>,
}

impl Canvas {
    pub fn translated(&mut self, x: f32, y: f32, draw: impl FnOnce(&mut Self)) {
        self.transformed(Affine::translate((f64::from(x), f64::from(y))), draw)
    }

    /// Draw larger or smaller around a point.
    pub fn scaled(&mut self, center: (f32, f32), factor: f32, draw: impl FnOnce(&mut Self)) {
        let center = (f64::from(center.0), f64::from(center.1));
        self.transformed(Affine::scale_about(f64::from(factor), center), draw)
    }

    fn transformed(&mut self, change: Affine, draw: impl FnOnce(&mut Self)) {
        let transform = self.transform;
        self.transform *= change;
        draw(self);
        self.transform = transform;
    }

    /// Seconds since the window opened. A picture without a window has no
    /// time: it shows everything at rest.
    pub fn time(&self) -> f64 {
        self.time.unwrap_or(0.)
    }

    /// Whether time stands still, so that nothing may wait for a later frame.
    pub fn is_still(&self) -> bool {
        self.time.is_none()
    }

    pub fn set_time(&mut self, seconds: Option<f64>) {
        self.time = seconds;
    }

    /// Ask for another frame soon because the picture depends on the time.
    pub fn animate(&mut self) {
        self.animate_in(0.);
    }

    /// Ask for another frame after some seconds. Slow movements do not need every frame of
    /// the screen, and fewer of them save power. The shortest wait of all painters counts.
    pub fn animate_in(&mut self, seconds: f32) {
        self.next = Some(self.next.map_or(seconds, |next| next.min(seconds)));
    }

    /// Whether anything asked for another frame since [`Canvas::begin`].
    pub fn is_animated(&self) -> bool {
        self.next_frame().is_some()
    }

    /// Seconds until the frame that was asked for since [`Canvas::begin`].
    pub fn next_frame(&self) -> Option<f32> {
        self.next.filter(|_| self.time.is_some())
    }

    pub fn begin(&mut self, scale: f64, background: u32) {
        for layer in &mut self.layers {
            layer.reset();
        }
        self.used = 1;
        self.glyphs.clear();
        self.clips.clear();
        self.groups = 0;
        self.next = None;
        self.transform = Affine::scale(scale);
        self.background = rgb(background);
    }

    /// Change the appearance of all text, starting with the current frame.
    pub fn set_text_rendering(&mut self, options: TextRendering) {
        self.text_rendering = options;
    }

    pub fn text_rendering(&self) -> TextRendering {
        self.text_rendering
    }

    pub(crate) fn layers(&self) -> &[Layer] {
        &self.layers[..self.used]
    }

    pub(crate) fn glyphs(&self) -> &[PlacedGlyph] {
        &self.glyphs
    }

    pub(crate) fn background(&self) -> Color {
        self.background
    }

    fn scale(&self) -> f32 {
        self.transform.as_coeffs()[0] as f32
    }

    /// Transforms only scale and move, so rectangles stay rectangles.
    fn device_area(&self, bounds: Rect) -> Area {
        let [scale, _, _, _, x, y] = self.transform.as_coeffs();
        let place = |v: f32, offset: f64| (f64::from(v) * scale + offset) as f32;
        Area([
            place(bounds.x, x),
            place(bounds.y, y),
            place(bounds.x + bounds.width, x),
            place(bounds.y + bounds.height, y),
        ])
    }

    fn visible(&self, area: Area) -> Area {
        self.clips
            .iter()
            .fold(area, |area, clip| area.intersect(clip.area))
    }

    fn layer(&mut self) -> &mut Layer {
        &mut self.layers[self.used - 1]
    }

    /// The scene for a shape, above everything drawn at this place before.
    fn scene(&mut self, area: Area) -> &mut Scene {
        let area = self.visible(area);
        if self.groups == 0 && !area.is_empty() && self.layer().covers(area) {
            for _ in 0..self.clips.len() {
                self.layer().scene.pop_layer();
            }
            if self.used == self.layers.len() {
                self.layers.push(Layer::default());
            }
            self.used += 1;
            let scene = &mut self.layers[self.used - 1].scene;
            for clip in &self.clips {
                scene.push_clip_layer(Fill::NonZero, clip.transform, &clip.shape);
            }
        }
        &mut self.layer().scene
    }

    /// The limits for drawing in the area above the shapes. Returns `None` if
    /// they are too complex: several clips cut it with round corners.
    fn overlay_clip(&self, area: Area) -> Option<Clip> {
        let visible = self.visible(Area::EVERYTHING);
        let area = area.intersect(visible);
        let mut round = self
            .clips
            .iter()
            .filter(|clip| area.touches_corner(clip.area, clip.radius));
        let (outline, radius) = round
            .next()
            .map_or((Area::EVERYTHING, 0.), |clip| (clip.area, clip.radius));
        round.next().is_none().then_some(Clip {
            area: visible,
            round: outline,
            radius,
        })
    }

    /// Draw a rectangle above earlier text. Returns false if it is not covering
    /// any text or needs a scene.
    fn quad(&mut self, bounds: Rect, corner: Corner, stroke: f32, color: u32) -> bool {
        let area = self.device_area(bounds);
        let visible = self.visible(area);
        if self.groups > 0 || visible.is_empty() || !self.layer().covers(visible) {
            return false;
        }
        let Some(clip) = self.overlay_clip(area) else {
            return false;
        };
        let scale = self.scale();
        let item = Item::Quad {
            area,
            radius: signed(corner) * scale,
            stroke: stroke * scale,
            color: channels(rgb(color)),
            clip,
        };
        let layer = self.layer();
        layer.items.push(item);
        layer.cover(visible);
        true
    }

    pub fn rounded_rect(&mut self, bounds: Rect, radius: f32, color: u32) {
        self.fill(bounds, Corner::Round(radius), &Paint::Color(color));
    }

    /// Stroke just inside the bounds.
    pub fn outline(&mut self, bounds: Rect, radius: f32, width: f32, color: u32) {
        self.stroke(bounds, Corner::Round(radius), width, &Paint::Color(color));
    }

    /// Fill a box.
    pub fn fill(&mut self, bounds: Rect, corner: Corner, paint: &Paint) {
        if invisible(paint)
            || matches!(paint, Paint::Color(color) if self.quad(bounds, corner, 0., *color))
        {
            return;
        }
        let transform = self.transform;
        let (brush, place) = brush(paint, bounds);
        self.scene(self.device_area(bounds)).fill(
            Fill::NonZero,
            transform,
            &brush,
            place,
            &path(bounds, corner),
        );
    }

    /// Stroke a box just inside its bounds.
    pub fn stroke(&mut self, bounds: Rect, corner: Corner, width: f32, paint: &Paint) {
        if width <= 0.
            || invisible(paint)
            || matches!(paint, Paint::Color(color) if self.quad(bounds, corner, width, *color))
        {
            return;
        }
        let inset = width / 2.;
        let middle = Rect {
            x: bounds.x + inset,
            y: bounds.y + inset,
            width: bounds.width - width,
            height: bounds.height - width,
        };
        let transform = self.transform;
        let (brush, place) = brush(paint, bounds);
        self.scene(self.device_area(bounds)).stroke(
            &Stroke::new(width.into()),
            transform,
            &brush,
            place,
            &path(middle, corner.inset(inset)),
        );
    }

    /// Fill a circle. A gradient covers the square around it.
    pub fn circle(&mut self, center: (f32, f32), radius: f32, paint: &Paint) {
        let bounds = Rect {
            x: center.0 - radius,
            y: center.1 - radius,
            width: radius * 2.,
            height: radius * 2.,
        };
        self.fill(bounds, Corner::Round(radius), paint);
    }

    /// Stroke a path with round ends. It is written like `d` of an SVG path,
    /// for example `M4 5 L20 5`. A path with an error is not drawn.
    pub fn stroke_path(&mut self, path: &str, width: f32, color: u32) {
        let Some((path, area)) = self.svg(path, width / 2.) else {
            return;
        };
        let stroke = Stroke::new(width.into())
            .with_caps(Cap::Round)
            .with_join(Join::Round);
        let transform = self.transform;
        self.scene(area)
            .stroke(&stroke, transform, rgb(color), None, &path);
    }

    /// Fill a path written like `d` of an SVG path. A path with an error is
    /// not drawn.
    pub fn fill_path(&mut self, path: &str, color: u32) {
        let Some((path, area)) = self.svg(path, 0.) else {
            return;
        };
        let transform = self.transform;
        self.scene(area)
            .fill(Fill::NonZero, transform, rgb(color), None, &path);
    }

    /// A path with the area that it covers with this much around it.
    fn svg(&self, path: &str, around: f32) -> Option<(BezPath, Area)> {
        let path = BezPath::from_svg(path)
            .inspect_err(|error| debug_assert!(false, "cannot read the path `{path}`: {error}"))
            .ok()?;
        let bounds = path.bounding_box().inflate(around.into(), around.into());
        let area = self.device_area(Rect {
            x: bounds.x0 as f32,
            y: bounds.y0 as f32,
            width: bounds.width() as f32,
            height: bounds.height() as f32,
        });
        Some((path, area))
    }

    pub fn shape_face(&mut self, value: &str, face: &TextFace) -> Text {
        self.text.shape(value, face)
    }

    pub fn shape(&mut self, value: &str, size: f32) -> Text {
        self.text.shape(value, &TextFace::new(size))
    }

    /// Clip a subtree in the same logical coordinate space as its contents.
    pub fn clipped(&mut self, bounds: Rect, radius: f32, draw: impl FnOnce(&mut Self)) {
        self.clipped_to(bounds, Corner::Round(radius), draw)
    }

    /// Clip a subtree to a box with any corners.
    pub fn clipped_to(&mut self, bounds: Rect, corner: Corner, draw: impl FnOnce(&mut Self)) {
        if bounds.width <= 0. || bounds.height <= 0. {
            return;
        }
        let limit = bounds.width.min(bounds.height) / 2.;
        let clip = OpenClip {
            area: self.device_area(bounds),
            radius: signed(corner).clamp(-limit, limit) * self.scale(),
            shape: path(bounds, corner),
            transform: self.transform,
        };
        self.layer()
            .scene
            .push_clip_layer(Fill::NonZero, clip.transform, &clip.shape);
        self.clips.push(clip);
        draw(self);
        self.clips.pop();
        self.layer().scene.pop_layer();
    }

    /// Draw a subtree as one group with reduced opacity.
    pub fn faded(&mut self, bounds: Rect, opacity: f32, draw: impl FnOnce(&mut Self)) {
        let shape = vello::kurbo::Rect::new(
            bounds.x.into(),
            bounds.y.into(),
            (bounds.x + bounds.width).into(),
            (bounds.y + bounds.height).into(),
        );
        let transform = self.transform;
        self.scene(self.device_area(bounds)).push_layer(
            Fill::NonZero,
            BlendMode::default(),
            opacity.clamp(0., 1.),
            transform,
            &shape,
        );
        self.groups += 1;
        draw(self);
        self.groups -= 1;
        self.layer().scene.pop_layer();
    }

    /// Stretch an image over an area.
    pub fn draw_image(&mut self, image: &Image, area: Rect) {
        self.draw_faded_image(image, area, 1.)
    }

    /// Stretch an image over an area with reduced opacity.
    pub fn draw_faded_image(&mut self, image: &Image, area: Rect, opacity: f32) {
        if area.width <= 0. || area.height <= 0. {
            return;
        }
        let (width, height) = (f64::from(area.width), f64::from(area.height));
        let scale = self.transform.as_coeffs()[0];
        let level = image.level(width * scale, height * scale);
        let fit = Affine::scale_non_uniform(
            width / f64::from(level.width),
            height / f64::from(level.height),
        );
        let place = Affine::translate((f64::from(area.x), f64::from(area.y)));
        // Edges blend with the nearest pixel, not with the opposite side.
        let brush = ImageBrushRef {
            image: level,
            sampler: ImageSampler::new()
                .with_extend(Extend::Pad)
                .with_alpha(opacity.clamp(0., 1.)),
        };
        let transform = self.transform * place * fit;
        self.scene(self.device_area(area))
            .draw_image(brush, transform);
    }

    /// Stroke connected lines with round ends.
    pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, color: u32) {
        let mut path = BezPath::new();
        let mut area = Area::NOTHING;
        for (i, &(x, y)) in points.iter().enumerate() {
            let point = (f64::from(x), f64::from(y));
            if i == 0 {
                path.move_to(point)
            } else {
                path.line_to(point)
            }
            area = area.union(self.device_area(Rect {
                x: x - width / 2.,
                y: y - width / 2.,
                width,
                height: width,
            }));
        }
        let stroke = Stroke::new(width.into())
            .with_caps(Cap::Round)
            .with_join(Join::Round);
        let transform = self.transform;
        self.scene(area)
            .stroke(&stroke, transform, rgb(color), None, &path);
    }

    pub fn draw_text(&mut self, text: &Text, x: f32, y: f32, color: u32) {
        self.translated(x, y, |canvas| canvas.draw_layout(text.layout(), color));
    }

    pub fn draw_editor(&mut self, editor: &Editor, x: f32, y: f32, color: u32) {
        if let Some(layout) = editor.layout() {
            self.translated(x, y, |canvas| canvas.draw_layout(layout, color));
        }
    }

    fn draw_layout(&mut self, layout: &Layout<[u8; 4]>, color: u32) {
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                    continue;
                };
                let run = glyphs.run();
                let size = run.font_size();
                // Slanted and decorated glyphs reach outside their advance.
                let area = self.device_area(Rect {
                    x: glyphs.offset() - size,
                    y: glyphs.baseline() - size * 1.5,
                    width: glyphs.advance() + size * 2.,
                    height: size * 2.25,
                });
                if self.visible(area).is_empty() {
                    continue;
                }
                let synthesis = run.synthesis();
                let face = Face {
                    font: run.font().clone(),
                    size: size * self.scale(),
                    coords: run
                        .normalized_coords()
                        .iter()
                        .map(|coord| coord.to_bits())
                        .collect(),
                    skew: synthesis.skew().unwrap_or(0.),
                    embolden: synthesis.embolden(),
                };
                let origins = glyphs.positioned_glyphs().map(|g| (g.id, g.x, g.y));
                self.draw_run(face, area, origins, color);
                let metrics = run.font_metrics();
                let mut rule = |offset: f32, size: f32| {
                    let bounds = Rect {
                        x: glyphs.offset(),
                        y: glyphs.baseline() - offset,
                        width: glyphs.advance(),
                        height: size.max(1.),
                    };
                    self.rounded_rect(bounds, 0., color);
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

    fn draw_run(
        &mut self,
        face: Face,
        area: Area,
        origins: impl Iterator<Item = (u32, f32, f32)> + Clone,
        color: u32,
    ) {
        let colored = *self
            .color_fonts
            .entry((face.font.data.id(), face.font.index))
            .or_insert_with(|| glyph::has_color(&face.font));
        let clip = self.overlay_clip(area);
        let (Some(clip), false, false, 0) = (clip, colored, face.size > LARGEST_GLYPH, self.groups)
        else {
            return self.draw_run_as_shapes(&face, area, origins, color);
        };
        let [scale, _, _, _, x, y] = self.transform.as_coeffs();
        let start = self.glyphs.len();
        self.glyphs
            .extend(origins.map(|(id, glyph_x, glyph_y)| PlacedGlyph {
                id,
                x: (f64::from(glyph_x) * scale + x) as f32,
                y: (f64::from(glyph_y) * scale + y) as f32,
            }));
        let item = Item::Glyphs {
            face,
            glyphs: start..self.glyphs.len(),
            color: channels(rgb(color)),
            clip,
        };
        let visible = self.visible(area);
        let layer = self.layer();
        layer.items.push(item);
        layer.cover(visible);
    }

    fn draw_run_as_shapes(
        &mut self,
        face: &Face,
        area: Area,
        origins: impl Iterator<Item = (u32, f32, f32)> + Clone,
        color: u32,
    ) {
        let (transform, scale) = (self.transform, self.scale());
        let size = face.size / scale;
        // The outline grows by this distance on each side.
        let bold = if face.embolden {
            f64::from(face.size) / 48.
        } else {
            0.
        };
        let skew = f64::from(face.skew).to_radians().tan();
        self.scene(area)
            .draw_glyphs(&face.font)
            .font_size(size)
            .normalized_coords(&face.coords)
            .hint(true)
            .font_embolden(FontEmbolden::new(Diagonal2::new(bold, bold)))
            // Outlines have the y axis pointing up, so this leans right.
            .glyph_transform((skew != 0.).then(|| Affine::skew(skew, 0.)))
            .transform(transform)
            .brush(rgb(color))
            .draw(Fill::NonZero, origins.map(|(id, x, y)| Glyph { id, x, y }));
    }
}

fn channels(color: Color) -> [f32; 4] {
    color.components
}

/// Size of a corner, negative for a straight cut.
fn signed(corner: Corner) -> f32 {
    match corner {
        Corner::Round(size) => size,
        Corner::Cut(size) => -size,
    }
}

fn invisible(paint: &Paint) -> bool {
    matches!(paint, Paint::Color(0xff000000..))
}

/// The outline of a box.
fn path(bounds: Rect, corner: Corner) -> BezPath {
    let [left, top] = [bounds.x, bounds.y].map(f64::from);
    let (right, bottom) = (
        left + f64::from(bounds.width),
        top + f64::from(bounds.height),
    );
    match corner {
        // Vello flattens shapes with the same tolerance.
        Corner::Round(radius) => {
            RoundedRect::new(left, top, right, bottom, f64::from(radius)).to_path(0.1)
        }
        Corner::Cut(size) => {
            let limit = (right - left).min(bottom - top) / 2.;
            let cut = f64::from(size).min(limit).max(0.);
            let mut path = BezPath::new();
            path.move_to((left + cut, top));
            for point in [
                (right - cut, top),
                (right, top + cut),
                (right, bottom - cut),
                (right - cut, bottom),
                (left + cut, bottom),
                (left, bottom - cut),
                (left, top + cut),
            ] {
                path.line_to(point);
            }
            path.close_path();
            path
        }
    }
}

/// A brush for a box, and the change of its coordinates.
fn brush(paint: &Paint, bounds: Rect) -> (Brush, Option<Affine>) {
    let gradient = match paint {
        Paint::Color(color) => return (Brush::Solid(rgb(*color)), None),
        Paint::Gradient(gradient) => gradient,
    };
    let (width, height) = (f64::from(bounds.width), f64::from(bounds.height));
    let place = |(x, y): (f32, f32)| {
        (
            f64::from(bounds.x) + width * f64::from(x),
            f64::from(bounds.y) + height * f64::from(y),
        )
    };
    let stops = stops(gradient);
    // Distances from a point to the farthest sides.
    let reach = |(x, y): (f32, f32)| {
        (
            width * f64::from(x.max(1. - x)),
            height * f64::from(y.max(1. - y)),
        )
    };
    let ellipse = |at: (f32, f32), (x, y): (f64, f64)| {
        let unit = peniko::Gradient::new_radial((0., 0.), 1.).with_stops(&stops[..]);
        let size = Affine::scale_non_uniform(x.max(1e-3), y.max(1e-3));
        (unit.into(), Some(Affine::translate(place(at)) * size))
    };
    match gradient.shape {
        GradientShape::Linear(degrees) => {
            let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
            // The colors at both ends just reach the corners.
            let half = (width * sin.abs() + height * cos.abs()) / 2.;
            let (x, y) = place((0.5, 0.5));
            let (dx, dy) = (sin * half, -cos * half);
            let line = peniko::Gradient::new_linear((x - dx, y - dy), (x + dx, y + dy));
            (line.with_stops(&stops[..]).into(), None)
        }
        GradientShape::Radial { at, circle: true } => {
            let (x, y) = reach(at);
            ellipse(at, (x.hypot(y), x.hypot(y)))
        }
        GradientShape::Radial { at, circle: false } => {
            let (x, y) = reach(at);
            let corner = std::f64::consts::SQRT_2;
            ellipse(at, (x * corner, y * corner))
        }
        GradientShape::Circle { at, radius } => ellipse(at, (radius.into(), radius.into())),
    }
}

fn stops(gradient: &Gradient) -> Vec<peniko::ColorStop> {
    let stop = |&(offset, color): &(f32, u32)| peniko::ColorStop::from((offset, rgb(color)));
    gradient.stops.iter().map(stop).collect()
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            layers: vec![Layer::default()],
            used: 1,
            glyphs: Vec::new(),
            clips: Vec::new(),
            groups: 0,
            transform: Affine::IDENTITY,
            text: Default::default(),
            color_fonts: HashMap::new(),
            background: rgb(0),
            text_rendering: TextRendering::default(),
            time: None,
            next: None,
        }
    }
}
