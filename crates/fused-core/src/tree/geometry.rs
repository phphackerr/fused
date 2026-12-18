use super::{Content, Element, Length, Overflow, Rect, WindowError, label::Label};
use fused_renderer::Typesetter;
use std::{cell::RefCell, rc::Rc};
use taffy::{prelude::*, style::Overflow as TaffyOverflow};

type Tree = TaffyTree<Rc<RefCell<Label>>>;

fn dimension(value: Length) -> Dimension {
    match value {
        Length::Auto => auto(),
        Length::Px(n) => length(n.max(0.)),
        Length::Percent(n) => percent(n.max(0.) / 100.),
    }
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
                align_items: Some(AlignItems::Center),
                justify_content: Some(JustifyContent::Center),
                ..Default::default()
            },
            &[root],
        )?;
        tree.compute_layout_with_measure(
            wrapper,
            Size::MAX_CONTENT,
            |known, space, _, label, _| {
                label.map_or(Size::ZERO, |label| {
                    measure(&mut label.borrow_mut(), fonts, known, space)
                })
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
        let mut style = Style {
            size: Size {
                width: dimension(self.width),
                height: dimension(self.height),
            },
            min_size: Size {
                width: length(0_f32),
                height: length(0_f32),
            },
            flex_shrink: if parent_row && self.width == Length::Auto {
                1.
            } else {
                0.
            },
            ..Default::default()
        };
        if self.width == Length::Auto {
            style.max_size.width = percent(1_f32)
        }
        if self.hidden() {
            style.display = Display::None
        }
        if self.scroll.clips() {
            style.overflow.x = TaffyOverflow::Hidden;
            style.overflow.y = TaffyOverflow::Hidden;
            if self.height == Length::Auto {
                style.max_size.height = percent(1_f32)
            }
        }
        match &self.content {
            Content::Label { label, .. } => tree.new_leaf_with_context(style, label.clone()),
            Content::Input(field) => {
                let (width, height) = field.natural();
                if self.width == Length::Auto {
                    style.size.width = length(width)
                }
                if self.height == Length::Auto {
                    style.size.height = length(height)
                }
                tree.new_leaf(style)
            }
            Content::Custom(_) => tree.new_leaf(style),
            Content::Flex {
                children,
                gap,
                row,
                padding,
            } => {
                style.flex_direction = if *row {
                    FlexDirection::Row
                } else {
                    FlexDirection::Column
                };
                let (main, cross) = if *row {
                    (self.scroll.x, self.scroll.y)
                } else {
                    (self.scroll.y, self.scroll.x)
                };
                style.align_items = Some(if cross == Overflow::Visible {
                    AlignItems::Center
                } else {
                    AlignItems::FlexStart
                });
                style.justify_content = Some(if main == Overflow::Visible {
                    JustifyContent::Center
                } else {
                    JustifyContent::FlexStart
                });
                style.gap = Size {
                    width: length(*gap),
                    height: length(*gap),
                };
                style.padding = length(*padding);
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
        match &mut self.content {
            Content::Label { label, .. } => {
                label.borrow_mut().measure(fonts, Some(layout.size.width));
            }
            Content::Input(field) => field.follow(self.bounds.width),
            Content::Flex {
                children, padding, ..
            } => {
                let mut extent = (0_f32, 0_f32);
                let ids = tree.children(id)?;
                for (&child, node) in ids.iter().zip(children.iter()) {
                    if node.hidden() {
                        continue;
                    }
                    let l = tree.layout(child)?;
                    extent.0 = extent.0.max(l.location.x + l.size.width + *padding);
                    extent.1 = extent.1.max(l.location.y + l.size.height + *padding);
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
