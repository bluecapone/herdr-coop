//! Task file text and state files: sections, Report counts, atomic writes and JSON as Python's
//! `json.dumps` writes it (the state files and the printed events stay byte-identical).

use serde_json::Value;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

/// Python's `str.isspace`: Unicode whitespace plus the separators \x1c-\x1f.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Python's `str.strip()`.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

fn is_line_end(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Python's `str.splitlines(keepends=True)`.
pub fn split_lines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !is_line_end(c) {
            continue;
        }
        let mut end = i + c.len_utf8();
        if c == '\r' && chars.next_if(|&(_, n)| n == '\n').is_some() {
            end += 1;
        }
        out.push(&s[start..end]);
        start = end;
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Python's `str.splitlines()`.
pub fn lines(s: &str) -> impl Iterator<Item = &str> {
    split_lines(s)
        .into_iter()
        .map(|l| l.trim_end_matches(is_line_end))
}

/// Splits a task file into (heading, body) by level-2 headings; the request is heading "".
pub fn sections(text: &str) -> Vec<(String, String)> {
    let (mut out, mut head, mut body) = (Vec::new(), String::new(), String::new());
    for line in split_lines(text) {
        match line.strip_prefix("## ") {
            Some(h) => out.push((
                std::mem::replace(&mut head, strip(h).to_owned()),
                std::mem::take(&mut body),
            )),
            None => body.push_str(line),
        }
    }
    out.push((head, body));
    out
}

/// Replaces section `name`, or adds it before the Report (the Brief) or at the end.
pub fn set_section(text: &str, name: &str, body: &str) -> String {
    let mut parts = sections(text);
    let new = (name.to_owned(), format!("{}\n\n", body.trim_matches('\n')));
    let name = name.to_lowercase();
    let names: Vec<String> = parts.iter().map(|(h, _)| h.to_lowercase()).collect();
    let report = names.iter().position(|h| h == "report");
    if let Some(i) = names.iter().position(|h| *h == name) {
        parts[i] = new;
    } else if let Some(i) = report.filter(|_| name != "report") {
        parts.insert(i, new);
    } else {
        // INFALLIBLE: sections() always returns the request part.
        let last = &mut parts.last_mut().expect("sections are never empty").1;
        if !last.is_empty() && !last.ends_with("\n\n") {
            *last = format!("{}\n\n", last.trim_end_matches('\n'));
        }
        parts.push(new);
    }
    let joined: String = parts
        .iter()
        .map(|(h, b)| match h.as_str() {
            "" => b.clone(),
            h => format!("## {h}\n{b}"),
        })
        .collect();
    format!("{}\n", joined.trim_end_matches('\n'))
}

pub const REPORT_KINDS: [&str; 3] = ["questions", "issues", "findings"];

/// Bullets under the Report's ### Questions for the user / Issues / Findings, "- none" not counted.
pub fn report_counts(text: &str) -> [usize; 3] {
    let report = sections(text)
        .into_iter()
        .find(|(h, _)| h.to_lowercase() == "report")
        .map(|(_, b)| b)
        .unwrap_or_default();
    let (mut counts, mut current) = ([0; 3], None);
    for line in lines(&report) {
        if let Some(title) = line.strip_prefix("### ") {
            let title = strip(title).to_lowercase();
            current = REPORT_KINDS.iter().position(|k| title.starts_with(k));
        } else if let (Some(i), Some(rest)) = (current, bullet(line))
            && !is_none(rest)
        {
            counts[i] += 1;
        }
    }
    counts
}

/// `^\s*[-*] `: what follows the bullet.
fn bullet(line: &str) -> Option<&str> {
    line.trim_start_matches(is_space)
        .strip_prefix(['-', '*'])?
        .strip_prefix(' ')
}

/// The rest of `^\s*[-*] +none\.?\s*$` (case-insensitive) after the bullet's first space.
fn is_none(rest: &str) -> bool {
    let rest = rest.trim_start_matches(' ');
    rest.get(..4)
        .is_some_and(|w| w.eq_ignore_ascii_case("none"))
        && strip(rest[4..].strip_prefix('.').unwrap_or(&rest[4..])).is_empty()
}

/// `^(\s*[-*] )\[ \] (.*?)(\s*)$` on one line: the bullet, the item and its trailing whitespace.
pub fn open_item(line: &str) -> Option<(&str, &str, &str)> {
    let rest = bullet(line)?;
    let item = rest.strip_prefix("[ ] ")?;
    let head = &line[..line.len() - rest.len()];
    let text = item.trim_end_matches(is_space);
    Some((head, text, &item[text.len()..]))
}

/// `Source: tasks/todo.md: <item>` lines (`^Source: tasks/todo\.md: (.+)$`, multiline).
pub fn sources(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .filter_map(|l| l.strip_prefix("Source: tasks/todo.md: "))
        .filter(|s| !s.is_empty())
}
/// The words joined, or stdin when there are none or just "-"; stripped, one trailing newline.
pub fn read_text_arg(words: &[String]) -> anyhow::Result<String> {
    let text = match words {
        [] => io::read_to_string(io::stdin())?,
        [w] if w == "-" => io::read_to_string(io::stdin())?,
        _ => words.join(" "),
    };
    if strip(&text).is_empty() {
        anyhow::bail!("empty text");
    }
    Ok(format!("{}\n", strip(&text)))
}

/// Writers never leave a half-written task file: temp name in the same folder, then rename.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// The file's JSON, or None when it is missing or not JSON.
pub fn load_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// `json.dumps(v)` (`indent` None) or `json.dumps(v, indent=2)`: ", " and ": " separators,
/// non-ASCII escaped.
pub fn py_json(v: &Value, indent: bool) -> String {
    let mut out = String::new();
    write_value(&mut out, v, indent.then_some(0));
    out
}

fn write_value(out: &mut String, v: &Value, level: Option<usize>) {
    let (open, close, items): (char, char, Vec<(Option<&str>, &Value)>) = match v {
        Value::Array(a) => ('[', ']', a.iter().map(|x| (None, x)).collect()),
        Value::Object(o) => (
            '{',
            '}',
            o.iter().map(|(k, x)| (Some(k.as_str()), x)).collect(),
        ),
        Value::String(s) => return write_str(out, s),
        other => return out.push_str(&other.to_string()),
    };
    out.push(open);
    let inner = level.map(|l| l + 1);
    for (i, (key, x)) in items.iter().enumerate() {
        match inner {
            Some(l) => {
                out.push_str(if i > 0 { ",\n" } else { "\n" });
                out.push_str(&"  ".repeat(l));
            }
            None if i > 0 => out.push_str(", "),
            None => {}
        }
        if let Some(k) = key {
            write_str(out, k);
            out.push_str(": ");
        }
        write_value(out, x, inner);
    }
    if let (Some(l), false) = (level, items.is_empty()) {
        out.push('\n');
        out.push_str(&"  ".repeat(l));
    }
    out.push(close);
}

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn splits_lines_like_python() {
        assert_eq!(
            split_lines("a\nb\r\nc\rd\u{2028}e"),
            ["a\n", "b\r\n", "c\r", "d\u{2028}", "e"]
        );
        assert_eq!(lines("a\r\nb\n").collect::<Vec<_>>(), ["a", "b"]);
        assert!(split_lines("").is_empty());
    }

    #[test]
    fn sets_sections() {
        let task = "# t\n\nDo it.\n\n## Report\n\n### Issues\n- one\n";
        let briefed = set_section(task, "Brief", "Plan\n");
        assert_eq!(
            briefed,
            "# t\n\nDo it.\n\n## Brief\nPlan\n\n## Report\n\n### Issues\n- one\n"
        );
        // like Python, a replaced heading takes the name as given
        assert_eq!(
            set_section(&briefed, "brief", "New"),
            briefed.replace("Brief\nPlan", "brief\nNew")
        );
        assert_eq!(
            set_section("# t\nbody", "Brief", "b"),
            "# t\nbody\n\n## Brief\nb\n"
        );
    }

    #[test]
    fn counts_report_bullets() {
        let task = "# t\n## Report\n### Questions for the user\n- a?\n  * b?\n### Issues\n- None.\n\
                    ### Findings\n-  NONE \n- found\nnot a bullet\n";
        assert_eq!(report_counts(task), [2, 0, 1]);
        assert_eq!(report_counts("# t\n- x\n"), [0, 0, 0]);
    }

    #[test]
    fn matches_open_items() {
        assert_eq!(
            open_item("  - [ ] fix it  \n"),
            Some(("  - ", "fix it", "  \n"))
        );
        assert_eq!(open_item("* [ ] "), Some(("* ", "", "")));
        assert_eq!(open_item("- [x] done"), None);
        assert_eq!(open_item("-[ ] x"), None);
        let text = "a\nSource: tasks/todo.md: item one\r\nSource: tasks/todo.md: \n";
        assert_eq!(sources(text).collect::<Vec<_>>(), ["item one\r"]);
    }

    #[test]
    fn dumps_json_like_python() {
        let v =
            json!({"kind": "note", "text": "olá \"✓\" 😀\n", "n": [1, 2.5], "e": {}, "z": null});
        assert_eq!(
            py_json(&v, false),
            r#"{"kind": "note", "text": "ol\u00e1 \"\u2713\" \ud83d\ude00\n", "n": [1, 2.5], "e": {}, "z": null}"#
        );
        assert_eq!(
            py_json(&json!({"a": [1], "b": [], "c": {"d": true}}), true),
            "{\n  \"a\": [\n    1\n  ],\n  \"b\": [],\n  \"c\": {\n    \"d\": true\n  }\n}"
        );
    }
}
