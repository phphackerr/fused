//! Shows compiler messages at their position in `.fused` files.
use serde_json::Value;
use std::{
    collections::HashMap,
    env, fs,
    io::IsTerminal,
    ops::Range,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub fn color() -> bool {
    static COLOR: OnceLock<bool> = OnceLock::new();
    *COLOR.get_or_init(|| std::io::stderr().is_terminal() && env::var_os("NO_COLOR").is_none())
}

/// Byte ranges written by `fused_compiler` next to a generated file.
struct Map {
    path: PathBuf,
    source: String,
    /// Generated and source range of every token and statement. Statements
    /// have an empty source range.
    rows: Vec<(Range<usize>, Range<usize>)>,
}

impl Map {
    fn parse(path: &Path, source: String, rows: &str) -> Option<Self> {
        let rows = rows
            .lines()
            .map(|line| {
                let mut numbers = line.split(' ').map(str::parse::<usize>);
                let mut next = || numbers.next()?.ok();
                Some((next()?..next()?, next()?..next()?))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            path: path.to_owned(),
            source,
            rows,
        })
    }

    fn load(generated: &Path, root: &Path) -> Option<Self> {
        if generated.extension()? != "rs" {
            return None;
        }
        let map = fs::read_to_string(generated.with_extension("map")).ok()?;
        let (path, rows) = map.split_once('\n')?;
        let source = fs::read_to_string(root.join(path)).ok()?;
        Self::parse(Path::new(path), source, rows)
    }

    /// Source range of the copied tokens inside a generated range, or else
    /// the position of the statement around it.
    fn locate(&self, at: &Range<usize>) -> Option<Range<usize>> {
        let end = at.end.max(at.start + 1);
        self.rows
            .iter()
            .filter(|(generated, source)| {
                !source.is_empty() && generated.start < end && at.start < generated.end
            })
            .map(|(_, source)| source.clone())
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
            .or_else(|| {
                self.rows
                    .iter()
                    .find(|(generated, source)| source.is_empty() && generated.contains(&at.start))
                    .map(|(_, source)| source.clone())
            })
    }
}

/// Source maps read during one build.
#[derive(Default)]
pub struct Maps(HashMap<PathBuf, Option<Map>>);

impl Maps {
    /// Render a rustc JSON message. Messages about ordinary Rust files keep
    /// the text produced by rustc.
    pub fn render(&mut self, message: &Value, root: &Path, color: bool) -> String {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let mut labels: Vec<Label> = Vec::new();
        for span in message["spans"].as_array().into_iter().flatten() {
            if let Some(label) = self.label(span, root)
                && !labels.contains(&label)
            {
                labels.push(label);
            }
        }
        if labels.is_empty() {
            return text(&message["rendered"]).trim_end().to_owned();
        }
        let mut title = text(&message["level"]);
        // Lint names are long and the notes repeat them.
        if let Some(code) = message["code"]["code"].as_str()
            && code.starts_with('E')
        {
            title = format!("{title}[{code}]");
        }
        let notes = message["children"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|note| (text(&note["level"]), text(&note["message"])))
            // Advice about generated names makes no sense in the source.
            .filter(|(_, message)| !message.contains("__fused"))
            .collect();
        Diagnostic {
            title,
            message: text(&message["message"]),
            labels,
            notes,
        }
        .render(color)
    }

    /// A span in a generated file, or in a macro called from one.
    fn label(&mut self, span: &Value, root: &Path) -> Option<Label> {
        let mut place = span;
        loop {
            let file = PathBuf::from(place["file_name"].as_str()?);
            let map = self
                .0
                .entry(file.clone())
                .or_insert_with(|| Map::load(&file, root));
            if let Some(map) = map {
                let byte = |name: &str| Some(place[name].as_u64()? as usize);
                let at = map.locate(&(byte("byte_start")?..byte("byte_end")?))?;
                // Secondary labels on code that the author did not write.
                if at.is_empty() && span["is_primary"] != true {
                    return None;
                }
                return Some(Label::new(
                    &map.path,
                    &map.source,
                    at,
                    span["label"].as_str().unwrap_or_default(),
                    span["is_primary"] == true,
                ));
            }
            place = &place["expansion"]["span"];
        }
    }
}

/// One underlined place in a source file.
#[derive(PartialEq)]
struct Label {
    path: PathBuf,
    line: usize,
    column: usize,
    code: String,
    width: usize,
    text: String,
    primary: bool,
}

impl Label {
    fn new(path: &Path, source: &str, at: Range<usize>, text: &str, primary: bool) -> Self {
        // The file can change while the build runs.
        let start = source.floor_char_boundary(at.start);
        let line_start = source[..start].rfind('\n').map_or(0, |n| n + 1);
        let code = source[line_start..].lines().next().unwrap_or_default();
        // A longer range is underlined to the end of its first line.
        let end = at.end.min(line_start + code.len()).max(start);
        let end = source.floor_char_boundary(end);
        Self {
            path: path.to_owned(),
            line: 1 + source[..start].matches('\n').count(),
            column: 1 + source[line_start..start].chars().count(),
            code: code.to_owned(),
            width: source[start..end].chars().count().max(1),
            text: text.to_owned(),
            primary,
        }
    }
}

pub struct Diagnostic {
    title: String,
    message: String,
    labels: Vec<Label>,
    notes: Vec<(String, String)>,
}

impl Diagnostic {
    /// `src/App.fused:3:1: message`, as printed by a build script.
    pub fn from_compiler(level: &str, line: &str, root: &Path) -> Option<Self> {
        let end = line.find(".fused:")? + ".fused".len();
        let path = Path::new(&line[..end]);
        let mut parts = line[end + 1..].splitn(3, ':');
        let row: usize = parts.next()?.parse().ok()?;
        let column: usize = parts.next()?.parse().ok()?;
        let source = fs::read_to_string(root.join(path)).ok()?;
        let before: usize = source
            .split_inclusive('\n')
            .take(row.checked_sub(1)?)
            .map(str::len)
            .sum();
        let start = source[before..]
            .char_indices()
            .nth(column.checked_sub(1)?)
            .map_or(source.len(), |(n, _)| before + n);
        Some(Self {
            title: level.to_owned(),
            message: parts.next()?.trim().to_owned(),
            labels: vec![Label::new(path, &source, start..start, "", true)],
            notes: Vec::new(),
        })
    }

    pub fn render(mut self, color: bool) -> String {
        const BLUE: &str = "1;34";
        let style = |code: &str, text: &str| {
            if color {
                format!("\x1b[{code}m{text}\x1b[0m")
            } else {
                text.to_owned()
            }
        };
        let accent = if self.title.starts_with("error") {
            "1;31"
        } else {
            "1;33"
        };
        self.labels.sort_by_key(|label| !label.primary);
        let last = self.labels.iter().map(|label| label.line).max();
        let gutter = last.unwrap_or_default().to_string().len();
        let bar = |text: &str| style(BLUE, &format!("{text:>gutter$} |"));
        let mut lines = vec![format!(
            "{}{}",
            style(accent, &self.title),
            style("1", &format!(": {}", self.message))
        )];
        let mut previous = None;
        for label in &self.labels {
            if previous != Some((&label.path, label.line)) {
                let arrow = style(BLUE, &format!("{:gutter$}-->", ""));
                let path = label.path.to_string_lossy().replace('\\', "/");
                lines.push(format!("{arrow} {path}:{}:{}", label.line, label.column));
                lines.push(bar(""));
                lines.push(format!("{} {}", bar(&label.line.to_string()), label.code));
                previous = Some((&label.path, label.line));
            }
            // Tabs keep their width under the code.
            let indent: String = label
                .code
                .chars()
                .take(label.column - 1)
                .map(|c| if c == '\t' { c } else { ' ' })
                .collect();
            let (code, mark) = if label.primary {
                (accent, "^")
            } else {
                (BLUE, "-")
            };
            let mark = format!("{} {}", mark.repeat(label.width), label.text);
            lines.push(format!(
                "{} {indent}{}",
                bar(""),
                style(code, mark.trim_end())
            ));
        }
        for (level, message) in &self.notes {
            let message = message.replace('\n', &format!("\n{:gutter$}   ", ""));
            let sign = style(BLUE, &format!("{:gutter$} =", ""));
            lines.push(format!("{sign} {level}: {message}"));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SOURCE: &str = "<script>
    let count = state(0);
\tfn go() { count = \"x\"; }
</script>
<div>{#if count > 1}<button onclick={go}>x</button>{/if}</div>
";

    fn maps() -> (Maps, String) {
        let output = fused_compiler::compile_source(SOURCE).unwrap();
        let map = Map::parse(Path::new("src/App.fused"), SOURCE.to_owned(), &output.map);
        assert!(map.is_some());
        (
            Maps(HashMap::from([("out/fused.rs".into(), map)])),
            output.rust,
        )
    }

    fn span(rust: &str, code: &str, label: &str, primary: bool) -> Value {
        let start = rust.find(code).unwrap();
        json!({
            "file_name": "out/fused.rs", "byte_start": start, "byte_end": start + code.len(),
            "label": label, "is_primary": primary, "expansion": null,
        })
    }

    #[test]
    fn rustc_errors_show_the_component() {
        let (mut maps, rust) = maps();
        let message = json!({
            "level": "error", "message": "mismatched types", "code": { "code": "E0308" },
            "spans": [
                span(&rust, "\"x\"", "expected integer, found `&str`", true),
                span(&rust, "count", "", false),
                span(&rust, "batch", "generated", false),
            ],
            "children": [
                { "level": "note", "message": "two\nlines" },
                { "level": "help", "message": "rename `__fused_rhs`" },
            ],
            "rendered": "unused",
        });
        let expected = [
            "error[E0308]: mismatched types",
            " --> src/App.fused:3:20",
            "  |",
            "3 | \tfn go() { count = \"x\"; }",
            "  | \t                  ^^^ expected integer, found `&str`",
            " --> src/App.fused:2:9",
            "  |",
            "2 |     let count = state(0);",
            "  |         -----",
            "  = note: two",
            "    lines",
        ];
        assert_eq!(
            maps.render(&message, Path::new(""), false),
            expected.join("\n")
        );
    }

    #[test]
    fn assigned_values_keep_their_position() {
        let (mut maps, rust) = maps();
        let start = rust.rfind("__fused_rhs").unwrap();
        let message = json!({
            "level": "error", "message": "m", "code": null, "children": [], "spans": [{
                "file_name": "out/fused.rs", "byte_start": start, "byte_end": start + 11,
                "label": null, "is_primary": true, "expansion": null,
            }],
        });
        let text = maps.render(&message, Path::new(""), false);
        assert!(text.contains("src/App.fused:3:20\n"), "{text}");
    }

    #[test]
    fn synthetic_code_points_to_its_statement() {
        let (mut maps, rust) = maps();
        let message = json!({
            "level": "error", "message": "m", "code": null, "children": [],
            "spans": [span(&rust, "column", "", true)], "rendered": "unused",
        });
        let text = maps.render(&message, Path::new(""), false);
        assert!(text.contains("src/App.fused:5:1\n"), "{text}");
    }

    #[test]
    fn ordinary_rust_keeps_the_text_of_rustc() {
        let message = json!({
            "level": "error", "message": "m", "children": [], "rendered": "as is\n\n",
            "spans": [{ "file_name": "src/main.rs", "byte_start": 0, "byte_end": 1 }],
        });
        assert_eq!(
            Maps::default().render(&message, Path::new(""), false),
            "as is"
        );
    }

    #[test]
    fn compiler_errors_show_the_line() {
        let root = env::temp_dir().join(format!("fused-diagnostic-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("App.fused"), "<p>\nя <b>\n</p>").unwrap();
        let error = Diagnostic::from_compiler("error", "App.fused:2:3: unsupported: <b>", &root);
        assert_eq!(
            error.unwrap().render(false),
            "error: unsupported: <b>\n --> App.fused:2:3\n  |\n2 | я <b>\n  |   ^"
        );
        assert!(Diagnostic::from_compiler("error", "App.fused: missing", &root).is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
