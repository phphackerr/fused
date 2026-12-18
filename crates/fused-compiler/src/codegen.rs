use crate::{
    Error, Output, Result, location,
    parser::{Component, Node, Part},
    style::{Rules, Style},
};
use fused_style::{Length, Overflow};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use syn::{Expr, Item, Pat, Stmt, spanned::Spanned, visit_mut::VisitMut};
mod component;

fn dimension(length: Option<Length>) -> TokenStream {
    match length.unwrap_or_default() {
        Length::Auto => quote!(::fused::prelude::Length::Auto),
        Length::Px(value) => quote!(::fused::prelude::Length::Px(#value)),
        Length::Percent(value) => quote!(::fused::prelude::Length::Percent(#value)),
    }
}

fn overflow(mode: Option<Overflow>) -> TokenStream {
    let variant = match mode.unwrap_or_default() {
        Overflow::Visible => quote!(Visible),
        Overflow::Hidden => quote!(Hidden),
        Overflow::Scroll => quote!(Scroll),
        Overflow::Auto => quote!(Auto),
    };
    quote!(::fused::prelude::Overflow::#variant)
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
        for f in functions {
            let at = pos(f.span());
            let name = f.sig.ident.to_string();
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
            let mut reads = Reads::new(&self.bindings);
            let mut body = TokenStream::new();
            for stmt in f.block.stmts {
                let at = pos(stmt.span());
                let invalid =
                    || Error::at(at, "expected an assignment to a writable state variable");
                let Stmt::Expr(expr, _) = stmt else {
                    return Err(invalid());
                };
                let (lhs, mut rhs, op) = match expr {
                    Expr::Call(mut call) => {
                        if let Expr::Path(path) = call.func.as_ref()
                            && let Some(id) = path.path.get_ident()
                            && self.bindings.events.contains(id)
                        {
                            reads.used.insert(id.clone());
                        }
                        for argument in &mut call.args {
                            reads.visit_expr_mut(argument)
                        }
                        body.extend(quote!(#call;));
                        continue;
                    }
                    Expr::Assign(a) => (a.left, a.right, None),
                    Expr::Binary(b)
                        if matches!(b.op, syn::BinOp::AddAssign(_) | syn::BinOp::SubAssign(_)) =>
                    {
                        (b.left, b.right, Some(b.op))
                    }
                    _ => return Err(invalid()),
                };
                let Expr::Path(path) = *lhs else {
                    return Err(invalid());
                };
                let target = path.path.get_ident().ok_or_else(invalid)?;
                if self.bindings.fields.get(&target.to_string()) != Some(&true) {
                    return Err(invalid());
                }
                reads.used.insert(target.clone());
                reads.visit_expr_mut(&mut rhs);
                if let Some(op) = op {
                    body.extend(
                        quote!({let __fused_rhs=#rhs;#target.update(|slot|*slot #op __fused_rhs);}),
                    );
                } else {
                    body.extend(quote!(#target.set(#rhs);))
                }
            }
            let captures = reads.capture();
            self.bindings.handlers.insert(
                name,
                quote!({#captures move|#args|::fused::prelude::batch(||{#body})}),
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
        let style = self.rules.resolve(node, parent);
        if node.tag != "div" && (style.row.is_some() || style.gap.is_some()) {
            return Err(Error::at(
                node.offset,
                "gap and flex-direction require a div",
            ));
        }
        if !matches!(node.tag, "div" | "input") && style.padding.is_some() {
            return Err(Error::at(node.offset, "padding requires a div or an input"));
        }
        if node.tag != "input" && (style.focus.is_some() || style.border.is_some()) {
            return Err(Error::at(
                node.offset,
                "border-color and a :focus background require an input",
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
        let code = if let Some(directive) = node.directive {
            self.control(node, directive, parent)?
        } else if node.tag == "slot" {
            quote!((__fused_slot)())
        } else if node.tag.as_bytes()[0].is_ascii_uppercase() {
            self.component(node, parent)?
        } else if node.tag == "div" {
            let children = node
                .children
                .iter()
                .map(|child| self.node(child, style))
                .collect::<Result<Vec<_>>>()?;
            let gap = style.gap.unwrap_or_default();
            let group = if style.row == Some(true) {
                quote!(row)
            } else {
                quote!(column)
            };
            let mut code = quote!(#element::#group([#(#children),*],#gap));
            if let Some(padding) = style.padding {
                code = quote!(#code.padded(#padding));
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
            self.input_element(node, style)?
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
        line: 2,
        output: Output {
            rust: "pub fn app() -> ::fused::prelude::Ui {\n".into(),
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
            "{header} impl {props} {{ fn build(self) -> ::fused::prelude::Element {{ {unpack}\n"
        );
        let end = g.output.rust.find('\n').unwrap() + 1;
        g.output.rust.replace_range(..end, &signature);
    } else if !g.bindings.inputs.is_empty() {
        return Err(Error::at(0, "entry component cannot have props"));
    }
    if name.is_some() {
        let (_, at, expr) = g.expression(&c.root, Style::default())?;
        g.emit(at, expr);
        g.output.rust.push_str("}}\n");
        g.output.warnings.extend(g.rules.unmatched());
        return Ok(g.output);
    }
    let root = g.node(&c.root, Style::default())?;
    g.emit(
        c.root.offset,
        quote!(::fused::prelude::Ui::new(#root,#background)),
    );
    g.output.rust.push_str("}\n");
    g.output.warnings.extend(g.rules.unmatched());
    Ok(g.output)
}
