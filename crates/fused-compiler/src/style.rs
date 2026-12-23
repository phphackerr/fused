use crate::{Error, Result, parser::Node};
use fused_style::{
    Distribution, Leading, Length, ObjectFit, Overflow, Paint as Fill, Placement, TextAlign, Wrap,
};
use lightningcss::{
    rules::CssRule,
    stylesheet::{PrinterOptions, StyleSheet},
    traits::ToCss,
};
use std::{cell::Cell, collections::BTreeMap};

mod gradient;
mod motion;
use gradient::{color, paint};
pub use motion::{Animation, Frame, Transition};

/// Per-side padding; each side is optional so longhands merge across rules.
#[derive(Default, Clone, Copy)]
pub struct Padding {
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub left: Option<f32>,
}

impl Padding {
    /// CSS shorthand order: top, right, bottom, left.
    fn shorthand(values: &[f32]) -> Self {
        let v = values;
        Self {
            top: Some(v[0]),
            right: Some(if v.len() > 1 { v[1] } else { v[0] }),
            bottom: Some(if v.len() > 2 { v[2] } else { v[0] }),
            left: Some(if v.len() > 3 {
                v[3]
            } else if v.len() > 1 {
                v[1]
            } else {
                v[0]
            }),
        }
    }
    pub fn any(self) -> bool {
        self.top.is_some() || self.right.is_some() || self.bottom.is_some() || self.left.is_some()
    }
    /// `over` wins on every side it sets.
    pub fn overlay(self, over: Self) -> Self {
        Self {
            top: over.top.or(self.top),
            right: over.right.or(self.right),
            bottom: over.bottom.or(self.bottom),
            left: over.left.or(self.left),
        }
    }
    /// Resolved sides in CSS order: top, right, bottom, left.
    pub fn resolve(self) -> [f32; 4] {
        [
            self.top.unwrap_or(0.),
            self.right.unwrap_or(0.),
            self.bottom.unwrap_or(0.),
            self.left.unwrap_or(0.),
        ]
    }
}

/// Per-side margins; each side is optional so longhands merge across rules.
#[derive(Default, Clone, Copy)]
pub struct Margin {
    pub top: Option<Length>,
    pub right: Option<Length>,
    pub bottom: Option<Length>,
    pub left: Option<Length>,
}

impl Margin {
    /// CSS shorthand order: top, right, bottom, left.
    fn shorthand(values: &[Length]) -> Self {
        let v = values;
        Self {
            top: Some(v[0]),
            right: Some(if v.len() > 1 { v[1] } else { v[0] }),
            bottom: Some(if v.len() > 2 { v[2] } else { v[0] }),
            left: Some(if v.len() > 3 {
                v[3]
            } else if v.len() > 1 {
                v[1]
            } else {
                v[0]
            }),
        }
    }
    pub fn any(self) -> bool {
        self.top.is_some() || self.right.is_some() || self.bottom.is_some() || self.left.is_some()
    }
    /// `over` wins on every side it sets.
    pub fn overlay(self, over: Self) -> Self {
        Self {
            top: over.top.or(self.top),
            right: over.right.or(self.right),
            bottom: over.bottom.or(self.bottom),
            left: over.left.or(self.left),
        }
    }
    /// Resolved sides in CSS order: top, right, bottom, left, where sides without a rule
    /// are `unset`. That is zero for margins, as `auto` would absorb free space, and `auto`
    /// for insets, as zero would stretch the element.
    pub fn resolve(self, unset: Length) -> [Length; 4] {
        [
            self.top.unwrap_or(unset),
            self.right.unwrap_or(unset),
            self.bottom.unwrap_or(unset),
            self.left.unwrap_or(unset),
        ]
    }
}

/// One edge's border overrides. `None` means no rule touched the property.
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Edge {
    pub width: Option<f32>,
    /// `Some(None)` is CSS `currentColor`, the initial value.
    pub color: Option<Option<u32>>,
    pub visible: Option<bool>,
}

impl Edge {
    fn overlay(self, over: Self) -> Self {
        Self {
            width: over.width.or(self.width),
            color: over.color.or(self.color),
            visible: over.visible.or(self.visible),
        }
    }

