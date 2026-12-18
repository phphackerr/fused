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

impl Element {
    pub(super) fn needs_measure(&self) -> bool {
        match &self.content {
            Content::Label { label, .. } => label.borrow().line_count().is_none(),
            _ => self.children().iter().any(Self::needs_measure),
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
        let border = self.border_widths();
        let mut style = Style {
            size: Size {
                width: dimension(self.width),
                height: dimension(self.height),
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
                .unwrap_or(if parent_row && self.width == Length::Auto {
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
        if self.width == Length::Auto && self.max_size.0 == Length::Auto {
            style.max_size.width = percent(1_f32)
        }
        if self.height == Length::Auto && self.max_size.1 == Length::Auto && self.scroll.clips() {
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
                if self.width == Length::Auto {
                    style.size.width = length(width)
                }
                if self.height == Length::Auto {
                    style.size.height = length(height)
                }
                tree.new_leaf_with_context(style, Leaf::Fixed(width, height))
            }
            Content::Image(picture) => {
                let (width, height) = picture.size;
                // A height limit also limits the width of a scaled image.
                if let (Length::Auto, Length::Auto, Length::Px(limit)) =
                    (self.width, self.height, self.max_size.1)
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
            Content::Check(_) => {
                let (width, height) = super::control::NATURAL;
                if self.width == Length::Auto {
                    style.size.width = length(width)
                }
                if self.height == Length::Auto {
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
                let ids = children
                    .iter()
                    .map(|child| child.insert(tree, *row))
                    .collect::<Result<Vec<_>, _>>()?;
                tree.new_with_children(style, &ids)
            }
        }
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
                label.borrow_mut().measure(fonts, Some(width));
            }
            Content::Input(field) => field.follow(self.bounds.width),
            Content::Flex {
                children, padding, ..
            } => {
                let mut extent = (0_f32, 0_f32);
                let ids = tree.children(id)?;
                for (child, node) in ids.iter().zip(children.iter()) {
                    if node.hidden() {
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
                for (child, id) in children.iter_mut().zip(ids) {
                    child.apply_layout(tree, id, origin, fonts)?
                }
            }
            _ => {}
        }
        Ok(())
    }
}
