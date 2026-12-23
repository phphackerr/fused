//! `transition`, `animation`, `transform` and `@keyframes`.
use super::{Error, PrinterOptions, Result, signed_px, split};
use lightningcss::{
    properties::Property,
    rules::keyframes::{KeyframeSelector, KeyframesName, KeyframesRule},
};

const LINEAR: [f32; 4] = [0., 0., 1., 1.];
const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.];

/// Seconds and the points of a cubic curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    pub seconds: f32,
    pub easing: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub timing: Transition,
    pub delay: f32,
    /// `None` is `infinite`.
    pub count: Option<f32>,
    pub alternate: bool,
}

/// Place, opacity, distance and scale.
pub type Frame = (f32, f32, (f32, f32), f32);

/// Values of a transform: distance and scale.
type Transform = ((f32, f32), f32);

fn seconds(v: &str) -> Option<f32> {
    let (number, unit) = match v.strip_suffix("ms") {
        Some(number) => (number, 0.001),
        None => (v.strip_suffix('s')?, 1.),
    };
    let value = number.parse::<f32>().ok()? * unit;
    (value.is_finite() && value >= 0.).then_some(value)
}

fn easing(v: &str) -> Option<[f32; 4]> {
    Some(match v {
        "linear" => LINEAR,
        "ease" => EASE,
        "ease-in" => [0.42, 0., 1., 1.],
        "ease-out" => [0., 0., 0.58, 1.],
        "ease-in-out" => [0.42, 0., 0.58, 1.],
        _ => {
            let points = v.strip_prefix("cubic-bezier(")?.strip_suffix(')')?;
            let points = split(points, ',')
                .map(|n| n.parse::<f32>().ok().filter(|n| n.is_finite()))
                .collect::<Option<Vec<_>>>()?;
            let points: [f32; 4] = points.try_into().ok()?;
            ((0.0..=1.).contains(&points[0]) && (0.0..=1.).contains(&points[2]))
                .then_some(points)?
        }
    })
}

/// `none`, or one or several items with the same duration and easing. The
/// names of properties are only checked: everything that can change does.
pub fn transition(v: &str) -> Option<Option<Transition>> {
    if v == "none" {
        return Some(None);
    }
    let mut result = None;
    for item in split(v, ',') {
        let mut time = None;
        let mut curve = EASE;
        for token in split(item, ' ') {
            if let Some(value) = seconds(token) {
                // A second time is a delay.
                if time.replace(value).is_some() {
                    return None;
                }
            } else if let Some(value) = easing(token) {
                curve = value;
            } else if !matches!(
                token,
                "all"
                    | "background"
                    | "background-color"
                    | "border-color"
                    | "color"
                    | "opacity"
                    | "transform"
            ) {
                return None;
            }
        }
        let item = Transition {
            seconds: time?,
            easing: curve,
        };
        if result.is_some_and(|result| result != item) {
            return None;
        }
        result = Some(item);
    }
    Some(result)
}

/// `none`, or one animation.
pub fn animation(v: &str) -> Option<Option<Animation>> {
    if v == "none" {
        return Some(None);
    }
    let mut times = Vec::new();
    let mut curve = EASE;
    let mut count = Some(1.);
    let mut alternate = false;
    let mut name = None;
    for token in split(v, ' ') {
        if let Some(time) = seconds(token) {
            times.push(time);
        } else if let Some(value) = easing(token) {
            curve = value;
        } else if let Ok(value) = token.parse::<f32>() {
            count = Some(value);
        } else {
            match token {
                "infinite" => count = None,
                "alternate" => alternate = true,
                // The first frame already shows during the delay.
                "normal" | "backwards" | "running" => {}
                _ if token.contains(',')
                    || matches!(
                        token,
                        "forwards" | "both" | "reverse" | "alternate-reverse" | "paused"
                    ) =>
                {
                    return None;
                }
                _ => {
                    if name.replace(token.trim_matches('"').to_owned()).is_some() {
                        return None;
                    }
                }
            }
        }
    }
    if times.len() > 2 {
        return None;
    }
    Some(Some(Animation {
        name: name?,
        timing: Transition {
            seconds: *times.first()?,
            easing: curve,
        },
        delay: times.get(1).copied().unwrap_or(0.),
        count,
        alternate,
    }))
}

fn transform(v: &str) -> Option<Transform> {
    let (mut shift, mut scale) = ((0., 0.), 1.);
    if v == "none" {
        return Some((shift, scale));
    }
    for item in split(v, ' ') {
        let (name, arguments) = item.strip_suffix(')')?.split_once('(')?;
        let arguments: Vec<&str> = split(arguments, ',').collect();
        match (name, arguments[..].as_ref()) {
            ("translate", [x]) => shift.0 += signed_px(x)?,
            ("translate", [x, y]) => {
                shift.0 += signed_px(x)?;
                shift.1 += signed_px(y)?;
            }
            ("translateX", [x]) => shift.0 += signed_px(x)?,
            ("translateY", [y]) => shift.1 += signed_px(y)?,
            ("scale", [factor]) => scale *= factor_of(factor)?,
            _ => return None,
        }
    }
    Some((shift, scale))
}

