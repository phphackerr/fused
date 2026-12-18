//! `fused new`: a Cargo project with one component.
use crate::{Result, cargo::cargo};
use std::{fs, path::Path};

const REPOSITORY: &str = "https://github.com/phphackerr/fused";

pub fn run(directory: &str, fused: Option<&str>) -> Result<()> {
    let checkout = fused.map(|path| checkout(Path::new(path))).transpose()?;
    let root = std::path::absolute(directory).map_err(|e| format!("{directory}: {e}"))?;
    // Cargo checks the name, refuses to overwrite a project, creates the
    // repository, and registers the package in an enclosing workspace.
    let status = cargo()
        .args(["new", "--bin", "--quiet", "--"])
        .arg(&root)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err(String::new());
    }
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    };
    let manifest = fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|e| format!("cannot read the new Cargo.toml: {e}"))?;
    write("Cargo.toml", &dependencies(&manifest, checkout.as_deref()))?;
    write("build.rs", include_str!("../template/build.rs"))?;
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    let fill = |text: &str| text.replace("{{name}}", &name);
    write(
        "src/main.rs",
        &fill(include_str!("../template/src/main.rs")),
    )?;
    write(
        "src/App.fused",
        &fill(include_str!("../template/src/App.fused")),
    )?;
    println!("Created {name}. Run it with:\n\n  cd {directory}\n  fused dev\n");
    println!("The first build compiles the renderer and takes a few minutes.");
    Ok(())
}

/// Absolute path of a Fused checkout, written with forward slashes.
fn checkout(path: &Path) -> Result<String> {
    let path = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !path.join("crates/fused/Cargo.toml").is_file() {
        return Err(format!("{} is not a Fused checkout", path.display()));
    }
    let path = path.to_string_lossy().replace('\\', "/");
    Ok(path.trim_end_matches('/').to_owned())
}

fn dependencies(manifest: &str, checkout: Option<&str>) -> String {
    let source = |name: &str| match checkout {
        Some(path) => format!("{name} = {{ path = \"{path}/crates/{name}\" }}"),
        None => format!("{name} = {{ git = \"{REPOSITORY}\" }}"),
    };
    let manifest = manifest.trim_end();
    let manifest = manifest
        .strip_suffix("[dependencies]")
        .unwrap_or(manifest)
        .trim_end();
    format!(
        "{manifest}\n\n[dependencies]\n{}\n\n[build-dependencies]\n{}\n",
        source("fused"),
        source("fused-compiler")
    )
}

#[cfg(test)]
mod tests {
    use super::dependencies;

    #[test]
    fn manifest_gets_runtime_and_compiler() {
        let manifest = "[package]\nname = \"a\"\n\n[dependencies]\n";
        assert_eq!(
            dependencies(manifest, Some("D:/Fused")),
            "[package]\nname = \"a\"\n\n\
             [dependencies]\nfused = { path = \"D:/Fused/crates/fused\" }\n\n\
             [build-dependencies]\nfused-compiler = { path = \"D:/Fused/crates/fused-compiler\" }\n"
        );
        assert!(dependencies(manifest, None).contains("fused = { git = \"https://"));
    }

    #[test]
    fn template_component_compiles() {
        let source = include_str!("../template/src/App.fused").replace("{{name}}", "my-app");
        let output = fused_compiler::compile_source(&source).unwrap();
        assert!(output.warnings.is_empty());
    }
}
