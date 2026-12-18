use crate::{Error, Result, parser::Node};
use fused_style::{Length, Overflow};
use lightningcss::{
    rules::CssRule,
    stylesheet::{PrinterOptions, StyleSheet},
    traits::{Parse, ToCss},
    values::color::CssColor,
};
use std::cell::Cell;

#[derive(Default, Clone, Copy)]
pub struct Style {
    pub width: Option<Length>,
    pub height: Option<Length>,
    pub overflow_x: Option<Overflow>,
    pub overflow_y: Option<Overflow>,
    pub font: Option<f32>,
    pub gap: Option<f32>,
    pub row: Option<bool>,
    pub padding: Option<f32>,
    pub radius: Option<f32>,
    pub color: Option<u32>,
    pub background: Option<u32>,
    pub hover: Option<u32>,
    pub active: Option<u32>,
    pub focus: Option<u32>,
    pub outline: Option<u32>,
    pub border: Option<u32>,
}

pub struct Rules(Vec<Rule>);

struct Rule {
    at: usize,
    matched: Cell<bool>,
    selector: String,
    properties: Style,
}

fn color(s: &str) -> Option<u32> {
    let CssColor::RGBA(c) = CssColor::parse_string(s).ok()?.to_rgb().ok()? else {
        return None;
    };
    (c.alpha == 255).then_some(u32::from_be_bytes([0, c.red, c.green, c.blue]))
}

fn apply(style: &mut Style, name: &str, v: &str, state: &str) -> Option<()> {
    let px = || {
        if v == "0" {
            Some(0.)
        } else {
            v.strip_suffix("px")?
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.)
        }
    };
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
    let overflow = || match v {
        "scroll" => Some(Overflow::Scroll),
        "auto" => Some(Overflow::Auto),
        "hidden" => Some(Overflow::Hidden),
        "visible" => Some(Overflow::Visible),
        _ => None,
    };
    match (name, state) {
        ("background" | "background-color", "hover") => style.hover = Some(color(v)?),
        ("background" | "background-color", "active") => style.active = Some(color(v)?),
        ("background" | "background-color", "focus") => style.focus = Some(color(v)?),
        ("outline-color", "focus") => style.outline = Some(color(v)?),
        ("border-color", "") => style.border = Some(color(v)?),
        ("background" | "background-color", "") => style.background = Some(color(v)?),
        ("color", "") => style.color = Some(color(v)?),
        ("font-size", "") => style.font = Some(px()?),
        ("width", "") => style.width = Some(dimension()?),
        ("height", "") => style.height = Some(dimension()?),
        ("overflow", "") => {
            style.overflow_x = Some(overflow()?);
            style.overflow_y = style.overflow_x;
        }
        ("overflow-x", "") => style.overflow_x = Some(overflow()?),
        ("overflow-y", "") => style.overflow_y = Some(overflow()?),
        ("gap", "") => style.gap = Some(px()?),
        ("border-radius", "") => style.radius = Some(px()?),
        ("display", "") if v == "flex" => {}
        ("flex-direction", "") if matches!(v, "row" | "column") => style.row = Some(v == "row"),
        ("padding", "") => style.padding = Some(px()?),
        ("align-items" | "justify-content", "") if v == "center" => {}
        _ => return None,
    }
    Some(())
}

impl Rules {
    pub fn parse(css: &str, base: usize) -> Result<Self> {
        let sheet = StyleSheet::parse(css, Default::default())
            .map_err(|e| Error::at(base, e.to_string()))?;
        let mut rules = Vec::new();
        for rule in sheet.rules.0 {
            let CssRule::Style(rule) = rule else {
                return Err(Error::at(base, "only style rules are supported"));
            };
            let at = base
                + css
                    .split_inclusive('\n')
                    .take(rule.loc.line as usize)
                    .map(str::len)
                    .sum::<usize>();
            let err = |e: lightningcss::error::PrinterError| Error::at(at, e.to_string());
            let selector = rule
                .selectors
                .to_css_string(PrinterOptions::default())
                .map_err(err)?;
            let (key, state) = selector.split_once(':').unwrap_or((&selector, ""));
            if !key
                .strip_prefix('.')
                .unwrap_or(key)
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                || (!state.is_empty() && !matches!(state, "hover" | "active" | "focus"))
                || !rule.rules.0.is_empty()
                || !rule.declarations.important_declarations.is_empty()
            {
                return Err(Error::at(
                    at,
                    "expected a simple tag or class rule without nesting or !important",
                ));
            }
            let mut properties = Style::default();
            for p in rule.declarations.declarations {
                let name = p.property_id().name().to_owned();
                let value = p
                    .value_to_css_string(PrinterOptions::default())
                    .map_err(err)?;
                apply(&mut properties, &name, &value, state)
                    .ok_or_else(|| Error::at(at, format!("unsupported CSS: {name}: {value}")))?;
            }
            rules.push(Rule {
                at,
                matched: Cell::new(false),
                selector,
                properties,
            });
        }
        rules.sort_by_key(|rule| rule.selector.starts_with('.'));
        Ok(Self(rules))
    }

    /// Rules that styled no element, usually because of a misspelled name.
    pub fn unmatched(&self) -> impl Iterator<Item = Error> + '_ {
        self.0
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
        } in &self.0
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
                    overflow_x: properties.overflow_x.or(style.overflow_x),
                    overflow_y: properties.overflow_y.or(style.overflow_y),
                    font: properties.font.or(style.font),
                    gap: properties.gap.or(style.gap),
                    row: properties.row.or(style.row),
                    padding: properties.padding.or(style.padding),
                    radius: properties.radius.or(style.radius),
                    color: properties.color.or(style.color),
                    background: properties.background.or(style.background),
                    active: properties.active.or(style.active),
                    hover: properties.hover.or(style.hover),
                    focus: properties.focus.or(style.focus),
                    outline: properties.outline.or(style.outline),
                    border: properties.border.or(style.border),
                };
            }
        }
        style
    }
}
