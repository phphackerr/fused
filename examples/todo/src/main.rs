include!(concat!(env!("OUT_DIR"), "/fused.rs"));

use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// Saved tasks, or `None` before the first save.
fn load(path: &str) -> Option<Vec<(u32, String, bool)>> {
    let text = std::fs::read_to_string(path).ok()?;
    let task = |line: &str| {
        let (id, title) = line.split_once('\t')?;
        // Finished tasks have a third column.
        let (title, done) = match title.strip_suffix("\tdone") {
            Some(title) => (title, true),
            None => (title, false),
        };
        Some((id.parse().ok()?, title.to_owned(), done))
    };
    Some(text.lines().filter_map(task).collect())
}

/// Save in the background. Threads can start in any order, so each one skips
/// its write when a newer list is already on disk.
fn save(path: String, items: Vec<(u32, String, bool)>) {
    static LATEST: AtomicU64 = AtomicU64::new(1);
    static WRITTEN: Mutex<u64> = Mutex::new(0);
    let version = LATEST.fetch_add(1, Ordering::Relaxed);
    fused::prelude::spawn(move || {
        let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
        if *written < version {
            let line = |(id, title, done): &(u32, String, bool)| {
                let done = if *done { "\tdone" } else { "" };
                format!("{id}\t{title}{done}\n")
            };
            let text: String = items.iter().map(line).collect();
            match write(Path::new(&path), &text) {
                Ok(()) => *written = version,
                Err(error) => eprintln!("cannot save {path}: {error}"),
            }
        }
    });
}

/// Replace the file in one step so a crash cannot leave half of it.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let draft = path.with_extension("tmp");
    std::fs::write(&draft, text)?;
    std::fs::rename(draft, path)
}

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("Fused · To do", (520, 560), app())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fused::prelude::{Application, Element, Key, KeyEvent, Modifiers, Ui};
    use std::sync::{Mutex, MutexGuard};

    // `init` reads FUSED_TODO_FILE while `app()` runs; serialize env access.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn temp_file(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "fused-todo-{tag}-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn app_with_file(path: &std::path::Path) -> (MutexGuard<'static, ()>, Ui) {
        let guard = ENV_LOCK.lock().unwrap();
        // SAFETY: serialized by ENV_LOCK; no other threads read the env here.
        unsafe { std::env::set_var("FUSED_TODO_FILE", path) };
        (guard, app())
    }

    fn press(ui: &mut Ui, key: Key, text: Option<&str>) {
        ui.key(KeyEvent {
            key,
            text: text.map(str::to_owned),
            modifiers: Modifiers::default(),
            physical_ascii: None,
            repeat: false,
        });
        ui.prepare().unwrap();
    }
    fn type_text(ui: &mut Ui, text: &str) {
        for c in text.chars() {
            press(ui, Key::Character(c.to_string()), Some(&c.to_string()));
        }
    }
    fn child(ui: &Ui, index: usize) -> &Element {
        &ui.root().children()[index]
    }
    fn titles(ui: &Ui) -> Vec<String> {
        child(ui, 2).children()[0]
            .children()
            .iter()
            // "Loading…" takes the place of the rows at first.
            .filter_map(|row| row.children().first()?.children().get(1)?.text())
            .collect()
    }

    fn wait_for(ui: &mut Ui, expected: &[&str]) {
        for _ in 0..5000 {
            ui.prepare().unwrap();
            if titles(ui) == expected {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("expected {expected:?}, shown {:?}", titles(ui));
    }

    fn wait_for_file(path: &std::path::Path, expected: &str) {
        for _ in 0..5000 {
            if std::fs::read_to_string(path).is_ok_and(|text| text == expected) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("{:?} never reached the file", expected);
    }

    #[test]
    fn list_is_usable_without_a_mouse() {
        let path = temp_file("edit");
        let (_guard, mut ui) = app_with_file(&path);
        ui.layout((520., 560.)).unwrap();
        wait_for(&mut ui, &["Try the Tab key"]);
        press(&mut ui, Key::Tab, None);
        press(&mut ui, Key::Enter, None);
        assert_eq!(titles(&ui).len(), 1, "blank input adds nothing");
        type_text(&mut ui, "купить чай");
        press(&mut ui, Key::Enter, None);
        assert_eq!(titles(&ui), ["Try the Tab key", "купить чай"]);
        assert_eq!(child(&ui, 1).children()[0].text().unwrap(), "");
        assert_eq!(child(&ui, 3).text().unwrap(), "2 left");
        // Typing continues in the same input after submitting.
        type_text(&mut ui, "b");
        assert_eq!(child(&ui, 1).children()[0].text().unwrap(), "b");
        // Input, Add, the first checkbox, then its Remove button.
        press(&mut ui, Key::Tab, None);
        press(&mut ui, Key::Tab, None);
        press(&mut ui, Key::Space, Some(" "));
        assert_eq!(child(&ui, 3).text().unwrap(), "1 left");
        wait_for_file(&path, "0\tTry the Tab key\tdone\n1\tкупить чай\n");
        press(&mut ui, Key::Tab, None);
        press(&mut ui, Key::Space, Some(" "));
        assert_eq!(titles(&ui), ["купить чай"]);
        assert_eq!(ui.focused(), None, "the removed button releases focus");
        wait_for_file(&path, "1\tкупить чай\n");
        for _ in 0..4 {
            press(&mut ui, Key::Tab, None);
        }
        press(&mut ui, Key::Space, Some(" "));
        wait_for_file(&path, "");
        // An emptied list stays empty after a restart.
        assert_eq!(load(path.to_str().unwrap()), Some(vec![]));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn tasks_load_from_file_in_the_background() {
        let path = temp_file("load");
        std::fs::write(&path, "7\tИз файла\tdone\n8\tЕщё одна\n").unwrap();
        let (_guard, mut ui) = app_with_file(&path);
        ui.layout((520., 560.)).unwrap();
        wait_for(&mut ui, &["Из файла", "Ещё одна"]);
        assert_eq!(child(&ui, 3).text().unwrap(), "1 left");
        let _ = std::fs::remove_file(&path);
    }
}