    /// A shorthand sets every property, including the ones it leaves out.
    fn shorthand((width, color, none): BorderSpec) -> Self {
        Self {
            width: Some(width.unwrap_or(1.)),
            color: Some(color),
            visible: Some(match none {
                Some(none) => !none,
                None => width.is_some(),
            }),
        }
    }

    /// Width and color to paint. A color alone does not create a border.
    /// A missing color is the text color that the component inherits.
    fn resolve(self, text: Option<u32>) -> Option<Paint> {
        let visible = self.visible.unwrap_or(self.width.is_some());
        let width = self.width.unwrap_or(1.);
        (visible && width > 0.).then(|| (width, self.color.flatten().or(text)))
    }
}

/// Width and color of an edge.
type Paint = (f32, Option<u32>);

/// Borders in CSS order: top, right, bottom, left.
#[derive(Default, Clone, Copy)]
pub struct Border([Edge; 4]);

impl Border {
    /// Merge `over` (a later rule) on top of `self` (accumulated).
    pub fn overlay(mut self, over: Self) -> Self {
        for (edge, over) in self.0.iter_mut().zip(over.0) {
            *edge = edge.overlay(over);
        }
        self
    }

    fn each(&mut self, edit: impl Fn(&mut Edge)) {
        self.0.iter_mut().for_each(edit)
    }

    /// Effective paint for each edge. `text` is the element's text color.
    pub fn resolve(self, text: Option<u32>) -> [Option<Paint>; 4] {
        self.0.map(|edge| edge.resolve(text))
    }

    /// The single border of an input, which has one by default. `None` when
    /// the edges differ.
    pub fn input(self, text: Option<u32>) -> Option<Paint> {
        let default = Edge {
            width: Some(1.),
            color: Some(Some(0xb8bcc4)),
            visible: Some(true),
        };
        let edges = self.0.map(|edge| default.overlay(edge).resolve(text));
        edges
            .iter()
            .all(|edge| *edge == edges[0])
            .then(|| edges[0].unwrap_or((0., Some(0))))
    }
}

#[derive(Default, Clone)]
pub struct Style {
    pub absolute: Option<bool>,
    pub inset: Margin,
    pub width: Option<Length>,
    pub height: Option<Length>,
    pub min_width: Option<Length>,
    pub min_height: Option<Length>,
    pub max_width: Option<Length>,
    pub max_height: Option<Length>,
    pub margin: Margin,
    pub scrollbar: Option<u32>,
    pub overflow_x: Option<Overflow>,
    pub overflow_y: Option<Overflow>,
    pub font: Option<f32>,
    pub gap: Option<f32>,
    pub gap_column: Option<f32>,
    pub gap_row: Option<f32>,
    pub row: Option<bool>,
    pub wrap: Option<Wrap>,
    pub padding: Padding,
    pub align: Option<Placement>,
    pub align_self: Option<Placement>,
    pub align_content: Option<Distribution>,
    pub justify: Option<Distribution>,
    pub grow: Option<f32>,
    pub shrink: Option<f32>,
    pub basis: Option<Length>,
    pub aspect: Option<f32>,
    pub display_none: Option<bool>,
    pub radius: Option<f32>,
    pub color: Option<u32>,
    pub background: Option<Fill>,
    pub hover: Look,
    pub active: Look,
    pub checked: Look,
    /// Color of the mark in a checkbox, or of the thumb of a switch.
    pub mark: Option<u32>,
    /// Color of the thumb of a slider.
    pub thumb: Option<u32>,
    /// The track of a slider behind its thumb.
    pub fill: Option<Fill>,
    /// `corner-shape: bevel`.
    pub cut: Option<bool>,
    pub opacity: Option<f32>,
    pub transition: Option<Option<Transition>>,
    pub animation: Option<Option<Animation>>,
    pub focus: Option<u32>,
    pub outline: Option<u32>,
    pub accent: Option<u32>,
    pub fit: Option<ObjectFit>,
    pub disabled: Disabled,
    pub outline_width: Option<f32>,
    pub outline_color: Option<u32>,
    pub border: Border,
    pub text_align: Option<TextAlign>,
    pub font_weight: Option<f32>,
    pub font_family: Option<String>,
    pub line_height: Option<Leading>,
    pub letter_spacing: Option<f32>,
    pub text_underline: Option<bool>,
    pub text_strike: Option<bool>,
    pub text_nowrap: Option<bool>,
}

