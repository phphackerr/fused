//! Ahead-of-time compilation of a single Fused component.
mod codegen;
mod parser;
mod style;

use std::{env, fmt, fs, path::Path};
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
    /// One line per generated statement: generated line, source line, source column.
    pub map: String,
}

pub fn compile_source(source: &str) -> Result<Output> {
    let component = parser::parse(source)?;
    codegen::generate(source, component)
}

/// Build script entry point. Emits a factory named `app` into OUT_DIR.
pub fn compile(path: impl AsRef<Path>) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let path = path.as_ref();
    println!("cargo::rerun-if-changed={}", path.display());
    let source = fs::read_to_string(path)?;
    let output = compile_source(&source).map_err(|e| {
        let (line, col) = e.location(&source);
        format!("{}:{line}:{col}: {e}", path.display())
    })?;
    let dir = std::path::PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo OUT_DIR")?);
    fs::write(dir.join("fused.rs"), output.rust)?;
    fs::write(
        dir.join("fused.map"),
        format!("{}\n{}", path.display(), output.map),
    )?;
    Ok(())
}
