use super::{
    Content, Distribution, Element, Length, Overflow, Placement, Rect, WindowError, Wrap,
    label::Label,
};
use fused_renderer::Typesetter;
use std::{cell::RefCell, rc::Rc};
use taffy::{prelude::*, style::Overflow as TaffyOverflow};

/// What a leaf measures itself with. Labels shape text; fixed leaves
/// (inputs, custom paints) report their natural size.
enum Leaf {
    Label(Rc<RefCell<Label>>),
    Fixed(f32, f32),
    /// Natural size of an image, which scales with one ratio.
    Image(f32, f32),
}
type Tree = TaffyTree<Leaf>;

fn dimension(value: Length) -> Dimension {
    match value {
        Length::Auto => auto(),
        Length::Px(n) => length(n.max(0.)),
        Length::Percent(n) => percent(n.max(0.) / 100.),
    }
}

/// Margin accepts auto, percentages, and negative lengths.
fn margin_side(value: Length) -> LengthPercentageAuto {
    match value {
        Length::Auto => auto(),
        Length::Px(n) => length(n),
        Length::Percent(n) => percent(n / 100.),
    }
}

fn size_side(value: Length) -> LengthPercentageAuto {
    match value {
        Length::Auto => auto(),
        Length::Px(n) => length(n.max(0.)),
        Length::Percent(n) => percent(n.max(0.) / 100.),
    }
}

fn min_side(value: Length) -> LengthPercentageAuto {
    match value {
        Length::Auto => length(0.),
        other => size_side(other),
    }
}

fn align_items(value: Option<Placement>, fallback: AlignItems) -> AlignItems {
    match value {
        Some(Placement::Start) => AlignItems::FLEX_START,
        Some(Placement::Center) => AlignItems::CENTER,
        Some(Placement::End) => AlignItems::FLEX_END,
        Some(Placement::Stretch) => AlignItems::STRETCH,
        None => fallback,
    }
}

fn align_self(value: Placement) -> AlignSelf {
    match value {
        Placement::Start => AlignSelf::FLEX_START,
        Placement::Center => AlignSelf::CENTER,
        Placement::End => AlignSelf::FLEX_END,
        Placement::Stretch => AlignSelf::STRETCH,
    }
}

fn distribution(value: Distribution) -> AlignContent {
    match value {
        Distribution::Start => AlignContent::FLEX_START,
        Distribution::Center => AlignContent::CENTER,
        Distribution::End => AlignContent::FLEX_END,
        Distribution::Stretch => AlignContent::STRETCH,
        Distribution::SpaceBetween => AlignContent::SPACE_BETWEEN,
        Distribution::SpaceAround => AlignContent::SPACE_AROUND,
        Distribution::SpaceEvenly => AlignContent::SPACE_EVENLY,
    }
}

fn justify_content(value: Option<Distribution>, fallback: JustifyContent) -> JustifyContent {
    value.map_or(fallback, distribution)
}

fn align_content(value: Option<Distribution>) -> AlignContent {
    value.map_or(AlignContent::NORMAL, distribution)
}

fn measure(
    label: &mut Label,
    fonts: &mut Typesetter,
    known: Size<Option<f32>>,
    space: Size<AvailableSpace>,
) -> Size<f32> {
    let limit = known.width.or(match space.width {
        AvailableSpace::Definite(w) => Some(w),
        AvailableSpace::MinContent => Some(1.),
        AvailableSpace::MaxContent => None,
    });
    let (w, h) = label.measure(fonts, limit);
    Size {
        width: known.width.unwrap_or(w),
        height: known.height.unwrap_or(h),
    }
}

