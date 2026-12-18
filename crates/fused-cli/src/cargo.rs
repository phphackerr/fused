//! Runs Cargo and translates its messages.
use crate::{
    Result,
    diagnostic::{self, Diagnostic, Maps},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

pub fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

pub struct Project {
    package: Option<String>,
    /// Root directory of each workspace package.
    packages: BTreeMap<String, PathBuf>,
    /// Packages whose sources are watched from the start.
    selected: Vec<String>,
    workspace: PathBuf,
    target: PathBuf,
}

pub struct Executable {
    pub name: String,
    pub path: PathBuf,
    /// Cargo reused the previous result.
    pub fresh: bool,
}

#[derive(Default)]
pub struct Build {
    pub success: bool,
    pub executables: Vec<Executable>,
    /// Local files and directories that affect the result.
    pub inputs: BTreeSet<PathBuf>,
}

impl Project {
    pub fn find(package: Option<String>) -> Result<Self> {
        let output = cargo()
            .args(["metadata", "--no-deps", "--format-version", "1"])
            .output()
            .map_err(|e| format!("cannot run cargo: {e}"))?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(error.trim().trim_start_matches("error: ").to_owned());
        }
        let metadata: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
        let mut packages = BTreeMap::new();
        for package in list(&metadata["packages"]) {
            let root = parent(&package["manifest_path"]).to_owned();
            packages.insert(text(&package["name"]).to_owned(), root);
        }
        let here = std::env::current_dir().map_err(|e| e.to_string())?;
        let nearest = packages
            .iter()
            .filter(|(_, root)| here.starts_with(root))
            .max_by_key(|(_, root)| root.as_os_str().len())
            .map(|(name, _)| name.clone());
        let selected = match package.clone().or(nearest) {
            Some(name) if packages.contains_key(&name) => vec![name],
            Some(name) => return Err(format!("there is no package `{name}` in this workspace")),
            None => packages.keys().cloned().collect(),
        };
        Ok(Self {
            package,
            packages,
            selected,
            workspace: text(&metadata["workspace_root"]).into(),
            target: text(&metadata["target_directory"]).into(),
        })
    }

    /// What to watch before the first build succeeds.
    pub fn inputs(&self) -> Vec<PathBuf> {
        let mut inputs = vec![self.workspace.join("Cargo.toml")];
        for name in &self.selected {
            inputs.extend(sources(&self.packages[name]));
        }
        inputs
    }

    /// Build and print translated diagnostics to stderr.
    pub fn build(&self, release: bool) -> Result<Build> {
        let mut command = cargo();
        command.args(["build", "--color", "never", "--message-format"]);
        command.arg(if diagnostic::color() {
            "json-diagnostic-rendered-ansi"
        } else {
            "json"
        });
        if let Some(package) = &self.package {
            command.args(["--package", package]);
        }
        if release {
            command.arg("--release");
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run cargo: {e}"))?;
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let mut build = Build::default();
        thread::scope(|scope| {
            scope.spawn(|| self.progress(stderr));
            let mut maps = Maps::default();
            let mut shown = BTreeSet::new();
            for line in lines(stdout) {
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    self.message(&message, &mut build, &mut maps, &mut shown);
                }
            }
        });
        build.success = child.wait().map_err(|e| e.to_string())?.success();
        Ok(build)
    }

    fn message(
        &self,
        message: &Value,
        build: &mut Build,
        maps: &mut Maps,
        shown: &mut BTreeSet<String>,
    ) {
        let root = parent(&message["manifest_path"]);
        match text(&message["reason"]) {
            "compiler-message" => {
                let text = maps.render(&message["message"], root, diagnostic::color());
                // One mistake can break several pieces of generated code.
                if !text.is_empty() && shown.insert(text.clone()) {
                    eprintln!("{text}\n");
                }
            }
            "compiler-artifact" => {
                // Packages from a registry or a repository do not change.
                if text(&message["package_id"]).starts_with("path+") {
                    build.inputs.extend(sources(root));
                }
                let is_bin = list(&message["target"]["kind"])
                    .iter()
                    .any(|kind| kind == "bin");
                let Some(path) = message["executable"].as_str().filter(|_| is_bin) else {
                    return;
                };
                let path = PathBuf::from(path);
                // Cargo lists every input here, such as included assets. Files
                // it generated itself change with each build.
                let inputs = std::fs::read_to_string(path.with_extension("d"));
                build.inputs.extend(
                    dep_info(&inputs.unwrap_or_default())
                        .into_iter()
                        .filter(|input| !input.starts_with(&self.target)),
                );
                build.executables.push(Executable {
                    name: text(&message["target"]["name"]).to_owned(),
                    path,
                    fresh: message["fresh"] == true,
                });
            }
            _ => {}
        }
    }

    /// Forward progress. Errors and warnings from the Fused compiler arrive as
    /// text from the build script, so show their source here.
    fn progress(&self, stderr: impl Read) {
        let mut failure: Vec<String> = Vec::new();
        for line in lines(stderr) {
            if !failure.is_empty() || line.starts_with("error: failed to run custom build command")
            {
                failure.push(line);
            } else if let Some(warning) = self.warning(&line) {
                eprintln!("{warning}\n");
            } else {
                eprintln!("{line}");
            }
        }
        if let Some(error) = build_script_error(&failure) {
            eprintln!("{error}\n");
        } else {
            failure.iter().for_each(|line| eprintln!("{line}"));
        }
    }

    /// `warning: package@version: src/App.fused:3:1: message`
    fn warning(&self, line: &str) -> Option<String> {
        let (package, message) = line.strip_prefix("warning: ")?.split_once(": ")?;
        let root = self.packages.get(package.split('@').next()?)?;
        let warning = Diagnostic::from_compiler("warning", message, root)?;
        Some(warning.render(diagnostic::color()))
    }
}

