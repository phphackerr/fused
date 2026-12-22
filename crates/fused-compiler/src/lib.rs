//! Ahead-of-time compilation of a single Fused component.
mod codegen;
mod parser;
mod style;

use std::{
    env, fmt, fs,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error {
    offset: usize,
    message: String,
}
impl Error {
    fn at(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset,
            message: message.into(),
        }
    }
    pub fn location(&self, source: &str) -> (usize, usize) {
        location(source, self.offset)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}

fn location(source: &str, offset: usize) -> (usize, usize) {
    let prefix = &source[..source.floor_char_boundary(offset.min(source.len()))];
    (
        1 + prefix.matches('\n').count(),
        1 + prefix.rsplit('\n').next().unwrap_or("").chars().count(),
    )
}

pub struct Output {
    pub rust: String,
    /// One line per mapped token or statement, as byte ranges:
    /// `generated_start generated_end source_start source_end`.
    /// A statement's line comes before its tokens and has an empty source range.
    pub map: String,
    /// Files compiled into the application.
    pub files: Vec<PathBuf>,
    /// Styles that compile but have no visible effect.
    pub warnings: Vec<Error>,
}

/// Compile a component without a file. Images are relative to the working
/// directory.
pub fn compile_source(source: &str) -> Result<Output> {
    let component = parser::parse(source)?;
    codegen::generate(source, component, Path::new(""), None)
}

/// Build script entry point. Emits a factory named `app` into OUT_DIR.
pub fn compile(path: impl AsRef<Path>) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo OUT_DIR")?);
    let mut visited = std::collections::BTreeSet::new();
    let mut stack = Vec::new();
    compile_file(path.as_ref(), None, &dir, &mut visited, &mut stack)
}

/// Compile a typed component for embedding in a Rust-owned view.
/// Include `component_<Name>.rs` from OUT_DIR in the module that builds it.
pub fn compile_view(path: impl AsRef<Path>) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let path = path.as_ref();
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("missing component name")?;
    syn::parse_str::<syn::Ident>(name)?;
    let dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo OUT_DIR")?);
    compile_file(
        path,
        Some(name),
        &dir,
        &mut Default::default(),
        &mut Vec::new(),
    )
}

fn compile_file(
    path: &Path,
    name: Option<&str>,
    dir: &Path,
    visited: &mut std::collections::BTreeSet<String>,
    stack: &mut Vec<String>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid component filename")?
        .to_owned();
    if stack.contains(&stem) {
        return Err(format!("cyclic component import: {} -> {stem}", stack.join(" -> ")).into());
    }
    if !visited.insert(stem.clone()) {
        return Ok(());
    }
    stack.push(stem);
    println!("cargo::rerun-if-changed={}", path.display());
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut references = Vec::new();
    let mut output = parser::parse(&source)
        .and_then(|c| {
            if name.is_none() && c.root.has_slot() {
                return Err(Error::at(
                    c.root.offset,
                    "entry component cannot contain a slot",
                ));
            }
            c.root.references(&mut references);
            let directory = path.parent().unwrap_or(Path::new(""));
            codegen::generate(&source, c, directory, name)
        })
        .map_err(|e| {
            let (line, col) = e.location(&source);
            format!("{}:{line}:{col}: {e}", path.display())
        })?;
    for file in &output.files {
        println!("cargo::rerun-if-changed={}", file.display());
    }
    for warning in &output.warnings {
        let (line, col) = warning.location(&source);
        println!("cargo::warning={}:{line}:{col}: {warning}", path.display());
    }
    for child in references {
        compile_file(
            &path.with_file_name(format!("{child}.fused")),
            Some(&child),
            dir,
            visited,
            stack,
        )?;
    }
    stack.pop();
    if stack.is_empty() {
        for child in visited
            .iter()
            .filter(|s| Some(s.as_str()) != path.file_stem().and_then(|s| s.to_str()))
        {
            output
                .rust
                .push_str(&format!("include!(\"component_{child}.rs\");\n"));
        }
    }
    let file = name.map_or_else(|| "fused".to_owned(), |name| format!("component_{name}"));
    fs::write(dir.join(format!("{file}.rs")), output.rust)?;
    fs::write(
        dir.join(format!("{file}.map")),
        format!("{}\n{}", path.display(), output.map),
    )?;
    Ok(())
}