fn measure_image(
    (width, height): (f32, f32),
    known: Size<Option<f32>>,
    space: Size<AvailableSpace>,
) -> Size<f32> {
    let ratio = height / width;
    let w = known
        .width
        .unwrap_or_else(|| match (known.height, space.width) {
            (Some(h), _) => h / ratio,
            (None, AvailableSpace::Definite(limit)) => width.min(limit),
            _ => width,
        });
    Size {
        width: w,
        height: known.height.unwrap_or(w * ratio),
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

impl Element {
    pub(super) fn needs_measure(&self) -> bool {
        self.needs_layout_with_clip(false)
    }

    fn needs_layout_with_clip(&self, clipped: bool) -> bool {
        if self.hidden() {
            return false;
        }
        if self
            .dimension_binding
            .as_ref()
            .is_some_and(|binding| binding.dirty())
        {
            return true;
        }
        if self
            .inset_binding
            .as_ref()
            .is_some_and(|binding| binding.dirty())
            && self.overlay_delta(clipped).is_none()
        {
            return true;
        }
        match &self.content {
            Content::Label { label, .. } => {
                let label = label.borrow();
                label.line_count().is_none() && (!self.fixed_box() || !label.has_allocation())
            }
            Content::Select(select) => select.stale(),
            _ => {
                let clipped = self.clips_overlay_children(clipped);
                self.children()
                    .iter()
                    .any(|child| child.needs_layout_with_clip(clipped))
            }
        }
    }

    fn fixed_box(&self) -> bool {
        let [width, height] = self
            .dimension_binding
            .as_ref()
            .map_or([None; 2], |binding| binding.value());
        matches!(width.unwrap_or(self.width), Length::Px(_))
            && matches!(height.unwrap_or(self.height), Length::Px(_))
            && (self.positioned.is_some_and(|(absolute, _)| absolute)
                || (self.shrink.unwrap_or(0.) == 0. && self.basis.is_none()))
    }

    fn clips_overlay_children(&self, inherited: bool) -> bool {
        match (self.scroll.x, self.scroll.y) {
            (Overflow::Clip, Overflow::Clip) => true,
            (Overflow::Auto | Overflow::Scroll, _) | (_, Overflow::Auto | Overflow::Scroll) => {
                false
            }
            _ => inherited,
        }
    }

    /// Absolute, fixed-size decorations can move without affecting flow or the
    /// scroll extent. A clip ancestor and explicit pixel insets bound this case.
    fn overlay_delta(&self, clipped: bool) -> Option<(f32, f32)> {
        if !clipped
            || !self.fixed_box()
            || !self.positioned.is_some_and(|(absolute, _)| absolute)
            || self.button.is_some()
            || self.widget.is_some()
            || !self.children().is_empty()
            || !matches!(self.content, Content::Label { .. } | Content::Flex { .. })
        {
            return None;
        }
        let binding = self
            .inset_binding
            .as_ref()
            .filter(|binding| binding.dirty())?;
        let [
            Length::Px(old_y),
            Length::Auto,
            Length::Auto,
            Length::Px(old_x),
        ] = binding.applied()?
        else {
            return None;
        };
        let [Length::Px(y), Length::Auto, Length::Auto, Length::Px(x)] = binding.value() else {
            return None;
        };
        let (dx, dy) = (x - old_x, y - old_y);
        (dx.is_finite() && dy.is_finite()).then_some((dx, dy))
    }

    pub(super) fn refresh_text_and_overlays(&mut self, fonts: &mut Typesetter, clipped: bool) {
        if self.hidden() {
            return;
        }
        if let Some((dx, dy)) = self.overlay_delta(clipped) {
            self.bounds.x += dx;
            self.bounds.y += dy;
            if let Some(binding) = &self.inset_binding {
                binding.consume();
            }
        }
        let fixed = self.fixed_box();
        let clipped = self.clips_overlay_children(clipped);
        match &mut self.content {
            Content::Label { label, .. } if fixed => label.borrow_mut().refresh_text(fonts),
            Content::Flex { children, .. } => {
                for child in children {
                    child.refresh_text_and_overlays(fonts, clipped);
                }
            }
            _ => {}
        }
    }

    /// A viewport-sized parent gives percentages a definite containing block
    /// and keeps intrinsic layout on the same tree as nested flex containers.
    pub(super) fn layout_tree(
        &mut self,
        viewport: (f32, f32),
        fonts: &mut Typesetter,
    ) -> Result<(), WindowError> {
        let mut tree = Tree::new();
        tree.disable_rounding();
        let root = self.insert(&mut tree, false)?;
        let wrapper = tree.new_with_children(
            Style {
                size: Size {
                    width: length(viewport.0),
                    height: length(viewport.1),
                },
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::CENTER,
                justify_content: JustifyContent::CENTER,
                ..Default::default()
            },
            &[root],
        )?;
        tree.compute_layout_with_measure(
            wrapper,
            Size::MAX_CONTENT,
            |input, _, context, style| {
                // taffy 0.17 hands leaf sizing entirely to this callback;
                // compute_leaf_layout applies style sizes, padding and
                // aspect-ratio around the measured content size.
                taffy::compute_leaf_layout(
                    input,
                    style,
                    |_, _| 0.,
                    |known, space| {
                        context.map_or(Size::ZERO, |leaf| match leaf {
                            Leaf::Label(label) => {
                                measure(&mut label.borrow_mut(), fonts, known, space)
                            }
                            Leaf::Image(width, height) => {
                                measure_image((*width, *height), known, space)
                            }
                            Leaf::Fixed(width, height) => Size {
                                width: known.width.unwrap_or(*width),
                                height: known.height.unwrap_or(*height),
                            },
                        })
                    },
                )
            },
        )?;
        self.apply_layout(&tree, root, (0., 0.), fonts)?;
        Ok(())
    }

    fn insert(
        &self,
        tree: &mut Tree,
        parent_row: bool,
    ) -> Result<taffy::NodeId, taffy::TaffyError> {
        let margin = self.margin;
        let (absolute, inset) = self.positioned.unwrap_or((false, [Length::Auto; 4]));
        let [top, right, bottom, left] = self
            .inset_binding
            .as_ref()
            .map_or(inset, |binding| binding.consume());
        let border = self.border_widths();
        let [width, height] = self
            .dimension_binding
            .as_ref()
            .map_or([None; 2], |binding| binding.consume());
        let (resolved_width, resolved_height) =
            (width.unwrap_or(self.width), height.unwrap_or(self.height));
        let mut style = Style {
            position: if absolute {
                taffy::style::Position::Absolute
            } else {
                taffy::style::Position::Relative
            },
            inset: taffy::geometry::Rect {
                top: margin_side(top),
                right: margin_side(right),
                bottom: margin_side(bottom),
                left: margin_side(left),
            },
            size: Size {
                width: dimension(resolved_width),
                height: dimension(resolved_height),
            },
            min_size: Size {
                width: min_side(self.min_size.0),
                height: min_side(self.min_size.1),
            },
            max_size: Size {
                width: size_side(self.max_size.0),
                height: size_side(self.max_size.1),
            },
            margin: taffy::geometry::Rect {
                left: margin_side(margin[3]),
                right: margin_side(margin[1]),
                top: margin_side(margin[0]),
                bottom: margin_side(margin[2]),
            },
            border: taffy::geometry::Rect {
                left: length(border[3]),
                right: length(border[1]),
                top: length(border[0]),
                bottom: length(border[2]),
            },
            flex_shrink: self
                .shrink
                .unwrap_or(if parent_row && resolved_width == Length::Auto {
                    1.
                } else {
                    0.
                }),
            flex_grow: self.grow,
            aspect_ratio: self.aspect,
            ..Default::default()
        };
        if let Some(basis) = self.basis {
            style.flex_basis = dimension(basis);
        }
        if let Some(align) = self.align_self {
            style.align_self = Some(align_self(align));
        }
        if resolved_width == Length::Auto && self.max_size.0 == Length::Auto {
            style.max_size.width = percent(1_f32)
        }
        if resolved_height == Length::Auto && self.max_size.1 == Length::Auto && self.scroll.clips()
        {
            style.max_size.height = percent(1_f32)
        }
        if self.hidden() {
            style.display = Display::None
        }
        if self.scroll.clips() {
            let clip =
                matches!(self.scroll.x, Overflow::Clip) || matches!(self.scroll.y, Overflow::Clip);
            let mode = if clip {
                TaffyOverflow::Clip
            } else {
                TaffyOverflow::Hidden
            };
            style.overflow.x = mode;
            style.overflow.y = mode;
        }
        match &self.content {
            Content::Label { label, .. } => {
                tree.new_leaf_with_context(style, Leaf::Label(label.clone()))
            }
            Content::Input(field) => {
                let (width, height) = field.natural();
                if resolved_width == Length::Auto {
                    style.size.width = length(width)
                }
                if resolved_height == Length::Auto {
                    style.size.height = length(height)
                }
                tree.new_leaf_with_context(style, Leaf::Fixed(width, height))
            }
            Content::Image(picture) => {
                let (width, height) = picture.size;
                // A height limit also limits the width of a scaled image.
                if let (Length::Auto, Length::Auto, Length::Px(limit)) =
                    (resolved_width, resolved_height, self.max_size.1)
                {
                    let limit = limit.max(0.) * width / height;
                    match self.max_size.0 {
                        Length::Auto => style.max_size.width = length(limit),
                        Length::Px(own) => style.max_size.width = length(own.max(0.).min(limit)),
                        Length::Percent(_) => {}
                    }
                }
                tree.new_leaf_with_context(style, Leaf::Image(width, height))
            }
            Content::Check(_) | Content::Slider(_) | Content::Select(_) => {
                let (width, height) = match &self.content {
                    Content::Slider(_) => super::slider::NATURAL,
                    Content::Select(select) => select.natural(),
                    _ => super::control::NATURAL,
                };
                if resolved_width == Length::Auto {
                    style.size.width = length(width)
                }
                if resolved_height == Length::Auto {
                    style.size.height = length(height)
                }
                tree.new_leaf_with_context(style, Leaf::Fixed(width, height))
            }
            Content::Custom(_) => tree
                .new_leaf_with_context(style, Leaf::Fixed(self.bounds.width, self.bounds.height)),
            Content::Flex {
                children,
                gap,
                row,
                padding,
                align_items: align,
                justify_content: justify,
                align_content: content_align,
                wrap,
            } => {
                style.flex_direction = if *row {
                    FlexDirection::Row
                } else {
                    FlexDirection::Column
                };
                style.flex_wrap = match wrap {
                    Wrap::NoWrap => FlexWrap::NoWrap,
                    Wrap::Wrap => FlexWrap::Wrap,
                    Wrap::WrapReverse => FlexWrap::WrapReverse,
                };
                let (main, cross) = if *row {
                    (self.scroll.x, self.scroll.y)
                } else {
                    (self.scroll.y, self.scroll.x)
                };
                style.align_items = align_items(
                    *align,
                    if cross == Overflow::Visible {
                        AlignItems::CENTER
                    } else {
                        AlignItems::FLEX_START
                    },
                );
                style.justify_content = justify_content(
                    *justify,
                    if main == Overflow::Visible {
                        JustifyContent::CENTER
                    } else {
                        JustifyContent::FLEX_START
                    },
                );
                style.align_content = align_content(*content_align);
                style.gap = Size {
                    width: length(gap.0),
                    height: length(gap.1),
                };
                // padding is top, right, bottom, left.
                style.padding = taffy::geometry::Rect {
                    left: length(padding[3]),
                    right: length(padding[1]),
                    top: length(padding[0]),
                    bottom: length(padding[2]),
                };
                let mut boxes = Vec::with_capacity(children.len());
                self.boxes(&mut boxes);
                let ids = boxes
                    .into_iter()
                    .map(|child| child.insert(tree, *row))
                    .collect::<Result<Vec<_>, _>>()?;
                tree.new_with_children(style, &ids)
            }
        }
    }

    /// Elements that this container lays out: its children, with the children
    /// of a group without a box in place of the group.
    fn boxes<'a>(&'a self, out: &mut Vec<&'a Element>) {
        for child in self.children() {
            if !child.contents {
                out.push(child)
            } else if !child.hidden() {
                child.boxes(out)
            }
        }
    }

    /// Place children in the order of `boxes`.
    fn place_children(
        children: &mut [Element],
        ids: &mut impl Iterator<Item = taffy::NodeId>,
        tree: &Tree,
        origin: (f32, f32),
        fonts: &mut Typesetter,
    ) -> Result<(), taffy::TaffyError> {
        for child in children {
            if !child.contents {
                let id = ids.next().expect("one layout node for each box");
                child.apply_layout(tree, id, origin, fonts)?;
                continue;
            }
            child.bounds = Rect {
                x: origin.0,
                y: origin.1,
                ..Default::default()
            };
            if child.hidden() {
                continue;
            }
            if let Some(mount) = child.mount.take() {
                child.cleanup = Some(mount())
            }
            if let Content::Flex { children, .. } = &mut child.content {
                Self::place_children(children, ids, tree, origin, fonts)?;
                // Report the area that the children cover.
                child.bounds = children
                    .iter()
                    .filter(|child| !child.hidden())
                    .map(|child| child.bounds)
                    .reduce(union)
                    .unwrap_or(child.bounds);
            }
        }
        Ok(())
    }

    fn apply_layout(
        &mut self,
        tree: &Tree,
        id: taffy::NodeId,
        origin: (f32, f32),
        fonts: &mut Typesetter,
    ) -> Result<(), taffy::TaffyError> {
        let layout = tree.layout(id)?;
        self.bounds = Rect {
            x: origin.0 + layout.location.x,
            y: origin.1 + layout.location.y,
            width: layout.size.width,
            height: layout.size.height,
        };
        if self.hidden() {
            return Ok(());
        }
        if let Some(mount) = self.mount.take() {
            self.cleanup = Some(mount())
        }
        let border = self.border_widths();
        match &mut self.content {
            Content::Label { label, .. } => {
                let width = layout.size.width - border[1] - border[3];
                label.borrow_mut().set_allocation(fonts, width);
            }
            Content::Input(_) => self.wrap_field(fonts),
            Content::Flex {
                children, padding, ..
            } => {
                let mut extent = (0_f32, 0_f32);
                let ids = tree.children(id)?;
                for child in &ids {
                    if tree.style(*child)?.display == Display::None {
                        continue;
                    }
                    let l = tree.layout(*child)?;
                    extent.0 = extent
                        .0
                        .max(l.location.x + l.size.width + padding[1] + border[1]);
                    extent.1 = extent
                        .1
                        .max(l.location.y + l.size.height + padding[2] + border[2]);
                }
                self.scroll.resize(self.bounds, extent);
                let origin = (
                    self.bounds.x - self.scroll.offset.0,
                    self.bounds.y - self.scroll.offset.1,
                );
                Self::place_children(children, &mut ids.into_iter(), tree, origin, fonts)?
            }
            _ => {}
        }
        Ok(())
    }
}