/// The message printed by `fused_compiler::compile` inside Cargo's report.
fn build_script_error(lines: &[String]) -> Option<String> {
    let first = lines.first()?;
    let root = &first[first.rfind('(')? + 1..first.rfind(')')?];
    let start = lines.iter().position(|line| line.trim() == "--- stderr")?;
    lines[start + 1..]
        .iter()
        .find_map(|line| Diagnostic::from_compiler("error", line.trim(), Path::new(root)))
        .map(|error| error.render(diagnostic::color()))
}

fn sources(root: &Path) -> [PathBuf; 3] {
    ["src", "Cargo.toml", "build.rs"].map(|name| root.join(name))
}

/// Inputs from a Makefile rule: `target: a b\ c`.
fn dep_info(rule: &str) -> Vec<PathBuf> {
    let Some((_, inputs)) = rule.lines().next().and_then(|line| line.split_once(": ")) else {
        return Vec::new();
    };
    inputs
        .replace("\\ ", "\0")
        .split(' ')
        .filter(|path| !path.is_empty())
        .map(|path| path.replace('\0', " ").into())
        .collect()
}

fn lines(stream: impl Read) -> impl Iterator<Item = String> {
    BufReader::new(stream)
        .split(b'\n')
        .map_while(std::result::Result::ok)
        .map(|line| {
            String::from_utf8_lossy(&line)
                .trim_end_matches('\r')
                .to_owned()
        })
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn parent(path: &Value) -> &Path {
    Path::new(text(path)).parent().unwrap_or(Path::new(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dep_info_keeps_escaped_spaces_and_drive_letters() {
        assert_eq!(
            dep_info("D:\\t\\app.exe: D:\\my\\ app\\a.rs D:\\b.fused\n"),
            [PathBuf::from("D:\\my app\\a.rs"), "D:\\b.fused".into()]
        );
        assert!(dep_info("").is_empty());
    }
}
