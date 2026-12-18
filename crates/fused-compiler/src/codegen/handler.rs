//! Rewrites Rust expressions that mention component state.
use super::Bindings;
use crate::{Error, Result};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use std::collections::{BTreeMap, BTreeSet};
use syn::{
    Arm, Block, Expr, ExprClosure, ExprForLoop, ExprIf, ExprWhile, FieldValue, Macro, Pat, Stmt,
    Token, parse::Parser, punctuated::Punctuated, spanned::Spanned, visit_mut::VisitMut,
};

/// Standard methods that mutate the receiver and return an owned value. They
/// run inside `update`, so the write finishes before the surrounding
/// expression continues: `while let Some(x) = queue.pop() { queue.push(y) }`.
const MUTATORS: &[&str] = &[
    "append",
    "clear",
    "dedup",
    "extend",
    "extend_from_slice",
    "insert",
    "insert_str",
    "pop",
    "pop_back",
    "pop_first",
    "pop_front",
    "pop_last",
    "push",
    "push_back",
    "push_front",
    "push_str",
    "remove",
    "resize",
    "reverse",
    "rotate_left",
    "rotate_right",
    "sort",
    "sort_unstable",
    "split_off",
    "swap",
    "swap_remove",
    "take",
    "truncate",
];

/// Standard methods that take the receiver by value. A guard cannot give up
/// the value it points to, so these work on a copy.
const CONSUMERS: &[&str] = &[
    "and_then",
    "err",
    "expect",
    "filter",
    "flatten",
    "map",
    "map_or",
    "map_or_else",
    "ok",
    "ok_or",
    "ok_or_else",
    "or",
    "or_else",
    "unwrap",
    "unwrap_err",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
    "xor",
    "zip",
];

/// Names bound by a pattern, used to track locals that shadow state.
fn pat_names(pat: &Pat, out: &mut BTreeSet<String>) {
    match pat {
        Pat::Ident(p) => {
            out.insert(p.ident.to_string());
            if let Some((_, pat)) = &p.subpat {
                pat_names(pat, out)
            }
        }
        Pat::Type(p) => pat_names(&p.pat, out),
        Pat::Paren(p) => pat_names(&p.pat, out),
        Pat::Reference(p) => pat_names(&p.pat, out),
        Pat::Tuple(p) => p.elems.iter().for_each(|p| pat_names(p, out)),
        Pat::TupleStruct(p) => p.elems.iter().for_each(|p| pat_names(p, out)),
        Pat::Slice(p) => p.elems.iter().for_each(|p| pat_names(p, out)),
        Pat::Or(p) => p.cases.iter().for_each(|p| pat_names(p, out)),
        Pat::Struct(p) => p.fields.iter().for_each(|f| pat_names(&f.pat, out)),
        _ => {}
    }
}

/// Whether a token stream mentions `name` as an identifier.
fn mentions(stream: TokenStream, name: &Ident) -> bool {
    stream.into_iter().any(|token| match token {
        proc_macro2::TokenTree::Group(group) => mentions(group.stream(), name),
        proc_macro2::TokenTree::Ident(id) => id == *name,
        _ => false,
    })
}

fn assign_op(op: &syn::BinOp) -> bool {
    use syn::BinOp::*;
    matches!(
        op,
        AddAssign(_)
            | SubAssign(_)
            | MulAssign(_)
            | DivAssign(_)
            | RemAssign(_)
            | BitXorAssign(_)
            | BitAndAssign(_)
            | BitOrAssign(_)
            | ShlAssign(_)
            | ShrAssign(_)
    )
}

/// The variable behind a place such as `items[0].title`.
fn root(expr: &Expr) -> Option<&Ident> {
    match expr {
        Expr::Path(path) => path.path.get_ident(),
        Expr::Field(field) => root(&field.base),
        Expr::Index(index) => root(&index.expr),
        Expr::Paren(paren) => root(&paren.expr),
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Deref(_)) => root(&unary.expr),
        _ => None,
    }
}

