//! The delegate-file cases the recorded oracle cases cannot cover (the Python coop only knew Herdr terminals):
//! coop reading `<state>/delegates/<repo-name>__<slug>.json` as the daemon writes it. Ending a
//! delegate goes through `coop daemon`, which needs no omp or pi for a delegate it does not run.

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Fixture {
    root: PathBuf,
    daemon: Option<Child>,
}

impl Fixture {
    /// A registered repo `alpha` (branch main) with tasks todo/a, doing/b and review/c.
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "coop-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        let alpha = root.join("alpha");
        for (state, slug) in [("todo", "a"), ("doing", "b"), ("review", "c")] {
            let dir = alpha.join(".agent/tasks").join(state);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join(format!("{slug}.md")),
                format!("# {slug}\n\nDo {slug}.\n"),
            )
            .unwrap();
        }
        let f = Fixture { root, daemon: None };
        f.git(&["init", "-q", "-b", "main"]);
        f.git(&["commit", "-q", "--allow-empty", "-m", "init"]);
        let state = f.state();
        fs::create_dir_all(state.join("delegates")).unwrap();
        fs::write(
            state.join("repos.json"),
            format!("[\"{}\"]\n", alpha.display()),
        )
        .unwrap();
        f
    }

    fn state(&self) -> PathBuf {
        self.root.join("state/coopdinator")
    }

    fn alpha(&self) -> PathBuf {
        self.root.join("alpha")
    }

    fn git(&self, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(self.alpha())
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn owned_delegate(&self, slug: &str, state: &str, owner: &str) {
        let file = self.state().join(format!("delegates/alpha__{slug}.json"));
        let json = serde_json::json!({
            "repo": self.alpha(), "slug": slug, "agent": "omp", "session_id": null, "pid": 42,
            "state": state, "since": "2026-01-01T00:00:00", "report": null, "owner": owner,
        });
        fs::write(file, json.to_string()).unwrap();
    }

    fn delegate(&self, slug: &str, state: &str, report: Option<&str>) {
        let file = self.state().join(format!("delegates/alpha__{slug}.json"));
        let json = serde_json::json!({
            "repo": self.alpha(), "slug": slug, "agent": "omp", "session_id": null, "pid": 42,
            "state": state, "since": "2026-01-01T00:00:00", "report": report,
        });
        fs::write(file, json.to_string()).unwrap();
    }

    /// `coop daemon` on this state dir. Start it before writing delegate files: it restarts the
    /// working and idle ones it finds, which would need omp.
    fn daemon(&mut self) {
        let child = Command::new(env!("CARGO_BIN_EXE_coop"))
            .arg("daemon")
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.root.join("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .spawn()
            .unwrap();
        self.daemon = Some(child);
        let sock = self.state().join("daemon.sock");
        for _ in 0..100 {
            if sock.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("coop daemon did not start");
    }

    fn coop(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_coop"))
            .args(args)
            .current_dir(&self.root)
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("COOP_DELEGATE")
            .output()
            .unwrap()
    }

    fn stdout(&self, args: &[&str]) -> String {
        let out = self.coop(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(d) = &mut self.daemon {
            let _ = d.kill();
            let _ = d.wait();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

#[test]
fn ls_shows_delegates_and_a_working_one_blocks_moves() {
    let f = Fixture::new();
    f.delegate("b", "working", None);
    f.delegate("c", "gone", None);
    assert_eq!(
        f.stdout(&["ls"]),
        "alpha/a: todo\nalpha/b: doing [alpha__b working]\nalpha/c: review\ndoing 1/10\n"
    );
    let out = f.coop(&["move", "alpha", "b", "review"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "coop: alpha/b: its delegate alpha__b is working; wait until it stops\n"
    );
    assert!(f.alpha().join(".agent/tasks/doing/b.md").exists());
}

#[test]
fn watch_reports_finished_blocked_and_gone_delegates() {
    let f = Fixture::new();
    let snapshot = serde_json::json!({
        "delegates": {"alpha/a": {"status": "working"}, "alpha/b": {"status": "working"},
                      "alpha/c": {"status": "working"}},
        "todo": [f.alpha().join(".agent/tasks/todo/a.md")],
        "since": {"alpha/a": 1.0, "alpha/b": 1.0, "alpha/c": 1.0},
    });
    fs::write(f.state().join("snapshot.json"), snapshot.to_string()).unwrap();
    f.delegate("a", "blocked", Some("needs a key"));
    f.delegate("b", "done", Some("all green"));
    assert_eq!(
        f.stdout(&["watch", "--timeout", "1"]),
        concat!(
            r#"{"kind": "delegate", "task": "alpha/a", "status": "blocked", "was": "working", "report": "needs a key"}"#,
            "\n",
            r#"{"kind": "delegate", "task": "alpha/b", "status": "done", "was": "working", "report": "all green"}"#,
            "\n",
            r#"{"kind": "delegate-gone", "task": "alpha/c"}"#,
            "\ndoing 1/10, todo 1\n"
        )
    );
    let events = fs::read_to_string(f.state().join("events.jsonl")).unwrap();
    assert_eq!(events.lines().count(), 3);
    assert!(events.starts_with(r#"{"at": ""#));
    let snap: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(f.state().join("snapshot.json")).unwrap())
            .unwrap();
    assert_eq!(
        snap["delegates"],
        serde_json::json!({"alpha/a": {"status": "blocked"}, "alpha/b": {"status": "done"}})
    );
    assert!(snap["since"]["alpha/a"].as_f64().unwrap() > 1.0);
    // the next round has nothing new
    assert_eq!(f.stdout(&["watch", "--timeout", "1"]), "no events\n");
}

#[test]
fn sweep_ends_delegates_quiet_for_a_day() {
    let mut f = Fixture::new();
    f.daemon();
    f.delegate("a", "idle", None);
    f.delegate("b", "working", None);
    let long_ago = now() - 25.0 * 3600.0;
    let snapshot = serde_json::json!({
        "delegates": {"alpha/a": {"status": "idle"}, "alpha/b": {"status": "working"}},
        "todo": [],
        "since": {"alpha/a": long_ago, "alpha/b": long_ago},
    });
    fs::write(f.state().join("snapshot.json"), snapshot.to_string()).unwrap();
    let line = "alpha/a: quiet 25 h, delegate alpha__a ended (coop resume brings it back)\n";
    assert_eq!(f.stdout(&["sweep", "--dry-run"]), line);
    assert!(f.state().join("delegates/alpha__a.json").exists());
    assert_eq!(f.stdout(&["sweep"]), line);
    assert!(!f.state().join("delegates/alpha__a.json").exists());
    assert!(f.state().join("delegates/alpha__b.json").exists());
}

#[test]
fn end_removes_the_delegate_file() {
    let mut f = Fixture::new();
    f.daemon();
    f.delegate("b", "idle", None);
    assert_eq!(
        f.stdout(&["end", "alpha", "b"]),
        "alpha/b: delegate alpha__b ended; coop resume brings its session back\n"
    );
    assert!(!f.state().join("delegates/alpha__b.json").exists());
    let out = f.coop(&["end", "alpha", "b"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "coop: alpha/b: no live delegate\n"
    );
}

#[test]
fn without_the_daemon_ending_says_how_to_start_it() {
    let f = Fixture::new();
    f.delegate("b", "idle", None);
    let out = f.coop(&["end", "alpha", "b"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "coop: coop daemon not running (systemctl --user start coop)\n"
    );
    assert!(f.state().join("delegates/alpha__b.json").exists());
}

#[test]
fn verifiers_get_a_short_slug_naming_their_branch() {
    let f = Fixture::new();
    let long = "a-slug-of-exactly-thirty-two-chr";
    f.stdout(&["add", "alpha", long, "x"]);
    let out = f.stdout(&["add", "alpha", "--verify", long, "review it"]);
    let slug = out
        .strip_prefix("alpha/")
        .unwrap()
        .split(':')
        .next()
        .unwrap();
    assert_eq!(slug.len(), 32, "{out}");
    assert!(slug.starts_with("v-a-slug-of-exactly-thirty-"), "{out}");
    let text = fs::read_to_string(f.alpha().join(format!(".agent/tasks/todo/{slug}.md"))).unwrap();
    assert!(
        text.contains(&format!("\nVerifies: coop/{long}\n")),
        "{text}"
    );
    assert_eq!(
        f.stdout(&["add", "alpha", "--verify", "a", "y"]),
        "alpha/v-a: filed in todo/\n"
    );
}

#[test]
fn one_follower_at_a_time() {
    let f = Fixture::new();
    let mut first = Command::new(env!("CARGO_BIN_EXE_coop"))
        .args(["watch", "--follow"])
        .env("XDG_STATE_HOME", f.root.join("state"))
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(first.stdout.as_mut().unwrap()),
        &mut line,
    )
    .unwrap();
    // the first round reports todo/a
    assert!(
        line.starts_with(r#"{"at": ""#) && line.contains(r#""kind": "todo""#),
        "{line}"
    );
    let out = f.coop(&["watch", "--follow"]);
    let _ = first.kill();
    let _ = first.wait();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "watch already running\n"
    );
}

#[test]
fn add_writes_the_ticket_template_with_its_agent() {
    let f = Fixture::new();
    assert_eq!(
        f.stdout(&["add", "alpha", "new-t", "--agent", "pi", "Build", "it"]),
        "alpha/new-t: filed in todo/\n"
    );
    let text = fs::read_to_string(f.alpha().join(".agent/tasks/todo/new-t.md")).unwrap();
    assert!(text.starts_with("---\n"), "{text}");
    assert!(text.contains("\nagent: pi\n"), "{text}");
    assert!(text.contains("\n# new-t\n"), "{text}");
    assert!(text.contains("Build it\n"), "{text}");
    f.stdout(&["add", "alpha", "other", "--from-todo", " an item ", "x"]);
    let text = fs::read_to_string(f.alpha().join(".agent/tasks/todo/other.md")).unwrap();
    assert!(text.contains("\nagent: omp\n"), "{text}");
    assert!(text.contains("Source: tasks/todo.md: an item\n"), "{text}");
    let bad = f.coop(&["add", "alpha", "x", "--agent", "claude", "y"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn delegates_may_only_file_read_and_report() {
    let f = Fixture::new();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_coop"));
    let out = cmd
        .args(["brief", "alpha", "a", "x"])
        .env("XDG_STATE_HOME", f.root.join("state"))
        .env("COOP_DELEGATE", "1")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "coop: coop brief is the coordinator's; a delegate writes its Report instead\n"
    );
}

/// A `coop watch --follow --owner <owner>` and its stdout lines, read on a thread.
struct Follower {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Follower {
    fn new(f: &Fixture, owner: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_coop"))
            .args(["watch", "--follow", "--owner", owner])
            .env("XDG_STATE_HOME", f.root.join("state"))
            .env("HC_TERMINAL_ID", format!("term-{owner}"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, lines) = mpsc::channel();
        let out = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            out.lines()
                .map_while(Result::ok)
                .try_for_each(|l| tx.send(l))
        });
        // built first so a panic below kills the child through Drop
        let follower = Follower { child, lines };
        let file = f.state().join(format!("watchers/{owner}.json"));
        for _ in 0..100 {
            if file.exists() {
                return follower;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{owner}: no watcher file");
    }

    /// The first line containing `want`, skipping others; panics after 15 s.
    fn expect(&self, want: &str) -> String {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match self.lines.recv_timeout(left) {
                Ok(line) if line.contains(want) => return line,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        panic!("no line with {want}");
    }

    /// Every line printed so far.
    fn drain(&self) -> Vec<String> {
        self.lines.try_iter().collect()
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn owners_get_their_delegates_events_and_main_the_rest() {
    let f = Fixture::new();
    let main = Follower::new(&f, "m");
    main.expect(r#"{"kind": "main"}"#);
    main.expect(r#""kind": "todo""#);
    let a = Follower::new(&f, "a");
    let b = Follower::new(&f, "b");
    let dup = f.coop(&["watch", "--follow", "--owner", "a"]);
    assert_eq!(dup.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&dup.stderr),
        "watch already running\n"
    );

    // a's delegate finishes: a hears it, main does not
    f.owned_delegate("b", "done", "a");
    let done = a.expect(r#""task": "alpha/b""#);
    assert!(done.contains(r#""status": "done""#), "{done}");
    std::thread::sleep(Duration::from_secs(4));
    let heard = |f: &Follower| f.drain().iter().any(|l| l.contains("alpha/b"));
    assert!(!heard(&main) && !heard(&b));
    let events = fs::read_to_string(f.state().join("events.jsonl")).unwrap();
    assert_eq!(events.lines().filter(|l| l.contains("alpha/b")).count(), 1);

    // b takes it over: a does not hear it gone, nobody wakes for a working delegate
    f.owned_delegate("b", "working", "b");
    std::thread::sleep(Duration::from_secs(4));
    assert!(!heard(&a) && !heard(&main) && !heard(&b));

    // b's follower is gone: the main one gets b's delegate
    drop(b);
    f.owned_delegate("b", "blocked", "b");
    let blocked = main.expect(r#""task": "alpha/b""#);
    assert!(blocked.contains(r#""status": "blocked""#), "{blocked}");
    assert!(!heard(&a));

    // the main follower stops: the next one to try becomes main
    drop(main);
    a.expect(r#"{"kind": "main"}"#);
}

/// The coordinator's ISSUES fix round on a task in review/: end -> move todo -> brief -> start.
#[test]
fn a_fix_round_briefs_after_moving_back_to_todo_and_records_its_owner() {
    let mut f = Fixture::new();
    // a stand-in pi: answers every RPC command, never ends a turn
    let bin = f.root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        bin.join("pi"),
        "#!/bin/sh\nwhile IFS= read -r l; do\n  id=$(printf '%s' \"$l\" | sed -n 's/.*\"id\":\"\\([^\"]*\\)\".*/\\1/p')\n  \
         [ -n \"$id\" ] && printf '{\"type\":\"response\",\"id\":\"%s\",\"success\":true,\"data\":{\"sessionId\":\"s1\"}}\\n' \"$id\"\ndone\n",
    )
    .unwrap();
    fs::set_permissions(bin.join("pi"), fs::Permissions::from_mode(0o755)).unwrap();
    let review = f.alpha().join(".agent/tasks/review/c.md");
    fs::write(&review, "---\nagent: pi\n---\n# c\n\n## Brief\nDo c.\n").unwrap();
    f.daemon();
    f.delegate("c", "done", Some("all green"));
    // the follower's host is this test process, the parent of the `coop start` below
    let _watch = Follower::new(&f, "own-1");

    let early = f.coop(&["brief", "alpha", "c", "fix the flaky test"]);
    assert_eq!(
        String::from_utf8_lossy(&early.stderr),
        "coop: alpha/c is in review/, not todo/\n"
    );
    assert!(!fs::read_to_string(&review).unwrap().contains("flaky"));

    f.stdout(&["end", "alpha", "c"]);
    f.stdout(&["move", "alpha", "c", "todo"]);
    f.stdout(&["brief", "alpha", "c", "fix the flaky test"]);
    let todo = f.alpha().join(".agent/tasks/todo/c.md");
    assert!(
        fs::read_to_string(&todo)
            .unwrap()
            .contains("fix the flaky test")
    );
    f.stdout(&["start", "alpha", "c"]);
    let rec: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(f.state().join("delegates/alpha__c.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(rec["state"], "working", "{rec}");
    assert_eq!(rec["owner"], "own-1", "{rec}");
    assert_eq!(rec["terminal"], "term-own-1", "{rec}");
}

/// The recorded brief-stdin and brief-by-path cases now hit the todo/ guard; their success paths live here.
#[test]
fn brief_from_stdin_by_path_replaces_the_brief_and_keeps_the_report() {
    let f = Fixture::new();
    let todo = f.alpha().join(".agent/tasks/todo/a.md");
    fs::write(
        &todo,
        "# a\n\nDo a.\n\n## Brief\nOld plan\n\n## Report\n\n### Issues\n- broken\n",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_coop"))
        .args(["brief", "alpha/.agent/tasks", "a", "-"])
        .current_dir(&f.root)
        .env("XDG_STATE_HOME", f.root.join("state"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"New plan\nline two\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "alpha/a: Brief written\n"
    );
    let text = fs::read_to_string(&todo).unwrap();
    assert!(text.contains("## Brief\nNew plan\nline two\n"), "{text}");
    assert!(!text.contains("Old plan"), "{text}");
    assert!(
        text.contains("## Report\n\n### Issues\n- broken\n"),
        "{text}"
    );
}
