//! Colors and gradients.
use super::{px_value, split};
use fused_style::{Gradient, GradientShape, Paint};
use lightningcss::{traits::Parse, values::color::CssColor};

/// A color packed as 0xTTRRGGBB, where TT is the transparency.
pub fn color(s: &str) -> Option<u32> {
    let CssColor::RGBA(c) = CssColor::parse_string(s).ok()?.to_rgb().ok()? else {
        return None;
    };
    Some(u32::from_be_bytes([255 - c.alpha, c.red, c.green, c.blue]))
}

pub fn paint(v: &str) -> Option<Paint> {
    // This is also how a transparent background is printed.
    if v == "none" {
        return Some(Paint::Color(0xff000000));
    }
    if let Some(color) = color(v) {
        return Some(Paint::Color(color));
    }
    let (kind, arguments) = v.strip_suffix(')')?.split_once('(')?;
    let mut arguments: Vec<&str> = split(arguments, ',').collect();
    let first = *arguments.first()?;
    let shape = match kind {
        "linear-gradient" => direction(first).map(GradientShape::Linear),
        "radial-gradient" => radial(first),
        _ => return None,
    };
    if shape.is_some() {
        arguments.remove(0);
    }
    Some(Paint::Gradient(Gradient {
        shape: shape.unwrap_or(match kind {
            "linear-gradient" => GradientShape::Linear(180.),
            _ => GradientShape::Radial {
                at: (0.5, 0.5),
                circle: false,
            },
        }),
        stops: stops(&arguments)?,
    }))
}

fn direction(v: &str) -> Option<f32> {
    if let Some(degrees) = v.strip_suffix("deg") {
        return degrees.parse::<f32>().ok().filter(|d| d.is_finite());
    }
    Some(match v {
        "to top" => 0.,
        "to right" => 90.,
        "to bottom" => 180.,
        "to left" => 270.,
        _ => return None,
    })
}

/// `[circle | ellipse] [<radius>] [at <x> <y>]`.
fn radial(v: &str) -> Option<GradientShape> {
    let (size, place) = match v.split_once("at ") {
        Some((size, place)) => (size.trim(), place),
        None => (v, "center"),
    };
    let at = position(place)?;
    let mut circle = false;
    let mut radius = None;
    for token in size.split_whitespace() {
        match token {
            "circle" => circle = true,
            "ellipse" | "farthest-corner" => {}
            _ => radius = Some(px_value(token)?),
        }
    }
    Some(match radius {
        Some(radius) => GradientShape::Circle { at, radius },
        None => GradientShape::Radial { at, circle },
    })
}

/// Parts of the width and of the height.
fn position(v: &str) -> Option<(f32, f32)> {
    let part = |token: &str| match token {
        "left" | "top" | "0" => Some(0.),
        "center" => Some(0.5),
        "right" | "bottom" => Some(1.),
        _ => Some(token.strip_suffix('%')?.parse::<f32>().ok()? / 100.),
    };
    let tokens: Vec<&str> = v.split_whitespace().collect();
    match tokens[..] {
        ["top" | "bottom"] => Some((0.5, part(tokens[0])?)),
        [x] => Some((part(x)?, 0.5)),
        [y @ ("top" | "bottom"), x] => Some((part(x)?, part(y)?)),
        [x, y] => Some((part(x)?, part(y)?)),
        _ => None,
    }
}

/// Colors with their places. Those without one lie evenly between others.
fn stops(items: &[&str]) -> Option<Vec<(f32, u32)>> {
    let mut places = Vec::new();
    for item in items {
        let mut parts = split(item, ' ');
        let color = color(parts.next()?)?;
        let mut any = false;
        // Two places make a band of one color.
        for place in parts {
            let place = match place {
                "0" => 0.,
                _ => place.strip_suffix('%')?.parse::<f32>().ok()? / 100.,
            };
            places.push((Some(place), color));
            any = true;
        }
        if !any {
            places.push((None, color));
        }
    }
    if places.len() < 2 {
        return None;
    }
    let last = places.len() - 1;
    places[0].0.get_or_insert(0.);
    places[last].0.get_or_insert(1.);
    let mut out: Vec<(f32, u32)> = Vec::new();
    for i in 0..places.len() {
        let place = places[i].0.unwrap_or_else(|| {
            // Both ends have a place by now.
            let ahead = (i..).find(|i| places[*i].0.is_some()).unwrap_or(last);
            let end = places[ahead].0.unwrap_or(1.);
            let start = out[i - 1].0;
            start + (end - start) / (ahead - i + 1) as f32
        });
        // A place never lies before the previous one.
        let place = out.last().map_or(place, |previous| previous.0.max(place));
        out.push((place, places[i].1));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(v: &str) -> Gradient {
        match paint(v) {
            Some(Paint::Gradient(gradient)) => gradient,
            other => panic!("{v} gave {other:?}"),
        }
    }

    #[test]
    fn colors_keep_their_transparency() {
        assert_eq!(color("#123456"), Some(0x123456));
        assert_eq!(color("rgba(255, 0, 0, 0.5)"), Some(0x7fff0000));
        assert_eq!(color("transparent"), Some(0xff000000));
        assert_eq!(paint("none"), Some(Paint::Color(0xff000000)));
    }

    #[test]
    fn stops_without_a_place_spread_out() {
        let g = gradient("linear-gradient(red, lime, blue 60%, black)");
        assert_eq!(g.shape, GradientShape::Linear(180.));
        let places: Vec<f32> = g.stops.iter().map(|stop| stop.0).collect();
        assert_eq!(places, [0., 0.3, 0.6, 1.]);
        assert_eq!(
            gradient("linear-gradient(90deg, red 20%, blue 10%)").stops,
            [(0.2, 0xff0000), (0.2, 0x0000ff)]
        );
    }

    #[test]
    fn circles_have_a_place_and_a_radius() {
        let shape = |v| gradient(v).shape;
        let at = (0.25, 0.5);
        assert_eq!(
            shape("radial-gradient(circle at 25% 50%, red, blue)"),
            GradientShape::Radial { at, circle: true }
        );
        assert_eq!(
            shape("radial-gradient(40px at 25%, red, blue)"),
            GradientShape::Circle { at, radius: 40. }
        );
        assert_eq!(paint("conic-gradient(red, blue)"), None);
        assert_eq!(paint("linear-gradient(red)"), None);
    }
}
