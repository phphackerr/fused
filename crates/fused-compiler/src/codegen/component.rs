use super::*;
use syn::{Path, Type};

fn referenced(tokens: TokenStream, names: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            proc_macro2::TokenTree::Group(group) => referenced(group.stream(), names),
            proc_macro2::TokenTree::Ident(id) => {
                names.insert(id.to_string());
            }
            _ => {}
        }
    }
}

impl Generator<'_> {
    /// Clone every binding a generated closure body references, so the
    /// `move` closure owns its captures without draining the parent scope.
    fn captures(&self, parts: &[TokenStream], at: usize) -> Result<TokenStream> {
        let mut used = BTreeSet::new();
        for part in parts {
            referenced(part.clone(), &mut used);
        }
        let names = self
            .bindings
            .fields
            .keys()
            .filter(|name| used.contains(*name))
            .map(|name| syn::parse_str::<Ident>(name))
            .collect::<syn::Result<Vec<_>>>()
            .map_err(|_| Error::at(at, "invalid binding"))?;
        let events = self
            .bindings
            .events
            .iter()
            .filter(|id| used.contains(&id.to_string()));
        // The slot factory is an Rc; clone it so sibling uses keep theirs.
        let slot = used
            .contains("__fused_slot")
            .then(|| quote!(let __fused_slot = ::std::rc::Rc::clone(&__fused_slot);));
        Ok(quote!(#slot #(let #names=#names.clone();)* #(let #events=#events.clone();)*))
    }

    pub(super) fn input(
        &mut self,
        at: usize,
        id: Ident,
        ty: Option<&Type>,
        kind: &Path,
    ) -> Result<()> {
        let name = id.to_string();
        if name.starts_with("__fused")
            || self.bindings.fields.contains_key(&name)
            || self.bindings.handlers.contains_key(&name)
        {
            return Err(Error::at(at, "duplicate or reserved prop name"));
        }
        let field = if kind.is_ident("event") {
            self.bindings.events.push(id.clone());
            let forward = if ty.is_some() {
                quote!(move |value| callback(value))
            } else {
                quote!(move || callback())
            };
            self.bindings
                .handlers
                .insert(name, quote!({let callback=#id.clone();#forward}));
            quote!(#id: ::std::rc::Rc<dyn Fn(#ty)>)
        } else {
            let ty = ty.ok_or_else(|| {
                Error::at(at, "expected a typed prop, e.g. let value: u64 = prop();")
            })?;
            let writable = kind.is_ident("binding");
            self.bindings.fields.insert(name, writable);
            if writable {
                quote!(#id: ::fused::prelude::Signal<#ty>)
            } else {
                quote!(#id: ::fused::prelude::Memo<#ty>)
            }
        };
        self.bindings.inputs.push(field);
        self.emit(at, quote!(let #id=self.#id;));
        Ok(())
    }

    pub(super) fn input_element(&self, node: &Node, style: Style) -> Result<TokenStream> {
        let at = node.offset;
        let value = node.value.unwrap_or_default();
        if self.bindings.fields.get(value) != Some(&true) {
            return Err(Error::at(
                at,
                "bind:value requires a String declared with state() or binding()",
            ));
        }
        let value = syn::parse_str::<Ident>(value).map_err(|e| Error::at(at, e.to_string()))?;
        let size = style.font.unwrap_or(16.);
        let color = style.color.unwrap_or(0);
        let (width, height) = (dimension(style.width), dimension(style.height));
        let background = style.background.unwrap_or(0xffffff);
        let focus = style.focus.unwrap_or(background);
        let border = style.border.unwrap_or(0xb8bcc4);
        let radius = style.radius.unwrap_or(4.);
        let padding = style.padding.unwrap_or(8.);
        let placeholder = node.placeholder.map(|text| {
            let text = join_lines(text);
            quote!(.placeholder(#text))
        });
        let outline = style.outline.map(|color| quote!(.outline(#color)));
        let submit = match node.submit {
            Some(name) => {
                let action =
                    self.bindings.handlers.get(name).ok_or_else(|| {
                        Error::at(at, "onsubmit={handler} needs a declared function")
                    })?;
                Some(quote!(.on_submit(#action)))
            }
            None => None,
        };
        Ok(quote!(
            ::fused::prelude::Element::input(
                #value.clone(), #size, #color,
                ::fused::prelude::InputStyle {
                    background: #background, focus: #focus,
                    border: #border, radius: #radius, padding: #padding,
                },
            ).dimensions(#width, #height) #placeholder #submit #outline
        ))
    }

    pub(super) fn component(&mut self, node: &Node, parent: Style) -> Result<TokenStream> {
        let component = format_ident!("__Fused{}", node.tag);
        let mut fields = vec![];
        for &(name, raw, bind) in &node.props {
            let id =
                syn::parse_str::<Ident>(name).map_err(|e| Error::at(node.offset, e.to_string()))?;
            let value = if bind {
                if self.bindings.fields.get(raw) != Some(&true) {
                    return Err(Error::at(node.offset, "bind: requires a writable signal"));
                }
                let signal = syn::parse_str::<Ident>(raw)
                    .map_err(|e| Error::at(node.offset, e.to_string()))?;
                quote!(#signal.clone())
            } else if let Some(action) = self.bindings.handlers.get(raw) {
                quote!(::std::rc::Rc::new(#action))
            } else {
                let mut expr = syn::parse_str::<Expr>(raw)
                    .map_err(|e| Error::at(node.offset, e.to_string()))?;
                let mut reads = Reads::new(&self.bindings);
                reads.visit_expr_mut(&mut expr);
                let captures = reads.capture();
                quote!({#captures ::fused::prelude::Memo::new(move||#expr)})
            };
            fields.push(quote!(#id: #value));
        }
        if !node.children.is_empty() {
            // Slot content is a factory so `<slot />` can mount repeatedly
            // (e.g. inside {#if}); each call rebuilds fresh elements.
            let start = self.output.rust.len();
            let map_start = self.output.map.len();
            let line = self.line;
            let children = node
                .children
                .iter()
                .map(|child| self.node(child, parent))
                .collect::<Result<Vec<_>>>()?;
            let statements = self
                .output
                .rust
                .split_off(start)
                .parse::<TokenStream>()
                .map_err(|e| Error::at(node.offset, e.to_string()))?;
            self.output.map.truncate(map_start);
            self.line = line;
            let column = quote!(::fused::prelude::Element::column([#(#children),*],0.));
            let captures = self.captures(&[statements.clone(), column.clone()], node.offset)?;
            fields.push(
                quote!(__fused_slot: ::std::rc::Rc::new({#captures move||{#statements #column}})),
            );
        }
        Ok(quote!(#component{#(#fields),*}.build()))
    }

    pub(super) fn control(&mut self, node: &Node, raw: &str, parent: Style) -> Result<TokenStream> {
        let at = node.offset;
        let parse =
            |text: &str| syn::parse_str::<Expr>(text).map_err(|e| Error::at(at, e.to_string()));
        let mut reads = Reads::new(&self.bindings);
        let mut locals = self.bindings.clone();
        let (prefix, parameter, args, tail) = if node.tag == "each" {
            let invalid = || Error::at(at, "expected {#each items as item (item.id)}");
            let (source, pattern) = raw.split_once(" as ").ok_or_else(invalid)?;
            let (item, key) = pattern
                .trim_end()
                .strip_suffix(')')
                .and_then(|p| p.split_once('('))
                .ok_or_else(invalid)?;
            let item = syn::parse_str::<Ident>(item.trim()).map_err(|_| invalid())?;
            if item.to_string().starts_with("__fused")
                || locals.fields.insert(item.to_string(), false).is_some()
            {
                return Err(Error::at(at, "loop variable shadows a binding"));
            }
            let key = parse(key)?;
            let mut source = parse(source)?;
            reads.visit_expr_mut(&mut source);
            let capture = reads.capture();
            let gap = parent.gap.unwrap_or_default();
            (
                quote!(keyed),
                quote!(#item),
                quote!({#capture move||#source},|#item| #key),
                quote!(,#gap),
            )
        } else {
            let mut condition = parse(raw)?;
            reads.visit_expr_mut(&mut condition);
            let capture = reads.capture();
            (
                quote!(when),
                quote!(),
                quote!({#capture move||#condition}),
                quote!(),
            )
        };
        // Build child statements inside a factory so row-local state is created
        // only for a newly mounted key. The parent retains its own signal handles.
        let start = self.output.rust.len();
        let map_start = self.output.map.len();
        let line = self.line;
        let old = std::mem::replace(&mut self.bindings, locals);
        let (_, _, child) = self.expression(&node.children[0], parent)?;
        self.bindings = old;
        let statements = self
            .output
            .rust
            .split_off(start)
            .parse::<TokenStream>()
            .map_err(|e| Error::at(at, e.to_string()))?;
        self.output.map.truncate(map_start);
        self.line = line;
        let captures = self.captures(&[statements.clone(), child.clone()], at)?;
        let body = if statements.is_empty() {
            child
        } else {
            quote!({#statements #child})
        };
        let factory = if captures.is_empty() {
            quote!(move|#parameter|#body)
        } else {
            quote!({#captures move|#parameter|#body})
        };
        Ok(quote!(::fused::prelude::Element::#prefix(#args,#factory #tail)))
    }
}
