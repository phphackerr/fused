//! Prints generated tokens and records where each one came from.
use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use std::fmt::Write;

/// Generated Rust with a map of byte ranges.
pub(super) struct Printer<'a> {
    pub source: &'a str,
    pub rust: String,
    /// `generated_start generated_end source_start source_end` per line.
    pub map: String,
}

impl Printer<'_> {
    /// Print one statement on its own line. The whole line maps to `at`, and
    /// tokens copied from the component map to their exact position.
    pub fn statement(&mut self, at: usize, tokens: TokenStream) {
        let start = self.rust.len();
        let mut map = String::new();
        self.tokens(tokens, &mut map);
        let end = self.rust.len();
        self.rust.push('\n');
        writeln!(self.map, "{start} {end} {at} {at}").unwrap();
        self.map.push_str(&map);
    }

    fn tokens(&mut self, tokens: TokenStream, map: &mut String) {
        for token in tokens {
            match &token {
                TokenTree::Group(group) => {
                    let (open, close) = match group.delimiter() {
                        Delimiter::Parenthesis => ("(", ")"),
                        Delimiter::Brace => ("{ ", "}"),
                        Delimiter::Bracket => ("[", "]"),
                        Delimiter::None => ("", ""),
                    };
                    self.rust.push_str(open);
                    self.tokens(group.stream(), map);
                    self.rust.push_str(close);
                }
                token => {
                    let source = token.span().byte_range();
                    let start = self.rust.len();
                    write!(self.rust, "{token}").unwrap();
                    // Tokens made by the compiler have an empty span or one
                    // that points into a snippet of its own. Its temporaries
                    // carry the span of the expression they hold.
                    let text = &self.rust[start..];
                    if !source.is_empty()
                        && (self.source.get(source.clone()) == Some(text)
                            || text.starts_with("__fused"))
                    {
                        let (end, from, to) = (self.rust.len(), source.start, source.end);
                        writeln!(map, "{start} {end} {from} {to}").unwrap();
                    }
                }
            }
            let joint =
                matches!(&token, TokenTree::Punct(punct) if punct.spacing() == Spacing::Joint);
            if !joint && !self.rust.ends_with(' ') {
                self.rust.push(' ');
            }
        }
    }
}
