//! Project creation, development, and build commands for Fused.
mod cargo;
mod create;
mod dev;
mod diagnostic;
mod watch;

use std::process::ExitCode;

type Result<T> = std::result::Result<T, String>;

const HELP: &str = "\
Create and run Fused applications.

Usage:
  fused new <directory> [--path <fused checkout>]
      Create a project. It uses Fused from GitHub unless --path names a local copy.
  fused dev [-p <package>] [-- <application arguments>]
      Build and run the application. Rebuild and restart it when a file changes.
  fused build [-p <package>] [--release]
      Build the application once.

Errors in generated code point to the .fused file they come from.";

fn main() -> ExitCode {
    let result = match Command::parse(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            println!("{HELP}");
            Ok(())
        }
        Ok(Command::New { directory, fused }) => create::run(&directory, fused.as_deref()),
        Ok(Command::Dev { package, args }) => dev::run(package, &args),
        Ok(Command::Build { package, release }) => build(package, release),
        Err(error) => Err(format!("{error}\n\nRun `fused --help` for usage.")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // An empty message means that the build already printed its errors.
        Err(error) => {
            if !error.is_empty() {
                eprintln!("error: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn build(package: Option<String>, release: bool) -> Result<()> {
    let build = cargo::Project::find(package)?.build(release)?;
    if !build.success {
        return Err(String::new());
    }
    for executable in &build.executables {
        println!("{}", executable.path.display());
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    New {
        directory: String,
        fused: Option<String>,
    },
    Dev {
        package: Option<String>,
        args: Vec<String>,
    },
    Build {
        package: Option<String>,
        release: bool,
    },
}

impl Command {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self> {
        let mut args = args.peekable();
        let Some(name) = args.next() else {
            return Ok(Self::Help);
        };
        if args
            .peek()
            .is_some_and(|arg| arg == "--help" || arg == "-h")
        {
            return Ok(Self::Help);
        }
        let value = |args: &mut dyn Iterator<Item = String>, option: &str| {
            args.next().ok_or_else(|| format!("{option} needs a value"))
        };
        let (mut package, mut directory, mut fused) = (None, None, None);
        let (mut release, mut rest) = (false, Vec::new());
        while let Some(arg) = args.next() {
            match (name.as_str(), arg.as_str()) {
                ("dev" | "build", "-p" | "--package") => package = Some(value(&mut args, &arg)?),
                ("build", "--release") => release = true,
                ("dev", "--") => rest.extend(args.by_ref()),
                ("new", "--path") => fused = Some(value(&mut args, &arg)?),
                ("new", _) if directory.is_none() && !arg.starts_with('-') => directory = Some(arg),
                _ => return Err(format!("unexpected argument `{arg}`")),
            }
        }
        match name.as_str() {
            "help" | "--help" | "-h" => Ok(Self::Help),
            "new" => Ok(Self::New {
                directory: directory.ok_or("`fused new` needs a directory")?,
                fused,
            }),
            "dev" => Ok(Self::Dev {
                package,
                args: rest,
            }),
            "build" => Ok(Self::Build { package, release }),
            _ => Err(format!("unknown command `{name}`")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Command;

    #[test]
    fn arguments_are_parsed_per_command() {
        let parse = |line: &str| Command::parse(line.split_whitespace().map(str::to_owned));
        assert_eq!(parse(""), Ok(Command::Help));
        assert_eq!(parse("dev --help"), Ok(Command::Help));
        assert_eq!(
            parse("dev -p notes -- --release file"),
            Ok(Command::Dev {
                package: Some("notes".into()),
                args: vec!["--release".into(), "file".into()],
            })
        );
        assert_eq!(
            parse("new my-app --path ../Fused"),
            Ok(Command::New {
                directory: "my-app".into(),
                fused: Some("../Fused".into()),
            })
        );
        for line in ["new", "run", "dev --release", "build -p", "new a b"] {
            assert!(parse(line).is_err(), "{line}");
        }
    }
}
