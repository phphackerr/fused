//! Retained elements laid out in logical pixels.
use crate::{
    Application, ButtonState, Canvas, Clipboard, Cursor, Distribution, ImeEvent, KeyEvent, Leading,
    Length, Modifiers, Overflow, Placement, PointerEvent, Rect, SecondaryButton, TextAlign,
    TextRendering, WindowError, Wrap, clipboard::SystemClipboard,
};
use fused_reactive::{Signal, Subscription};
use fused_style::{Corner, Paint as Fill};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

mod control;
use control::{Check, Flag};
pub use control::{CheckboxStyle, DisabledStyle};
mod dynamic;
mod effects;
use effects::Effects;
pub use effects::{Animation, Easing, Keyframe, StateStyle, StateStyles, Transition};
mod field;
use field::Field;
pub use field::InputStyle;
mod focus;
use focus::{Focus, Paint};
mod geometry;
mod history;
mod scroll;
mod select;
pub use select::SelectStyle;
use select::{Popup, Select};
mod slider;
use slider::Slider;
pub use slider::SliderStyle;
mod style_binding;
use scroll::Scroll;
pub use style_binding::FontOverrides;
mod label;
mod picture;
use label::Label;
use picture::Picture;

/// Stable for the lifetime of one mounted element.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct NodeId(u64);

#[derive(Clone, Copy, Debug)]
pub struct ButtonStyle {
    pub normal: u32,
    pub hover: u32,
    pub pressed: u32,
    pub radius: f32,
}

struct Button {
    state: ButtonState,
    style: ButtonStyle,
    action: Box<dyn FnMut()>,
}

impl Button {
    fn color(&self, bounds: Rect) -> u32 {
        if self.state.pressed(bounds) {
            self.style.pressed
        } else if self.state.hovered(bounds) {
            self.style.hover
        } else {
            self.style.normal
        }
    }
}

type Painter = Box<dyn Fn(&mut Canvas, Rect)>;

enum Content {
    Flex {
        children: Vec<Element>,
        /// (column, row) gaps in logical pixels.
        gap: (f32, f32),
        row: bool,
        align_items: Option<Placement>,
        justify_content: Option<Distribution>,
        align_content: Option<Distribution>,
        wrap: Wrap,
    },
    Label {
        label: Rc<RefCell<Label>>,
        _subscription: Option<Subscription>,
    },
    Input(Box<Field>),
    Check(Check),
    Slider(Slider),
    Select(Box<Select>),
    Image(Picture),
    Custom(Painter),
}

/// What is left of an area without its sides: top, right, bottom, left.
fn inside(area: Rect, [top, right, bottom, left]: [f32; 4]) -> Rect {
    Rect {
        x: area.x + left,
        y: area.y + top,
        width: area.width - left - right,
        height: area.height - top - bottom,
    }
}

/// An owned node. Dropping a subtree releases its listeners and text caches.
pub struct Element {
    widget: Option<RefCell<Box<dyn Application>>>,
    dynamic: Option<Box<dynamic::Dynamic>>,
    mount: Option<Box<dyn FnOnce() -> dynamic::Cleanup>>,
    cleanup: Option<dynamic::Cleanup>,
    id: NodeId,
    bounds: Rect,
    background: Option<Fill>,
    effects: Option<Box<Effects>>,
    /// Asks for a frame when the state behind a canvas changes.
    repaint: Option<style_binding::Binding<u64>>,
    positioned: Option<(bool, [Length; 4])>,
    inset_binding: Option<style_binding::Binding<[Length; 4]>>,
    font_binding: Option<Subscription>,
    color_binding: Option<style_binding::Binding<[Option<u32>; 2]>>,
    dimension_binding: Option<style_binding::Binding<[Option<Length>; 2]>>,
    width: Length,
    height: Length,
    scroll: Scroll,
    radius: f32,
    /// Corners are cut straight instead of rounded.
    cut: bool,
    outline: u32,
    grow: f32,
    /// Top, right, bottom, left margins.
    margin: [Length; 4],
    /// Top, right, bottom, left in logical pixels.
    padding: [f32; 4],
    min_size: (Length, Length),
    max_size: (Length, Length),
    aspect: Option<f32>,
    shrink: Option<f32>,
    basis: Option<Length>,
    align_self: Option<Placement>,
    display_none: bool,
    /// Per-side borders as (width, color); `None` leaves an edge unpainted.
    borders: [Option<(f32, u32)>; 4],
    /// Always-on outline drawn outside the bounds: (width, color).
    outline_box: Option<(f32, u32)>,
    content: Content,
    button: Option<Button>,
    disabled: Option<Flag>,
    disabled_style: DisabledStyle,
    /// Clicks on this container act on the first control inside it.
    labels: bool,
    /// The parent lays out the children of this group as its own.
    contents: bool,
}

