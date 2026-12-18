use crate::{
    Error, Output, Result, location,
    parser::{Component, Node, Part},
    style::{Rules, Style},
};
use fused_style::{Distribution, Leading, Length, Overflow, Placement, TextAlign, Wrap};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use syn::{Expr, Item, Pat, Stmt, spanned::Spanned, visit_mut::VisitMut};
mod component;
mod handler;
use handler::Handler;

fn length(length: Length) -> TokenStream {
    match length {
        Length::Auto => quote!(::fused::prelude::Length::Auto),
        Length::Px(value) => quote!(::fused::prelude::Length::Px(#value)),
        Length::Percent(value) => quote!(::fused::prelude::Length::Percent(#value)),
    }
}

fn dimension(opt: Option<Length>) -> TokenStream {
    length(opt.unwrap_or_default())
}

fn overflow(mode: Option<Overflow>) -> TokenStream {
    let variant = match mode.unwrap_or_default() {
        Overflow::Visible => quote!(Visible),
        Overflow::Hidden => quote!(Hidden),
        Overflow::Scroll => quote!(Scroll),
        Overflow::Auto => quote!(Auto),
        Overflow::Clip => quote!(Clip),
    };
    quote!(::fused::prelude::Overflow::#variant)
}

fn placement(value: Placement) -> TokenStream {
    let variant = match value {
        Placement::Start => quote!(Start),
        Placement::Center => quote!(Center),
        Placement::End => quote!(End),
        Placement::Stretch => quote!(Stretch),
    };
    quote!(::fused::prelude::Placement::#variant)
}

fn distribution(value: Distribution) -> TokenStream {
    let variant = match value {
        Distribution::Start => quote!(Start),
        Distribution::Center => quote!(Center),
        Distribution::End => quote!(End),
        Distribution::Stretch => quote!(Stretch),
        Distribution::SpaceBetween => quote!(SpaceBetween),
        Distribution::SpaceAround => quote!(SpaceAround),
        Distribution::SpaceEvenly => quote!(SpaceEvenly),
    };
    quote!(::fused::prelude::Distribution::#variant)
}

fn wrap_kind(value: Wrap) -> TokenStream {
    let variant = match value {
        Wrap::NoWrap => quote!(NoWrap),
        Wrap::Wrap => quote!(Wrap),
        Wrap::WrapReverse => quote!(WrapReverse),
    };
    quote!(::fused::prelude::Wrap::#variant)
}

fn text_align(value: TextAlign) -> TokenStream {
    let variant = match value {
        TextAlign::Left => quote!(Left),
        TextAlign::Center => quote!(Center),
        TextAlign::Right => quote!(Right),
        TextAlign::Start => quote!(Start),
        TextAlign::End => quote!(End),
        TextAlign::Justify => quote!(Justify),
    };
    quote!(::fused::prelude::TextAlign::#variant)
}

fn leading(value: Leading) -> TokenStream {
    match value {
        Leading::Ratio(ratio) => {
            quote!(::fused::prelude::LineHeight::FontSizeRelative(#ratio))
        }
        Leading::Absolute(px) => quote!(::fused::prelude::LineHeight::Absolute(#px)),
    }
}

/// Join wrapped source lines with one space. Spacing within a line and line
/// breaks produced by Rust expressions are intentional and stay untouched.
fn join_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_whitespace()) {
        out.push_str(&rest[..start]);
        let tail = rest[start..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        let gap = &rest[start..rest.len() - tail.len()];
        out.push_str(if gap.contains('\n') { " " } else { gap });
        rest = tail;
    }
    out + rest
}

#[derive(Default, Clone)]
struct Bindings {
    inputs: Vec<TokenStream>,
    events: Vec<Ident>,
    // true denotes writable state; derived values are read-only.
    fields: BTreeMap<String, bool>,
    handlers: BTreeMap<String, TokenStream>,
}

struct Reads<'a> {
    bindings: &'a Bindings,
    used: BTreeSet<Ident>,
}

impl VisitMut for Reads<'_> {
    fn visit_expr_mut(&mut self, e: &mut Expr) {
        if let Expr::Path(path) = e
            && let Some(id) = path.path.get_ident()
            && self.bindings.fields.contains_key(&id.to_string())
        {
            self.used.insert(id.clone());
            *e = syn::parse_quote!(#id.get());
        } else {
            syn::visit_mut::visit_expr_mut(self, e)
        }
    }
    fn visit_macro_mut(&mut self, mac: &mut syn::Macro) {
        let bindings = self.bindings;
        handler::visit_macro(mac, &|name| bindings.fields.contains_key(name), &mut |e| {
            self.visit_expr_mut(e)
        });
    }
}

impl<'a> Reads<'a> {
    fn new(bindings: &'a Bindings) -> Self {
        Self {
            bindings,
            used: BTreeSet::new(),
        }
    }
    fn capture(&self) -> TokenStream {
        let names = &self.used;
        quote!(#(let #names=#names.clone();)*)
    }
}

struct Generator<'a> {
    source: &'a str,
    rules: Rules,
    bindings: Bindings,
    next: usize,
    line: usize,
    output: Output,
}

impl Generator<'_> {
    fn emit(&mut self, at: usize, tokens: TokenStream) {
        let (row, col) = location(self.source, at);
        let code = tokens.to_string();
        writeln!(self.output.map, "{} {row} {col}", self.line).unwrap();
        self.line += 1 + code.matches('\n').count();
        writeln!(self.output.rust, "{code}").unwrap();
    }

    fn script(&mut self, script: &str) -> Result<()> {
        let base = script.as_ptr() as usize - self.source.as_ptr() as usize;
        let pos = |span: proc_macro2::Span| base + span.byte_range().start.saturating_sub(1);
        let block = syn::parse_str::<syn::Block>(&format!("{{{script}\n}}"))
            .map_err(|e| Error::at(pos(e.span()), e.to_string()))?;
        let mut functions = vec![];
        for stmt in block.stmts {
            let at = pos(stmt.span());
            let invalid = || {
                Error::at(
                    at,
                    "expected let name = state(expr), derived(expr), or fn handler()",
                )
            };
            match stmt {
                Stmt::Local(local) => {
                    let (pattern, ty) = match local.pat {
                        Pat::Type(p) => (*p.pat, Some(p.ty)),
                        p => (p, None),
                    };
                    let Pat::Ident(name) = pattern else {
                        return Err(invalid());
                    };
                    let id = name.ident;
                    let init = local.init.ok_or_else(invalid)?;
                    let Expr::Call(call) = *init.expr else {
                        return Err(invalid());
                    };
                    let Expr::Path(kind) = *call.func else {
                        return Err(invalid());
                    };
                    if call.args.is_empty()
                        && (kind.path.is_ident("prop")
                            || kind.path.is_ident("binding")
                            || kind.path.is_ident("event"))
                    {
                        self.input(at, id, ty.as_deref(), &kind.path)?;
                        continue;
                    }
                    if ty.is_some() {
                        return Err(invalid());
                    }
                    if call.args.len() != 1
                        || self.bindings.fields.contains_key(&id.to_string())
                        || self.bindings.handlers.contains_key(&id.to_string())
                        || id.to_string().starts_with("__fused")
                    {
                        return Err(invalid());
                    }
                    let mut value = call.args[0].clone();
                    let writable = kind.path.is_ident("state");
                    let code = if writable {
                        quote!(::fused::prelude::Signal::new(#value))
                    } else if kind.path.is_ident("derived") {
                        let mut reads = Reads::new(&self.bindings);
                        reads.visit_expr_mut(&mut value);
                        let captures = reads.capture();
                        quote!({#captures ::fused::prelude::Memo::new(move||#value)})
                    } else {
                        return Err(invalid());
                    };
                    self.emit(at, quote!(let #id=#code;));
                    self.bindings.fields.insert(id.to_string(), writable);
                }
                Stmt::Item(Item::Fn(f)) => functions.push(f),
                _ => return Err(invalid()),
            }
        }
        for mut f in functions {
            let at = pos(f.span());
            let name = f.sig.ident.to_string();
            if name == "init" && !f.sig.inputs.is_empty() {
                return Err(Error::at(at, "init takes no arguments"));
            }
            if f.sig.inputs.len() > 1
                || f.sig.asyncness.is_some()
                || !matches!(f.sig.output, syn::ReturnType::Default)
                || self.bindings.handlers.contains_key(&name)
                || self.bindings.fields.contains_key(&name)
            {
                return Err(Error::at(
                    at,
                    "expected a synchronous handler with zero or one argument",
                ));
            }
            let args = &f.sig.inputs;
            if let Some(arg) = args.first() {
                let syn::FnArg::Typed(arg) = arg else {
                    return Err(Error::at(at, "expected a typed handler parameter"));
                };
                let Pat::Ident(param) = arg.pat.as_ref() else {
                    return Err(Error::at(at, "expected a named handler parameter"));
                };
                if self.bindings.fields.contains_key(&param.ident.to_string())
                    || self.bindings.events.contains(&param.ident)
                {
                    return Err(Error::at(
                        at,
                        "handler parameter shadows a component binding",
                    ));
                }
            }
            let mut handler = Handler::new(&self.bindings, base);
            for stmt in &mut f.block.stmts {
                handler.visit_stmt_mut(stmt);
            }
            let captures = handler.finish()?;
            let block = &f.block;
            self.bindings.handlers.insert(
                name,
                quote!({#captures move|#args|::fused::prelude::batch(||#block)}),
            );
        }
        Ok(())
    }

    fn node(&mut self, node: &Node, parent: Style) -> Result<Ident> {
        let (id, at, code) = self.expression(node, parent)?;
        self.emit(at, quote!(let #id=#code;));
        Ok(id)
    }

    fn expression(&mut self, node: &Node, parent: Style) -> Result<(Ident, usize, TokenStream)> {
        let style = self.rules.resolve(node, parent.clone());
        let container_only = |set: bool, what: &str| {
            (node.tag != "div" && set)
                .then(|| Error::at(node.offset, format!("{what} requires a div")))
        };
        if let Some(error) = container_only(
            style.row.is_some()
                || style.gap.is_some()
                || style.gap_column.is_some()
                || style.gap_row.is_some()
                || style.wrap.is_some()
                || style.align_content.is_some(),
            "gap, flex-direction, flex-wrap and align-content",
        ) {
            return Err(error);
        }
        if node.tag != "div" && (style.align.is_some() || style.justify.is_some()) {
            return Err(Error::at(
                node.offset,
                "align-items and justify-content require a div",
            ));
        }
        if !matches!(node.tag, "div" | "input") && style.padding.any() {
            return Err(Error::at(node.offset, "padding requires a div or an input"));
        }
        if matches!(node.tag, "div" | "input")
            && (style.text_align.is_some()
                || style.font_weight.is_some()
                || style.font_family.is_some()
                || style.line_height.is_some()
                || style.letter_spacing.is_some()
                || style.text_underline.is_some()
                || style.text_strike.is_some()
                || style.text_nowrap.is_some())
        {
            return Err(Error::at(
                node.offset,
                "text properties require a text element",
            ));
        }
        if node.tag != "input" && style.focus.is_some() {
            return Err(Error::at(
                node.offset,
                "a :focus background requires an input",
            ));
        }
        if !matches!(node.tag, "input" | "button") && style.outline.is_some() {
            return Err(Error::at(
                node.offset,
                "outline-color requires an input or a button",
            ));
        }
        if node.tag != "button" && (style.hover.is_some() || style.active.is_some()) {
            return Err(Error::at(
                node.offset,
                format!(":hover and :active require a button, found <{}>", node.tag),
            ));
        }
        if !matches!(node.tag, "button" | "input")
            && style.background.is_none()
            && style.overflow_x.is_none()
            && style.overflow_y.is_none()
            && style.radius.is_some_and(|radius| radius > 0.)
        {
            self.output.warnings.push(Error::at(
                node.offset,
                format!(
                    "border-radius on <{}> has no effect without a background",
                    node.tag
                ),
            ));
        }
        let id = format_ident!("__fused_node_{}", self.next);
        self.next += 1;
        let width = dimension(style.width);
        let size = style.font.unwrap_or(16.);
        let height = dimension(style.height);
        if node.tag != "div" && (style.overflow_x.is_some() || style.overflow_y.is_some()) {
            return Err(Error::at(node.offset, "overflow requires a div"));
        }
        let color = style.color.unwrap_or(0);
        let element = quote!(::fused::prelude::Element);
        let mut at = node.offset;
        let mut code = if let Some(directive) = node.directive {
            self.control(node, directive, parent)?
        } else if node.tag == "slot" {
            quote!((__fused_slot)())
        } else if node.tag.as_bytes()[0].is_ascii_uppercase() {
            self.component(node, parent)?
        } else if node.tag == "div" {
            let children = node
                .children
                .iter()
                .map(|child| self.node(child, style.clone()))
                .collect::<Result<Vec<_>>>()?;
            let gap = style.gap.unwrap_or_default();
            let group = if style.row == Some(true) {
                quote!(row)
            } else {
                quote!(column)
            };
            let mut code = quote!(#element::#group([#(#children),*],#gap));
            if style.padding.any() {
                let padding = style.padding.resolve();
                code = quote!(#code.padded_sides(#(#padding),*));
            }
            if let Some(align) = style.align {
                let align = placement(align);
                code = quote!(#code.align_items(#align));
            }
            if let Some(justify) = style.justify {
                let justify = distribution(justify);
                code = quote!(#code.justify_content(#justify));
            }
            if let Some(align) = style.align_content {
                let align = distribution(align);
                code = quote!(#code.align_content(#align));
            }
            if let Some(wrap) = style.wrap {
                let wrap = wrap_kind(wrap);
                code = quote!(#code.flex_wrap(#wrap));
            }
            let column = style.gap_column.unwrap_or(gap);
            let row = style.gap_row.unwrap_or(gap);
            if (column, row) != (gap, gap) {
                code = quote!(#code.gap_axes(#column,#row));
            }
            if let Some(background) = style.background {
                let radius = style.radius.unwrap_or_default();
                code = quote!(#code.surface(#background,#radius));
            }
            if style.overflow_x.is_some() || style.overflow_y.is_some() {
                let x = overflow(style.overflow_x);
                let y = overflow(style.overflow_y);
                code = quote!(#code.overflow(#x,#y));
            }
            quote!(#code.dimensions(#width,#height))
        } else if node.tag == "input" {
            self.input_element(node, style.clone())?
        } else {
            let mut reads = Reads::new(&self.bindings);
            let mut pattern = String::new();
            // `format!` treats braces as placeholders, so literal braces in
            // the text must be doubled in the pattern used for interpolation.
            let mut format_pattern = String::new();
            let mut expressions = Vec::new();
            for part in &node.text {
                match part {
                    Part::Static(text) => {
                        let text = join_lines(text);
                        pattern.push_str(&text);
                        format_pattern.push_str(&text.replace('{', "{{").replace('}', "}}"));
                    }
                    Part::Expr(raw) => {
                        at = raw.as_ptr() as usize - self.source.as_ptr() as usize;
                        let mut expr = syn::parse_str::<Expr>(raw)
                            .map_err(|e| Error::at(at, e.to_string()))?;
                        reads.visit_expr_mut(&mut expr);
                        expressions.push(expr);
                        pattern.push_str("{}");
                        format_pattern.push_str("{}");
                    }
                }
            }
            let pattern = pattern.trim();
            let format_pattern = format_pattern.trim();
            if node.tag == "button" {
                if !expressions.is_empty() {
                    return Err(Error::at(at, "button labels must be static"));
                }
                let action = self
                    .bindings
                    .handlers
                    .get(node.click.unwrap_or(""))
                    .ok_or_else(|| {
                        Error::at(
                            at,
                            "button needs onclick={handler} with a declared function",
                        )
                    })?;
                let outline = style.outline.map(|color| quote!(.outline(#color)));
                let normal = style.background.unwrap_or(0xe4492b);
                let hover = style.hover.unwrap_or(normal);
                let pressed = style.active.unwrap_or(hover);
                let radius = style.radius.unwrap_or_default();
                quote!(#element::button(#pattern,#size,#color,(0.,0.),::fused::prelude::ButtonStyle{normal:#normal,hover:#hover,pressed:#pressed,radius:#radius},#action).dimensions(#width,#height) #outline)
            } else {
                let mut code = if expressions.is_empty() {
                    quote!(#element::label(#pattern,#size,#color,(0.,0.)).dimensions(#width,#height))
                } else {
                    let captures = reads.capture();
                    let text = if let [expr] = expressions.as_slice()
                        && format_pattern == "{}"
                    {
                        quote!(::std::string::ToString::to_string(&(#expr)))
                    } else {
                        quote!(format!(#format_pattern,#(#expressions),*))
                    };
                    quote!({#captures #element::bound_text(move||#text,#size,#color,(0.,0.)).dimensions(#width,#height)})
                };
                if let Some(background) = style.background {
                    let radius = style.radius.unwrap_or_default();
                    code = quote!(#code.surface(#background,#radius));
                }
                code
            }
        };
        // Box-level properties apply to every element kind.
        if style.margin.any() {
            let margin = style.margin.resolve().map(length);
            code = quote!(#code.margin(#(#margin),*));
        }
        if style.min_width.is_some() || style.min_height.is_some() {
            let width = dimension(style.min_width);
            let height = dimension(style.min_height);
            code = quote!(#code.min_size(#width,#height));
        }
        if style.max_width.is_some() || style.max_height.is_some() {
            let width = dimension(style.max_width);
            let height = dimension(style.max_height);
            code = quote!(#code.max_size(#width,#height));
        }
        if let Some(shrink) = style.shrink {
            code = quote!(#code.shrink(#shrink));
        }
        if let Some(basis) = style.basis {
            let basis = length(basis);
            code = quote!(#code.flex_basis(#basis));
        }
        if let Some(align) = style.align_self {
            let align = placement(align);
            code = quote!(#code.align_self(#align));
        }
        if let Some(aspect) = style.aspect {
            code = quote!(#code.aspect_ratio(#aspect));
        }
        if style.display_none == Some(true) {
            code = quote!(#code.display_none());
        }
        if let Some(grow) = style.grow {
            code = quote!(#code.grow(#grow));
        }
        if let Some(width) = style.outline_width.filter(|width| *width > 0.) {
            let color = style.outline_color.or(style.color).unwrap_or(0);
            code = quote!(#code.outline_box(#width,#color));
        }
        // Text properties restyle label content; they are rejected on
        // containers and inputs during validation above.
        if let Some(align) = style.text_align {
            let align = text_align(align);
            code = quote!(#code.text_align(#align));
        }
        if let Some(weight) = style.font_weight {
            code = quote!(#code.font_weight(#weight));
        }
        if let Some(family) = &style.font_family {
            code = quote!(#code.font_family(#family));
        }
        if let Some(value) = style.line_height {
            let value = leading(value);
            code = quote!(#code.line_height(#value));
        }
        if let Some(spacing) = style.letter_spacing {
            code = quote!(#code.letter_spacing(#spacing));
        }
        if style.text_underline.is_some() || style.text_strike.is_some() {
            let underline = style.text_underline.unwrap_or(false);
            let strike = style.text_strike.unwrap_or(false);
            code = quote!(#code.text_decoration(#underline,#strike));
        }
        if style.text_nowrap == Some(true) {
            code = quote!(#code.text_nowrap());
        }
        // Inputs draw their border inside the field; every other element
        // strokes it around its bounds. A missing color falls back to the
        // text color, like CSS `currentColor`.
        if node.tag != "input" {
            let edges = style.border.resolve(style.color);
            if edges.iter().any(Option::is_some) {
                if let Some((width, color)) = edges[0]
                    && edges.iter().all(|edge| *edge == edges[0])
                {
                    code = quote!(#code.bordered(#width,#color));
                } else {
                    let edges = edges.map(|edge| match edge {
                        Some((width, color)) => {
                            quote!(::core::option::Option::Some((#width,#color)))
                        }
                        None => quote!(::core::option::Option::None),
                    });
                    code = quote!(#code.border_sides([#(#edges),*]));
                }
            }
        }
        Ok((id, at, code))
    }
}

pub fn generate(source: &str, c: Component) -> Result<Output> {
    generate_named(source, c, None)
}

pub(crate) fn generate_named(source: &str, c: Component, name: Option<&str>) -> Result<Output> {
    let rules = Rules::parse(
        c.style,
        c.style.as_ptr() as usize - source.as_ptr() as usize,
    )?;
    let background = rules
        .resolve(&c.root, Style::default())
        .background
        .unwrap_or(0xffffff);
    let mut g = Generator {
        source,
        rules,
        bindings: Bindings::default(),
        next: 0,
        // The generated header spans two lines in both entry and component
        // output (components keep the `use` line inside `build`).
        line: 3,
        // Rewritten handlers trip style lints that their author cannot fix.
        output: Output {
            rust: "#[allow(clippy::complexity, clippy::style)] pub fn app() -> ::fused::prelude::Ui {\n#[allow(unused_imports)] use ::fused::prelude::*;\n".into(),
            map: String::new(),
            warnings: Vec::new(),
        },
    };
    g.script(c.script)?;
    if let Some(name) = name {
        let props = format_ident!("__Fused{}", name);
        let fields = &g.bindings.inputs;
        let slot = if c.root.has_slot() {
            quote!(__fused_slot: ::std::rc::Rc<dyn Fn() -> ::fused::prelude::Element>)
        } else {
            quote!()
        };
        let unpack = if c.root.has_slot() {
            "let __fused_slot=self.__fused_slot;"
        } else {
            ""
        };
        let header = quote!(struct #props{#(#fields,)* #slot});
        let signature = format!(
            "{header} #[allow(clippy::complexity, clippy::style)] impl {props} {{ fn build(self) -> ::fused::prelude::Element {{ {unpack}\n"
        );
        let end = g.output.rust.find('\n').unwrap() + 1;
        g.output.rust.replace_range(..end, &signature);
    } else if !g.bindings.inputs.is_empty() {
        return Err(Error::at(0, "entry component cannot have props"));
    }
    if name.is_some() {
        let init = g.bindings.handlers.get("init").cloned();
        let (_, at, expr) = g.expression(&c.root, Style::default())?;
        match init {
            Some(handler) => g.emit(at, quote!({ (#handler)(); #expr })),
            None => g.emit(at, expr),
        }
        g.output.rust.push_str("}}\n");
        g.output.warnings.extend(g.rules.unmatched());
        return Ok(g.output);
    }
    let root = g.node(&c.root, Style::default())?;
    let init = g.bindings.handlers.get("init").cloned();
    let ui = quote!(::fused::prelude::Ui::new(#root,#background));
    let ui = match init {
        Some(init) => quote!({ let __fused_ui = #ui; (#init)(); __fused_ui }),
        None => ui,
    };
    g.emit(c.root.offset, ui);
    g.output.rust.push_str("}\n");
    g.output.warnings.extend(g.rules.unmatched());
    Ok(g.output)
}
