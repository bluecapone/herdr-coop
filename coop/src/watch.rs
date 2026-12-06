//! What wakes the coordinator: events, notes and the watch that diffs the fleet between runs.

use crate::consts::{CAP, POLL_SECONDS, Paths};
use crate::delegates;
use crate::queue::{doing, fleet, name};
use crate::text::{load_json, py_json, read_text_arg, strip, write_atomic};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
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

/// A coordinator session's follower, `<state dir>/watchers/<owner>.json`: the follower's pid,
/// its parent (the coordinator's omp, whose `coop` children find their owner through it) and
/// that coordinator's Herdr terminal.
#[derive(Serialize, Deserialize)]
pub struct Watcher {
    pub pid: u32,
    pub host: u32,
    pub terminal: Option<String>,
}

fn watchers_dir(paths: &Paths) -> PathBuf {
    paths.state_dir.join("watchers")
}

/// `[A-Za-z0-9._-]+`
pub fn is_owner_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

/// The owner's watcher, if its process still runs a `watch` (pids get reused).
fn live_watcher(paths: &Paths, owner: &str) -> Option<Watcher> {
    let file = watchers_dir(paths).join(format!("{owner}.json"));
    let w: Watcher = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    let cmdline = fs::read(format!("/proc/{}/cmdline", w.pid)).ok()?;
    cmdline
        .split(|b| *b == 0)
        .any(|arg| arg == b"watch")
        .then_some(w)
}

/// Every live watcher by owner.
pub fn live_watchers(paths: &Paths) -> BTreeMap<String, Watcher> {
    let files = fs::read_dir(watchers_dir(paths)).into_iter().flatten();
    files
        .flatten()
        .filter_map(|e| {
            let owner = e.file_name().to_str()?.strip_suffix(".json")?.to_owned();
            Some((owner.clone(), live_watcher(paths, &owner)?))
        })
        .collect()
}

/// What one watch round found: the events (already logged) and the queue's counts.
pub struct Round {
    pub events: Vec<Value>,
    pub doing: usize,
    pub todo: usize,
}