impl Element {
    fn new(content: Content, width: f32, height: f32) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            widget: None,
            id: NodeId(NEXT.fetch_add(1, Ordering::Relaxed)),
            dynamic: None,
            mount: None,
            cleanup: None,
            bounds: Rect {
                width,
                height,
                ..Default::default()
            },
            background: None,
            effects: None,
            repaint: None,
            positioned: None,
            inset_binding: None,
            font_binding: None,
            color_binding: None,
            dimension_binding: None,
            width: Length::Px(width),
            height: Length::Px(height),
            scroll: Scroll::default(),
            radius: 0.,
            cut: false,
            outline: 0x3b82f6,
            grow: 0.,
            // Auto margins absorb free space; zero is the CSS initial value.
            margin: [Length::Px(0.); 4],
            padding: [0.; 4],
            min_size: (Length::Auto, Length::Auto),
            max_size: (Length::Auto, Length::Auto),
            aspect: None,
            shrink: None,
            basis: None,
            align_self: None,
            display_none: false,
            borders: [None; 4],
            outline_box: None,
            content,
            button: None,
            disabled: None,
            disabled_style: DisabledStyle::default(),
            labels: false,
            contents: false,
        }
    }

    pub fn id(&self) -> NodeId {
        self.id
    }
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn children(&self) -> &[Element] {
        match &self.content {
            Content::Flex { children, .. } => children,
            _ => &[],
        }
    }

    pub fn text(&self) -> Option<String> {
        match &self.content {
            Content::Label { label, .. } => Some(label.borrow().value.clone()),
            Content::Input(field) => Some(field.text()),
            Content::Select(select) => Some(select.text()),
            _ => None,
        }
    }

    /// Paint a rounded background behind this element's content.
    pub fn surface(self, color: u32, radius: f32) -> Self {
        self.filled(color, radius)
    }

    /// Override the intrinsic size this element requests from its parent.
    pub fn sized(mut self, width: Option<f32>, height: Option<f32>) -> Self {
        if let Some(width) = width {
            self.bounds.width = width.max(0.);
            self.width = Length::Px(self.bounds.width);
        }
        if let Some(height) = height {
            self.bounds.height = height.max(0.);
            self.height = Length::Px(self.bounds.height);
        }
        self
    }

    /// Set each axis independently, including auto and parent-relative sizes.
    pub fn dimensions(mut self, width: Length, height: Length) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Measure a label from its shaped text within the available width.
    pub fn text_label(value: impl Into<String>, size: f32, color: u32) -> Self {
        Self::label(value, size, color, (0., 0.)).dimensions(Length::Auto, Length::Auto)
    }

    pub fn line_count(&self) -> Option<usize> {
        if let Content::Label { label, .. } = &self.content {
            label.borrow().line_count()
        } else {
            None
        }
    }

    /// Centers the children and sizes this group to their combined extent.
    pub fn column(children: impl IntoIterator<Item = Element>, gap: f32) -> Self {
        Self::flex(children, gap, false)
    }

    /// Centers fixed-size children horizontally.
    pub fn row(children: impl IntoIterator<Item = Element>, gap: f32) -> Self {
        Self::flex(children, gap, true)
    }

    fn flex(children: impl IntoIterator<Item = Element>, gap: f32, row: bool) -> Self {
        let children = children.into_iter().collect();
        let group = Self::new(
            Content::Flex {
                children,
                gap: (gap, gap),
                row,
                align_items: None,
                justify_content: None,
                align_content: None,
                wrap: Wrap::NoWrap,
            },
            0.,
            0.,
        );

        group.dimensions(Length::Auto, Length::Auto)
    }

    /// `display: contents`: the parent container lays out this group's children
    /// as its own, with its direction, gap and alignment. The group keeps its
    /// place in the tree but has no box, so its own size and style are ignored.
    pub fn contents(mut self) -> Self {
        self.contents = matches!(self.content, Content::Flex { .. });
        self
    }

    /// Uniform logical-pixel padding inside a flex container or around text.
    pub fn padded(self, amount: f32) -> Self {
        self.padded_sides(amount, amount, amount, amount)
    }

    /// Per-side padding inside a flex container or around text: top, right, bottom, left.
    pub fn padded_sides(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        if matches!(self.content, Content::Flex { .. } | Content::Label { .. }) {
            self.padding = [top.max(0.), right.max(0.), bottom.max(0.), left.max(0.)];
        }
        self
    }

    /// Cross-axis placement of children in a flex container.
    pub fn align_items(mut self, align: Placement) -> Self {
        if let Content::Flex { align_items, .. } = &mut self.content {
            *align_items = Some(align);
        }
        self
    }

    /// Main-axis placement of children in a flex container.
    pub fn justify_content(mut self, justify: Distribution) -> Self {
        if let Content::Flex {
            justify_content, ..
        } = &mut self.content
        {
            *justify_content = Some(justify);
        }
        self
    }

    /// Distribution of wrapped lines in a flex container.
    pub fn align_content(mut self, align: Distribution) -> Self {
        if let Content::Flex { align_content, .. } = &mut self.content {
            *align_content = Some(align);
        }
        self
    }

    /// Whether this flex container's lines wrap.
    pub fn flex_wrap(mut self, wrap: Wrap) -> Self {
        if let Content::Flex { wrap: w, .. } = &mut self.content {
            *w = wrap;
        }
        self
    }

    /// Independent column (horizontal) and row (vertical) gaps.
    pub fn gap_axes(mut self, column: f32, row: f32) -> Self {
        if let Content::Flex { gap, .. } = &mut self.content {
            *gap = (column.max(0.), row.max(0.));
        }
        self
    }

    /// How much this element grows to fill spare main-axis space.
    pub fn grow(mut self, grow: f32) -> Self {
        self.grow = grow.max(0.);
        self
    }

    /// How much this element shrinks when the container overflows.
    pub fn shrink(mut self, shrink: f32) -> Self {
        self.shrink = Some(shrink.max(0.));
        self
    }

    /// Initial main-axis size used by flex layout.
    pub fn flex_basis(mut self, basis: Length) -> Self {
        self.basis = Some(basis);
        self
    }

    /// Cross-axis placement overriding the container's `align-items`.
    pub fn align_self(mut self, align: Placement) -> Self {
        self.align_self = Some(align);
        self
    }

    /// Position an element with insets in top, right, bottom, left order.
    pub fn positioned(mut self, absolute: bool, inset: [Length; 4]) -> Self {
        self.positioned = Some((absolute, inset));
        self
    }

    /// Set the margin in top, right, bottom, left order.
    pub fn margin(mut self, top: Length, right: Length, bottom: Length, left: Length) -> Self {
        self.margin = [top, right, bottom, left];
        self
    }

    /// Minimum content-box size on each axis.
    pub fn min_size(mut self, width: Length, height: Length) -> Self {
        self.min_size = (width, height);
        self
    }

    /// Maximum content-box size on each axis.
    pub fn max_size(mut self, width: Length, height: Length) -> Self {
        self.max_size = (width, height);
        self
    }

    /// Preferred width-to-height ratio.
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect = (ratio.is_finite() && ratio > 0.).then_some(ratio);
        self
    }

    /// `display: none` — the element keeps no space and is not painted.
    pub fn display_none(mut self) -> Self {
        self.display_none = true;
        self
    }

    /// Stroke a border just inside this element's bounds on every edge.
    pub fn bordered(mut self, width: f32, color: u32) -> Self {
        self.borders = [(Some((width.max(0.), color))); 4];
        self
    }

    /// Per-side borders in CSS order: top, right, bottom, left.
    pub fn border_sides(mut self, edges: [Option<(f32, u32)>; 4]) -> Self {
        self.borders = edges;
        self
    }

    /// Always-on outline drawn outside this element's bounds.
    pub fn outline_box(mut self, width: f32, color: u32) -> Self {
        self.outline_box = Some((width.max(0.), color));
        self
    }

    /// Mutate this element's text face when it holds a label.
    fn restyle(&mut self, edit: impl FnOnce(&mut Label)) {
        if let Content::Label { label, .. } = &self.content {
            edit(&mut label.borrow_mut());
        }
    }

    /// `text-align` for label content.
    pub fn text_align(mut self, align: TextAlign) -> Self {
        use crate::Alignment as A;
        let align = match align {
            TextAlign::Left => A::Left,
            TextAlign::Center => A::Center,
            TextAlign::Right => A::Right,
            TextAlign::Start => A::Start,
            TextAlign::End => A::End,
            TextAlign::Justify => A::Justify,
        };
        self.restyle(|label| label.set_alignment(align));
        self
    }

    /// Bind text-face overrides on a label.
    pub fn bound_font(mut self, read: impl Fn() -> FontOverrides + 'static) -> Self {
        if let Content::Label { label, .. } = &self.content {
            let label = label.clone();
            let last = RefCell::new(None);
            self.font_binding = Some(Subscription::new(move || {
                let value = read();
                if last.borrow().as_ref() == Some(&value) {
                    return;
                }

                let mut label = label.borrow_mut();
                label.edit_face(|face| {
                    if let Some(family) = &value.family {
                        face.family = Some(family.clone());
                    }
                    if let Some(size) = value.size.filter(|v| v.is_finite() && *v > 0.) {
                        face.size = size;
                    }
                    if let Some(line) = value.line_height.filter(|v| v.is_finite() && *v > 0.) {
                        face.line_height = Some(fused_renderer::LineHeight::Absolute(line));
                    }
                    if let Some(weight) = value.weight.filter(|v| v.is_finite()) {
                        face.weight = weight.clamp(1., 1000.);
                    }
                    if let Some(italic) = value.italic {
                        face.italic = italic;
                    }
                    if let Some((underline, strikethrough)) = value.decoration {
                        face.underline = underline;
                        face.strikethrough = strikethrough;
                    }
                });
                let request = label.request.clone();
                drop(label);
                last.replace(Some(value));
                if let Some(request) = request {
                    request();
                }
            }));
        }
        self
    }

    /// `font-weight` for label content: 100 through 900.
    pub fn font_weight(mut self, weight: f32) -> Self {
        self.restyle(|label| label.edit_face(|face| face.weight = weight.clamp(1., 1000.)));
        self
    }

    /// `font-family` for label content.
    pub fn font_family(mut self, family: impl Into<String>) -> Self {
        let family = family.into();
        self.restyle(|label| label.edit_face(|face| face.family = Some(family.clone())));
        self
    }

    /// `line-height` for label content.
    pub fn line_height(mut self, leading: Leading) -> Self {
        self.restyle(|label| {
            label.edit_face(|face| {
                face.line_height = Some(match leading {
                    Leading::Ratio(ratio) => fused_renderer::LineHeight::FontSizeRelative(ratio),
                    Leading::Absolute(px) => fused_renderer::LineHeight::Absolute(px),
                })
            })
        });
        self
    }

    /// `letter-spacing` for label content, in logical pixels.
    pub fn letter_spacing(mut self, spacing: f32) -> Self {
        self.restyle(|label| label.edit_face(|face| face.letter_spacing = spacing));
        self
    }

    /// `text-decoration` for label content.
    pub fn text_decoration(mut self, underline: bool, strikethrough: bool) -> Self {
        self.restyle(|label| {
            label.edit_face(|face| {
                face.underline = underline;
                face.strikethrough = strikethrough;
            })
        });
        self
    }

    /// `white-space: nowrap` for label content.
    pub fn text_nowrap(mut self) -> Self {
        self.restyle(|label| label.edit_face(|face| face.nowrap = true));
        self
    }

    pub fn label(value: impl Into<String>, size: f32, color: u32, bounds: (f32, f32)) -> Self {
        let label = Rc::new(RefCell::new(Label::new(value.into(), size, color)));
        Self::new(
            Content::Label {
                label,
                _subscription: None,
            },
            bounds.0,
            bounds.1,
        )
    }

    pub fn bound_text(
        read: impl Fn() -> String + 'static,
        size: f32,
        color: u32,
        bounds: (f32, f32),
    ) -> Self {
        let label = Rc::new(RefCell::new(Label::new(String::new(), size, color)));
        let target = label.clone();
        let sub = Subscription::new(move || {
            let next = read();
            let request = target.borrow_mut().set(next);
            if let Some(request) = request {
                request();
            }
        });

        Self::new(
            Content::Label {
                label,
                _subscription: Some(sub),
            },
            bounds.0,
            bounds.1,
        )
    }

    pub fn button(
        value: impl Into<String>,
        size: f32,
        color: u32,
        bounds: (f32, f32),
        style: ButtonStyle,
        action: impl FnMut() + 'static,
    ) -> Self {
        Self::label(value, size, color, bounds).pressable(style, action)
    }

    /// A button whose text follows reactive state.
    pub fn bound_button(
        read: impl Fn() -> String + 'static,
        size: f32,
        color: u32,
        bounds: (f32, f32),
        style: ButtonStyle,
        action: impl FnMut() + 'static,
    ) -> Self {
        Self::bound_text(read, size, color, bounds).pressable(style, action)
    }

    /// Make a button of a label or of a container with everything in it.
    pub fn pressable(mut self, style: ButtonStyle, action: impl FnMut() + 'static) -> Self {
        self.button = Some(Button {
            state: ButtonState::default(),
            style,
            action: Box::new(action),
        });
        self.text_align(TextAlign::Center)
    }

    pub fn paint(bounds: (f32, f32), draw: impl Fn(&mut Canvas, Rect) + 'static) -> Self {
        Self::new(Content::Custom(Box::new(draw)), bounds.0, bounds.1)
    }

    /// Embed a custom Fused application inside this element tree.
    pub fn widget(app: impl Application + 'static, size: (f32, f32)) -> Self {
        let mut element = Self::paint(size, |_, _| {});
        element.widget = Some(RefCell::new(Box::new(app)));
        element
    }

    fn visit_widgets(
        &self,
        action: &mut impl FnMut(&mut dyn Application, Rect) -> Result<(), WindowError>,
    ) -> Result<(), WindowError> {
        if let Some(widget) = &self.widget {
            action(widget.borrow_mut().as_mut(), self.bounds)?;
        }
        for child in self.children() {
            child.visit_widgets(action)?;
        }
        Ok(())
    }

    fn connect(&self, request: &Rc<dyn Fn()>) {
        if let Some(binding) = &self.color_binding {
            binding.connect(request);
        }
        if let Some(binding) = &self.dimension_binding {
            binding.connect(request);
        }
        if let Some(binding) = &self.inset_binding {
            binding.connect(request);
        }
        if let Some(binding) = &self.repaint {
            binding.connect(request);
        }
        if let Some(effects) = &self.effects
            && let Some(binding) = &effects.opacity_binding
        {
            binding.connect(request);
        }
        if let Some(widget) = &self.widget {
            widget.borrow_mut().on_redraw_ready(request.clone());
        }
        if let Some(dynamic) = &self.dynamic {
            dynamic.wake.replace(Some(request.clone()));
        }
        if let Content::Label {
            label,
            _subscription: Some(_),
        } = &self.content
        {
            label.borrow_mut().request = Some(request.clone());
        }
        if self.font_binding.is_some()
            && let Content::Label { label, .. } = &self.content
        {
            label.borrow_mut().request = Some(request.clone());
        }
        match &self.content {
            Content::Input(field) => field.connect(request),
            Content::Check(check) => check.on.connect(request),
            Content::Slider(slider) => slider.state.connect(request),
            Content::Select(select) => {
                select.options.connect(request);
                select.index.connect(request)
            }
            _ => {}
        }
        if let Some(disabled) = &self.disabled {
            disabled.connect(request);
        }
        for child in self.children() {
            child.connect(request);
        }
    }

    fn draw(&self, canvas: &mut Canvas, state: &Paint) {
        if self.hidden() {
            return;
        }
        let pose = self.pose(canvas);
        if pose.opacity <= 0. {
            return;
        }
        let r = self.bounds;
        let draw = |canvas: &mut Canvas| {
            if pose.opacity >= 1. {
                return self.draw_visible(canvas, state);
            }
            // Leave room for borders and outlines outside the bounds.
            let margin = self.outline_box.map_or(0., |(width, _)| width) + 1.;
            let area = Rect {
                x: r.x - margin,
                y: r.y - margin,
                width: r.width + margin * 2.,
                height: r.height + margin * 2.,
            };
            canvas.faded(area, pose.opacity, |canvas| {
                self.draw_visible(canvas, state)
            });
        };
        if pose.shift == (0., 0.) && pose.scale == 1. {
            return draw(canvas);
        }
        let center = (r.x + r.width / 2., r.y + r.height / 2.);
        canvas.translated(pose.shift.0, pose.shift.1, |canvas| {
            canvas.scaled(center, pose.scale, draw)
        });
    }

    fn corner(&self, radius: f32) -> Corner {
        if self.cut {
            Corner::Cut(radius)
        } else {
            Corner::Round(radius)
        }
    }

    fn draw_visible(&self, canvas: &mut Canvas, state: &Paint) {
        if self.scroll.clips() || matches!(self.content, Content::Label { .. }) {
            canvas.clipped_to(self.bounds, self.corner(self.radius), |canvas| {
                self.paint_content(canvas, state);
                self.paint_bars(canvas)
            });
        } else {
            self.paint_content(canvas, state)
        }
        // Outside the bounds, so outside the element's own clip as well.
        if let Some((width, color)) = self.outline_box {
            let r = self.bounds;
            let ring = Rect {
                x: r.x - width,
                y: r.y - width,
                width: r.width + width * 2.,
                height: r.height + width * 2.,
            };
            let corner = self.corner(self.radius).inset(-width);
            canvas.stroke(ring, corner, width, &color.into());
        }
        if let Some(radius) = self.ring_radius()
            && state.ring
            && state.focus == Some(self.id)
            && !self.is_disabled()
        {
            let r = self.bounds;
            let ring = Rect {
                x: r.x - 4.,
                y: r.y - 4.,
                width: r.width + 8.,
                height: r.height + 8.,
            };
            let corner = self.corner(radius).inset(-4.);
            canvas.stroke(ring, corner, 2., &self.outline.into());
        }
    }

    /// Corner radius of a control that shows a ring around itself.
    fn ring_radius(&self) -> Option<f32> {
        match &self.content {
            Content::Slider(_) | Content::Select(_) => Some(4.),
            Content::Check(check) => Some(check.radius(self.bounds)),
            _ => self.button.as_ref().map(|button| button.style.radius),
        }
    }

    fn paint_content(&self, canvas: &mut Canvas, state: &Paint) {
        let look = self.is_disabled().then_some(&self.disabled_style);
        let [foreground, background] = self.reactive_colors();
        let background = background.map(Fill::Color);
        if let Some(background) = background.as_ref().or(self.background.as_ref()) {
            canvas.fill(self.bounds, self.corner(self.radius), background);
        }
        if let Some(button) = &self.button {
            let color = match look {
                Some(look) => look.background.unwrap_or(button.style.normal),
                None => button.color(self.bounds),
            };
            let radius = match &self.content {
                Content::Check(check) => check.radius(self.bounds),
                _ => button.style.radius,
            };
            let face = self.face(canvas, color);
            canvas.fill(self.bounds, self.corner(radius), &face);
        }
        self.paint_borders(canvas);
        match &self.content {
            Content::Flex { children, .. } => {
                for c in children {
                    c.draw(canvas, state)
                }
            }
            Content::Label { label, .. } => {
                let area = inside(self.inside_borders(), self.padding);
                let label = label.borrow();
                let color = look.and_then(|look| look.color).or(foreground);
                let color = self.ink(canvas, color.unwrap_or(label.color));
                label.draw(canvas, area, color)
            }
            Content::Input(field) => {
                let focused = look.is_none() && state.focus == Some(self.id);
                field.draw(
                    canvas,
                    self.bounds,
                    self.scroll.offset.1,
                    focused.then_some((self.outline, state.caret)),
                    look,
                    self.cut,
                )
            }
            Content::Check(check) => {
                let on = self.checked_part(canvas, check.on.get());
                let corner = self.corner(check.radius(self.bounds));
                check.draw(canvas, self.bounds, corner, on, &self.checked_style())
            }
            Content::Slider(slider) => slider.draw(canvas, self.bounds, self.cut),
            Content::Select(select) => select.draw(canvas, self.bounds, look, self.cut),
            Content::Image(picture) => {
                let border = self.border_widths().into_iter().fold(0., f32::max);
                let radius = (self.radius - border).max(0.);
                picture.draw(canvas, self.inside_borders(), self.corner(radius))
            }
            Content::Custom(paint) => {
                if let Some(widget) = &self.widget {
                    canvas.clipped_to(self.bounds, self.corner(self.radius), |canvas| {
                        canvas.translated(self.bounds.x, self.bounds.y, |canvas| {
                            widget.borrow_mut().draw(canvas)
                        });
                    });
                } else {
                    paint(canvas, self.bounds);
                }
            }
        }
    }

    /// Border widths in CSS order: top, right, bottom, left.
    fn border_widths(&self) -> [f32; 4] {
        self.borders.map(|edge| edge.map_or(0., |(width, _)| width))
    }

    fn inside_borders(&self) -> Rect {
        inside(self.bounds, self.border_widths())
    }

    /// Uniform borders follow the rounded corners. Mixed edges paint as
    /// strips, with the corners belonging to the top and bottom edges.
    fn paint_borders(&self, canvas: &mut Canvas) {
        let edges = self.borders;
        if let Some((width, color)) = edges[0]
            && edges.iter().all(|edge| *edge == edges[0])
        {
            let radius = self
                .button
                .as_ref()
                .map_or(self.radius, |button| button.style.radius.max(self.radius));
            let color = self.edge(canvas, color);
            canvas.stroke(self.bounds, self.corner(radius), width, &color.into());
            return;
        }
        let [top, right, bottom, left] = self.border_widths();
        let b = self.bounds;
        let side = Rect {
            y: b.y + top,
            height: (b.height - top - bottom).max(0.),
            ..b
        };
        let strips = [
            Rect { height: top, ..b },
            Rect {
                x: b.x + b.width - right,
                width: right,
                ..side
            },
            Rect {
                y: b.y + b.height - bottom,
                height: bottom,
                ..b
            },
            Rect {
                width: left,
                ..side
            },
        ];
        for (area, edge) in strips.into_iter().zip(edges) {
            if let Some((_, color)) = edge {
                canvas.rounded_rect(area, 0., color);
            }
        }
    }

    fn dispatch(&mut self, event: PointerEvent) -> bool {
        let event = match event {
            PointerEvent::Move(x, y) if self.scroll.clips() && !self.bounds.contains((x, y)) => {
                PointerEvent::Leave
            }
            // The text of a label counts as the middle of its control.
            // A slider and a list need the real position, so it only focuses them.
            PointerEvent::Move(x, y) => match self
                .labelled_at((x, y))
                .filter(|control| control.button.is_some())
            {
                Some(control) => {
                    let r = control.bounds;
                    PointerEvent::Move(r.x + r.width / 2., r.y + r.height / 2.)
                }
                None => event,
            },
            _ => event,
        };
        let disabled = self.is_disabled();
        if let Some(button) = &mut self.button {
            if disabled {
                button.state.disarm();
                // Keep tracking the pointer for when the button is enabled.
                if !matches!(event, PointerEvent::Press) {
                    button.state.update(event, self.bounds);
                }
                return false;
            }
            let look = |button: &Button| {
                let state = &button.state;
                let state = (state.hovered(self.bounds), state.pressed(self.bounds));
                (
                    button.color(self.bounds),
                    self.effects.as_ref().map(|_| state),
                )
            };
            let before = look(button);
            if button.state.update(event, self.bounds) {
                fused_reactive::batch(&mut button.action);
                return true;
            }
            return before != look(button);
        }
        let mut changed = false;
        if let Content::Slider(slider) = &mut self.content {
            if disabled {
                slider.release();
                if matches!(event, PointerEvent::Press) {
                    return false;
                }
            }
            return slider.pointer(event, self.bounds);
        }
        if let Content::Select(select) = &mut self.content {
            let before = select.hover.hovered(self.bounds);
            select.hover.update(event, self.bounds);
            return before != select.hover.hovered(self.bounds);
        }
        if let Content::Flex { children, .. } = &mut self.content {
            for child in children {
                // Every button must receive release/cancel, even outside its bounds.
                changed |= child.dispatch(event);
            }
        }
        changed
    }
}

