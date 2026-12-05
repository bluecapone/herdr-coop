//! What wakes the coordinator: events, notes and the watch that diffs the fleet between runs.

use crate::consts::{CAP, POLL_SECONDS, Paths};
use crate::delegates;
use crate::queue::{doing, fleet, name};
use crate::text::{load_json, py_json, read_text_arg, strip, write_atomic};
use anyhow::Result;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Appends `{"at": <local time>, ...event}` to events.jsonl.
pub fn log_event(paths: &Paths, event: Value) -> Result<()> {
    fs::create_dir_all(&paths.state_dir)?;
    let mut line = Map::new();
    let at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    line.insert("at".into(), at.to_string().into());
    line.extend(event.as_object().cloned().unwrap_or_default());
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.events)?;
    writeln!(f, "{}", py_json(&Value::Object(line), false))?;
    Ok(())
}

pub fn cmd_note(paths: &Paths, text: &[String]) -> Result<()> {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    write_atomic(
        &paths.notes.join(format!("{ns}.txt")),
        &read_text_arg(text)?,
    )?;
    println!("noted");
    Ok(())
}

/// What one watch round found: the events (already logged) and the queue's counts.
pub struct Round {
    pub events: Vec<Value>,
    pub doing: usize,
    pub todo: usize,
}

/// One look at the fleet against the snapshot on disk. Events are logged, the snapshot is
/// rewritten when something changed and the notes reported are removed.
pub fn watch_round(paths: &Paths) -> Result<Round> {
    let old = load_json(&paths.snapshot).unwrap_or_else(|| json!({}));
    let all = delegates::list(paths);
    let rows = fleet(paths, &all)?;
    let key = |(r, s): &(String, String)| format!("{}/{s}", name(Path::new(r)));
    let mut todo: Vec<String> = rows
        .iter()
        .filter(|r| r.state == "todo")
        .map(|r| r.file.to_string_lossy().into_owned())
        .collect();
    todo.sort();
    let mut new = json!({
        "delegates": all.iter().map(|(k, d)| (key(k), json!({"status": d.state}))).collect::<Map<_, _>>(),
        "todo": todo,
    });
    let since = old
        .get("since")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let now = json!(now_secs());
    let new_since: Map<String, Value> = all
        .iter()
        .map(|(k, d)| {
            let k = key(k);
            let kept = old["delegates"][&k]["status"] == d.state.as_str();
            let at = kept.then(|| since.get(&k).cloned()).flatten();
            (k, at.unwrap_or_else(|| now.clone()))
        })
        .collect();
    let changed = new_since != since;
    new["since"] = Value::Object(new_since);
    let reports = all
        .iter()
        .map(|(k, d)| (key(k), d.report.as_deref()))
        .collect();
    let mut events = diff(&old, &new, &reports);
    let notes = notes(paths);
    events.extend(
        notes
            .iter()
            .map(|(_, text)| json!({"kind": "note", "text": text})),
    );
    if !events.is_empty() || changed || old.as_object().is_none_or(Map::is_empty) {
        write_atomic(&paths.snapshot, &(py_json(&new, true) + "\n"))?;
    }
    for e in &events {
        log_event(paths, e.clone())?;
    }
    for (p, _) in &notes {
        if let Err(e) = fs::remove_file(p)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
    }
    let todo = new["todo"].as_array().map_or(0, Vec::len);
    Ok(Round {
        events,
        doing: doing(&rows),
        todo,
    })
}

/// The notes waiting, oldest first: (path, stripped text).
fn notes(paths: &Paths) -> Vec<(PathBuf, String)> {
    let mut files: Vec<PathBuf> = fs::read_dir(&paths.notes)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|p| Some((strip(&fs::read_to_string(&p).ok()?).to_owned(), p)))
        .map(|(text, p)| (p, text))
        .collect()
}