/// What a control looks like in one of its states.
#[derive(Default, Clone, PartialEq)]
pub struct Look {
    pub background: Option<Fill>,
    pub color: Option<u32>,
    pub border: Option<u32>,
    pub scale: Option<f32>,
}

impl Look {
    fn overlay(self, over: &Self) -> Self {
        Self {
            background: over.background.clone().or(self.background),
            color: over.color.or(self.color),
            border: over.border.or(self.border),
            scale: over.scale.or(self.scale),
        }
    }
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// Properties of a `:disabled` rule.
#[derive(Default, Clone, PartialEq)]
pub struct Disabled {
    pub opacity: Option<f32>,
    pub look: Look,
}

impl Disabled {
    fn overlay(self, over: &Self) -> Self {
        Self {
            opacity: over.opacity.or(self.opacity),
            look: self.look.overlay(&over.look),
        }
    }
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// Split at a character outside of brackets, without the spaces around.
fn split(text: &str, at: char) -> impl Iterator<Item = &str> {
    let mut depth = 0;
    text.split(move |c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        depth == 0 && c == at
    })
    .map(str::trim)
    .filter(|part| !part.is_empty())
}

pub struct Rules {
    rules: Vec<Rule>,
    pub keyframes: BTreeMap<String, Vec<Frame>>,
}

struct Rule {
    at: usize,
    matched: Cell<bool>,
    selector: String,
    properties: Style,
}

fn px_value(v: &str) -> Option<f32> {
    if v == "0" {
        return Some(0.);
    }
    v.strip_suffix("px")?
        .parse::<f32>()
        .ok()
        .filter(|x| x.is_finite() && *x >= 0.)
}

/// Margins and offsets accept negative lengths; everything else clamps at 0.
fn signed_px(v: &str) -> Option<f32> {
    if v == "0" {
        return Some(0.);
    }
    let (sign, rest) = v.strip_prefix('-').map_or((1., v), |rest| (-1., rest));
    Some(sign * px_value(rest)?)
}

fn placement(v: &str) -> Option<Placement> {
    match v {
        "flex-start" | "start" => Some(Placement::Start),
        "center" => Some(Placement::Center),
        "flex-end" | "end" => Some(Placement::End),
        "stretch" => Some(Placement::Stretch),
        _ => None,
    }
}

fn distribution(v: &str) -> Option<Distribution> {
    match v {
        "flex-start" | "start" => Some(Distribution::Start),
        "center" => Some(Distribution::Center),
        "flex-end" | "end" => Some(Distribution::End),
        "stretch" => Some(Distribution::Stretch),
        "space-between" => Some(Distribution::SpaceBetween),
        "space-around" => Some(Distribution::SpaceAround),
        "space-evenly" => Some(Distribution::SpaceEvenly),
        _ => None,
    }
}

fn text_align(v: &str) -> Option<TextAlign> {
    match v {
        "left" => Some(TextAlign::Left),
        "center" => Some(TextAlign::Center),
        "right" => Some(TextAlign::Right),
        "start" => Some(TextAlign::Start),
        "end" => Some(TextAlign::End),
        "justify" => Some(TextAlign::Justify),
        _ => None,
    }
}

/// Width, color, and whether the style is `none`.
type BorderSpec = (Option<f32>, Option<u32>, Option<bool>);

/// `<width> [<style>] [<color>]` tokens in any order; returns the edge spec
/// or `None` when the declaration is not a border we can paint.
fn border_spec(v: &str) -> Option<BorderSpec> {
    let mut width = None;
    let mut paint = None;
    let mut none = None;
    for token in v.split_whitespace() {
        match token {
            "solid" => none = Some(false),
            "none" => none = Some(true),
            _ => {
                if let Some(w) = px_value(token) {
                    if width.replace(w).is_some() {
                        return None;
                    }
                } else if paint.replace(color(token)?).is_some() {
                    return None;
                }
            }
        }
    }
    if width.is_none() && paint.is_none() && none.is_none() {
        return None;
    }
    Some((width, paint, none))
}

fn border_style(v: &str) -> Option<bool> {
    match v {
        "solid" => Some(true),
        "none" => Some(false),
        _ => None,
    }
}

fn apply(style: &mut Style, name: &str, v: &str, state: &str) -> Option<()> {
    let px = || px_value(v);
    let dimension = || {
        if v == "auto" {
            return Some(Length::Auto);
        }
        if let Some(p) = v.strip_suffix('%') {
            let n = p.parse::<f32>().ok()?;
            return (n.is_finite() && n >= 0.).then_some(Length::Percent(n));
        }
        px().map(Length::Px)
    };
    let margin_length = || margin_length_for(v);
    let overflow = || match v {
        "scroll" => Some(Overflow::Scroll),
        "auto" => Some(Overflow::Auto),
        "hidden" => Some(Overflow::Hidden),
        "clip" => Some(Overflow::Clip),
        "visible" => Some(Overflow::Visible),
        _ => None,
    };
    let gap_px = || px_value(v);
    match (name, state) {
        ("position", "") => {
            style.absolute = Some(match v {
                "absolute" => true,
                "relative" => false,
                _ => return None,
            })
        }
        ("inset", "") => {
            let values = v
                .split_ascii_whitespace()
                .map(margin_length_for)
                .collect::<Option<Vec<_>>>()?;
            if !(1..=4).contains(&values.len()) {
                return None;
            }
            style.inset = Margin::shorthand(&values);
        }
        ("top", "") => style.inset.top = Some(margin_length()?),
        ("right", "") => style.inset.right = Some(margin_length()?),
        ("bottom", "") => style.inset.bottom = Some(margin_length()?),
        ("left", "") => style.inset.left = Some(margin_length()?),

        ("background" | "background-color", "focus") => style.focus = Some(color(v)?),
        ("color", ":checkmark") => style.mark = Some(color(v)?),
        ("background" | "background-color", ":slider-thumb") => style.thumb = Some(color(v)?),
        ("background" | "background-color", ":slider-fill") => style.fill = Some(paint(v)?),
        ("opacity", "disabled") => style.disabled.opacity = Some(motion::opacity(v)?),
        (_, "hover" | "active" | "checked" | "disabled") => {
            let look = match state {
                "hover" => &mut style.hover,
                "active" => &mut style.active,
                "checked" => &mut style.checked,
                _ => &mut style.disabled.look,
            };
            match name {
                "background" | "background-color" => look.background = Some(paint(v)?),
                "color" => look.color = Some(color(v)?),
                "border-color" => look.border = Some(color(v)?),
                "transform" => look.scale = Some(motion::scale(v)?),
                _ => return None,
            }
        }
        ("opacity", "") => style.opacity = Some(motion::opacity(v)?),
        ("transition", "") => style.transition = Some(motion::transition(v)?),
        ("animation", "") => style.animation = Some(motion::animation(v)?),
        ("corner-shape", "") => {
            style.cut = Some(match v {
                "bevel" => true,
                "round" => false,
                _ => return None,
            })
        }
        ("object-fit", "") => {
            style.fit = Some(match v {
                "fill" => ObjectFit::Fill,
                "contain" => ObjectFit::Contain,
                "cover" => ObjectFit::Cover,
                _ => return None,
            })
        }
        ("accent-color", "") => style.accent = Some(color(v)?),
        ("outline-color", "focus") => style.outline = Some(color(v)?),
        ("border-color", "") => {
            let c = color(v)?;
            style.border.each(|edge| edge.color = Some(Some(c)));
        }
        ("background" | "background-color", "") => style.background = Some(paint(v)?),
        ("color", "") => style.color = Some(color(v)?),
        ("font-size", "") => style.font = Some(px()?),
        ("font-family", "") => {
            let single = v.trim_matches(['"', '\'']);
            let family = if v.contains(',') { v } else { single };
            if family.is_empty() {
                return None;
            }
            style.font_family = Some(family.to_owned());
        }
        ("font-weight", "") => {
            style.font_weight = Some(match v {
                "normal" => 400.,
                "bold" => 700.,
                "bolder" | "lighter" => return None,
                _ => {
                    let n = v.parse::<f32>().ok()?;
                    if !(100.0..=1000.).contains(&n) {
                        return None;
                    }
                    n
                }
            });
        }
        ("line-height", "") => {
            style.line_height = Some(if v == "normal" {
                return Some(());
            } else if v.ends_with("px") {
                Leading::Absolute(px_value(v)?)
            } else {
                let n = v.parse::<f32>().ok()?;
                if !(n.is_finite() && n > 0.) {
                    return None;
                }
                Leading::Ratio(n)
            });
        }
        ("letter-spacing", "") => {
            style.letter_spacing = Some(if v == "normal" { 0. } else { signed_px(v)? });
        }
        ("text-align", "") => style.text_align = Some(text_align(v)?),
        ("text-decoration" | "text-decoration-line", "") => {
            let mut underline = false;
            let mut strike = false;
            for token in v.split_whitespace() {
                match token {
                    "none" => {}
                    "underline" => underline = true,
                    "line-through" => strike = true,
                    _ => return None,
                }
            }
            style.text_underline = Some(underline);
            style.text_strike = Some(strike);
        }
        ("white-space", "") => {
            style.text_nowrap = Some(match v {
                "nowrap" | "pre" => true,
                "normal" | "pre-wrap" | "pre-line" => false,
                _ => return None,
            });
        }
        ("width", "") => style.width = Some(dimension()?),
        ("height", "") => style.height = Some(dimension()?),
        ("min-width", "") => style.min_width = Some(dimension()?),
        ("min-height", "") => style.min_height = Some(dimension()?),
        ("max-width", "") => style.max_width = Some(dimension()?),
        ("max-height", "") => style.max_height = Some(dimension()?),
        ("margin", "") => {
            let values = v
                .split_whitespace()
                .map(margin_length_for)
                .collect::<Option<Vec<_>>>()?;
            if !(1..=4).contains(&values.len()) {
                return None;
            }
            style.margin = Margin::shorthand(&values);
        }
        ("margin-top", "") => style.margin.top = Some(margin_length()?),
        ("margin-right", "") => style.margin.right = Some(margin_length()?),
        ("margin-bottom", "") => style.margin.bottom = Some(margin_length()?),
        ("margin-left", "") => style.margin.left = Some(margin_length()?),
        // The second color is of the track, and there is none.
        ("scrollbar-color", "") => {
            style.scrollbar = Some(color(v.split_once(' ').map_or(v, |(thumb, _)| thumb))?)
        }
        ("overflow", "") => {
            style.overflow_x = Some(overflow()?);
            style.overflow_y = style.overflow_x;
        }
        ("overflow-x", "") => style.overflow_x = Some(overflow()?),
        ("overflow-y", "") => style.overflow_y = Some(overflow()?),
        ("gap", "") => {
            let n = gap_px()?;
            style.gap = Some(n);
            style.gap_column = Some(n);
            style.gap_row = Some(n);
        }
        ("column-gap", "") => style.gap_column = Some(gap_px()?),
        ("row-gap", "") => style.gap_row = Some(gap_px()?),
        ("border-radius", "") => style.radius = Some(px()?),
        ("display", "") => match v {
            "none" => style.display_none = Some(true),
            "flex" | "block" | "inline-block" => style.display_none = Some(false),
            _ => return None,
        },
        ("flex-direction", "") if matches!(v, "row" | "column") => style.row = Some(v == "row"),
        ("flex-wrap", "") => {
            style.wrap = Some(match v {
                "nowrap" => Wrap::NoWrap,
                "wrap" => Wrap::Wrap,
                "wrap-reverse" => Wrap::WrapReverse,
                _ => return None,
            });
        }
        ("flex-grow", "") => {
            let n = v.parse::<f32>().ok()?;
            if !n.is_finite() || n < 0. {
                return None;
            }
            style.grow = Some(n);
        }
        ("flex-shrink", "") => {
            let n = v.parse::<f32>().ok()?;
            if !n.is_finite() || n < 0. {
                return None;
            }
            style.shrink = Some(n);
        }
        ("flex-basis", "") => style.basis = Some(dimension()?),
        ("flex", "") => {
            if v == "none" {
                style.grow = Some(0.);
                style.shrink = Some(0.);
                style.basis = Some(Length::Auto);
                return Some(());
            }
            if v == "auto" {
                style.grow = Some(1.);
                style.shrink = Some(1.);
                style.basis = Some(Length::Auto);
                return Some(());
            }
            let mut grow = None;
            let mut shrink = None;
            let mut basis = None;
            for token in v.split_whitespace() {
                if let Ok(n) = token.parse::<f32>() {
                    if grow.is_none() {
                        grow = Some(n);
                    } else if shrink.is_none() {
                        shrink = Some(n);
                    } else {
                        return None;
                    }
                } else if basis.is_none() {
                    basis = Some(token);
                } else {
                    return None;
                }
            }
            let grow = grow.filter(|n| n.is_finite() && *n >= 0.)?;
            style.grow = Some(grow);
            style.shrink = Some(shrink.filter(|n| n.is_finite() && *n >= 0.).unwrap_or(1.));
            // CSS defaults an omitted flex-basis to 0% in the shorthand.
            style.basis = Some(match basis {
                None => Length::Px(0.),
                Some("auto") => Length::Auto,
                Some(token) => {
                    if let Some(p) = token.strip_suffix('%') {
                        Length::Percent(p.parse::<f32>().ok()?)
                    } else {
                        Length::Px(px_value(token)?)
                    }
                }
            });
        }
        ("aspect-ratio", "") => {
            style.aspect = if v == "auto" {
                None
            } else {
                let (w, h) = v.split_once('/').unwrap_or((v, "1"));
                let w: f32 = w.trim().parse().ok()?;
                let h: f32 = h.trim().parse().ok()?;
                (w.is_finite() && h.is_finite() && w > 0. && h > 0.).then_some(w / h)
            };
        }
        ("align-items", "") => style.align = Some(placement(v)?),
        ("align-self", "") => style.align_self = Some(placement(v)?),
        ("align-content", "") => style.align_content = Some(distribution(v)?),
        ("justify-content", "") => style.justify = Some(distribution(v)?),
        ("justify-items", "") | ("justify-self", "") => return None,
        ("padding", "") => {
            let values = v
                .split_whitespace()
                .map(px_value)
                .collect::<Option<Vec<_>>>()?;
            if !(1..=4).contains(&values.len()) {
                return None;
            }
            style.padding = Padding::shorthand(&values);
        }
        ("padding-top", "") => style.padding.top = Some(px()?),
        ("padding-right", "") => style.padding.right = Some(px()?),
        ("padding-bottom", "") => style.padding.bottom = Some(px()?),
        ("padding-left", "") => style.padding.left = Some(px()?),
        ("border", "") => {
            let edge = Edge::shorthand(border_spec(v)?);
            style.border = Border([edge; 4]);
        }
        ("border-width", "") => {
            let values = v
                .split_whitespace()
                .map(px_value)
                .collect::<Option<Vec<_>>>()?;
            if !(1..=4).contains(&values.len()) {
                return None;
            }
            let widths = Padding::shorthand(&values).resolve();
            for (edge, width) in style.border.0.iter_mut().zip(widths) {
                edge.width = Some(width);
            }
        }
        ("border-style", "") => {
            let visible = border_style(v)?;
            style.border.each(|edge| edge.visible = Some(visible));
        }
        ("outline", "") if v == "none" => {
            style.outline_width = Some(0.);
            style.outline_color = None;
        }
        ("outline", "") => {
            let outline = Edge::shorthand(border_spec(v)?);
            let visible = outline.visible == Some(true);
            style.outline_width = outline.width.map(|w| if visible { w } else { 0. });
            style.outline_color = outline.color.flatten();
        }
        ("outline-width", "") => style.outline_width = Some(px()?),
        ("outline-color", "") => style.outline_color = Some(color(v)?),
        ("outline-style", "") => {
            if border_style(v)? {
                style.outline_width.get_or_insert(1.);
            } else {
                style.outline_width = Some(0.);
            }
        }
        _ if name.starts_with("border-") => {
            // border-<side>[: -width|-color] longhands.
            let rest = &name[7..];
            let (side, part) = match rest.rsplit_once('-') {
                Some((side, part)) if matches!(side, "top" | "right" | "bottom" | "left") => {
                    (side, Some(part))
                }
                _ if matches!(rest, "top" | "right" | "bottom" | "left") => (rest, None),
                _ => return None,
            };
            let index = match side {
                "top" => 0,
                "right" => 1,
                "bottom" => 2,
                _ => 3,
            };
            let edge = &mut style.border.0[index];
            match part {
                None => *edge = Edge::shorthand(border_spec(v)?),
                Some("width") => edge.width = Some(px()?),
                Some("color") => edge.color = Some(Some(color(v)?)),
                Some("style") => edge.visible = Some(border_style(v)?),
                _ => return None,
            }
        }
        _ => return None,
    }
    Some(())
}

/// Parse one margin token outside the shorthand closure (keeps borrows simple).
fn margin_length_for(token: &str) -> Option<Length> {
    if token == "auto" {
        return Some(Length::Auto);
    }
    if let Some(p) = token.strip_suffix('%') {
        let n = p.parse::<f32>().ok()?;
        return n.is_finite().then_some(Length::Percent(n));
    }
    signed_px(token).map(Length::Px)
}

/// What can follow the first colon of a selector.
const STATES: [&str; 8] = [
    "hover",
    "active",
    "focus",
    "disabled",
    "checked",
    ":checkmark",
    ":slider-thumb",
    ":slider-fill",
];

impl Rules {
    pub fn parse(css: &str, base: usize) -> Result<Self> {
        let sheet = StyleSheet::parse(css, Default::default())
            .map_err(|e| Error::at(base, e.to_string()))?;
        let mut rules = Vec::new();
        let mut keyframes = BTreeMap::new();
        let place = |line: u32| {
            let line: usize = css
                .split_inclusive('\n')
                .take(line as usize)
                .map(str::len)
                .sum();
            let text = &css[line..];
            base + line + text.len() - text.trim_start().len()
        };
        for rule in sheet.rules.0 {
            let rule = match rule {
                CssRule::Style(rule) => rule,
                CssRule::Keyframes(rule) => {
                    let (name, frames) = motion::keyframes(&rule, place(rule.loc.line))?;
                    keyframes.insert(name, frames);
                    continue;
                }
                _ => {
                    return Err(Error::at(
                        base,
                        "only style rules and @keyframes are supported",
                    ));
                }
            };
            let at = place(rule.loc.line);
            let err = |e: lightningcss::error::PrinterError| Error::at(at, e.to_string());
            let mut selectors = Vec::new();
            for selector in &rule.selectors.0 {
                let selector = selector
                    .to_css_string(PrinterOptions::default())
                    .map_err(err)?;
                let (key, state) = selector.split_once(':').unwrap_or((&selector, ""));
                if !key
                    .strip_prefix('.')
                    .unwrap_or(key)
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                    || (!state.is_empty() && !STATES.contains(&state))
                    || !rule.rules.0.is_empty()
                    || !rule.declarations.important_declarations.is_empty()
                {
                    return Err(Error::at(
                        at,
                        "expected a simple tag or class rule without nesting or !important",
                    ));
                }
                selectors.push((selector, Style::default()));
            }
            for p in rule.declarations.declarations {
                let name = p.property_id().name().to_owned();
                let value = p
                    .value_to_css_string(PrinterOptions::default())
                    .map_err(err)?;
                for (selector, properties) in &mut selectors {
                    let state = selector.split_once(':').map_or("", |(_, state)| state);
                    apply(properties, &name, &value, state).ok_or_else(|| {
                        Error::at(at, format!("unsupported CSS: {name}: {value}"))
                    })?;
                }
            }
            for (selector, properties) in selectors {
                rules.push(Rule {
                    at,
                    matched: Cell::new(false),
                    selector,
                    properties,
                });
            }
        }
        rules.sort_by_key(|rule| rule.selector.starts_with('.'));
        Ok(Self { rules, keyframes })
    }

