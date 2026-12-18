use fused_renderer::Rect;
use taffy::prelude::*;

/// Lay out fixed-size children in a centered flex column, in logical pixels.
pub fn centered_column<const N: usize>(
    viewport: (f32, f32),
    sizes: [(f32, f32); N],
    gap: f32,
) -> Result<[Rect; N], taffy::TaffyError> {
    let mut result = [Rect::default(); N];
    layout_flex(viewport, &sizes, gap, false, &mut result)?;
    Ok(result)
}

pub(crate) fn layout_flex(
    viewport: (f32, f32),
    sizes: &[(f32, f32)],
    gap: f32,
    row: bool,
    result: &mut [Rect],
) -> Result<(), taffy::TaffyError> {
    let mut tree = TaffyTree::<()>::with_capacity(sizes.len() + 1);
    tree.disable_rounding();
    let mut children = Vec::with_capacity(sizes.len());
    for &(w, h) in sizes {
        children.push(tree.new_leaf(Style {
            size: Size {
                width: length(w),
                height: length(h),
            },
            flex_shrink: 0.,
            ..Default::default()
        })?);
    }
    let root = tree.new_with_children(
        Style {
            display: Display::Flex,
            flex_direction: if row {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            },
            align_items: Some(AlignItems::Center),
            justify_content: Some(JustifyContent::Center),
            gap: Size {
                width: length(gap),
                height: length(gap),
            },
            size: Size {
                width: length(viewport.0),
                height: length(viewport.1),
            },
            ..Default::default()
        },
        &children,
    )?;
    tree.compute_layout(root, Size::MAX_CONTENT)?;
    for (rect, id) in result.iter_mut().zip(children) {
        let l = tree.layout(id)?;
        *rect = Rect {
            x: l.location.x,
            y: l.location.y,
            width: l.size.width,
            height: l.size.height,
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resize_preserves_gap_and_alignment() {
        for size in [(400., 300.), (801., 501.)] {
            let [a, b] = centered_column(size, [(130., 20.), (80., 40.)], 10.).unwrap();
            assert_eq!(a.y, (size.1 - 70.) / 2.);
            assert_eq!(b.y, a.y + 30.);
            assert_eq!(b.x, (size.0 - 80.) / 2.);
        }
    }
}