/// Native application backed by a retained element tree.
pub struct Ui {
    widget_wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    focus: Focus,
    clipboard: Box<dyn Clipboard>,
    drag: Option<scroll::Drag>,
    popup: Option<Popup>,
    pointer_position: Option<(f32, f32)>,
    hovered_widget: Option<NodeId>,
    request: Option<Rc<dyn Fn()>>,
    viewport: (f32, f32),
    fonts: fused_renderer::Typesetter,
    root: Element,
    background: u32,
    text_rendering: Option<Signal<TextRendering>>,
    _text_rendering_redraw: Option<Subscription>,
}

impl Ui {
    pub fn new(root: Element, background: u32) -> Self {
        Self {
            widget_wake: None,
            focus: Focus::default(),
            clipboard: Box::new(SystemClipboard::default()),
            pointer_position: None,
            hovered_widget: None,
            drag: None,
            popup: None,
            root,
            background,
            request: None,
            viewport: (0., 0.),
            fonts: Default::default(),
            text_rendering: None,
            _text_rendering_redraw: None,
        }
    }
    pub fn root(&self) -> &Element {
        &self.root
    }

    /// Replace the system clipboard, for example in tests.
    pub fn with_clipboard(mut self, clipboard: impl Clipboard + 'static) -> Self {
        self.clipboard = Box::new(clipboard);
        self
    }

