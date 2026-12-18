use crate::{Error, Result};
use rustc_lexer::{TokenKind, tokenize};

pub struct Component<'a> {
    pub script: &'a str,
    pub style: &'a str,
    pub root: Node<'a>,
}

pub struct Node<'a> {
    pub offset: usize,
    pub tag: &'a str,
    pub class: Option<&'a str>,
    pub click: Option<&'a str>,
    pub children: Vec<Node<'a>>,
    pub text: Vec<Part<'a>>,
}

pub enum Part<'a> {
    Static(&'a str),
    Expr(&'a str),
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
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'-')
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

    fn node(&mut self, depth: usize) -> Result<Node<'a>> {
        let offset = self.pos;
        if depth > 128 {
            return Err(Error::at(offset, "template nesting exceeds 128 levels"));
        }
        self.expect("<")?;
        let tag = self.name()?;
        if !matches!(tag, "div" | "h1" | "p" | "span" | "button") {
            return Err(Error::at(offset, format!("unsupported element <{tag}>")));
        }
        let mut node = Node {
            offset,
            tag,
            class: None,
            click: None,
            children: vec![],
            text: vec![],
        };
        loop {
            self.skip();
            if self.take(">") {
                break;
            }
            let at = self.pos;
            let name = self.name()?;
            self.skip();
            self.expect("=")?;
            self.skip();
            match name {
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
        if tag == "div" {
            self.skip();
            while !self.rest().starts_with("</") {
                node.children.push(self.node(depth + 1)?);
                self.skip();
            }
        } else {
            while !self.rest().starts_with('<') {
                if self.take("{") {
                    node.text.push(Part::Expr(self.rust(false)?))
                } else {
                    let n = self
                        .rest()
                        .find(['<', '{'])
                        .ok_or_else(|| Error::at(offset, format!("unclosed <{tag}>")))?;
                    node.text.push(Part::Static(&self.rest()[..n]));
                    self.pos += n;
                }
            }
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