/// What changed between two snapshots that the coordinator must act on. A finished, blocked or
/// failed delegate's event carries its report (for `error`, why the turn failed).
fn diff(old: &Value, new: &Value, reports: &BTreeMap<String, Option<&str>>) -> Vec<Value> {
    let none = Map::new();
    let old_d = old
        .get("delegates")
        .and_then(Value::as_object)
        .unwrap_or(&none);
    let new_d = new["delegates"].as_object().unwrap_or(&none);
    let mut events = Vec::new();
    for (key, d) in new_d {
        let before = old_d
            .get(key)
            .and_then(|o| o.get("status"))
            .unwrap_or(&Value::Null);
        let status = &d["status"];
        // a turn ended, or the delegate needs someone; idle after done only means the user looked
        let wakes = matches!(status.as_str(), Some("done" | "blocked" | "error" | "gone"))
            || (status == "idle" && (before == "working" || before.is_null()));
        if status != before && wakes {
            let mut e = json!({"kind": "delegate", "task": key, "status": status, "was": before});
            if let (Some("done" | "blocked" | "error" | "gone"), Some(Some(report))) =
                (status.as_str(), reports.get(key))
            {
                e["report"] = json!(report);
            }
            events.push(e);
        }
    }
    for key in old_d.keys().filter(|k| !new_d.contains_key(*k)) {
        events.push(json!({"kind": "delegate-gone", "task": key}));
    }
    let todo = |v: &Value| -> Vec<String> {
        let list = v
            .get("todo")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        list.iter()
            .filter_map(|f| f.as_str().map(str::to_owned))
            .collect()
    };
    let (old_todo, mut new_todo) = (todo(old), todo(new));
    new_todo.sort();
    new_todo.dedup();
    for f in new_todo.into_iter().filter(|f| !old_todo.contains(f)) {
        events.push(json!({"kind": "todo", "file": f}));
    }
    events
}

/// Waits for something the coordinator must act on, prints it and exits (one wake per run).
/// The last snapshot is kept on disk, so changes between two runs are reported by the next.
pub fn cmd_watch(paths: &Paths, timeout: u64) -> Result<()> {
    let deadline = (timeout > 0).then(|| now_secs() + timeout as f64);
    loop {
        let round = watch_round(paths)?;
        if !round.events.is_empty() {
            for e in &round.events {
                println!("{}", py_json(e, false));
            }
            println!("doing {}/{CAP}, todo {}", round.doing, round.todo);
            return Ok(());
        }
        if deadline.is_some_and(|d| now_secs() > d) {
            println!("no events");
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(POLL_SECONDS));
    }
}

/// Watch rounds until killed: each event as a JSON line with its time, then the fleet's counts.
/// One follower at a time: a second one would steal the first one's events.
pub fn cmd_watch_follow(paths: &Paths) -> Result<()> {
    fs::create_dir_all(&paths.state_dir)?;
    let lock = fs::File::create(paths.state_dir.join("watch.lock"))?;
    if lock.try_lock().is_err() {
        eprintln!("watch already running");
        std::process::exit(1);
    }
    loop {
        let round = watch_round(paths)?;
        if !round.events.is_empty() {
            let at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
            for e in round.events {
                let mut line = Map::from_iter([("at".to_owned(), json!(at))]);
                line.extend(e.as_object().cloned().unwrap_or_default());
                println!("{}", py_json(&Value::Object(line), false));
            }
            let fleet =
                json!({"kind": "fleet", "doing": round.doing, "cap": CAP, "todo": round.todo});
            println!("{}", py_json(&fleet, false));
        }
        std::thread::sleep(Duration::from_secs(POLL_SECONDS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(dels: &[(&str, &str)], todo: &[&str]) -> Value {
        let dels: Map<String, Value> = dels
            .iter()
            .map(|(k, s)| (k.to_string(), json!({"status": s})))
            .collect();
        json!({"delegates": dels, "todo": todo})
    }

    #[test]
    fn diffs_snapshots() {
        let old = snap(
            &[
                ("r/a", "working"),
                ("r/b", "done"),
                ("r/c", "working"),
                ("r/e", "working"),
            ],
            &["t1"],
        );
        let new = snap(
            &[
                ("r/a", "blocked"),
                ("r/b", "idle"),
                ("r/d", "idle"),
                ("r/e", "done"),
            ],
            &["t1", "t2"],
        );
        let reports = BTreeMap::from([("r/a".to_owned(), Some("stuck")), ("r/e".to_owned(), None)]);
        let events: Vec<String> = diff(&old, &new, &reports)
            .iter()
            .map(|e| py_json(e, false))
            .collect();
        assert_eq!(
            events,
            [
                r#"{"kind": "delegate", "task": "r/a", "status": "blocked", "was": "working", "report": "stuck"}"#,
                r#"{"kind": "delegate", "task": "r/d", "status": "idle", "was": null}"#,
                r#"{"kind": "delegate", "task": "r/e", "status": "done", "was": "working"}"#,
                r#"{"kind": "delegate-gone", "task": "r/c"}"#,
                r#"{"kind": "todo", "file": "t2"}"#,
            ]
        );
    }
}
