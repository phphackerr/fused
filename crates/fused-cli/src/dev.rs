//! `fused dev`: build, run, and restart after changes.
use crate::{
    Result,
    cargo::{Build, Executable, Project},
    watch::Watcher,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::Duration,
};

const POLL: Duration = Duration::from_millis(200);

/// The running application. Dropping it closes the window.
struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn run(package: Option<String>, args: &[String]) -> Result<()> {
    let project = Project::find(package)?;
    let mut watcher = Watcher::default();
    let mut seen = watcher.add(project.inputs());
    let mut app: Option<App> = None;
    loop {
        let build = project.build(false)?;
        // Files found by this build are new to the watcher, not changed.
        seen.extend(watcher.add(build.inputs.iter().cloned()));
        if build.success {
            let executable = single(&build)?;
            if app.is_none() || !executable.fresh {
                let restarted = app.is_some();
                // The old window stays open until its replacement is built.
                drop(app.take());
                app = Some(start(&executable.path, args)?);
                let state = if restarted { "Restarted" } else { "Running" };
                eprintln!("{state}. Watching for changes, press Ctrl+C to stop.");
            }
        } else {
            eprintln!("Build failed. Waiting for changes.");
        }
        loop {
            sleep(POLL);
            let exit = match &mut app {
                Some(app) => app.0.try_wait().map_err(|e| e.to_string())?,
                None => None,
            };
            if let Some(status) = exit {
                app = None;
                // Closing the window ends the session, unless there is an
                // error to fix.
                if status.success() && build.success {
                    return Ok(());
                }
                eprintln!("The application stopped ({status}). Waiting for changes.");
            }
            let mut now = watcher.snapshot();
            if now != seen {
                // Editors can write several files, or one file in steps.
                loop {
                    sleep(POLL / 2);
                    let next = watcher.snapshot();
                    if next == now {
                        break;
                    }
                    now = next;
                }
                seen = now;
                break;
            }
        }
    }
}

fn single(build: &Build) -> Result<&Executable> {
    match build.executables.as_slice() {
        [executable] => Ok(executable),
        [] => Err("this package has no executable".into()),
        many => {
            let names: Vec<_> = many.iter().map(|e| e.name.as_str()).collect();
            Err(format!(
                "choose one application with -p: {}",
                names.join(", ")
            ))
        }
    }
}

/// Run a copy, because Windows locks a running executable and the next build
/// could not replace it.
fn start(executable: &Path, args: &[String]) -> Result<App> {
    let copy = running_copy(executable);
    let mut attempts = 0;
    while let Err(error) = fs::copy(executable, &copy) {
        // The lock can outlive the process for a moment.
        attempts += 1;
        if attempts == 20 {
            return Err(format!("cannot write {}: {error}", copy.display()));
        }
        sleep(Duration::from_millis(50));
    }
    Command::new(&copy)
        .args(args)
        .stdin(Stdio::null())
        .spawn()
        .map(App)
        .map_err(|e| format!("cannot start {}: {e}", copy.display()))
}

/// `app.exe` runs as `app.dev.exe` next to it, so it finds the same libraries.
fn running_copy(executable: &Path) -> PathBuf {
    let mut name = executable.file_stem().unwrap_or_default().to_owned();
    name.push(".dev");
    if let Some(extension) = executable.extension() {
        name.push(".");
        name.push(extension);
    }
    executable.with_file_name(name)
}