    /// Rules that styled no element, usually because of a misspelled name.
    pub fn unmatched(&self) -> impl Iterator<Item = Error> + '_ {
        self.rules
            .iter()
            .filter(|rule| !rule.matched.get())
            .map(|rule| {
                Error::at(
                    rule.at,
                    format!("CSS rule `{}` matches no element", rule.selector),
                )
            })
    }

    pub fn resolve(&self, node: &Node, parent: Style) -> Style {
        let mut style = Style {
            color: parent.color,
            font: parent.font,
            ..Default::default()
        };
        // Components, slots and control blocks have no box of their own.
        if node.directive.is_some()
            || node.tag == "slot"
            || node.tag.as_bytes()[0].is_ascii_uppercase()
        {
            return style;
        }
        for Rule {
            selector,
            properties,
            matched,
            ..
        } in &self.rules
        {
            let key = selector
                .split_once(':')
                .map_or(selector.as_str(), |(key, _)| key);
            if key == node.tag
                || key.strip_prefix('.').is_some_and(|class| {
                    node.class
                        .is_some_and(|s| s.split_whitespace().any(|x| x == class))
                })
            {
                matched.set(true);
                style = Style {
                    width: properties.width.or(style.width),
                    height: properties.height.or(style.height),
                    min_width: properties.min_width.or(style.min_width),
                    min_height: properties.min_height.or(style.min_height),
                    max_width: properties.max_width.or(style.max_width),
                    max_height: properties.max_height.or(style.max_height),
                    absolute: properties.absolute.or(style.absolute),
                    inset: style.inset.overlay(properties.inset),
                    margin: style.margin.overlay(properties.margin),
                    scrollbar: properties.scrollbar.or(style.scrollbar),
                    overflow_x: properties.overflow_x.or(style.overflow_x),
                    overflow_y: properties.overflow_y.or(style.overflow_y),
                    font: properties.font.or(style.font),
                    gap: properties.gap.or(style.gap),
                    gap_column: properties.gap_column.or(style.gap_column),
                    gap_row: properties.gap_row.or(style.gap_row),
                    row: properties.row.or(style.row),
                    wrap: properties.wrap.or(style.wrap),
                    padding: style.padding.overlay(properties.padding),
                    align: properties.align.or(style.align),
                    align_self: properties.align_self.or(style.align_self),
                    align_content: properties.align_content.or(style.align_content),
                    justify: properties.justify.or(style.justify),
                    grow: properties.grow.or(style.grow),
                    shrink: properties.shrink.or(style.shrink),
                    basis: properties.basis.or(style.basis),
                    aspect: properties.aspect.or(style.aspect),
                    display_none: properties.display_none.or(style.display_none),
                    radius: properties.radius.or(style.radius),
                    color: properties.color.or(style.color),
                    background: properties.background.clone().or(style.background),
                    active: style.active.overlay(&properties.active),
                    hover: style.hover.overlay(&properties.hover),
                    checked: style.checked.overlay(&properties.checked),
                    mark: properties.mark.or(style.mark),
                    thumb: properties.thumb.or(style.thumb),
                    fill: properties.fill.clone().or(style.fill),
                    cut: properties.cut.or(style.cut),
                    opacity: properties.opacity.or(style.opacity),
                    transition: properties.transition.or(style.transition),
                    animation: properties.animation.clone().or(style.animation),
                    focus: properties.focus.or(style.focus),
                    outline: properties.outline.or(style.outline),
                    accent: properties.accent.or(style.accent),
                    fit: properties.fit.or(style.fit),
                    disabled: style.disabled.overlay(&properties.disabled),
                    outline_width: properties.outline_width.or(style.outline_width),
                    outline_color: properties.outline_color.or(style.outline_color),
                    border: style.border.overlay(properties.border),
                    text_align: properties.text_align.or(style.text_align),
                    font_weight: properties.font_weight.or(style.font_weight),
                    font_family: properties
                        .font_family
                        .clone()
                        .or_else(|| style.font_family.clone()),
                    line_height: properties.line_height.or(style.line_height),
                    letter_spacing: properties.letter_spacing.or(style.letter_spacing),
                    text_underline: properties.text_underline.or(style.text_underline),
                    text_strike: properties.text_strike.or(style.text_strike),
                    text_nowrap: properties.text_nowrap.or(style.text_nowrap),
                };
            }
        }
        style
    }
}
