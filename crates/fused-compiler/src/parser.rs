use crate::{Error, Result};
use rustc_lexer::{TokenKind, tokenize};

pub struct Component<'a> {
    pub script: &'a str,
    pub style: &'a str,
    pub root: Node<'a>,
}

pub struct Node<'a> {
    pub font: [Option<&'a str>; 6],
    pub dimensions: [Option<&'a str>; 2],
    pub colors: [Option<&'a str>; 2],
    pub inset: [Option<&'a str>; 4],
    pub props: Vec<(&'a str, &'a str, bool)>,
    pub directive: Option<&'a str>,
    pub offset: usize,
    pub tag: &'a str,
    pub class: Option<&'a str>,
    pub click: Option<&'a str>,
    /// Signal named by `bind:value` on a control.
    pub value: Option<&'a str>,
    /// Expression of `value` on a slider or a list without `bind:`.
    pub shown: Option<&'a str>,
    /// `<input type="range" />`.
    pub range: bool,
    /// Minimum, maximum and step of a slider.
    pub limits: [Option<&'a str>; 3],
    /// Expression with the texts of a `<select>`.
    pub options: Option<&'a str>,
    pub placeholder: Option<&'a str>,
    pub submit: Option<&'a str>,
    pub checkbox: bool,
    /// `<input type="radio" />`.
    pub radio: bool,
    /// Signal named by `bind:group` on a radio button.
    pub group: Option<&'a str>,
    /// Expression of `checked`, or a signal when written as `bind:checked`.
    pub checked: Option<(&'a str, bool)>,
    pub change: Option<&'a str>,
    pub disabled: Option<&'a str>,
    /// File shown by an image, relative to the component.
    pub src: Option<&'a str>,
    pub alt: Option<&'a str>,
    /// Expression with the function that paints a `<canvas>`.
    pub draw: Option<&'a str>,
    /// `<input type="checkbox" switch />`.
    pub switch: bool,
    /// Expression of `style:opacity`.
    pub opacity: Option<&'a str>,
    pub children: Vec<Node<'a>>,
    pub text: Vec<Part<'a>>,
}

pub enum Part<'a> {
    Static(&'a str),
    Expr(&'a str),
}

/// Tag of text written directly inside a label. No CSS selector matches it.
const TEXT: &str = "#text";

impl<'a> Node<'a> {
    fn new(tag: &'a str, offset: usize) -> Self {
        Self {
            inset: [None; 4],
            dimensions: [None; 2],
            font: [None; 6],
            colors: [None; 2],
            props: vec![],
            directive: None,
            offset,
            tag,
            class: None,
            click: None,
            value: None,
            shown: None,
            range: false,
            limits: [None; 3],
            options: None,
            placeholder: None,
            submit: None,
            checkbox: false,
            radio: false,
            group: None,
            checked: None,
            change: None,
            disabled: None,
            src: None,
            alt: None,
            draw: None,
            switch: false,
            opacity: None,
            children: vec![],
            text: vec![],
        }
    }
}

impl Node<'_> {
    /// Lays out children with flexbox.
    pub fn is_container(&self) -> bool {
        matches!(self.tag, "div" | "label") || self.tag == "button" && !self.children.is_empty()
    }
    /// Editable text, with one line or several.
    pub fn is_text_input(&self) -> bool {
        self.tag == "textarea" || self.tag == "input" && !self.is_check() && !self.range
    }
    /// A checkbox or a radio button.
    pub fn is_check(&self) -> bool {
        self.checkbox || self.radio
    }
    pub fn has_slot(&self) -> bool {
        self.tag == "slot" || self.children.iter().any(Self::has_slot)
    }
    pub fn references(&self, out: &mut Vec<String>) {
        if self.tag.as_bytes()[0].is_ascii_uppercase() {
            out.push(self.tag.to_string())
        }
        for child in &self.children {
            child.references(out)
        }
    }
}

impl Node<'_> {
    /// Reject attributes that belong to the other kind of input.
    fn check_input(&self) -> Result<()> {
        let message = if self.radio {
            if self.value.is_some()
                || self.placeholder.is_some()
                || self.submit.is_some()
                || self.limits.iter().any(Option::is_some)
                || matches!(self.checked, Some((_, true)))
            {
                "a radio button accepts bind:group, value, checked, onchange and disabled"
            } else {
                match (self.group, self.checked, self.shown, self.change) {
                    (Some(_), None, None, _) => {
                        "bind:group={signal} needs value={expression}, which the button writes"
                    }
                    (Some(_), None, Some(_), _) | (None, Some(_), _, Some(_)) => return Ok(()),
                    (None, Some(_), _, None) => {
                        "checked={value} needs onchange={handler}; use bind:group to write a signal"
                    }
                    _ => "a radio button requires bind:group={signal} or checked={value}",
                }
            }
        } else if self.group.is_some() {
            "bind:group requires <input type=\"radio\" />"
        } else if self.range || self.tag == "select" {
            let what = if self.range { "a slider" } else { "<select>" };
            if self.placeholder.is_some() || self.submit.is_some() || self.checked.is_some() {
                return Err(Error::at(
                    self.offset,
                    format!("{what} accepts bind:value, value, onchange and disabled"),
                ));
            }
            if !self.range && self.options.is_none() {
                "<select> requires options={list}"
            } else {
                match (self.value, self.shown, self.change) {
                    (None, None, _) | (Some(_), Some(_), _) => {
                        return Err(Error::at(
                            self.offset,
                            format!(
                                "{what} requires bind:value={{signal}} or value={{expression}}"
                            ),
                        ));
                    }
                    (_, Some(_), None) => {
                        "value={expression} needs onchange={handler}; use bind:value to write a signal"
                    }
                    _ => return Ok(()),
                }
            }
        } else if self.limits.iter().any(Option::is_some) || self.shown.is_some() {
            "min, max, step and value={expression} require <input type=\"range\" />"
        } else if self.checkbox {
            if self.value.is_some() || self.placeholder.is_some() || self.submit.is_some() {
                "a checkbox accepts bind:checked, checked, onchange and disabled"
            } else {
                match (self.checked, self.change) {
                    (None, _) => "a checkbox requires bind:checked={signal} or checked={value}",
                    (Some((_, false)), None) => {
                        "checked={value} needs onchange={handler}; use bind:checked to write a signal"
                    }
                    _ => return Ok(()),
                }
            }
        } else if self.checked.is_some() || self.change.is_some() {
            "checked and onchange require <input type=\"checkbox\" />"
        } else if self.value.is_none() {
            return Err(Error::at(
                self.offset,
                format!("<{}> requires bind:value={{signal}}", self.tag),
            ));
        } else {
            return Ok(());
        };
        Err(Error::at(self.offset, message))
    }
}

struct Cursor<'a> {
    source: &'a str,
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.pos..]
    }
    fn skip(&mut self) {
        self.pos = self.source.len() - self.rest().trim_start().len()
    }
    fn take(&mut self, s: &str) -> bool {
        if self.rest().starts_with(s) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.take(s) {
            Ok(())
        } else {
            Err(Error::at(self.pos, format!("expected `{s}`")))
        }
    }
    fn until(&mut self, end: &str) -> Result<&'a str> {
        let start = self.pos;
        let len = self
            .rest()
            .find(end)
            .ok_or_else(|| Error::at(start, format!("missing `{end}`")))?;
        self.pos += len + end.len();
        Ok(&self.source[start..start + len])
    }
    fn name(&mut self) -> Result<&'a str> {
        let start = self.pos;
        self.pos += self
            .rest()
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, b'-' | b'_'))
            .count();
        if self.pos == start {
            return Err(Error::at(start, "expected name"));
        }
        Ok(&self.source[start..self.pos])
    }

    // Rust literals and comments may contain braces or a closing script tag.
    fn rust(&mut self, script: bool) -> Result<&'a str> {
        let start = self.pos;
        let mut depth = 0;
        for token in tokenize(self.rest()) {
            if script && self.take("</script>") {
                return Ok(&self.source[start..self.pos - 9]);
            }
            match token.kind {
                TokenKind::OpenBrace => depth += 1,
                TokenKind::CloseBrace if !script && depth == 0 => {
                    self.pos += 1;
                    return Ok(&self.source[start..self.pos - 1]);
                }
                TokenKind::CloseBrace => depth -= 1,
                _ => {}
            }
            self.pos += token.len;
        }
        Err(Error::at(
            start,
            if script {
                "missing </script>"
            } else {
                "unclosed expression"
            },
        ))
    }

    /// Text with `{expressions}` up to the next tag or block.
    fn text(&mut self, node: &mut Node<'a>) -> Result<()> {
        while !self.rest().starts_with('<') {
            if node.tag == TEXT && self.rest().starts_with("{#") {
                break;
            }
            if self.take("{") {
                node.text.push(Part::Expr(self.rust(false)?))
            } else {
                let n = self
                    .rest()
                    .find(['<', '{'])
                    .ok_or_else(|| Error::at(node.offset, "text has no closing tag after it"))?;
                node.text.push(Part::Static(&self.rest()[..n]));
                self.pos += n;
            }
        }
        Ok(())
    }

    fn node(&mut self, depth: usize) -> Result<Node<'a>> {
        let offset = self.pos;
        if depth > 128 {
            return Err(Error::at(offset, "template nesting exceeds 128 levels"));
        }
        if self.take("{#") {
            let tag = self.name()?;
            if !matches!(tag, "if" | "each") {
                return Err(Error::at(offset, "expected #if or #each"));
            }
            let directive = self.rust(false)?.trim();
            self.skip();
            let mut children = vec![self.node(depth + 1)?];
            self.skip();
            if self.take("{:else}") {
                self.skip();
                children.push(self.node(depth + 1)?);
                self.skip();
            }
            self.expect(&format!("{{/{tag}}}"))?;
            return Ok(Node {
                directive: Some(directive),
                children,
                ..Node::new(tag, offset)
            });
        }
        self.expect("<")?;
        let tag = self.name()?;
        let custom = tag.as_bytes()[0].is_ascii_uppercase() && !tag.contains('-');
        if !custom
            && !matches!(
                tag,
                "div"
                    | "label"
                    | "h1"
                    | "p"
                    | "span"
                    | "button"
                    | "input"
                    | "textarea"
                    | "select"
                    | "img"
                    | "canvas"
                    | "slot"
            )
        {
            return Err(Error::at(offset, format!("unsupported element <{tag}>")));
        }
        let mut node = Node::new(tag, offset);
        loop {
            self.skip();
            if (custom
                || matches!(
                    tag,
                    "slot" | "input" | "textarea" | "select" | "img" | "canvas"
                ))
                && self.take("/>")
            {
                if tag == "img" && node.src.is_none() {
                    return Err(Error::at(offset, "<img> requires src=\"file.png\""));
                }
                if tag == "canvas" && node.draw.is_none() {
                    return Err(Error::at(offset, "<canvas> requires draw={function}"));
                }
                if matches!(tag, "input" | "textarea" | "select") {
                    node.check_input()?;
                }
                if node.switch && !node.checkbox {
                    return Err(Error::at(offset, "switch requires type=\"checkbox\""));
                }
                return Ok(node);
            }
            if matches!(tag, "input" | "textarea" | "select" | "img" | "canvas")
                && self.rest().starts_with('>')
            {
                return Err(Error::at(self.pos, format!("close <{tag}> with `/>`")));
            }
            if tag == "slot" {
                return Err(Error::at(offset, "expected <slot />"));
            }
            if self.take(">") {
                break;
            }
            let at = self.pos;
            let inline_style = self.take("style:");
            let bind =
                (custom || matches!(tag, "input" | "textarea" | "select")) && self.take("bind:");
            let name = self.name()?;
            self.skip();
            // `disabled` alone means `disabled={true}`, as in HTML.
            if !custom && !bind && name == "disabled" && !self.rest().starts_with('=') {
                if !matches!(tag, "button" | "input" | "textarea" | "select")
                    || node.disabled.is_some()
                {
                    return Err(Error::at(at, "disabled requires a button or an input"));
                }
                node.disabled = Some("true");
                continue;
            }
            if tag == "input" && !bind && name == "switch" && !node.switch {
                node.switch = true;
                continue;
            }
            self.expect("=")?;
            self.skip();
            if inline_style {
                let binding = match name {
                    "top" => &mut node.inset[0],
                    "right" => &mut node.inset[1],
                    "bottom" => &mut node.inset[2],
                    "left" => &mut node.inset[3],
                    "font-family" if matches!(tag, "p" | "span" | "h1") => &mut node.font[0],
                    "font-size" if matches!(tag, "p" | "span" | "h1") => &mut node.font[1],
                    "line-height" if matches!(tag, "p" | "span" | "h1") => &mut node.font[2],
                    "font-weight" if matches!(tag, "p" | "span" | "h1") => &mut node.font[3],
                    "font-style" if matches!(tag, "p" | "span" | "h1") => &mut node.font[5],
                    "text-decoration" if matches!(tag, "p" | "span" | "h1") => &mut node.font[4],
                    "width" => &mut node.dimensions[0],
                    "height" => &mut node.dimensions[1],
                    "opacity" => &mut node.opacity,
                    "color" if matches!(tag, "p" | "span" | "h1") => &mut node.colors[0],
                    "background" | "background-color"
                        if matches!(tag, "div" | "p" | "span" | "h1") =>
                    {
                        &mut node.colors[1]
                    }
                    _ => {
                        return Err(Error::at(
                            at,
                            format!("unsupported style:{name} on <{tag}>"),
                        ));
                    }
                };
                if custom || binding.is_some() {
                    return Err(Error::at(
                        at,
                        "style binding requires a built-in element and must be unique",
                    ));
                }
                self.expect("{")?;
                *binding = Some(self.rust(false)?.trim());
                continue;
            }
            if custom {
                if node.props.iter().any(|(n, _, _)| *n == name)
                    || syn::parse_str::<syn::Ident>(name).is_err()
                {
                    return Err(Error::at(at, "invalid or duplicate prop"));
                }
                self.expect("{")?;
                node.props.push((name, self.rust(false)?.trim(), bind));
                continue;
            }
            if bind {
                self.expect("{")?;
                match name {
                    "value" if node.value.is_none() => node.value = Some(self.rust(false)?.trim()),
                    "checked" if node.checked.is_none() => {
                        node.checked = Some((self.rust(false)?.trim(), true))
                    }
                    "group" if tag == "input" && node.group.is_none() => {
                        node.group = Some(self.rust(false)?.trim())
                    }
                    _ => {
                        return Err(Error::at(
                            at,
                            "expected one bind:value, bind:checked or bind:group on <input>",
                        ));
                    }
                }
                continue;
            }
            match name {
                "placeholder"
                    if matches!(tag, "input" | "textarea") && node.placeholder.is_none() =>
                {
                    self.expect("\"")?;
                    node.placeholder = Some(self.until("\"")?)
                }
                "onsubmit" if tag == "input" && node.submit.is_none() => {
                    self.expect("{")?;
                    node.submit = Some(self.rust(false)?.trim())
                }
                "type" if tag == "input" => {
                    self.expect("\"")?;
                    node.checkbox = match self.until("\"")? {
                        "checkbox" => true,
                        "text" => false,
                        "range" => {
                            node.range = true;
                            false
                        }
                        "radio" => {
                            node.radio = true;
                            false
                        }
                        other => {
                            return Err(Error::at(at, format!("unsupported input type `{other}`")));
                        }
                    }
                }
                "checked" if tag == "input" && node.checked.is_none() => {
                    self.expect("{")?;
                    node.checked = Some((self.rust(false)?.trim(), false))
                }
                "onchange" if matches!(tag, "input" | "select") && node.change.is_none() => {
                    self.expect("{")?;
                    node.change = Some(self.rust(false)?.trim())
                }
                "disabled"
                    if matches!(tag, "button" | "input" | "textarea" | "select")
                        && node.disabled.is_none() =>
                {
                    self.expect("{")?;
                    node.disabled = Some(self.rust(false)?.trim())
                }
                "value" if matches!(tag, "input" | "select") && node.shown.is_none() => {
                    self.expect("{")?;
                    node.shown = Some(self.rust(false)?.trim())
                }
                "options" if tag == "select" && node.options.is_none() => {
                    self.expect("{")?;
                    node.options = Some(self.rust(false)?.trim())
                }
                "min" | "max" | "step" if tag == "input" => {
                    let index = ["min", "max", "step"].iter().position(|n| *n == name);
                    let limit = &mut node.limits[index.unwrap_or_default()];
                    if limit.is_some() {
                        return Err(Error::at(at, format!("duplicate attribute `{name}`")));
                    }
                    self.expect("{")?;
                    *limit = Some(self.rust(false)?.trim())
                }
                "src" if tag == "img" && node.src.is_none() => {
                    if !self.take("\"") {
                        return Err(Error::at(at, "src must be a file name in quotes"));
                    }
                    node.src = Some(self.until("\"")?)
                }
                "alt" if tag == "img" && node.alt.is_none() => {
                    self.expect("\"")?;
                    node.alt = Some(self.until("\"")?)
                }
                "draw" if tag == "canvas" && node.draw.is_none() => {
                    self.expect("{")?;
                    node.draw = Some(self.rust(false)?.trim())
                }
                "class" if node.class.is_none() => {
                    self.expect("\"")?;
                    node.class = Some(self.until("\"")?)
                }
                "onclick" if tag == "button" && node.click.is_none() => {
                    self.expect("{")?;
                    node.click = Some(self.rust(false)?.trim())
                }
                _ => {
                    return Err(Error::at(
                        at,
                        format!("unsupported or duplicate attribute `{name}`"),
                    ));
                }
            }
        }
        // A button has text, or elements and no text of its own.
        let inside = self.rest().trim_start();
        let filled = tag == "button"
            && (inside.starts_with("{#") || inside.starts_with('<') && !inside.starts_with("</"));
        if matches!(tag, "div" | "label") || custom || filled {
            self.skip();
            while !self.rest().starts_with("</") {
                if tag == "label" && !self.rest().starts_with('<') && !self.rest().starts_with("{#")
                {
                    let mut text = Node::new(TEXT, self.pos);
                    self.text(&mut text)?;
                    node.children.push(text);
                    continue;
                }
                node.children.push(self.node(depth + 1)?);
                self.skip();
            }
        } else {
            self.text(&mut node)?;
        }
        self.expect(&format!("</{tag}>"))?;
        Ok(node)
    }
}

pub fn parse(source: &str) -> Result<Component<'_>> {
    let mut c = Cursor { source, pos: 0 };
    c.skip();
    let script = if c.take("<script>") {
        c.rust(true)?
    } else {
        &source[..0]
    };
    c.skip();
    let root = c.node(0)?;
    c.skip();
    let style = if c.take("<style>") {
        c.until("</style>")?
    } else {
        &source[..0]
    };
    c.skip();
    if !c.rest().is_empty() {
        return Err(Error::at(
            c.pos,
            "expected one root followed by an optional style block",
        ));
    }
    Ok(Component {
        root,
        script,
        style,
    })
}