    /// Choose the appearance of all text. Writing to the signal applies the
    /// new options to the open window.
    pub fn with_text_rendering(mut self, options: Signal<TextRendering>) -> Self {
        self.text_rendering = Some(options);
        self
    }
}

impl Application for Ui {
    fn on_wake_ready(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.widget_wake = Some(wake);
    }
    fn scroll(&mut self, dx: f32, dy: f32) -> bool {
        self.scroll_with_modifiers(dx, dy, Modifiers::default())
    }
    fn scroll_with_modifiers(&mut self, dx: f32, dy: f32, modifiers: Modifiers) -> bool {
        if self.popup.is_some() {
            return self.popup_scroll(dy);
        }
        if let Some(node) = self
            .hovered_widget
            .or_else(|| self.focused())
            .and_then(|id| self.root.find(id))
            && let Some(widget) = &node.widget
            && self
                .pointer_position
                .is_some_and(|p| node.bounds.contains(p))
            && widget.borrow_mut().scroll_with_modifiers(dx, dy, modifiers)
        {
            return true;
        }
        self.scroll_by(dx, dy)
    }
    fn on_redraw_ready(&mut self, request: Rc<dyn Fn()>) {
        self.root.connect(&request);
        self._text_rendering_redraw = self.text_rendering.clone().map(|options| {
            let request = request.clone();
            Subscription::new(move || {
                options.with(|_| ());
                request();
            })
        });
        self.request = Some(request);
    }
    fn text_rendering(&self) -> TextRendering {
        self.text_rendering
            .as_ref()
            .map_or_else(Default::default, Signal::get)
    }
    fn background(&self) -> u32 {
        self.background
    }
    fn layout(&mut self, (width, height): (f32, f32)) -> Result<(), WindowError> {
        self.viewport = (width, height);
        self.root.reconcile()?;
        self.place()
    }
    fn prepare(&mut self) -> Result<(), WindowError> {
        crate::task::drain();
        self.release_disabled();
        if self.root.reconcile()? || self.root.needs_measure() {
            self.place()?
        } else {
            self.root.sync_fields(&mut self.fonts);
            self.root.refresh_text_and_overlays(&mut self.fonts, false);
        }
        self.check_popup();
        self.root.visit_widgets(&mut |widget, _| widget.prepare())
    }
    fn draw(&mut self, canvas: &mut Canvas) {
        self.root.draw(canvas, &self.paint_state());
        self.draw_popup(canvas)
    }
    fn cursor(&self) -> Cursor {
        self.popup_cursor()
            .unwrap_or_else(|| self.cursor_at_pointer())
    }
    fn secondary_pointer(
        &mut self,
        button: SecondaryButton,
        pressed: bool,
        point: (f32, f32),
        modifiers: Modifiers,
    ) -> bool {
        let target = if pressed {
            self.root.control_at(point)
        } else {
            self.focused().and_then(|id| self.root.find(id))
        };
        let Some(node) = target else { return false };
        let Some(widget) = &node.widget else {
            return false;
        };
        let id = node.id();
        let local = (point.0 - node.bounds.x, point.1 - node.bounds.y);
        let handled = widget
            .borrow_mut()
            .secondary_pointer(button, pressed, local, modifiers);
        if handled && pressed {
            self.set_focus(Some(id));
        }
        handled
    }
    fn context_menu(&mut self, point: (f32, f32)) -> bool {
        let Some(node) = self.root.control_at(point) else {
            return false;
        };
        let Some(widget) = &node.widget else {
            return false;
        };
        let id = node.id();
        let local = (point.0 - node.bounds.x, point.1 - node.bounds.y);
        let handled = widget.borrow_mut().context_menu(local);
        if handled {
            self.set_focus(Some(id));
        }
        handled
    }
    fn key(&mut self, event: KeyEvent) -> bool {
        if self.popup.is_some() {
            return self.popup_key(&event);
        }
        if event.key == crate::Key::Tab && event.modifiers.control {
            return self.step_focus(event.modifiers.shift);
        }
        if let Some(widget) = self
            .focused()
            .and_then(|id| self.root.find(id))
            .filter(|node| !node.is_disabled())
            .and_then(|node| node.widget.as_ref())
        {
            return widget.borrow_mut().key(event);
        }
        self.press_key(event)
    }

