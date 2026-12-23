use crate::{
    Error, Output, Result,
    parser::{Component, Node, Part},
    style::{Look, Rules, Style},
};
use fused_style::{
    Distribution, GradientShape, Leading, Length, ObjectFit, Overflow, Paint, Placement, TextAlign,
    Wrap,
};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use syn::{Expr, Item, Pat, Stmt, spanned::Spanned, visit_mut::VisitMut};
mod component;
mod effects;
mod handler;
mod image;
mod printer;
use handler::Handler;
use printer::Printer;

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

/// An expression that makes a string from a pattern and its values.
fn interpolate(expressions: &[Expr], pattern: &str) -> TokenStream {
    match expressions {
        [expr] if pattern == "{}" => quote!(::std::string::ToString::to_string(&(#expr))),
        _ => quote!(format!(#pattern,#(#expressions),*)),
    }
}

#[derive(Default, Clone)]
struct Bindings {
    inputs: Vec<TokenStream>,
    // true denotes writable state; derived values are read-only.
    fields: BTreeMap<String, bool>,
    // Handlers and events; true when they take an argument.
    handlers: BTreeMap<String, bool>,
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
    /// Statements of the function being generated, with source offsets.
    statements: Vec<(usize, TokenStream)>,
    warnings: Vec<Error>,
    /// Directory of the component, for files it refers to.
    directory: &'a Path,
    files: Vec<PathBuf>,
    /// Whether `__fused_color`, the text color around a component or a slot,
    /// exists where the code is generated.
    inherits: bool,
}

/// A handler body waiting for the handlers it calls.
struct Function {
    at: usize,
    code: TokenStream,
    /// Called handlers with the offset of the first call.
    calls: BTreeMap<String, usize>,
}

impl Generator<'_> {
    /// Text color of an element, which can come from outside the component.
    fn color(&self, color: Option<u32>) -> TokenStream {
        match color {
            Some(color) => quote!(#color),
            None if self.inherits => quote!(__fused_color.unwrap_or(0)),
            None => quote!(0u32),
        }
    }

    /// The text color handed to a component or a slot, if any rule sets it.
    fn passed_color(&self, color: Option<u32>) -> TokenStream {
        match color {
            Some(color) => quote!(::core::option::Option::Some(#color)),
            None if self.inherits => quote!(__fused_color),
            None => quote!(::core::option::Option::None),
        }
    }

    fn emit(&mut self, at: usize, tokens: TokenStream) {
        self.statements.push((at, tokens));
    }

    /// Statements emitted since there were `start` of them.
    fn take_since(&mut self, start: usize) -> TokenStream {
        self.statements
            .drain(start..)
            .map(|(_, tokens)| tokens)
            .collect()
    }

    /// Offset of a slice of the source.
    fn offset(&self, text: &str) -> usize {
        let offset = (text.as_ptr() as usize).wrapping_sub(self.source.as_ptr() as usize);
        if offset > self.source.len() {
            0
        } else {
            offset
        }
    }

    /// Parse a slice of the source so that spans hold source offsets.
    fn parse<T: syn::parse::Parse>(&self, text: &str) -> Result<T> {
        parse_at(self.offset(text), "", text)
    }

    /// A closure that calls the handler or event named by an attribute.
    fn action(&self, name: &str) -> Result<Option<TokenStream>> {
        let Some(argument) = self.bindings.handlers.get(name) else {
            return Ok(None);
        };
        let id: Ident = self.parse(name)?;
        Ok(Some(if *argument {
            quote!({ let #id = #id.clone(); move |__fused_value| #id(__fused_value) })
        } else {
            quote!({ let #id = #id.clone(); move || #id() })
        }))
    }

    /// Like `action`, for attributes that call the handler without a value.
    fn plain_action(&self, at: usize, name: &str, missing: &str) -> Result<TokenStream> {
        if self.bindings.handlers.get(name) == Some(&true) {
            return Err(Error::at(
                at,
                format!("`{name}` takes an argument, but this element does not pass one"),
            ));
        }
        self.action(name)?.ok_or_else(|| Error::at(at, missing))
    }

    /// Emit handlers so that each one follows the handlers it calls.
    fn functions(&mut self, mut functions: BTreeMap<String, Function>) -> Result<()> {
        fn visit(
            g: &mut Generator,
            functions: &mut BTreeMap<String, Function>,
            path: &mut Vec<String>,
            name: &str,
            at: usize,
        ) -> Result<()> {
            if let Some(start) = path.iter().position(|caller| caller == name) {
                let cycle = path[start..].join("` -> `");
                return Err(Error::at(
                    at,
                    format!("handlers cannot call each other in a cycle: `{cycle}` -> `{name}`"),
                ));
            }
            let Some(function) = functions.get(name) else {
                return Ok(());
            };
            path.push(name.to_owned());
            for (call, at) in function.calls.clone() {
                visit(g, functions, path, &call, at)?;
            }
            path.pop();
            let function = functions.remove(name).expect("visited once");
            g.emit(function.at, function.code);
            Ok(())
        }
        while let Some(name) = functions.keys().next().cloned() {
            visit(self, &mut functions, &mut Vec::new(), &name, 0)?;
        }
        Ok(())
    }

    fn script(&mut self, script: &str) -> Result<()> {
        if script.trim().is_empty() {
            return Ok(());
        }
        let block: syn::Block = parse_at(self.offset(script) - 1, "{", &format!("{script}\n}}"))?;
        let pos = |span: proc_macro2::Span| span.byte_range().start;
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
        // Register every name first: handlers can call ones declared later.
        for f in &functions {
            let at = pos(f.span());
            let name = f.sig.ident.to_string();
            if name == "init" && !f.sig.inputs.is_empty() {
                return Err(Error::at(at, "init takes no arguments"));
            }
            if f.sig.inputs.len() > 1
                || f.sig.asyncness.is_some()
                || !matches!(f.sig.output, syn::ReturnType::Default)
                || self.bindings.fields.contains_key(&name)
                || name.starts_with("__fused")
                || self
                    .bindings
                    .handlers
                    .insert(name, !f.sig.inputs.is_empty())
                    .is_some()
            {
                return Err(Error::at(
                    at,
                    "expected a synchronous handler with zero or one argument",
                ));
            }
        }
        let mut bodies = BTreeMap::new();
        for mut f in functions {
            let at = pos(f.span());
            let args = &f.sig.inputs;
            let mut handler = Handler::new(&self.bindings);
            if let Some(arg) = args.first() {
                let syn::FnArg::Typed(arg) = arg else {
                    return Err(Error::at(at, "expected a typed handler parameter"));
                };
                let Pat::Ident(param) = arg.pat.as_ref() else {
                    return Err(Error::at(at, "expected a named handler parameter"));
                };
                if self.bindings.fields.contains_key(&param.ident.to_string()) {
                    return Err(Error::at(
                        at,
                        "handler parameter shadows a component binding",
                    ));
                }
                handler.shadow(&param.ident);
            }
            for stmt in &mut f.block.stmts {
                handler.visit_stmt_mut(stmt);
            }
            let (captures, calls) = handler.finish()?;
            let (id, block) = (&f.sig.ident, &f.block);
            let code = quote!(let #id = ::std::rc::Rc::new({
                #captures move |#args| ::fused::prelude::batch(|| #block)
            }););
            bodies.insert(id.to_string(), Function { at, code, calls });
        }
        self.functions(bodies)
    }

    fn node(&mut self, node: &Node, parent: Style) -> Result<Ident> {
        let (id, at, code) = self.expression(node, parent)?;
        self.emit(at, quote!(let #id=#code;));
        Ok(id)
    }

    fn expression(&mut self, node: &Node, parent: Style) -> Result<(Ident, usize, TokenStream)> {
        let style = self.rules.resolve(node, parent.clone());
        let container_only = |set: bool, what: &str| {
            // Only a button that holds elements arranges them, but this can come from a class
            // that is shared with such a button.
            (!node.is_container() && node.tag != "button" && set)
                .then(|| Error::at(node.offset, format!("{what} requires a div or a label")))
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
        if !node.is_container()
            && node.tag != "button"
            && (style.align.is_some() || style.justify.is_some())
        {
            return Err(Error::at(
                node.offset,
                "align-items and justify-content require a div or a label",
            ));
        }
        let text_input = node.is_text_input();
        let select = node.tag == "select";
        self.check_looks(node, &style)?;
        let text = matches!(node.tag, "p" | "span" | "h1" | "button");
        if !(node.is_container() || text_input || select || text) && style.padding.any() {
            return Err(Error::at(
                node.offset,
                "padding requires a div, text, a button, a list or a text input",
            ));
        }
        if (node.is_container() || matches!(node.tag, "input" | "textarea" | "select" | "img"))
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
        if !text_input && style.focus.is_some() {
            return Err(Error::at(
                node.offset,
                "a :focus background requires a text input",
            ));
        }
        let control = matches!(node.tag, "input" | "textarea" | "select" | "button");
        if !control && style.outline.is_some() {
            return Err(Error::at(
                node.offset,
                "outline-color requires an input or a button",
            ));
        }
        if !control && style.disabled.any() {
            return Err(Error::at(
                node.offset,
                format!(
                    ":disabled requires a button or an input, found <{}>",
                    node.tag
                ),
            ));
        }
        if node.tag != "img" && style.fit.is_some() {
            return Err(Error::at(node.offset, "object-fit requires an image"));
        }
        if !(node.is_check() || node.range || select) && style.accent.is_some() {
            return Err(Error::at(
                node.offset,
                "accent-color requires a checkbox, a radio button, a slider or a list",
            ));
        }
        if !matches!(node.tag, "button" | "input" | "textarea" | "select" | "img")
            && style.background.is_none()
            && !style.border.resolve(None).iter().any(Option::is_some)
            && style.overflow_x.is_none()
            && style.overflow_y.is_none()
            && style.radius.is_some_and(|radius| radius > 0.)
        {
            self.warnings.push(Error::at(
                node.offset,
                format!(
                    "border-radius on <{}> has no effect without a background",
                    node.tag
                ),
            ));
        }
        if node.radio && style.radius.is_some() {
            self.warnings.push(Error::at(
                node.offset,
                "border-radius has no effect on a radio button, which is always round",
            ));
        }
        let id = format_ident!("__fused_node_{}", self.next);
        self.next += 1;
        let width = dimension(style.width);
        let size = style.font.unwrap_or(16.);
        let height = dimension(style.height);
        if node.tag != "div"
            && (style.overflow_x.is_some()
                || style.overflow_y.is_some()
                || style.scrollbar.is_some())
        {
            return Err(Error::at(
                node.offset,
                "overflow and scrollbar-color require a div",
            ));
        }
        let color = self.color(style.color);
        let element = quote!(::fused::prelude::Element);
        let mut at = node.offset;
        let mut code = if let Some(directive) = node.directive {
            self.control(node, directive, parent)?
        } else if node.tag == "slot" {
            let color = self.passed_color(style.color);
            quote!((__fused_slot)(#color))
        } else if node.tag.as_bytes()[0].is_ascii_uppercase() {
            self.component(node, parent)?
        } else if node.is_container() {
            let label = node.tag == "label";
            let children = node
                .children
                .iter()
                .map(|child| self.node(child, style.clone()))
                .collect::<Result<Vec<_>>>()?;
            // A label is a row with a small gap, like a box next to its text.
            let gap = style.gap.unwrap_or(if label { 8. } else { 0. });
            // A button is as wide as an icon next to its text.
            let group = if style.row.unwrap_or(label || node.tag == "button") {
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
            if node.tag == "button" {
                let press = self.press(at, node, &style)?;
                code = quote!(#code #press);
            } else if let Some(background) = effects::background(&style) {
                code = quote!(#code #background);
            } else if let Some(radius) = style.radius {
                code = quote!(#code.rounded(#radius));
            }
            if style.overflow_x.is_some() || style.overflow_y.is_some() {
                let x = overflow(style.overflow_x);
                let y = overflow(style.overflow_y);
                code = quote!(#code.overflow(#x,#y));
            }
            if let Some(color) = style.scrollbar {
                code = quote!(#code.scrollbar_color(#color));
            }
            let label = label.then(|| quote!(.labelled()));
            quote!(#code.dimensions(#width,#height) #label)
        } else if node.tag == "canvas" {
            self.canvas(node, &style)?
        } else if node.tag == "img" {
            self.image(node, &style)?
        } else if node.is_check() {
            self.checkbox(node, &style)?
        } else if node.range {
            self.slider(node, &style)?
        } else if select {
            self.select(node, &style)?
        } else if text_input {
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
                        at = self.offset(raw);
                        let mut expr: Expr = self.parse(raw)?;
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
                let press = self.press(at, node, &style)?;
                let label = if expressions.is_empty() {
                    quote!(#element::label(#pattern,#size,#color,(0.,0.)))
                } else {
                    let captures = reads.capture();
                    let text = interpolate(&expressions, format_pattern);
                    quote!(#element::bound_text({#captures move||#text},#size,#color,(0.,0.)))
                };
                quote!(#label #press.dimensions(#width,#height))
            } else {
                let code = if expressions.is_empty() {
                    quote!(#element::label(#pattern,#size,#color,(0.,0.)).dimensions(#width,#height))
                } else {
                    let captures = reads.capture();
                    let text = interpolate(&expressions, format_pattern);
                    quote!({#captures #element::bound_text(move||#text,#size,#color,(0.,0.)).dimensions(#width,#height)})
                };
                let background = effects::background(&style);
                quote!(#code #background)
            }
        };
        if text && !node.is_container() && style.padding.any() {
            let padding = style.padding.resolve();
            code = quote!(#code.padded_sides(#(#padding),*));
        }
        if let Some(disabled) = node.disabled {
            let disabled = self.disabled(node, disabled, &style)?;
            code = quote!(#code #disabled);
        }
        let effects = self.effects(node, &style)?;
        code = quote!(#code #effects);
        // Box-level properties apply to every element kind.
        if node.inset.iter().any(Option::is_some) {
            let mut reads = Reads::new(&self.bindings);
            let mut sides = Vec::with_capacity(4);
            for (dynamic, fallback) in node
                .inset
                .into_iter()
                .zip(style.inset.resolve(Length::Auto))
            {
                if let Some(raw) = dynamic {
                    let mut expr = syn::parse_str(raw).map_err(|e| {
                        Error::at(self.offset(raw), format!("invalid inset expression: {e}"))
                    })?;
                    reads.visit_expr_mut(&mut expr);
                    sides.push(quote!(::fused::prelude::Length::Px(#expr)));
                } else {
                    sides.push(length(fallback));
                }
            }
            let captures = reads.capture();
            let absolute = style.absolute.unwrap_or(false);
            code = quote!(#code.bound_inset(#absolute,{#captures move||[#(#sides),*]}));
        } else if style.absolute.is_some() || style.inset.any() {
            let absolute = style.absolute.unwrap_or(false);
            let inset = style.inset.resolve(Length::Auto).map(length);
            code = quote!(#code.positioned(#absolute,[#(#inset),*]));
        }
        for (expressions, method, pixels) in [
            (node.dimensions, format_ident!("bound_dimensions"), true),
            (node.colors, format_ident!("bound_colors"), false),
        ] {
            if !expressions.iter().any(Option::is_some) {
                continue;
            }
            let mut reads = Reads::new(&self.bindings);
            let mut values = Vec::with_capacity(2);
            for raw in expressions {
                let Some(raw) = raw else {
                    values.push(quote!(::core::option::Option::None));
                    continue;
                };
                let mut expr = syn::parse_str(raw).map_err(|e| {
                    Error::at(self.offset(raw), format!("invalid style expression: {e}"))
                })?;
                reads.visit_expr_mut(&mut expr);
                values.push(if pixels {
                    quote!(::core::option::Option::Some(::fused::prelude::Length::Px(#expr)))
                } else {
                    quote!(::core::option::Option::Some(#expr))
                });
            }
            let captures = reads.capture();
            code = quote!(#code.#method({#captures move || [#(#values),*]}));
        }
        if style.margin.any() {
            let margin = style.margin.resolve(Length::Px(0.)).map(length);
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
            let color = self.color(style.outline_color.or(style.color));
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
        if !matches!(node.tag, "input" | "textarea" | "select") {
            let edges = style.border.resolve(style.color);
            if edges.iter().any(Option::is_some) {
                if let Some((width, color)) = edges[0]
                    && edges.iter().all(|edge| *edge == edges[0])
                {
                    let color = self.color(color);
                    code = quote!(#code.bordered(#width,#color));
                } else {
                    let edges = edges.map(|edge| match edge {
                        Some((width, color)) => {
                            let color = self.color(color);
                            quote!(::core::option::Option::Some((#width,#color)))
                        }
                        None => quote!(::core::option::Option::None),
                    });
                    code = quote!(#code.border_sides([#(#edges),*]));
                }
            }
        }
        if node.font.iter().any(Option::is_some) {
            let mut reads = Reads::new(&self.bindings);
            let mut values = Vec::with_capacity(node.font.len());
            for (index, raw) in node.font.into_iter().enumerate() {
                let Some(raw) = raw else {
                    values.push(quote!(None));
                    continue;
                };
                let mut expr = syn::parse_str(raw).map_err(|e| {
                    Error::at(self.offset(raw), format!("invalid font expression: {e}"))
                })?;
                reads.visit_expr_mut(&mut expr);
                values.push(if index == 0 {
                    quote!(Some(::std::string::String::from(#expr)))
                } else {
                    quote!(Some(#expr))
                });
            }
            let fields = [
                "family",
                "size",
                "line_height",
                "weight",
                "decoration",
                "italic",
            ]
            .map(|field| format_ident!("{field}"));
            let captures = reads.capture();
            code = quote!(#code.bound_font({#captures move || ::fused::prelude::FontOverrides {#(#fields: #values),*}}));
        }
        Ok((id, at, code))
    }
}

/// Parse text that starts at `offset` in the source. Padding makes every span
/// hold a source offset, which the printer turns into a source map.
fn parse_at<T: syn::parse::Parse>(offset: usize, open: &str, text: &str) -> Result<T> {
    syn::parse_str(&format!("{:offset$}{open}{text}", "")).map_err(|error| {
        // Errors at the end of the input have no position of their own.
        let at = error.span().byte_range().start;
        Error::at(at.max(offset), error.to_string())
    })
}

/// Generate a component stored in `directory`. The entry has no name.
pub(crate) fn generate(
    source: &str,
    c: Component,
    directory: &Path,
    name: Option<&str>,
) -> Result<Output> {
    let rules = Rules::parse(
        c.style,
        c.style.as_ptr() as usize - source.as_ptr() as usize,
    )?;
    let background =
        rules
            .resolve(&c.root, Style::default())
            .background
            .map_or(0xffffff, |paint| match paint {
                Paint::Color(color) => color & 0xffffff,
                // Only seen where the root does not reach the edge of the window.
                Paint::Gradient(gradient) => {
                    gradient.stops.last().map_or(0, |stop| stop.1 & 0xffffff)
                }
            });
    let mut g = Generator {
        source,
        rules,
        bindings: Bindings::default(),
        next: 0,
        statements: Vec::new(),
        warnings: Vec::new(),
        directory,
        files: Vec::new(),
        inherits: name.is_some(),
    };
    g.script(c.script)?;
    let init = g.bindings.handlers.contains_key("init");
    // Generated code trips style lints that the author cannot fix.
    const ALLOW: &str = "#[allow(unused_braces, unused_parens, clippy::complexity, clippy::style)]";
    let (header, footer) = if let Some(name) = name {
        let props = format_ident!("__Fused{}", name);
        let (slot, unpack) = if c.root.has_slot() {
            (
                quote!(__fused_slot: ::std::rc::Rc<dyn Fn(::core::option::Option<u32>) -> ::fused::prelude::Element>),
                "let __fused_slot=self.__fused_slot;",
            )
        } else {
            (quote!(), "")
        };
        let fields = std::mem::take(&mut g.bindings.inputs);
        let fields = quote!(struct #props{#(#fields,)* #slot});
        let (_, at, root) = g.expression(&c.root, Style::default())?;
        g.emit(
            at,
            if init {
                quote!({ init(); #root })
            } else {
                root
            },
        );
        (
            format!(
                "{fields} {ALLOW} impl {props} {{ \
                 #[allow(dead_code)] fn build(self) -> ::fused::prelude::Element {{ self.build_in(::core::option::Option::None) }} \
                 fn build_in(self, __fused_color: ::core::option::Option<u32>) -> ::fused::prelude::Element {{ {unpack}"
            ),
            "}}",
        )
    } else {
        if !g.bindings.inputs.is_empty() {
            return Err(Error::at(0, "entry component cannot have props"));
        }
        let root = g.node(&c.root, Style::default())?;
        let ui = quote!(::fused::prelude::Ui::new(#root,#background));
        let ui = if init {
            quote!({ let __fused_ui = #ui; init(); __fused_ui })
        } else {
            ui
        };
        g.emit(c.root.offset, ui);
        (
            format!("{ALLOW} pub fn app() -> ::fused::prelude::Ui {{"),
            "}",
        )
    };
    let mut printer = Printer {
        source,
        rust: format!("{header}\n#[allow(unused_imports)] use ::fused::prelude::*;\n"),
        map: String::new(),
    };
    for (at, tokens) in g.statements {
        printer.statement(at, tokens);
    }
    printer.rust.push_str(footer);
    printer.rust.push('\n');
    let mut warnings = g.warnings;
    warnings.extend(g.rules.unmatched());
    Ok(Output {
        rust: printer.rust,
        map: printer.map,
        files: g.files,
        warnings,
    })
}
