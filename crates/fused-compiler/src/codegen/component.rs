use super::{effects::solid, *};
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
    fn captures(&self, parts: &[TokenStream]) -> TokenStream {
        let mut used = BTreeSet::new();
        for part in parts {
            referenced(part.clone(), &mut used);
        }
        let names = self
            .bindings
            .fields
            .keys()
            .chain(self.bindings.handlers.keys())
            .filter(|name| used.contains(*name))
            .map(|name| format_ident!("{name}"));
        // The slot factory is an Rc; clone it so sibling uses keep theirs.
        let slot = used
            .contains("__fused_slot")
            .then(|| quote!(let __fused_slot = ::std::rc::Rc::clone(&__fused_slot);));
        // A method or field can share a binding's name without using it.
        quote!(#slot #(#[allow(unused_variables)] let #names=#names.clone();)*)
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
            self.bindings.handlers.insert(name, ty.is_some());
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
        let value: Ident = self.parse(value)?;
        let size = style.font.unwrap_or(16.);
        let color = self.color(style.color);
        let (width, height) = (dimension(style.width), dimension(style.height));
        let background = solid(node, style.background.as_ref())?.unwrap_or(0xffffff);
        let focus = style.focus.unwrap_or(background);
        let Some((border_width, border)) = style.border.input(style.color) else {
            return Err(Error::at(
                at,
                "an input needs the same border on every side",
            ));
        };
        let border = self.color(border);
        let radius = style.radius.unwrap_or(4.);
        let p = style.padding;
        let padding = [p.top, p.right, p.bottom, p.left].map(|side| side.unwrap_or(8.));
        let placeholder = node.placeholder.map(|text| {
            let text = join_lines(text);
            quote!(.placeholder(#text))
        });
        let outline = style.outline.map(|color| quote!(.outline(#color)));
        let submit = match node.submit {
            Some(name) => {
                let action =
                    self.plain_action(at, name, "onsubmit={handler} needs a declared function")?;
                Some(quote!(.on_submit(#action)))
            }
            None => None,
        };
        let kind = format_ident!("{}", node.tag);
        Ok(quote!(
            ::fused::prelude::Element::#kind(
                #value.clone(), #size, #color,
                ::fused::prelude::InputStyle {
                    background: #background, focus: #focus,
                    border: #border, border_width: #border_width,
                    radius: #radius, padding: [#(#padding),*],
                },
            ).dimensions(#width, #height) #placeholder #submit #outline
        ))
    }

    pub(super) fn checkbox(&mut self, node: &Node, style: &Style) -> Result<TokenStream> {
        let at = node.offset;
        let Some((border_width, border)) = style.border.input(style.color) else {
            return Err(Error::at(
                at,
                "an input needs the same border on every side",
            ));
        };
        let border = self.color(border);
        let background = solid(node, style.background.as_ref())?.unwrap_or(0xffffff);
        let hover = solid(node, style.hover.background.as_ref())?.unwrap_or(background);
        let accent = style.accent.unwrap_or(0x3b82f6);
        let radius = style.radius.unwrap_or(4.);
        let outline = style.outline.map(|color| quote!(.outline(#color)));
        let mark = style.mark.map(|color| quote!(.thumb_color(#color)));
        let switch = node.switch.then(|| quote!(.switch()));
        // Dimensions keep their natural size unless CSS sets them.
        let (width, height) = (dimension(style.width), dimension(style.height));
        let look = quote!(::fused::prelude::CheckboxStyle {
            background: #background, hover: #hover, accent: #accent,
            border: #border, border_width: #border_width, radius: #radius,
        });
        if node.radio {
            let (checked, change, group) = self.radio(node)?;
            return Ok(quote!(
                ::fused::prelude::Element::radio(#checked, #look, #change)
                    #group.dimensions(#width, #height) #outline #mark
            ));
        }
        let (raw, bind) = node.checked.unwrap_or_default();
        let checked = self.condition(raw)?;
        let (setup, call) = self.change(node, quote!(__fused_on))?;
        let change = if bind {
            if self.bindings.fields.get(raw) != Some(&true) {
                return Err(Error::at(
                    at,
                    "bind:checked requires a bool declared with state() or binding()",
                ));
            }
            let signal: Ident = self.parse(raw)?;
            quote!({ let #signal = #signal.clone(); #setup move |__fused_on: bool| { #signal.set(__fused_on); #call } })
        } else {
            quote!({ #setup move |__fused_on: bool| { let _ = __fused_on; #call } })
        };
        Ok(quote!(
            ::fused::prelude::Element::checkbox(#checked, #look, #change)
                .dimensions(#width, #height) #outline #switch #mark
        ))
    }

    /// Whether a radio button is chosen, what a press does, and its group.
    fn radio(&self, node: &Node) -> Result<(TokenStream, TokenStream, TokenStream)> {
        let at = node.offset;
        let value = match node.shown {
            Some(raw) => {
                let mut expr: Expr = self.parse(raw)?;
                Reads::new(&self.bindings).visit_expr_mut(&mut expr);
                Some(quote!(#expr))
            }
            None => None,
        };
        // The handler receives the value of the chosen button.
        let (setup, call) = self.change(node, value.clone().unwrap_or_default())?;
        let takes = node
            .change
            .is_some_and(|name| self.bindings.handlers.get(name) == Some(&true));
        if takes && value.is_none() {
            return Err(Error::at(
                at,
                "this onchange handler takes an argument, so the radio button needs value={expression}",
            ));
        }
        let Some(raw) = node.group else {
            let checked = self.condition(node.checked.unwrap_or_default().0)?;
            let captures = self.captures(std::slice::from_ref(&call));
            return Ok((
                checked,
                quote!({ #setup #captures move || { #call } }),
                quote!(),
            ));
        };
        if self.bindings.fields.get(raw) != Some(&true) {
            return Err(Error::at(
                at,
                "bind:group requires a value declared with state() or binding()",
            ));
        }
        let signal: Ident = self.parse(raw)?;
        let read = quote!(#signal.get() == (#value));
        let write = quote!(#signal.set(#value); #call);
        let (reads, writes) = (
            self.captures(std::slice::from_ref(&read)),
            self.captures(std::slice::from_ref(&write)),
        );
        Ok((
            quote!({ #reads move || #read }),
            quote!({ #setup #writes move || { #write } }),
            quote!(.radio_group(&#signal)),
        ))
    }

    /// Setup and call of an `onchange` handler. The handler can take the new
    /// value or ignore it.
    fn change(&self, node: &Node, value: TokenStream) -> Result<(TokenStream, TokenStream)> {
        let Some(name) = node.change else {
            return Ok(Default::default());
        };
        let action = self.action(name)?.ok_or_else(|| {
            Error::at(node.offset, "onchange={handler} needs a declared function")
        })?;
        let argument = (self.bindings.handlers.get(name) == Some(&true)).then_some(value);
        Ok((
            quote!(let __fused_change = #action;),
            quote!(__fused_change(#argument);),
        ))
    }

    /// What a slider or a list shows, and a closure for its new value.
    fn value(&self, node: &Node, ty: TokenStream) -> Result<(TokenStream, TokenStream)> {
        let at = node.offset;
        let (setup, call) = self.change(node, quote!(__fused_value))?;
        if let Some(raw) = node.value {
            if self.bindings.fields.get(raw) != Some(&true) {
                return Err(Error::at(
                    at,
                    format!("bind:value requires a {ty} declared with state() or binding()"),
                ));
            }
            let signal: Ident = self.parse(raw)?;
            return Ok((
                quote!(#signal.get()),
                quote!({ let #signal = #signal.clone(); #setup move |__fused_value: #ty| { #signal.set(__fused_value); #call } }),
            ));
        }
        let mut expr: Expr = self.parse(node.shown.unwrap_or_default())?;
        Reads::new(&self.bindings).visit_expr_mut(&mut expr);
        Ok((
            quote!(#expr),
            quote!({ #setup move |__fused_value: #ty| { let _ = __fused_value; #call } }),
        ))
    }

    pub(super) fn slider(&mut self, node: &Node, style: &Style) -> Result<TokenStream> {
        let (value, change) = self.value(node, quote!(f32))?;
        let mut limits = Vec::with_capacity(3);
        // The same range as in HTML.
        for (raw, default) in node.limits.into_iter().zip([0_f32, 100., 1.]) {
            limits.push(match raw {
                Some(raw) => {
                    let mut expr: Expr = self.parse(raw)?;
                    Reads::new(&self.bindings).visit_expr_mut(&mut expr);
                    quote!(#expr)
                }
                None => quote!(#default),
            });
        }
        let thumb = style.thumb.map(|color| quote!(.thumb_color(#color)));
        let fill = style.fill.as_ref().map(|fill| {
            let fill = effects::paint(fill);
            quote!(.track_fill(#fill))
        });
        let read = quote!([#value, #(#limits),*]);
        let captures = self.captures(std::slice::from_ref(&read));
        let background = solid(node, style.background.as_ref())?.unwrap_or(0xd3d6dc);
        let accent = style.accent.unwrap_or(0x3b82f6);
        let outline = style.outline.map(|color| quote!(.outline(#color)));
        let (width, height) = (dimension(style.width), dimension(style.height));
        Ok(quote!(
            ::fused::prelude::Element::slider(
                { #captures move || #read },
                ::fused::prelude::SliderStyle { background: #background, accent: #accent },
                #change,
            ).dimensions(#width, #height) #outline #thumb #fill
        ))
    }

    pub(super) fn select(&mut self, node: &Node, style: &Style) -> Result<TokenStream> {
        let (value, change) = self.value(node, quote!(usize))?;
        let options = self.condition(node.options.unwrap_or_default())?;
        let captures = self.captures(std::slice::from_ref(&value));
        let Some((border_width, border)) = style.border.input(style.color) else {
            return Err(Error::at(
                node.offset,
                "a list needs the same border on every side",
            ));
        };
        let border = self.color(border);
        let size = style.font.unwrap_or(16.);
        let color = self.color(style.color);
        let background = solid(node, style.background.as_ref())?.unwrap_or(0xffffff);
        let hover = solid(node, style.hover.background.as_ref())?.unwrap_or(background);
        let accent = style.accent.unwrap_or(0x3b82f6);
        let radius = style.radius.unwrap_or(4.);
        let p = style.padding;
        let padding = [p.top, p.right, p.bottom, p.left].map(|side| side.unwrap_or(8.));
        let outline = style.outline.map(|color| quote!(.outline(#color)));
        let (width, height) = (dimension(style.width), dimension(style.height));
        Ok(quote!(
            ::fused::prelude::Element::select(
                #options, { #captures move || #value }, #size, #color,
                ::fused::prelude::SelectStyle {
                    background: #background, hover: #hover, accent: #accent,
                    border: #border, border_width: #border_width,
                    radius: #radius, padding: [#(#padding),*],
                },
                #change,
            ).dimensions(#width, #height) #outline
        ))
    }

    /// A closure that reads an expression.
    fn condition(&self, raw: &str) -> Result<TokenStream> {
        let mut expr: Expr = self.parse(raw)?;
        let mut reads = Reads::new(&self.bindings);
        reads.visit_expr_mut(&mut expr);
        let captures = reads.capture();
        Ok(quote!({#captures move || #expr}))
    }

    pub(super) fn disabled(&self, node: &Node, raw: &str, style: &Style) -> Result<TokenStream> {
        let condition = self.condition(raw)?;
        if !style.disabled.any() {
            return Ok(quote!(.disabled(#condition)));
        }
        // Explicit colors replace the default fading.
        let opacity = style.disabled.opacity.unwrap_or(1.);
        let option = |color: Option<u32>| match color {
            Some(color) => quote!(::core::option::Option::Some(#color)),
            None => quote!(::core::option::Option::None),
        };
        let background = match &style.disabled.look.background {
            // The states of a button know its gradient.
            Some(Paint::Gradient(_)) if node.tag == "button" => None,
            background => solid(node, background.as_ref())?,
        };
        let background = option(background);
        let color = option(style.disabled.look.color);
        Ok(quote!(
            .disabled(#condition).disabled_style(::fused::prelude::DisabledStyle {
                opacity: #opacity, background: #background, color: #color,
            })
        ))
    }

    pub(super) fn component(&mut self, node: &Node, parent: Style) -> Result<TokenStream> {
        let component = format_ident!("__Fused{}", node.tag);
        let mut fields = vec![];
        for &(name, raw, bind) in &node.props {
            let id: Ident = self.parse(name)?;
            let value = if bind {
                if self.bindings.fields.get(raw) != Some(&true) {
                    return Err(Error::at(node.offset, "bind: requires a writable signal"));
                }
                let signal = syn::parse_str::<Ident>(raw)
                    .map_err(|e| Error::at(node.offset, e.to_string()))?;
                quote!(#signal.clone())
            } else if let Some(action) = self.action(raw)? {
                quote!(::std::rc::Rc::new(#action))
            } else {
                let mut expr: Expr = self.parse(raw)?;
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
            // The component decides the text color around its slot.
            let start = self.statements.len();
            let inherits = std::mem::replace(&mut self.inherits, true);
            let around = Style {
                color: None,
                ..parent.clone()
            };
            let children = node
                .children
                .iter()
                .map(|child| self.node(child, around.clone()))
                .collect::<Result<Vec<_>>>();
            self.inherits = inherits;
            let children = children?;
            let statements = self.take_since(start);
            let column = quote!(::fused::prelude::Element::column([#(#children),*],0.).contents());
            let captures = self.captures(&[statements.clone(), column.clone()]);
            fields.push(
                quote!(__fused_slot: ::std::rc::Rc::new({#captures move|__fused_color: ::core::option::Option<u32>|{#statements #column}})),
            );
        }
        let color = self.passed_color(parent.color);
        Ok(quote!(#component{#(#fields),*}.build_in(#color)))
    }

    /// Emit one control-flow child inside a factory so row-local state is
    /// created only for a newly mounted key. Returns the captured setup
    /// statements and the child's element expression.
    fn branch(
        &mut self,
        child: &Node,
        bindings: Bindings,
        parent: Style,
    ) -> Result<(TokenStream, TokenStream)> {
        let start = self.statements.len();
        let old = std::mem::replace(&mut self.bindings, bindings);
        let result = self.expression(child, parent);
        self.bindings = old;
        let (_, _, child) = result?;
        Ok((self.take_since(start), child))
    }

    fn factory(
        &self,
        parameter: &TokenStream,
        statements: TokenStream,
        child: TokenStream,
    ) -> TokenStream {
        let captures = self.captures(&[statements.clone(), child.clone()]);
        let body = if statements.is_empty() {
            child
        } else {
            quote!({#statements #child})
        };
        if captures.is_empty() {
            quote!(move|#parameter|#body)
        } else {
            quote!({#captures move|#parameter|#body})
        }
    }

    pub(super) fn control(&mut self, node: &Node, raw: &str, parent: Style) -> Result<TokenStream> {
        let at = node.offset;
        let mut reads = Reads::new(&self.bindings);
        let mut locals = self.bindings.clone();
        let has_else = node.children.len() > 1;
        if node.tag == "each" {
            let invalid = || Error::at(at, "expected {#each items as item (item.id)}");
            let (source, pattern) = raw.split_once(" as ").ok_or_else(invalid)?;
            let (item, key) = pattern
                .trim_end()
                .strip_suffix(')')
                .and_then(|p| p.split_once('('))
                .ok_or_else(invalid)?;
            let item: Ident = self.parse(item.trim()).map_err(|_| invalid())?;
            if item.to_string().starts_with("__fused")
                || locals.fields.insert(item.to_string(), false).is_some()
            {
                return Err(Error::at(at, "loop variable shadows a binding"));
            }
            let key: Expr = self.parse(key)?;
            let mut source: Expr = self.parse(source)?;
            reads.visit_expr_mut(&mut source);
            let capture = reads.capture();
            let gap = parent.gap.unwrap_or_default();
            let (statements, child) = self.branch(&node.children[0], locals, parent.clone())?;
            let row = self.factory(&quote!(#item), statements, child);
            if !has_else {
                return Ok(quote!(
                    ::fused::prelude::Element::keyed(
                        {#capture move||#source}, |#item| #key, #row, #gap,
                    ).contents()
                ));
            }
            // `{:else}` occupies the same slot as the rows, so the tree depth
            // stays identical between the empty and non-empty states.
            let bindings = self.bindings.clone();
            let (statements, child) = self.branch(&node.children[1], bindings, parent.clone())?;
            let empty = self.factory(&quote!(), statements, child);
            return Ok(quote!(
                ::fused::prelude::Element::keyed_else(
                    {#capture move||#source}, |#item| #key, #row, #gap, #empty,
                ).contents()
            ));
        }
        let mut condition: Expr = self.parse(raw)?;
        reads.visit_expr_mut(&mut condition);
        let capture = reads.capture();
        let test = quote!({#capture move||#condition});
        let (statements, child) = self.branch(&node.children[0], locals, parent.clone())?;
        let yes = self.factory(&quote!(), statements, child);
        if !has_else {
            return Ok(quote!(::fused::prelude::Element::when(#test,#yes).contents()));
        }
        let bindings = self.bindings.clone();
        let (statements, child) = self.branch(&node.children[1], bindings, parent.clone())?;
        let no = self.factory(&quote!(), statements, child);
        Ok(quote!(::fused::prelude::Element::either(#test,#yes,#no).contents()))
    }
}