fn factor_of(v: &str) -> Option<f32> {
    let factor = match v.strip_suffix('%') {
        Some(percent) => percent.parse::<f32>().ok()? / 100.,
        None => v.parse::<f32>().ok()?,
    };
    (factor.is_finite() && factor > 0.).then_some(factor)
}

/// `none` or `scale()`, which are all that a state of a control can have.
pub fn scale(v: &str) -> Option<f32> {
    let (shift, scale) = transform(v)?;
    (shift == (0., 0.)).then_some(scale)
}

pub fn opacity(v: &str) -> Option<f32> {
    let opacity = match v.strip_suffix('%') {
        Some(percent) => percent.parse::<f32>().ok()? / 100.,
        None => v.parse::<f32>().ok()?,
    };
    (0.0..=1.).contains(&opacity).then_some(opacity)
}

/// Frames in order, with the values that a frame leaves out taken from its
/// neighbours.
pub fn keyframes(rule: &KeyframesRule, at: usize) -> Result<(String, Vec<Frame>)> {
    let name = match &rule.name {
        KeyframesName::Ident(name) => name.0.to_string(),
        KeyframesName::Custom(name) => name.to_string(),
    };
    let mut frames: Vec<(f32, Option<f32>, Option<Transform>)> = Vec::new();
    for frame in &rule.keyframes {
        let (mut fade, mut change) = (None, None);
        for property in &frame.declarations.declarations {
            let name = Property::property_id(property).name().to_owned();
            let value = property
                .value_to_css_string(PrinterOptions::default())
                .map_err(|e| Error::at(at, e.to_string()))?;
            let known = match name.as_str() {
                "opacity" => {
                    fade = opacity(&value);
                    fade.is_some()
                }
                "transform" => {
                    change = transform(&value);
                    change.is_some()
                }
                _ => false,
            };
            if !known {
                return Err(Error::at(
                    at,
                    format!(
                        "unsupported CSS in @keyframes: {name}: {value}; \
                         expected opacity or transform with translate() and scale()"
                    ),
                ));
            }
        }
        for selector in &frame.selectors {
            let place = match selector {
                KeyframeSelector::From => 0.,
                KeyframeSelector::To => 1.,
                KeyframeSelector::Percentage(percent) => percent.0,
                _ => return Err(Error::at(at, "expected from, to or a percentage")),
            };
            frames.push((place, fade, change));
        }
    }
    // The element itself is the frame that is missing at either end.
    for end in [0., 1.] {
        if !frames.iter().any(|frame| frame.0 == end) {
            frames.push((end, None, None));
        }
    }
    frames.sort_by(|a, b| a.0.total_cmp(&b.0));
    let known = |value: &dyn Fn(usize) -> Option<f32>, rest: f32, i: usize| {
        let set = |i: usize| Some((frames[i].0, value(i)?));
        let before = (0..=i).rev().find_map(set).unwrap_or((0., rest));
        let after = (i..frames.len()).find_map(set).unwrap_or((1., rest));
        if after.0 <= before.0 {
            return before.1;
        }
        let part = (frames[i].0 - before.0) / (after.0 - before.0);
        before.1 + (after.1 - before.1) * part
    };
    let filled = (0..frames.len())
        .map(|i| {
            let of = |get: fn(Transform) -> f32, rest| known(&|i| frames[i].2.map(get), rest, i);
            (
                frames[i].0,
                known(&|i| frames[i].1, 1., i),
                (of(|t| t.0.0, 0.), of(|t| t.0.1, 0.)),
                of(|t| t.1, 1.),
            )
        })
        .collect();
    Ok((name, filled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_curves_and_names_come_in_any_order() {
        let item = transition("background-color .2s ease-in, transform 200ms ease-in");
        let expected = Transition {
            seconds: 0.2,
            easing: [0.42, 0., 1., 1.],
        };
        assert_eq!(item, Some(Some(expected)));
        assert_eq!(transition("none"), Some(None));
        for wrong in ["color .1s, opacity .2s", "color", "width 1s", "color 1s 1s"] {
            assert_eq!(transition(wrong), None, "{wrong}");
        }
        let motion = animation("2s cubic-bezier(.1, 0, .9, 1) 1s infinite alternate breathe");
        let motion = motion.flatten().unwrap();
        assert_eq!((motion.name.as_str(), motion.count), ("breathe", None));
        assert_eq!((motion.timing.seconds, motion.delay), (2., 1.));
        assert_eq!(motion.timing.easing, [0.1, 0., 0.9, 1.]);
        assert!(motion.alternate);
        assert_eq!(animation("1s forwards move"), None);
    }

    #[test]
    fn transforms_move_and_scale() {
        assert_eq!(
            transform("translate(10px, -4px) scale(.5)"),
            Some(((10., -4.), 0.5))
        );
        assert_eq!(scale("scale(97%)"), Some(0.97));
        assert_eq!(scale("translateX(1px)"), None);
        assert_eq!(transform("rotate(10deg)"), None);
    }
}
