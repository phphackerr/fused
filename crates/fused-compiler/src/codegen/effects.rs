//! Looks of states, motion and painted areas.
use super::*;

/// An expression for a color or a gradient.
pub(super) fn paint(paint: &Paint) -> TokenStream {
    let prelude = quote!(::fused::prelude);
    let gradient = match paint {
        Paint::Color(color) => return quote!(#prelude::Paint::Color(#color)),
        Paint::Gradient(gradient) => gradient,
    };
    let shape = match gradient.shape {
        GradientShape::Linear(degrees) => quote!(Linear(#degrees)),
        GradientShape::Radial { at: (x, y), circle } => {
            quote!(Radial { at: (#x, #y), circle: #circle })
        }
        GradientShape::Circle { at: (x, y), radius } => {
            quote!(Circle { at: (#x, #y), radius: #radius })
        }
    };
    let stops = gradient
        .stops
        .iter()
        .map(|(at, color)| quote!((#at, #color)));
    quote!(#prelude::Paint::Gradient(#prelude::Gradient {
        shape: #prelude::GradientShape::#shape,
        stops: ::std::vec![#(#stops),*],
    }))
}

/// A call that paints the background of an element.
pub(super) fn background(style: &Style) -> Option<TokenStream> {
    let radius = style.radius.unwrap_or_default();
    Some(match style.background.as_ref()? {
        Paint::Color(color) => quote!(.surface(#color,#radius)),
        gradient => {
            let gradient = paint(gradient);
            quote!(.filled(#gradient,#radius))
        }
    })
}

fn option(value: Option<impl quote::ToTokens>) -> TokenStream {
    match value {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    }
}

/// A color where a gradient is not possible.
pub(super) fn solid(node: &Node, paint: Option<&Paint>) -> Result<Option<u32>> {
    match paint {
        None => Ok(None),
        Some(Paint::Color(color)) => Ok(Some(*color)),
        Some(Paint::Gradient(_)) => Err(Error::at(
            node.offset,
            format!("<{}> needs a color here, not a gradient", node.tag),
        )),
    }
}

impl Generator<'_> {
    /// Reject states that this element does not have.
    pub(super) fn check_looks(&self, node: &Node, style: &Style) -> Result<()> {
        let button = node.tag == "button";
        let select = node.tag == "select";
        let error = |message: &str| Err(Error::at(node.offset, message));
        if !(button || node.is_check() || select) && (style.hover.any() || style.active.any()) {
            return Err(Error::at(
                node.offset,
                format!(
                    ":hover and :active require a button, a checkbox, a radio button or a list, found <{}>",
                    node.tag
                ),
            ));
        }
        let beyond = |look: &Look| look.color.is_some() || look.border.is_some();
        let disabled = &style.disabled.look;
        if !button && (beyond(&style.hover) || beyond(&style.active) || disabled.border.is_some()) {
            return error("a color and a border-color in a state require a button");
        }
        if !(button || node.is_check())
            && [&style.hover, &style.active, disabled]
                .iter()
                .any(|look| look.scale.is_some())
        {
            return error("a transform in a state requires a button or a checkbox");
        }
        if !node.is_check() && style.checked.any() {
            return error(":checked requires a checkbox or a radio button");
        }
        if style.checked.scale.is_some() {
            return error(":checked accepts background, color and border-color");
        }
        if !node.is_check() && style.mark.is_some() {
            return error("::checkmark requires a checkbox or a radio button");
        }
        if !node.range && (style.thumb.is_some() || style.fill.is_some()) {
            return error("::slider-thumb and ::slider-fill require a slider");
        }
        if (node.is_check() || node.range) && disabled.color.is_some() {
            return error("a :disabled color requires a button, a list or a text input");
        }
        if node.range && disabled.background.is_some() {
            return error("a :disabled slider accepts opacity only");
        }
        Ok(())
    }

    /// What makes a button of a label or of a container.
    pub(super) fn press(&self, at: usize, node: &Node, style: &Style) -> Result<TokenStream> {
        let action = self.plain_action(
            at,
            node.click.unwrap_or_default(),
            "button needs onclick={handler} with a declared function",
        )?;
        let color = |paint: &Option<Paint>| match paint {
            Some(Paint::Color(color)) => Some(*color),
            _ => None,
        };
        let outline = style.outline.map(|color| quote!(.outline(#color)));
        let normal = color(&style.background).unwrap_or(0xe4492b);
        let hover = color(&style.hover.background).unwrap_or(normal);
        let pressed = color(&style.active.background).unwrap_or(hover);
        let radius = style.radius.unwrap_or_default();
        Ok(quote!(.pressable(
            ::fused::prelude::ButtonStyle{normal:#normal,hover:#hover,pressed:#pressed,radius:#radius},
            #action
        ) #outline))
    }

    /// `<canvas draw={function} />`.
    pub(super) fn canvas(&self, node: &Node, style: &Style) -> Result<TokenStream> {
        let mut draw: Expr = self.parse(node.draw.unwrap_or_default())?;
        if let Expr::Closure(closure) = &mut draw {
            // It outlives the function that builds the element.
            closure.capture.get_or_insert_with(Default::default);
        }
        let mut reads = Reads::new(&self.bindings);
        reads.visit_expr_mut(&mut draw);
        let captures = reads.capture();
        // Painting happens long after the state was read, so watch it here.
        let repaints = (!reads.used.is_empty()).then(|| {
            let names = &reads.used;
            quote!(.repaints({#captures move || { #(let _ = #names.get();)* }}))
        });
        let (width, height) = (dimension(style.width), dimension(style.height));
        let background = background(style);
        Ok(quote!(
            ::fused::prelude::Element::canvas({#captures #draw})
                #repaints.dimensions(#width, #height) #background
        ))
    }

    /// Properties that most elements do without.
    pub(super) fn effects(&self, node: &Node, style: &Style) -> Result<TokenStream> {
        let mut code = TokenStream::new();
        let mut looks = [
            Look {
                background: style.background.clone(),
                ..Default::default()
            },
            style.hover.clone(),
            style.active.clone(),
            style.disabled.look.clone(),
            style.checked.clone(),
        ];
        let gradient = |look: &Look| matches!(look.background, Some(Paint::Gradient(_)));
        // Plain colors are already in the style of the button.
        let plain = node.tag != "button" || !looks[..4].iter().any(gradient);
        if plain {
            looks[..4]
                .iter_mut()
                .for_each(|look| look.background = None);
        }
        // `DisabledStyle` has the color.
        looks[3].color = None;
        if (node.tag == "button" || node.is_check()) && looks.iter().any(Look::any) {
            let fields = ["normal", "hover", "pressed", "disabled", "checked"]
                .into_iter()
                .zip(&looks)
                .filter(|(_, look)| look.any())
                .map(|(name, look)| {
                    let name = format_ident!("{name}");
                    let background = option(look.background.as_ref().map(paint));
                    let (border, color) = (option(look.border), option(look.color));
                    let scale = option(look.scale);
                    quote!(#name: ::fused::prelude::StateStyle {
                        background: #background, border: #border, color: #color, scale: #scale,
                    })
                });
            code.extend(quote!(.state_styles(::fused::prelude::StateStyles {
                #(#fields,)* ..::core::default::Default::default()
            })));
        }
        if style.cut == Some(true) {
            code.extend(quote!(.cut_corners()));
        }
        if let Some(raw) = node.opacity {
            let mut value: Expr = self.parse(raw)?;
            let mut reads = Reads::new(&self.bindings);
            reads.visit_expr_mut(&mut value);
            let captures = reads.capture();
            code.extend(quote!(.bound_opacity({#captures move || #value})));
        } else if let Some(opacity) = style.opacity {
            code.extend(quote!(.opacity(#opacity)));
        }
        let easing = |points: [f32; 4]| quote!(::fused::prelude::Easing([#(#points),*]));
        if let Some(Some(transition)) = style.transition {
            let (seconds, easing) = (transition.seconds, easing(transition.easing));
            code.extend(quote!(.transition(::fused::prelude::Transition {
                seconds: #seconds, easing: #easing,
            })));
        }
        if let Some(Some(animation)) = &style.animation {
            let name = &animation.name;
            let Some(frames) = self.rules.keyframes.get(name) else {
                return Err(Error::at(
                    node.offset,
                    format!("this component has no @keyframes {name}"),
                ));
            };
            let frames = frames.iter().map(|(at, opacity, (x, y), scale)| {
                quote!(::fused::prelude::Keyframe {
                    at: #at, opacity: #opacity, shift: (#x, #y), scale: #scale,
                })
            });
            let (seconds, easing) = (animation.timing.seconds, easing(animation.timing.easing));
            let (delay, alternate) = (animation.delay, animation.alternate);
            let count = option(animation.count);
            code.extend(quote!(.animation(::fused::prelude::Animation {
                frames: ::std::vec![#(#frames),*], seconds: #seconds, delay: #delay,
                count: #count, alternate: #alternate, easing: #easing,
            })));
        }
        Ok(code)
    }
}