/// Variables captured inline by a format string: `{name}`, `{name:>width$}`.
fn inline_captures(format: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let text = format.replace("{{", "").replace("}}", "");
    let mut add = |name: &str| {
        if syn::parse_str::<Ident>(name).is_ok() {
            names.insert(name.to_owned());
        }
    };
    for piece in text.split('{').skip(1) {
        let spec = piece.split('}').next().unwrap_or_default();
        let (name, options) = spec.split_once(':').unwrap_or((spec, ""));
        add(name.trim());
        for part in options.split_inclusive('$') {
            if let Some(part) = part.strip_suffix('$') {
                let start = part
                    .rfind(|c: char| !c.is_alphanumeric() && c != '_')
                    .map_or(0, |at| {
                        at + part[at..].chars().next().map_or(1, char::len_utf8)
                    });
                add(&part[start..]);
            }
        }
    }
    names
}

/// Visit the expressions inside well-known standard macros. Other macros
/// stay untouched because their syntax is unknown.
pub(super) fn visit_macro(
    mac: &mut Macro,
    is_state: &dyn Fn(&str) -> bool,
    visit: &mut dyn FnMut(&mut Expr),
) {
    let Some(name) = mac.path.segments.last().map(|s| s.ident.to_string()) else {
        return;
    };
    let tokens = mac.tokens.clone();
    // Position of the format string among the arguments.
    let format = match name.as_str() {
        "format" | "format_args" | "print" | "println" | "eprint" | "eprintln" | "panic"
        | "todo" | "unimplemented" | "unreachable" => 0,
        "write" | "writeln" | "assert" | "debug_assert" => 1,
        "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => 2,
        "vec" => {
            let Ok(mut list) = syn::parse2::<Expr>(quote!([#tokens])) else {
                return;
            };
            match &mut list {
                Expr::Array(array) => {
                    array.elems.iter_mut().for_each(&mut *visit);
                    let elems = &array.elems;
                    mac.tokens = quote!(#elems);
                }
                Expr::Repeat(repeat) => {
                    visit(&mut repeat.expr);
                    visit(&mut repeat.len);
                    let (value, len) = (&repeat.expr, &repeat.len);
                    mac.tokens = quote!(#value; #len);
                }
                _ => {}
            }
            return;
        }
        "matches" => {
            let parser = |input: syn::parse::ParseStream| {
                Ok((input.parse::<Expr>()?, input.parse::<TokenStream>()?))
            };
            if let Ok((mut value, pattern)) = parser.parse2(tokens) {
                visit(&mut value);
                mac.tokens = quote!(#value #pattern);
            }
            return;
        }
        _ => return,
    };
    let Ok(mut args) = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(tokens) else {
        return;
    };
    let mut captured = match args.iter().nth(format) {
        Some(Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(text),
            ..
        })) => inline_captures(&text.value()),
        _ => BTreeSet::new(),
    };
    for arg in &mut args {
        // `name = value` names a format argument; it is not an assignment.
        if let Expr::Assign(named) = arg {
            if let Some(name) = root(&named.left) {
                captured.remove(&name.to_string());
            }
            visit(&mut named.right);
        } else {
            visit(arg);
        }
    }
    for name in captured.iter().filter(|name| is_state(name)) {
        let name = format_ident!("{name}");
        let mut value: Expr = syn::parse_quote!(#name);
        visit(&mut value);
        args.push(syn::parse_quote!(#name = #value));
    }
    mac.tokens = quote!(#args);
}

/// Arguments evaluated before the state they might refer to is touched.
/// `match` keeps their temporaries alive for the whole call, unlike `let`.
#[derive(Default)]
struct Early(Vec<(Ident, Expr)>);

impl Early {
    fn bind(&mut self, expr: &mut Expr) {
        if !matches!(expr, Expr::Lit(_)) {
            let name = format_ident!("__fused_arg_{}", self.0.len(), span = expr.span());
            let value = std::mem::replace(expr, syn::parse_quote!(#name));
            self.0.push((name, value));
        }
    }
    fn wrap(self, body: TokenStream) -> Expr {
        if self.0.is_empty() {
            return syn::parse_quote!(#body);
        }
        let (names, values): (Vec<_>, Vec<_>) = self.0.into_iter().unzip();
        syn::parse_quote!((match (#(#values,)*) { (#(#names,)*) => #body }))
    }
}

/// Rewrites a handler body into plain Rust. Writes to state become `set` and
/// `update`, method calls go through `Signal::guard`, and reads become `get`.
/// Locals shadow state names for the rest of their block.
pub(super) struct Handler<'a> {
    bindings: &'a Bindings,
    used: BTreeSet<Ident>,
    calls: BTreeMap<String, usize>,
    shadowed: BTreeSet<String>,
    error: Option<Error>,
}

impl<'a> Handler<'a> {
    pub fn new(bindings: &'a Bindings) -> Self {
        Self {
            bindings,
            used: BTreeSet::new(),
            calls: BTreeMap::new(),
            shadowed: BTreeSet::new(),
            error: None,
        }
    }

    pub fn shadow(&mut self, name: &Ident) {
        self.shadowed.insert(name.to_string());
    }

    /// Clones of the captured signals and handlers, and the handlers called.
    pub fn finish(self) -> Result<(TokenStream, BTreeMap<String, usize>)> {
        match self.error {
            Some(error) => Err(error),
            None => Ok((captures(&self.used), self.calls)),
        }
    }

    /// `Some(true)` for writable state, `Some(false)` for read-only values,
    /// `None` for locals and unrelated names.
    fn field(&self, id: &Ident) -> Option<bool> {
        let name = id.to_string();
        if self.shadowed.contains(&name) {
            return None;
        }
        self.bindings.fields.get(&name).copied()
    }

    /// Writable state at the root of a place.
    fn state(&self, expr: &Expr) -> Option<Ident> {
        root(expr)
            .filter(|id| self.field(id) == Some(true))
            .cloned()
    }

    /// State written by an assignment to `expr`.
    fn target(&mut self, expr: &Expr) -> Option<Ident> {
        let id = root(expr)?.clone();
        if self.field(&id) == Some(false) && self.error.is_none() {
            let at = expr.span().byte_range().start;
            self.error = Some(Error::at(at, format!("cannot assign to read-only `{id}`")));
        }
        self.state(expr)
    }

    /// Names bound inside `visit` stop shadowing state afterwards.
    fn scoped(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = self.shadowed.clone();
        visit(self);
        self.shadowed = outer;
    }

    /// Replace the variable at the root of a place. Index expressions are
    /// rewritten, and evaluated early when `early` is given.
    fn place(&mut self, expr: &mut Expr, with: &Expr, mut early: Option<&mut Early>) {
        match expr {
            Expr::Field(field) => self.place(&mut field.base, with, early),
            Expr::Paren(paren) => self.place(&mut paren.expr, with, early),
            Expr::Unary(unary) => self.place(&mut unary.expr, with, early),
            Expr::Index(index) => {
                self.place(&mut index.expr, with, early.as_deref_mut());
                self.visit_expr_mut(&mut index.index);
                if let Some(early) = early {
                    early.bind(&mut index.index);
                }
            }
            _ => *expr = with.clone(),
        }
    }

    fn assign(&mut self, target: Ident, left: &mut Expr, right: &mut Expr) -> Expr {
        self.used.insert(target.clone());
        // Type errors in the write belong to the assigned expression.
        let rhs = Ident::new("__fused_rhs", right.span());
        self.visit_expr_mut(right);
        if matches!(left, Expr::Path(_)) {
            return syn::parse_quote!(({ let #rhs = #right; #target.set(#rhs) }));
        }
        let mut early = Early::default();
        self.place(left, &syn::parse_quote!((*__fused_slot)), Some(&mut early));
        let write = early.wrap(quote!(#target.update(|__fused_slot| #left = #rhs)));
        syn::parse_quote!(({ let #rhs = #right; #write }))
    }

    fn compound(
        &mut self,
        target: Ident,
        left: &mut Expr,
        op: syn::BinOp,
        right: &mut Expr,
    ) -> Expr {
        self.used.insert(target.clone());
        self.visit_expr_mut(right);
        let mut early = Early::default();
        // The right side may borrow, as in `text += other.trim()`.
        early.bind(right);
        self.place(left, &syn::parse_quote!((*__fused_slot)), Some(&mut early));
        early.wrap(quote!(#target.update(|__fused_slot| #left #op #right)))
    }

    fn method(&mut self, id: Ident, call: &mut syn::ExprMethodCall) -> Expr {
        self.used.insert(id.clone());
        let name = call.method.to_string();
        let mut early = Early::default();
        let mut direct = MUTATORS.contains(&name.as_str());
        for arg in &mut call.args {
            // Closures stay in place: their parameter types come from the call.
            if matches!(arg, Expr::Closure(_)) {
                direct = false;
            }
        }
        for arg in &mut call.args {
            let shared = mentions(quote!(#arg), &id);
            self.visit_expr_mut(arg);
            if direct || shared && !matches!(arg, Expr::Closure(_)) {
                early.bind(arg);
            }
        }
        if direct {
            self.place(
                &mut call.receiver,
                &syn::parse_quote!((*__fused_slot)),
                Some(&mut early),
            );
            early.wrap(quote!(#id.update(|__fused_slot| #call)))
        } else {
            self.place(&mut call.receiver, &syn::parse_quote!(#id.guard()), None);
            early.wrap(quote!(#call))
        }
    }
}

fn captures(names: &BTreeSet<Ident>) -> TokenStream {
    let names = names.iter();
    quote!(#(let #names=#names.clone();)*)
}

impl VisitMut for Handler<'_> {
    fn visit_stmt_mut(&mut self, stmt: &mut Stmt) {
        // Nested items cannot capture component bindings; leave them alone.
        if matches!(stmt, Stmt::Item(_)) {
            return;
        }
        syn::visit_mut::visit_stmt_mut(self, stmt);
        if let Stmt::Local(local) = stmt {
            pat_names(&local.pat, &mut self.shadowed);
        }
    }

    fn visit_block_mut(&mut self, block: &mut Block) {
        self.scoped(|this| syn::visit_mut::visit_block_mut(this, block));
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut ExprClosure) {
        self.scoped(|this| {
            for pat in &closure.inputs {
                pat_names(pat, &mut this.shadowed);
            }
            this.visit_expr_mut(&mut closure.body);
        });
    }

    fn visit_expr_for_loop_mut(&mut self, for_loop: &mut ExprForLoop) {
        self.visit_expr_mut(&mut for_loop.expr);
        self.scoped(|this| {
            pat_names(&for_loop.pat, &mut this.shadowed);
            this.visit_block_mut(&mut for_loop.body);
        });
    }

    fn visit_expr_if_mut(&mut self, if_expr: &mut ExprIf) {
        // `let` conditions add their names while the condition is visited.
        self.scoped(|this| {
            this.visit_expr_mut(&mut if_expr.cond);
            this.visit_block_mut(&mut if_expr.then_branch);
        });
        if let Some((_, else_expr)) = &mut if_expr.else_branch {
            self.visit_expr_mut(else_expr);
        }
    }

    fn visit_expr_while_mut(&mut self, while_expr: &mut ExprWhile) {
        self.scoped(|this| {
            this.visit_expr_mut(&mut while_expr.cond);
            this.visit_block_mut(&mut while_expr.body);
        });
    }

    fn visit_expr_let_mut(&mut self, expr: &mut syn::ExprLet) {
        self.visit_expr_mut(&mut expr.expr);
        pat_names(&expr.pat, &mut self.shadowed);
    }

    fn visit_arm_mut(&mut self, arm: &mut Arm) {
        self.scoped(|this| {
            pat_names(&arm.pat, &mut this.shadowed);
            syn::visit_mut::visit_arm_mut(this, arm);
        });
    }

    fn visit_field_value_mut(&mut self, field: &mut FieldValue) {
        // `Task { title }` becomes `Task { title: title.get() }`.
        if matches!(&field.expr, Expr::Path(path)
            if path.path.get_ident().is_some_and(|id| self.field(id).is_some()))
        {
            field.colon_token.get_or_insert_default();
        }
        syn::visit_mut::visit_field_value_mut(self, field);
    }

    fn visit_macro_mut(&mut self, mac: &mut Macro) {
        let (bindings, shadowed) = (self.bindings, self.shadowed.clone());
        visit_macro(
            mac,
            &|name| bindings.fields.contains_key(name) && !shadowed.contains(name),
            &mut |expr| self.visit_expr_mut(expr),
        );
    }

    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if self.error.is_some() {
            return;
        }
        match expr {
            Expr::Assign(assign) => {
                if let Some(target) = self.target(&assign.left) {
                    *expr = self.assign(target, &mut assign.left, &mut assign.right);
                    return;
                }
            }
            Expr::Binary(binary) if assign_op(&binary.op) => {
                if let Some(target) = self.target(&binary.left) {
                    *expr = self.compound(target, &mut binary.left, binary.op, &mut binary.right);
                    return;
                }
            }
            Expr::Reference(reference) if reference.mutability.is_some() => {
                if let Some(id) = self.state(&reference.expr) {
                    self.used.insert(id.clone());
                    let guard = syn::parse_quote!((*#id.guard()));
                    self.place(&mut reference.expr, &guard, None);
                    return;
                }
            }
            Expr::MethodCall(call) => {
                let method = call.method.to_string();
                // Explicit Signal/Memo API calls pass through untouched.
                let api = match method.as_str() {
                    "get" | "guard" => call.args.is_empty(),
                    "set" | "update" | "with" => call.args.len() == 1,
                    _ => false,
                };
                if api
                    && let Expr::Path(path) = call.receiver.as_ref()
                    && let Some(id) = path.path.get_ident()
                    && self.field(id).is_some()
                {
                    self.used.insert(id.clone());
                    call.args
                        .iter_mut()
                        .for_each(|arg| self.visit_expr_mut(arg));
                    return;
                }
                if !method.starts_with("into_")
                    && !CONSUMERS.contains(&method.as_str())
                    && let Some(id) = self.state(&call.receiver)
                {
                    *expr = self.method(id, call);
                    return;
                }
            }
            // A `move` closure takes its own handles, so the handler can run
            // again and the rest of its body can keep using the state.
            Expr::Closure(closure) if closure.capture.is_some() => {
                let outer = std::mem::take(&mut self.used);
                self.visit_expr_closure_mut(closure);
                let inner = std::mem::replace(&mut self.used, outer);
                if !inner.is_empty() {
                    let captures = captures(&inner);
                    *expr = syn::parse_quote!({ #captures #closure });
                    self.used.extend(inner);
                }
                return;
            }
            Expr::Path(path) => {
                if let Some(id) = path.path.get_ident().cloned() {
                    if self.field(&id).is_some() {
                        self.used.insert(id.clone());
                        *expr = syn::parse_quote!(#id.get());
                    } else if self.bindings.handlers.contains_key(&id.to_string())
                        && !self.shadowed.contains(&id.to_string())
                    {
                        self.calls
                            .entry(id.to_string())
                            .or_insert(id.span().byte_range().start);
                        self.used.insert(id);
                    }
                }
                return;
            }
            _ => {}
        }
        syn::visit_mut::visit_expr_mut(self, expr)
    }
}

#[cfg(test)]
mod tests {
    use super::inline_captures;

    #[test]
    fn format_strings_list_inline_captures() {
        let names = |text: &str| inline_captures(text).into_iter().collect::<Vec<_>>();
        assert_eq!(
            names("{a} {{b}} {c:?} {} {0} {d:>wide$.deep$}"),
            ["a", "c", "d", "deep", "wide"]
        );
    }
}
