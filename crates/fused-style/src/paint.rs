//! Colors, gradients and the shape of corners.

/// Colors are packed as 0xTTRRGGBB. TT is the transparency, so 0xRRGGBB is an
/// opaque color and 0xff000000 is invisible.
pub fn with_opacity(color: u32, opacity: f32) -> u32 {
    let solid = (255 - (color >> 24)) as f32 * opacity.clamp(0., 1.);
    (255 - solid.round() as u32) << 24 | color & 0xffffff
}

/// A color between two others. `part` goes from 0 to 1.
pub fn mix(from: u32, to: u32, part: f32) -> u32 {
    if part <= 0. || part.is_nan() {
        return from;
    }
    if part >= 1. {
        return to;
    }
    let ([a, r, g, b], [c, s, h, d]) = (from.to_be_bytes(), to.to_be_bytes());
    let (before, after) = (f32::from(255 - a) * (1. - part), f32::from(255 - c) * part);
    let solid = before + after;
    if solid <= 0. {
        return to;
    }
    // An invisible color must not tint the other one.
    let channel =
        |x: u8, y: u8| ((f32::from(x) * before + f32::from(y) * after) / solid).round() as u8;
    u32::from_be_bytes([
        255 - solid.round() as u8,
        channel(r, s),
        channel(g, h),
        channel(b, d),
    ])
}

/// How the corners of a box are cut off. Sizes are in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    /// Radius of a quarter of a circle.
    Round(f32),
    /// `corner-shape: bevel`: a straight cut that takes this much of each side.
    Cut(f32),
}

impl Corner {
    pub fn size(self) -> f32 {
        let (Self::Round(size) | Self::Cut(size)) = self;
        size
    }

    /// The corner of a box that is smaller by `distance` on every side, or
    /// larger if it is negative.
    pub fn inset(self, distance: f32) -> Self {
        match self {
            Self::Round(size) => Self::Round((size - distance).max(0.)),
            // The slanted side moves by the same distance as the others.
            Self::Cut(size) => {
                Self::Cut((size - distance * (2. - std::f32::consts::SQRT_2)).max(0.))
            }
        }
    }
}

/// Where the colors of a gradient lie in a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientShape {
    /// Direction in degrees: 0 goes up and 90 to the right.
    Linear(f32),
    /// From a point to the farthest corner. The point is a part of the width
    /// and of the height, from 0 to 1. Without `circle` it is an ellipse with
    /// the proportions of the box.
    Radial { at: (f32, f32), circle: bool },
    /// A circle with a radius in logical pixels.
    Circle { at: (f32, f32), radius: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub shape: GradientShape,
    /// Places from 0 to 1 with their colors, in this order.
    pub stops: Vec<(f32, u32)>,
}

/// What fills an area.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Color(u32),
    Gradient(Gradient),
}

impl From<u32> for Paint {
    fn from(color: u32) -> Self {
        Self::Color(color)
    }
}

impl From<Gradient> for Paint {
    fn from(gradient: Gradient) -> Self {
        Self::Gradient(gradient)
    }
}

impl Paint {
    fn recolored(&self, edit: impl Fn(u32) -> u32) -> Self {
        match self {
            Self::Color(color) => Self::Color(edit(*color)),
            Self::Gradient(gradient) => Self::Gradient(Gradient {
                shape: gradient.shape,
                stops: gradient
                    .stops
                    .iter()
                    .map(|(at, c)| (*at, edit(*c)))
                    .collect(),
            }),
        }
    }

    /// Paint between two others. Gradients of different kinds do not blend:
    /// the second one takes over at once.
    pub fn mix(&self, to: &Self, part: f32) -> Self {
        match (self, to) {
            (Self::Color(from), Self::Color(to)) => Self::Color(mix(*from, *to, part)),
            (Self::Color(from), to) => to.recolored(|color| mix(*from, color, part)),
            (from, Self::Color(to)) => from.recolored(|color| mix(color, *to, part)),
            (Self::Gradient(from), Self::Gradient(to))
                if from.shape == to.shape && from.stops.len() == to.stops.len() =>
            {
                let stops = from.stops.iter().zip(&to.stops);
                Self::Gradient(Gradient {
                    shape: to.shape,
                    stops: stops
                        .map(|(a, b)| (a.0 + (b.0 - a.0) * part, mix(a.1, b.1, part)))
                        .collect(),
                })
            }
            _ => to.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency_is_the_first_byte() {
        assert_eq!(with_opacity(0x123456, 1.), 0x123456);
        assert_eq!(with_opacity(0x123456, 0.), 0xff123456);
        assert_eq!(with_opacity(with_opacity(0x123456, 0.5), 0.5), 0xbf123456);
    }

    #[test]
    fn colors_mix_by_their_visible_parts() {
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(0x000000, 0xffffff, 1.), 0xffffff);
        assert_eq!(mix(0xff00ff00, 0xff0000, 0.5), 0x7fff0000);
        let red = Paint::Color(0xff0000);
        let gradient = Paint::Gradient(Gradient {
            shape: GradientShape::Linear(180.),
            stops: vec![(0., 0x0000ff), (1., 0xff0000)],
        });
        let Paint::Gradient(half) = red.mix(&gradient, 0.5) else {
            panic!("a gradient")
        };
        assert_eq!(half.stops, [(0., 0x800080), (1., 0xff0000)]);
        assert_eq!(gradient.mix(&red, 1.).mix(&red, 1.), {
            let Paint::Gradient(mut g) = gradient.clone() else {
                unreachable!()
            };
            g.stops.iter_mut().for_each(|stop| stop.1 = 0xff0000);
            Paint::Gradient(g)
        });
    }

    #[test]
    fn a_cut_keeps_its_width_when_inset() {
        assert_eq!(Corner::Round(8.).inset(10.), Corner::Round(0.));
        let Corner::Cut(size) = Corner::Cut(12.).inset(1.) else {
            panic!("still a cut")
        };
        assert!((size - 11.414).abs() < 0.001);
    }
}