    fn key_up(&mut self, event: KeyEvent) -> bool {
        self.focused()
            .and_then(|id| self.root.find(id))
            .filter(|node| !node.is_disabled())
            .and_then(|node| node.widget.as_ref())
            .is_some_and(|widget| widget.borrow_mut().key_up(event))
    }
    fn ime(&mut self, event: ImeEvent) -> bool {
        if let Some(widget) = self
            .focused()
            .and_then(|id| self.root.find(id))
            .and_then(|node| node.widget.as_ref())
        {
            return widget.borrow_mut().ime(event);
        }
        self.compose(event)
    }
    fn ime_area(&self) -> Option<Rect> {
        if let Some(node) = self.focused().and_then(|id| self.root.find(id))
            && let Some(widget) = &node.widget
        {
            return widget.borrow().ime_area().map(|mut area| {
                area.x += node.bounds.x;
                area.y += node.bounds.y;
                area
            });
        }
        self.caret_area()
    }
    fn window_focus(&mut self, focused: bool) -> bool {
        let closed = !focused && self.close_popup();
        let changed = self
            .focused()
            .and_then(|id| self.root.find(id))
            .and_then(|node| node.widget.as_ref())
            .is_some_and(|widget| widget.borrow_mut().window_focus(focused));
        self.activate(focused) || changed || closed
    }
    fn next_frame(&self) -> Option<std::time::Instant> {
        let widget = self
            .focused()
            .and_then(|id| self.root.find(id))
            .and_then(|node| node.widget.as_ref())
            .and_then(|widget| widget.borrow().next_frame());
        let hover = self
            .hovered_widget
            .filter(|id| Some(*id) != self.focused())
            .and_then(|id| self.root.find(id))
            .and_then(|node| node.widget.as_ref())
            .and_then(|widget| widget.borrow().next_frame());
        self.next_blink()
            .into_iter()
            .chain(widget)
            .chain(hover)
            .min()
    }
    fn pointer(&mut self, event: PointerEvent) -> bool {
        self.pointer_with_modifiers(event, Modifiers::default())
    }
    fn pointer_with_modifiers(&mut self, event: PointerEvent, modifiers: Modifiers) -> bool {
        match event {
            PointerEvent::Move(x, y) => self.pointer_position = Some((x, y)),
            PointerEvent::Leave | PointerEvent::Cancel => self.pointer_position = None,
            _ => {}
        }
        if self.popup.is_some() {
            return self.popup_pointer(event);
        }
        if self.drag_scrollbar(event) {
            return true;
        }
        let focus = self.focus_pointer(event);
        if matches!(event, PointerEvent::Press)
            && let Some(point) = self.pointer_position
            && let Some(node) = self.root.control_at(point)
            && node.as_select().is_some()
            && node.bounds.contains(point)
        {
            let id = node.id();
            return self.open_popup(id) || focus;
        }
        let hovered = self
            .pointer_position
            .and_then(|point| self.root.control_at(point))
            .filter(|node| node.widget.is_some())
            .map(Element::id);
        let previous = std::mem::replace(&mut self.hovered_widget, hovered);
        let focused = self.focused();
        let mut hover_changed = false;
        if previous != hovered
            && previous != focused
            && let Some(widget) = previous
                .and_then(|id| self.root.find(id))
                .and_then(|node| node.widget.as_ref())
        {
            hover_changed |= widget.borrow_mut().pointer(PointerEvent::Leave);
        }
        if hovered != focused
            && let Some(node) = hovered.and_then(|id| self.root.find(id))
            && let (Some((x, y)), Some(widget)) = (self.pointer_position, &node.widget)
        {
            hover_changed |= widget.borrow_mut().pointer_with_modifiers(
                PointerEvent::Move(x - node.bounds.x, y - node.bounds.y),
                modifiers,
            );
        }
        let changed = self
            .focused()
            .and_then(|id| self.root.find(id))
            .and_then(|node| {
                let widget = node.widget.as_ref()?;
                let mut widget = widget.borrow_mut();
                if let Some((x, y)) = self.pointer_position {
                    widget.pointer_with_modifiers(
                        PointerEvent::Move(x - node.bounds.x, y - node.bounds.y),
                        modifiers,
                    );
                }
                Some(if matches!(event, PointerEvent::Move(..)) {
                    true
                } else {
                    widget.pointer_with_modifiers(event, modifiers)
                })
            })
            .unwrap_or(false);
        self.root.dispatch(event) || focus || changed || hover_changed
    }
}

impl Ui {
    fn place(&mut self) -> Result<(), WindowError> {
        let (width, height) = self.viewport;
        if let Some(request) = &self.request {
            self.root.connect(request)
        }
        self.root.sync_fields(&mut self.fonts);
        self.root.layout_tree((width, height), &mut self.fonts)?;
        self.root.visit_widgets(&mut |widget, bounds| {
            if let Some(wake) = &self.widget_wake {
                widget.on_wake_ready(wake.clone());
            }
            widget.layout((bounds.width, bounds.height))
        })?;
        self.forget_removed_focus();
        if let Some((x, y)) = self.pointer_position
            && self.popup.is_none()
        {
            self.root.dispatch(PointerEvent::Move(x, y));
        }
        Ok(())
    }
}