/// One look at the fleet against the snapshot on disk. Events are logged, the snapshot is
/// rewritten when something changed and the notes reported are removed.
///
/// With an owner, the round is that coordinator's: only the delegates it owns, no todo or
/// notes. Without, it is the main one: everything, except the delegate events a live owner's
/// own round reports.
pub fn watch_round(paths: &Paths, snapshot: &Path, owner: Option<&str>) -> Result<Round> {
    let old = load_json(snapshot).unwrap_or_else(|| json!({}));
    let all = delegates::list(paths);
    let rows = fleet(paths, &all)?;
    let key = |(r, s): &(String, String)| format!("{}/{s}", name(Path::new(r)));
    let tracked: Vec<(String, &delegates::Delegate)> = all
        .iter()
        .filter(|(_, d)| owner.is_none_or(|o| d.owner.as_deref() == Some(o)))
        .map(|(k, d)| (key(k), d))
        .collect();
    let mut todo: Vec<String> = rows
        .iter()
        .filter(|r| r.state == "todo")
        .map(|r| r.file.to_string_lossy().into_owned())
        .collect();
    todo.sort();
    let entry = |d: &delegates::Delegate| match &d.owner {
        Some(o) => json!({"status": d.state, "owner": o}),
        None => json!({"status": d.state}),
    };
    let mut new = json!({
        "delegates": tracked.iter().map(|(k, d)| (k.clone(), entry(d))).collect::<Map<_, _>>(),
    });
    if owner.is_none() {
        new["todo"] = json!(todo);
    }
    let since = old
        .get("since")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let now = json!(now_secs());
    let new_since: Map<String, Value> = tracked
        .iter()
        .map(|(k, d)| {
            let kept = old["delegates"][k]["status"] == d.state.as_str();
            let at = kept.then(|| since.get(k).cloned()).flatten();
            (k.clone(), at.unwrap_or_else(|| now.clone()))
        })
        .collect();
    let changed = new_since != since || old.get("delegates") != new.get("delegates");
    new["since"] = Value::Object(new_since);
    let reports = tracked
        .iter()
        .map(|(k, d)| (k.clone(), d.report.as_deref()))
        .collect();
    let live: BTreeSet<String> = match owner {
        Some(_) => BTreeSet::new(),
        None => live_watchers(paths).into_keys().collect(),
    };
    let existing = all.keys().map(key).collect();
    let mut events = route(
        diff(&old, &new, &reports),
        &old,
        &new,
        owner,
        &existing,
        &live,
    );
    let notes = if owner.is_none() {
        notes(paths)
    } else {
        Vec::new()
    };
    events.extend(
        notes
            .iter()
            .map(|(_, text)| json!({"kind": "note", "text": text})),
    );
    if !events.is_empty() || changed || old.as_object().is_none_or(Map::is_empty) {
        write_atomic(snapshot, &(py_json(&new, true) + "\n"))?;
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
    Ok(Round {
        events,
        doing: doing(&rows),
        todo: todo.len(),
    })
}

/// Which round reports a delegate event. An owner's round drops `delegate-gone` for delegates
/// that still exist (another coordinator took them over); the main round drops the events of
/// delegates whose owner has a live watcher, which reports them itself.
fn route(
    events: Vec<Value>,
    old: &Value,
    new: &Value,
    owner: Option<&str>,
    existing: &BTreeSet<String>,
    live: &BTreeSet<String>,
) -> Vec<Value> {
    let owned_live = |snap: &Value, task: &Value| {
        let task = task.as_str().unwrap_or_default();
        snap["delegates"][task]["owner"]
            .as_str()
            .is_some_and(|o| live.contains(o))
    };
    let keep = |e: &Value| match (e["kind"].as_str(), owner) {
        (Some("delegate-gone"), Some(_)) => !existing.contains(e["task"].as_str().unwrap_or("")),
        (Some("delegate-gone"), None) => !owned_live(old, &e["task"]),
        (Some("delegate"), None) => !owned_live(new, &e["task"]),
        _ => true,
    };
    events.into_iter().filter(keep).collect()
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
        let round = watch_round(paths, &paths.snapshot, None)?;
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
///
/// Without an owner, the follower is the main one or exits: a second main would steal the
/// first one's events. With one, it registers as that coordinator's watcher, reports the
/// delegates it owns, and also becomes main (printing `{"kind": "main"}`) once no other
/// follower is.
pub fn cmd_watch_follow(paths: &Paths, owner: Option<&str>) -> Result<()> {
    fs::create_dir_all(&paths.state_dir)?;
    let lock = fs::File::create(paths.state_dir.join("watch.lock"))?;
    let mut main = lock.try_lock().is_ok();
    if owner.is_none() && !main {
        eprintln!("watch already running");
        std::process::exit(1);
    }
    let own_snapshot = match owner {
        Some(o) => Some(register(paths, o)?),
        None => None,
    };
    let mut announced = owner.is_none();
    loop {
        let mut rounds = Vec::new();
        if let Some(snapshot) = &own_snapshot {
            rounds.push(watch_round(paths, snapshot, owner)?);
        }
        main = main || lock.try_lock().is_ok();
        if main {
            if !announced {
                println!("{}", py_json(&json!({"kind": "main"}), false));
                announced = true;
            }
            rounds.push(watch_round(paths, &paths.snapshot, None)?);
        }
        let fleet = rounds
            .last()
            .map(|r| json!({"kind": "fleet", "doing": r.doing, "cap": CAP, "todo": r.todo}));
        let events: Vec<Value> = rounds.into_iter().flat_map(|r| r.events).collect();
        if let Some(fleet) = fleet
            && !events.is_empty()
        {
            let at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
            for e in events {
                let mut line = Map::from_iter([("at".to_owned(), json!(at))]);
                line.extend(e.as_object().cloned().unwrap_or_default());
                println!("{}", py_json(&Value::Object(line), false));
            }
            println!("{}", py_json(&fleet, false));
        }
        std::thread::sleep(Duration::from_secs(POLL_SECONDS));
    }
}

/// Writes the owner's watcher file and returns its snapshot path; exits when a live follower
/// already holds that owner.
fn register(paths: &Paths, owner: &str) -> Result<PathBuf> {
    if live_watcher(paths, owner).is_some_and(|w| w.pid != std::process::id()) {
        eprintln!("watch already running");
        std::process::exit(1);
    }
    let me = Watcher {
        pid: std::process::id(),
        host: std::os::unix::process::parent_id(),
        terminal: std::env::var("HC_TERMINAL_ID")
            .ok()
            .filter(|t| !t.is_empty()),
    };
    let dir = watchers_dir(paths);
    write_atomic(
        &dir.join(format!("{owner}.json")),
        &(serde_json::to_string(&me)? + "\n"),
    )?;
    Ok(dir.join(format!("{owner}.snapshot.json")))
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

    /// Snapshot delegates as (task, status, owner).
    fn owned(dels: &[(&str, &str, &str)]) -> Value {
        let dels: Map<String, Value> = dels
            .iter()
            .map(|(k, s, o)| (k.to_string(), json!({"status": s, "owner": o})))
            .collect();
        json!({"delegates": dels})
    }

    /// One round's events: `owner` None is the main round.
    fn round(
        old: &Value,
        new: &Value,
        owner: Option<&str>,
        existing: &[&str],
        live: &[&str],
    ) -> Vec<String> {
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
        let events = diff(old, new, &BTreeMap::new());
        route(events, old, new, owner, &set(existing), &set(live))
            .iter()
            .map(|e| py_json(e, false))
            .collect()
    }

    #[test]
    fn owned_events_go_to_a_live_owner_else_main() {
        let old = owned(&[("r/a", "working", "A")]);
        let new = owned(&[("r/a", "done", "A")]);
        let done = [r#"{"kind": "delegate", "task": "r/a", "status": "done", "was": "working"}"#];
        assert_eq!(round(&old, &new, Some("A"), &["r/a"], &[]), done);
        assert!(round(&old, &new, None, &["r/a"], &["A"]).is_empty());
        assert_eq!(round(&old, &new, None, &["r/a"], &[]), done);
        assert_eq!(round(&old, &new, None, &["r/a"], &["B"]), done);
    }

    #[test]
    fn a_transfer_is_not_gone() {
        let old = owned(&[("r/a", "done", "A")]);
        let taken = owned(&[("r/a", "working", "B")]);
        assert!(round(&old, &owned(&[]), Some("A"), &["r/a"], &[]).is_empty());
        assert!(round(&owned(&[]), &taken, Some("B"), &["r/a"], &[]).is_empty());
        assert!(round(&old, &taken, None, &["r/a"], &["A", "B"]).is_empty());
        // ended for real: its owner hears it, main only when that owner is not watching
        let gone = [r#"{"kind": "delegate-gone", "task": "r/a"}"#];
        assert_eq!(round(&old, &owned(&[]), Some("A"), &[], &[]), gone);
        assert!(round(&old, &owned(&[]), None, &[], &["A"]).is_empty());
        assert_eq!(round(&old, &owned(&[]), None, &[], &[]), gone);
    }
}
