use crate::{
    Error, Output, Result, location,
    parser::{Component, Node, Part},
    style::{Rules, Style},
};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use syn::{Expr, Item, Pat, Stmt, spanned::Spanned, visit_mut::VisitMut};

#[derive(Default)]
struct Bindings {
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
                    let Pat::Ident(name) = local.pat else {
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
                    if call.args.len() != 1
                        || self.bindings.fields.contains_key(&id.to_string())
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
            if !f.sig.inputs.is_empty()
                || f.sig.asyncness.is_some()
                || !matches!(f.sig.output, syn::ReturnType::Default)
                || self.bindings.handlers.contains_key(&name)
            {
                return Err(Error::at(at, "expected a unique synchronous fn handler()"));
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
            self.bindings
                .handlers
                .insert(name, quote!({#captures move||{#body}}));
        }
        Ok(())
    }

    fn node(&mut self, node: &Node, parent: Style) -> Result<Ident> {
        let style = self.rules.resolve(node, parent);
        let id = format_ident!("__fused_node_{}", self.next);
        self.next += 1;
        let width = style.width.unwrap_or(230.);
        let size = style.font.unwrap_or(16.);
        let height = style.height.unwrap_or(size * 1.5);
        let color = style.color.unwrap_or(0);
        let element = quote!(::fused::prelude::Element);
        let mut at = node.offset;
        let code = if node.tag == "div" {
            let children = node
                .children
                .iter()
                .map(|child| self.node(child, style))
                .collect::<Result<Vec<_>>>()?;
            let gap = style.gap.unwrap_or_default();
            quote!(#element::column([#(#children),*],#gap))
        } else {
            let mut reads = Reads::new(&self.bindings);
            let mut pattern = String::new();
            let mut expressions = Vec::new();
            for part in &node.text {
                match part {
                    Part::Static(text) => pattern.push_str(text),
                    Part::Expr(raw) => {
                        at = raw.as_ptr() as usize - self.source.as_ptr() as usize;
                        let mut expr = syn::parse_str::<Expr>(raw)
                            .map_err(|e| Error::at(at, e.to_string()))?;
                        reads.visit_expr_mut(&mut expr);
                        expressions.push(expr);
                        pattern.push_str("{}");
                    }
                }
            }
            let pattern = pattern.trim();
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
                let normal = style.background.unwrap_or(0xe4492b);
                let hover = style.hover.unwrap_or(normal);
                let pressed = style.active.unwrap_or(hover);
                let radius = style.radius.unwrap_or_default();
                quote!(#element::button(#pattern,#size,#color,(#width,#height),::fused::prelude::ButtonStyle{normal:#normal,hover:#hover,pressed:#pressed,radius:#radius},#action))
            } else if expressions.is_empty() {
                quote!(#element::label(#pattern,#size,#color,(#width,#height)))
            } else {
                let captures = reads.capture();
                quote!({#captures #element::bound_text(move||format!(#pattern,#(#expressions),*),#size,#color,(#width,#height))})
            }
        };
        self.emit(at, quote!(let #id=#code;));
        Ok(id)
    }
}

pub fn generate(source: &str, c: Component) -> Result<Output> {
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
        },
    };
    g.script(c.script)?;
    let root = g.node(&c.root, Style::default())?;
    g.emit(
        c.root.offset,
        quote!(::fused::prelude::Ui::new(#root,#background)),
    );
    g.output.rust.push_str("}\n");
    Ok(g.output)
}
