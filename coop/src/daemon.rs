//! `coop daemon`: holds one omp or pi RPC child per delegate and is the only writer of the
//! delegate files. Clients talk to it over `<state dir>/daemon.sock`, one JSON line each way:
//! `{"cmd": ..., "repo": <registered path>, "slug": ...}` answered by `{"ok": true, "message": ...}`
//! or `{"ok": false, "error": ...}`. `attach` keeps its connection open while the user drives the
//! session; the next line on it, or its end, hands the delegate back to the daemon.
//!
//! Threads: one per connection, one reader (stdout frames) and one waiter (exit) per child, one
//! timer per turn and one for SIGTERM/SIGINT. Every request on a delegate holds its `op` lock for
//! its whole run; frames and exits only take the short `st` lock.

use crate::consts::{CAP, Paths, is_slug};
use crate::delegates;
use crate::git::{default_branch, ensure_excluded, git};
use crate::queue::{find_task, move_task, name, resolve_repo};
use crate::text::{lines, sections, set_section, strip, write_atomic};
use crate::watch::{is_owner_id, log_event};
use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

const BOOT: Duration = Duration::from_secs(60);
const ANSWER: Duration = Duration::from_secs(30);
const SETTLE: Duration = Duration::from_secs(10);
/// Default per-turn limit; `COOP_TURN_SECONDS` overrides it (tests).
const TURN_SECONDS: u64 = 90 * 60;
/// Unexpected exits in a row (no settled turn between them) before a delegate is given up as gone.
const MAX_CRASHES: u32 = 3;
const DIALOGS: [&str; 6] = ["select", "confirm", "input", "editor", "ask", "form"];
const CONTINUE: &str = "Your previous turn was interrupted before it finished (the coop daemon or \
your process restarted). Check the worktree's state, carry on with the task, and end the turn with \
`coop report done|blocked`.";

/// The coordinator session giving a delegate work, and its Herdr terminal.
type Owner<'a> = Option<(&'a str, Option<&'a str>)>;

/// A delegate file, `<state dir>/delegates/<repo-name>__<slug>.json`.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Record {
    pub repo: String,
    pub slug: String,
    pub agent: String,
    pub session_id: Option<String>,
    pub pid: Option<u32>,
    /// working | idle | done | blocked | error | gone
    pub state: String,
    pub since: String,
    pub report: Option<String>,
    /// The coordinator session that last gave it work (start, resume, send), and its terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
}

#[derive(Default)]
struct St {
    rec: Record,
    /// Bumped per child, so frames and exits of an older child are ignored.
    generation: u64,
    alive: bool,
    stdin: Option<ChildStdin>,
    /// omp sent `ready` (pi has no such frame).
    booted: bool,
    responses: HashMap<String, Value>,
    /// A turn the daemon started has not settled yet.
    busy: bool,
    turn: u64,
    /// The last assistant message of the latest `agent_end`.
    last: Option<Value>,
    /// `coop report` received during the running turn: (done|blocked, text).
    pending: Option<(String, String)>,
    timed_out: bool,
    /// The child is being stopped on purpose: its exit is not a crash.
    stopping: bool,
    /// The user drives the session through `coop attach`; nothing is respawned.
    attached: bool,
    reported_attached: bool,
    /// `coop end` removed the delegate: nothing writes its file again.
    ended: bool,
    crashes: u32,
}

struct Del {
    address: String,
    file: PathBuf,
    /// `<repo-name>/<slug>`; fixed, so messages never need the state lock.
    task: String,
    worktree: PathBuf,
    op: Mutex<()>,
    st: Mutex<St>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Del {
    fn st(&self) -> MutexGuard<'_, St> {
        lock(&self.st)
    }

    /// Polls until `done` holds; false on timeout.
    fn wait_until(&self, t: Duration, done: impl Fn(&St) -> bool) -> bool {
        let start = Instant::now();
        loop {
            if done(&self.st()) {
                return true;
            }
            if start.elapsed() > t {
                return false;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl St {
    fn send(&mut self, frame: &Value) -> Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("its process is not running"))?;
        writeln!(stdin, "{frame}")?;
        stdin.flush()?;
        Ok(())
    }
}

pub fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// The `agent:` of a task file's frontmatter: omp unless it says pi.
fn agent_of(text: &str) -> &'static str {
    let front = text
        .strip_prefix("---\n")
        .and_then(|t| t.split("\n---").next())
        .unwrap_or("");
    let agent = lines(front)
        .find_map(|l| l.strip_prefix("agent:"))
        .map(strip);
    if agent == Some("pi") { "pi" } else { "omp" }
}

fn text_of(msg: &Value) -> String {
    match &msg["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn kill(pid: u32, sig: i32) {
    // SAFETY: plain syscall; the child leads its own process group (process_group(0)), so the
    // negative pid reaches it and the tools it started.
    unsafe {
        libc::kill(-(pid as i32), sig);
    }
}

pub struct Daemon {
    paths: Paths,
    dels: Mutex<HashMap<String, Arc<Del>>>,
    /// start and resume: the CAP check and task moves, one at a time.
    queue: Mutex<()>,
    shutting: AtomicBool,
    turn_limit: Duration,
    ids: AtomicU64,
}

impl Daemon {
    fn address(repo: &Path, slug: &str) -> String {
        format!("{}__{slug}", name(repo))
    }

    fn file(&self, address: &str) -> PathBuf {
        self.paths
            .state_dir
            .join("delegates")
            .join(format!("{address}.json"))
    }

    fn insert(&self, rec: Record) -> Arc<Del> {
        let address = Self::address(Path::new(&rec.repo), &rec.slug);
        let d = Arc::new(Del {
            file: self.file(&address),
            address: address.clone(),
            task: format!("{}/{}", name(Path::new(&rec.repo)), rec.slug),
            worktree: Path::new(&rec.repo).join(".wt").join(&rec.slug),
            op: Mutex::new(()),
            st: Mutex::new(St {
                rec,
                ..St::default()
            }),
        });
        lock(&self.dels).insert(address, d.clone());
        d
    }

    /// The delegate the daemon holds, or the one its file describes.
    fn get(&self, repo: &Path, slug: &str) -> Option<Arc<Del>> {
        let address = Self::address(repo, slug);
        if let Some(d) = lock(&self.dels).get(&address) {
            return Some(d.clone());
        }
        let rec: Record =
            serde_json::from_str(&fs::read_to_string(self.file(&address)).ok()?).ok()?;
        Some(self.insert(rec))
    }

    fn save(&self, d: &Del, g: &St) {
        if g.ended {
            return;
        }
        let text = serde_json::to_string(&g.rec).unwrap_or_default() + "\n";
        if let Err(e) = write_atomic(&d.file, &text) {
            eprintln!("coop daemon: {}: {e}", d.file.display());
        }
    }

    fn set_state(&self, d: &Del, g: &mut St, state: &str, report: Option<String>) {
        g.rec.state = state.to_owned();
        g.rec.since = now_iso();
        g.rec.report = report;
        self.save(d, g);
    }

    /// Sends one command and waits for its `response`; its `data` on success.
    fn call(&self, d: &Del, mut frame: Value, t: Duration) -> Result<Value> {
        let id = format!("coop-{}", self.ids.fetch_add(1, Ordering::Relaxed));
        frame["id"] = json!(id);
        d.st().send(&frame)?;
        d.wait_until(t, |s| s.responses.contains_key(&id) || !s.alive);
        let kind = frame["type"].as_str().unwrap_or_default();
        match d.st().responses.remove(&id) {
            Some(r) if r["success"] == true => Ok(r["data"].clone()),
            Some(r) => bail!("{kind}: {}", r["error"].as_str().unwrap_or("refused")),
            None => bail!("{kind}: no answer from the delegate"),
        }
    }

    /// Starts the delegate's RPC child: a fresh session (`None`), the newest one in its session
    /// dir (`Some("")`) or the given one. The session id is on disk before this returns.
    fn spawn(self: &Arc<Self>, d: &Arc<Del>, resume: Option<&str>) -> Result<()> {
        let (agent, repo, slug) = {
            let g = d.st();
            (g.rec.agent.clone(), g.rec.repo.clone(), g.rec.slug.clone())
        };
        let sessions = self.paths.state_dir.join("sessions").join(&d.address);
        let logs = self.paths.state_dir.join("logs");
        fs::create_dir_all(&sessions)?;
        fs::create_dir_all(&logs)?;
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join(format!("{}.log", d.address)))?;
        let mut cmd = Command::new(&agent);
        cmd.args(["--mode", "rpc"]);
        if agent == "omp" {
            cmd.args(["--approval-mode", "yolo"]);
        }
        cmd.arg("--session-dir").arg(&sessions);
        cmd.args(session_args(&agent, resume));
        cmd.args(extension_args())
            .envs(delegate_env(&repo, &slug))
            .current_dir(Path::new(&repo).join(".wt").join(&slug))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .process_group(0);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("{}: cannot run {agent}", d.task))?;
        let stdout = child.stdout.take().expect("piped");
        let generation = {
            let mut g = d.st();
            g.generation += 1;
            g.alive = true;
            g.stdin = child.stdin.take();
            g.booted = agent != "omp";
            g.busy = false;
            g.stopping = false;
            g.timed_out = false;
            g.responses.clear();
            g.rec.pid = Some(child.id());
            g.generation
        };
        let (me, d2) = (self.clone(), d.clone());
        thread::spawn(move || me.read_frames(&d2, generation, stdout));
        let (me, d2) = (self.clone(), d.clone());
        thread::spawn(move || {
            let _ = child.wait();
            me.exited(&d2, generation);
        });
        let booted = d.wait_until(BOOT, |s| s.booted || !s.alive) && d.st().alive;
        let state = if booted {
            self.call(d, json!({"type": "get_state"}), BOOT)
        } else {
            Err(anyhow!("did not start"))
        };
        match state {
            Ok(state) => {
                let mut g = d.st();
                g.rec.session_id = state["sessionId"].as_str().map(str::to_owned);
                self.save(d, &g);
                Ok(())
            }
            Err(e) => {
                self.stop_child(d);
                bail!(
                    "{}: {agent} {e} (see {})",
                    d.task,
                    logs.join(format!("{}.log", d.address)).display()
                )
            }
        }
    }

    fn read_frames(self: &Arc<Self>, d: &Arc<Del>, generation: u64, out: ChildStdout) {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let mut g = d.st();
            if g.generation != generation {
                return;
            }
            match frame["type"].as_str().unwrap_or_default() {
                "ready" => g.booted = true,
                "response" => {
                    if let Some(id) = frame["id"].as_str() {
                        g.responses.insert(id.to_owned(), frame);
                    }
                }
                // A turn the daemon did not start: a prompt delivered while it was ending.
                "agent_start" if !g.busy && !g.attached && !g.stopping => {
                    self.begin_turn(d, &mut g)
                }
                "agent_end" => {
                    let msgs = frame["messages"].as_array();
                    let last = msgs.and_then(|m| m.iter().rev().find(|m| m["role"] == "assistant"));
                    g.last = last.cloned();
                }
                "session_settled" | "agent_settled" => self.settled(d, &mut g),
                "extension_ui_request"
                    if DIALOGS.contains(&frame["method"].as_str().unwrap_or("")) =>
                {
                    // Nobody watches a delegate: every dialog is cancelled at once.
                    let answer = json!({"type": "extension_ui_response", "id": frame["id"], "cancelled": true});
                    let _ = g.send(&answer);
                }
                _ => {}
            }
        }
    }

    /// A turn the daemon started is over: its report, or an error.
    fn settled(&self, d: &Del, g: &mut St) {
        let ours = g.busy && !g.attached && !self.shutting.load(Ordering::SeqCst);
        g.busy = false;
        if !ours {
            return;
        }
        let last = g.last.take().unwrap_or_default();
        let stop = last["stopReason"].as_str().unwrap_or_default();
        let (state, report) = if g.timed_out {
            let secs = self.turn_limit.as_secs();
            (
                "error".to_owned(),
                format!("the turn hit the {secs}-second limit and was aborted"),
            )
        } else if matches!(stop, "aborted" | "error") {
            let why = last["errorMessage"].as_str().unwrap_or_default();
            (
                "error".to_owned(),
                format!("the turn failed ({stop}): {why}"),
            )
        } else if let Some(p) = g.pending.take() {
            p
        } else {
            let words: String = text_of(&last).chars().take(500).collect();
            (
                "error".to_owned(),
                format!("the turn ended without coop report; its last words: {words}"),
            )
        };
        g.crashes = 0;
        self.set_state(d, g, &state, Some(report));
    }

    fn exited(self: &Arc<Self>, d: &Arc<Del>, generation: u64) {
        let crashed = {
            let mut g = d.st();
            if g.generation != generation {
                return;
            }
            g.alive = false;
            g.stdin = None;
            g.busy = false;
            g.rec.pid = None;
            !(g.stopping || g.attached || self.shutting.load(Ordering::SeqCst))
        };
        if crashed {
            let (me, d) = (self.clone(), d.clone());
            thread::spawn(move || {
                let _op = lock(&d.op);
                let mut g = d.st();
                if g.alive || g.attached || g.ended || g.rec.state == "gone" {
                    return;
                }
                g.crashes += 1;
                if g.crashes > MAX_CRASHES {
                    let why = format!("its process exited {MAX_CRASHES} times in a row");
                    me.set_state(&d, &mut g, "gone", Some(why));
                    return;
                }
                drop(g);
                if let Err(e) = me.revive(&d) {
                    me.set_state(&d, &mut d.st(), "gone", Some(format!("{e:#}")));
                }
            });
        }
    }

    /// Respawns with the delegate's session. A turn that was running is never continued by the
    /// host, so an interrupted one gets an explicit continuation prompt.
    fn revive(self: &Arc<Self>, d: &Arc<Del>) -> Result<()> {
        let id = d.st().rec.session_id.clone().unwrap_or_default();
        self.spawn(d, Some(&id))?;
        if d.st().rec.state != "working" {
            return Ok(());
        }
        let msgs = self.call(d, json!({"type": "get_messages"}), ANSWER);
        let last = msgs
            .as_ref()
            .ok()
            .and_then(|m| m["messages"].as_array()?.last().cloned());
        let interrupted = last.is_none_or(|m| {
            m["role"] != "assistant"
                || matches!(m["stopReason"].as_str(), Some("aborted" | "error"))
        });
        if interrupted {
            self.prompt(d, CONTINUE, None)?;
        } else {
            self.set_state(d, &mut d.st(), "idle", None);
        }
        Ok(())
    }

    /// Marks a turn as running and starts its timer.
    fn begin_turn(self: &Arc<Self>, d: &Arc<Del>, g: &mut St) {
        g.busy = true;
        g.turn += 1;
        g.pending = None;
        g.last = None;
        g.timed_out = false;
        self.set_state(d, g, "working", None);
        let (me, d, turn) = (self.clone(), d.clone(), g.turn);
        thread::spawn(move || me.turn_timer(&d, turn));
    }

    /// Delivers a message: a new turn when idle, a steer into the running one when busy.
    /// `streamingBehavior` keeps it safe on both hosts if the turn ends meanwhile. A new owner is
    /// written with the `working` state, so it never sees the previous owner's finished turn.
    fn prompt(self: &Arc<Self>, d: &Arc<Del>, msg: &str, owner: Owner) -> Result<&'static str> {
        let started = {
            let mut g = d.st();
            if let Some((id, terminal)) = owner {
                g.rec.owner = Some(id.to_owned());
                g.rec.terminal = terminal.map(str::to_owned);
            }
            let idle = !g.busy;
            if idle {
                self.begin_turn(d, &mut g);
            } else if owner.is_some() {
                self.save(d, &g);
            }
            idle
        };
        let frame = json!({"type": "prompt", "message": msg, "streamingBehavior": "steer"});
        let sent = self.call(d, frame, ANSWER);
        if !started {
            return sent.map(|_| "steered into its turn");
        }
        if let Err(e) = sent {
            let mut g = d.st();
            g.busy = false;
            self.set_state(d, &mut g, "error", Some(format!("prompt refused: {e:#}")));
            return Err(e);
        }
        Ok("new turn started")
    }

    /// The per-turn limit: abort, then escalate until the child is gone.
    fn turn_timer(&self, d: &Del, turn: u64) {
        thread::sleep(self.turn_limit);
        let _op = lock(&d.op);
        {
            let mut g = d.st();
            if g.turn != turn || !g.busy || g.attached {
                return;
            }
            g.timed_out = true;
        }
        let _ = self.call(d, json!({"type": "abort"}), SETTLE);
        if !d.wait_until(SETTLE, |s| !s.busy) {
            self.stop_child(d);
            let mut g = d.st();
            g.busy = false;
            let secs = self.turn_limit.as_secs();
            let why = format!("the turn hit the {secs}-second limit; its process was stopped");
            self.set_state(d, &mut g, "error", Some(why));
        }
    }

    /// Closes stdin (the host writes an aborted message mid-turn and exits), then SIGTERM, SIGKILL.
    fn stop_child(&self, d: &Del) {
        let pid = {
            let mut g = d.st();
            if !g.alive {
                return;
            }
            g.stopping = true;
            g.stdin = None;
            g.rec.pid
        };
        if d.wait_until(SETTLE, |s| !s.alive) {
            return;
        }
        for sig in [libc::SIGTERM, libc::SIGKILL] {
            if let Some(pid) = pid {
                kill(pid, sig);
            }
            if d.wait_until(Duration::from_secs(5), |s| !s.alive) {
                return;
            }
        }
    }

    fn live(&self, d: &Del) -> Result<()> {
        let g = d.st();
        if g.attached {
            bail!("{}: attached; the user has it until they quit", d.task);
        }
        if g.rec.state == "gone" {
            bail!(
                "{}: its delegate is gone; coop resume brings it back",
                d.task
            );
        }
        Ok(())
    }

    fn need(&self, repo: &Path, slug: &str) -> Result<Arc<Del>> {
        self.get(repo, slug)
            .ok_or_else(|| anyhow!("{}/{slug}: no live delegate", name(repo)))
    }

    fn cmd_start(self: &Arc<Self>, repo: &Path, slug: &str, owner: Owner) -> Result<String> {
        let _q = lock(&self.queue);
        let (state, task) = find_task(repo, slug)?;
        let n = name(repo);
        if state != "todo" {
            bail!("{n}/{slug} is in {state}/, not todo/");
        }
        let text = fs::read_to_string(&task)?;
        if !sections(&text)
            .iter()
            .any(|(h, _)| h.eq_ignore_ascii_case("brief"))
        {
            bail!("{n}/{slug}: write its Brief first (coop brief)");
        }
        let live = delegates::list(&self.paths);
        if live
            .values()
            .filter(|d| !matches!(d.state.as_str(), "done" | "gone"))
            .count()
            >= CAP
        {
            bail!("{CAP} delegates already live; end one first");
        }
        if let Some(old) = self.get(repo, slug).filter(|d| d.st().rec.state != "gone") {
            bail!(
                "{n}/{slug}: delegate {} already exists (coop end it first)",
                old.address
            );
        }
        let base = default_branch(repo)?;
        ensure_excluded(repo)?;
        let wt = repo.join(".wt").join(slug);
        if !wt.exists() {
            let branch = format!("coop/{slug}");
            let has = git(
                repo,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{branch}"),
                ],
            );
            let wt_s = wt.to_string_lossy();
            match has {
                Ok(_) => git(repo, &["worktree", "add", &wt_s, &branch])?,
                Err(_) => git(repo, &["worktree", "add", "-b", &branch, &wt_s, &base])?,
            };
        }
        let task = move_task(repo, slug, "doing")?;
        let agent = agent_of(&text);
        let d = self.insert(Record {
            repo: repo.to_string_lossy().into_owned(),
            slug: slug.to_owned(),
            agent: agent.to_owned(),
            state: "working".to_owned(),
            since: now_iso(),
            owner: owner.map(|(id, _)| id.to_owned()),
            terminal: owner.and_then(|(_, t)| t).map(str::to_owned),
            ..Record::default()
        });
        let _op = lock(&d.op);
        let prompt = format!(
            "{}\n---\nThis is your coop task. Task file: {}. Worktree: {}, branch coop/{slug}, base branch {base}. \
             Read and follow the coop-delegate skill; end every turn with `coop report done|blocked`.",
            fs::read_to_string(&task)?.trim_end(),
            task.display(),
            wt.display(),
        );
        if let Err(e) = self
            .spawn(&d, None)
            .and_then(|()| self.prompt(&d, &prompt, owner))
        {
            self.stop_child(&d);
            d.st().ended = true;
            lock(&self.dels).remove(&d.address);
            let _ = fs::remove_file(&d.file);
            move_task(repo, slug, "todo")?;
            return Err(e);
        }
        log_event(
            &self.paths,
            json!({"kind": "started", "repo": repo, "slug": slug, "agent": agent}),
        )?;
        Ok(format!(
            "{n}/{slug}: delegate {} ({agent}) in {}",
            d.address,
            wt.display()
        ))
    }

    fn cmd_resume(
        self: &Arc<Self>,
        repo: &Path,
        slug: &str,
        message: Option<&str>,
        owner: Owner,
    ) -> Result<String> {
        let _q = lock(&self.queue);
        let (state, mut task) = find_task(repo, slug)?;
        let n = name(repo);
        let known = self.get(repo, slug);
        if known.as_ref().is_some_and(|d| d.st().rec.state != "gone") {
            bail!("{n}/{slug}: its delegate is alive; talk to it with coop send");
        }
        if !repo.join(".wt").join(slug).exists() {
            bail!(
                "{}: no worktree to resume in",
                repo.join(".wt").join(slug).display()
            );
        }
        if state != "doing" {
            let live = delegates::list(&self.paths);
            if live
                .values()
                .filter(|d| !matches!(d.state.as_str(), "done" | "gone"))
                .count()
                >= CAP
            {
                bail!("{CAP} delegates already live; end one first");
            }
            task = move_task(repo, slug, "doing")?;
        }
        let d = known.unwrap_or_else(|| {
            let agent = agent_of(&fs::read_to_string(&task).unwrap_or_default());
            self.insert(Record {
                repo: repo.to_string_lossy().into_owned(),
                slug: slug.to_owned(),
                agent: agent.to_owned(),
                state: "idle".to_owned(),
                since: now_iso(),
                ..Record::default()
            })
        });
        let _op = lock(&d.op);
        d.st().crashes = 0;
        let id = d.st().rec.session_id.clone().unwrap_or_default();
        let default = format!(
            "Resumed by the coordinator. Your task file is now {}. Re-read it and carry on; end the turn with `coop report done|blocked`.",
            task.display()
        );
        let resumed = self
            .spawn(&d, Some(&id))
            .and_then(|()| self.prompt(&d, message.unwrap_or(&default), owner));
        if let Err(e) = resumed {
            self.set_state(&d, &mut d.st(), "gone", Some(format!("{e:#}")));
            return Err(e);
        }
        log_event(
            &self.paths,
            json!({"kind": "resumed", "repo": repo, "slug": slug}),
        )?;
        Ok(format!("{n}/{slug}: delegate {} resumed", d.address))
    }

    fn cmd_end(&self, repo: &Path, slug: &str) -> Result<String> {
        let d = self.need(repo, slug)?;
        let _op = lock(&d.op);
        if d.st().attached {
            bail!("{}: attached; the user has it until they quit", d.task);
        }
        self.stop_child(&d);
        d.st().ended = true;
        lock(&self.dels).remove(&d.address);
        match fs::remove_file(&d.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(format!("{}: ended", d.task)),
        }
    }

    fn cmd_send(
        self: &Arc<Self>,
        repo: &Path,
        slug: &str,
        text: &str,
        owner: Owner,
    ) -> Result<String> {
        let d = self.need(repo, slug)?;
        let _op = lock(&d.op);
        self.live(&d)?;
        if !d.st().alive {
            let id = d.st().rec.session_id.clone().unwrap_or_default();
            self.spawn(&d, Some(&id))?;
        }
        Ok(format!("{}: {}", d.task, self.prompt(&d, text, owner)?))
    }

    /// `coop report` from the delegate: the task's ## Report now, its state when the turn ends.
    fn cmd_report(&self, repo: &Path, slug: &str, status: &str, text: &str) -> Result<String> {
        if !matches!(status, "done" | "blocked") {
            bail!("{status}: report done or blocked");
        }
        let d = self.need(repo, slug)?;
        let text = text.trim_end();
        let (_, task) = find_task(repo, slug)?;
        write_atomic(
            &task,
            &set_section(&fs::read_to_string(&task)?, "Report", text),
        )?;
        let mut g = d.st();
        if g.busy {
            g.pending = Some((status.to_owned(), text.to_owned()));
            return Ok(format!("reported {status}; end your turn now"));
        }
        g.reported_attached = g.attached;
        self.set_state(&d, &mut g, status, Some(text.to_owned()));
        Ok(format!("reported {status}"))
    }

    /// Hands the session to the user: the turn aborted, the child gone, the omp lease free.
    /// Answers with what the client runs.
    fn cmd_attach(&self, repo: &Path, slug: &str) -> Result<Value> {
        let d = self.need(repo, slug)?;
        let _op = lock(&d.op);
        self.live(&d)?;
        d.st().attached = true;
        d.st().reported_attached = false;
        let taken = self.take_over(&d);
        if taken.is_err() {
            d.st().attached = false;
        }
        taken
    }

    fn take_over(&self, d: &Del) -> Result<Value> {
        if d.st().busy {
            let _ = self.call(d, json!({"type": "abort"}), SETTLE);
            d.wait_until(SETTLE, |s| !s.busy);
            let mut g = d.st();
            g.busy = false;
            if g.rec.state == "working" {
                self.set_state(d, &mut g, "idle", None);
            }
        }
        self.stop_child(d);
        let (agent, id, repo, slug) = {
            let g = d.st();
            if g.alive {
                bail!("{}: its process would not stop", d.task);
            }
            let id = g
                .rec
                .session_id
                .clone()
                .ok_or_else(|| anyhow!("{}: no session yet", d.task))?;
            (
                g.rec.agent.clone(),
                id,
                g.rec.repo.clone(),
                g.rec.slug.clone(),
            )
        };
        let wt = &d.worktree;
        if agent == "omp" {
            let free = (0..50).any(|i| {
                if i > 0 {
                    thread::sleep(Duration::from_millis(100));
                }
                let out = Command::new("omp")
                    .args(["session", "lease", "--json", "--", &id])
                    .current_dir(wt)
                    .output();
                let held = out
                    .ok()
                    .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok());
                held.is_some_and(|h| h["held"].as_array().is_some_and(Vec::is_empty))
            });
            if !free {
                bail!("{}: session {id} is still leased by another omp", d.task);
            }
        }
        let sessions = self.paths.state_dir.join("sessions").join(&d.address);
        let mut argv = vec![
            agent.clone(),
            "--session-dir".into(),
            sessions.to_string_lossy().into_owned(),
        ];
        argv.extend(session_args(&agent, Some(&id)));
        argv.extend(extension_args());
        let env: serde_json::Map<String, Value> = delegate_env(&repo, &slug)
            .into_iter()
            .map(|(k, v)| (k.to_owned(), json!(v)))
            .collect();
        Ok(json!({"cwd": wt, "argv": argv, "env": env, "session_id": id}))
    }

    /// The user quit: back to an RPC child on the session (it may have forked), idle.
    fn cmd_reattach(self: &Arc<Self>, repo: &Path, slug: &str) -> Result<String> {
        let d = self.need(repo, slug)?;
        let _op = lock(&d.op);
        if !d.st().attached {
            bail!("{}: not attached", d.task);
        }
        let id = d.st().rec.session_id.clone().unwrap_or_default();
        let spawned = self.spawn(&d, Some(&id));
        let mut g = d.st();
        g.attached = false;
        match spawned {
            Ok(()) if g.reported_attached => {}
            Ok(()) => self.set_state(&d, &mut g, "idle", None),
            Err(e) => {
                self.set_state(&d, &mut g, "gone", Some(format!("{e:#}")));
                return Err(e);
            }
        }
        Ok(format!(
            "{}: back with the daemon ({})",
            d.task, g.rec.state
        ))
    }

    fn handle(self: &Arc<Self>, req: &Value) -> Result<Value> {
        if self.shutting.load(Ordering::SeqCst) {
            bail!("coop daemon is shutting down");
        }
        let arg = |k: &str| req[k].as_str().unwrap_or_default();
        let cmd = arg("cmd");
        let owner = req["owner"]
            .as_str()
            .filter(|o| is_owner_id(o))
            .map(|o| (o, req["terminal"].as_str()));
        if cmd == "ping" {
            return Ok(json!({"pid": std::process::id()}));
        }
        let repo = resolve_repo(&self.paths, arg("repo"))?;
        let slug = arg("slug");
        if !is_slug(slug) {
            bail!("{slug}: not a slug");
        }
        let message = match cmd {
            "start" => self.cmd_start(&repo, slug, owner)?,
            "resume" => self.cmd_resume(&repo, slug, req["message"].as_str(), owner)?,
            "end" => self.cmd_end(&repo, slug)?,
            "send" => self.cmd_send(&repo, slug, arg("text"), owner)?,
            "report" => self.cmd_report(&repo, slug, arg("status"), arg("text"))?,
            "attach" => return self.cmd_attach(&repo, slug),
            "reattach" => self.cmd_reattach(&repo, slug)?,
            _ => bail!("{cmd}: unknown request"),
        };
        Ok(json!({"message": message}))
    }

    fn serve(self: &Arc<Self>, stream: UnixStream) {
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let req: Value = serde_json::from_str(&line).unwrap_or_default();
        let answer = self.handle(&req);
        let ok = answer.is_ok();
        let _ = reply(&stream, answer);
        if ok && req["cmd"] == "attach" {
            // Whatever ends the client (a line, its exit, a crash) hands the delegate back.
            let _ = reader.read_line(&mut String::new());
            let mut back = req.clone();
            back["cmd"] = json!("reattach");
            let _ = reply(&stream, self.handle(&back));
        }
    }

    fn shutdown(&self, sock: &Path) -> ! {
        self.shutting.store(true, Ordering::SeqCst);
        let all: Vec<Arc<Del>> = lock(&self.dels).values().cloned().collect();
        // EOF on stdin: an idle child exits, a busy one writes its aborted message first.
        for d in &all {
            let mut g = d.st();
            g.stopping = true;
            g.stdin = None;
        }
        for d in &all {
            if !d.wait_until(SETTLE, |s| !s.alive)
                && let Some(pid) = d.st().rec.pid
            {
                kill(pid, libc::SIGKILL);
            }
        }
        let _ = fs::remove_file(sock);
        eprintln!("coop daemon: stopped");
        std::process::exit(0)
    }
}

fn reply(mut stream: &UnixStream, answer: Result<Value>) -> std::io::Result<()> {
    let out = match answer {
        Ok(mut v) => {
            v["ok"] = json!(true);
            v
        }
        Err(e) => json!({"ok": false, "error": format!("{e:#}")}),
    };
    writeln!(stream, "{out}")
}

fn session_args(agent: &str, resume: Option<&str>) -> Vec<String> {
    match resume {
        None => vec![],
        Some("") => vec!["--continue".into()],
        Some(id) if agent == "pi" => vec!["--session".into(), id.into()],
        Some(id) => vec!["--resume".into(), id.into()],
    }
}

/// `-e $COOP_EXTENSION`, the coop extension that injects the delegate skill.
fn extension_args() -> Vec<String> {
    match std::env::var("COOP_EXTENSION") {
        Ok(p) if !p.is_empty() => vec!["-e".into(), p],
        _ => vec![],
    }
}

/// What a delegate process (and `coop report` inside it) knows about itself.
fn delegate_env(repo: &str, slug: &str) -> [(&'static str, String); 3] {
    [
        ("COOP_DELEGATE", "1".to_owned()),
        ("COOP_REPO", repo.to_owned()),
        ("COOP_SLUG", slug.to_owned()),
    ]
}

pub fn socket(paths: &Paths) -> PathBuf {
    paths.state_dir.join("daemon.sock")
}

pub fn cmd_daemon(paths: Paths) -> Result<()> {
    // SAFETY: sigset calls on a local set, before any thread exists, so every thread inherits the
    // mask and only the waiter below receives SIGTERM/SIGINT. Children get a clean mask from std.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    fs::create_dir_all(paths.state_dir.join("delegates"))?;
    let lock_file = File::create(paths.state_dir.join("daemon.lock"))?;
    if lock_file.try_lock().is_err() {
        bail!("coop daemon already running");
    }
    let sock = socket(&paths);
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).with_context(|| sock.display().to_string())?;
    // Anyone who can connect can run commands in the user's repos.
    fs::set_permissions(&sock, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    let turn_limit = std::env::var("COOP_TURN_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(TURN_SECONDS);
    let me = Arc::new(Daemon {
        paths,
        dels: Mutex::new(HashMap::new()),
        queue: Mutex::new(()),
        shutting: AtomicBool::new(false),
        turn_limit: Duration::from_secs(turn_limit),
        ids: AtomicU64::new(0),
    });
    let (me2, sock2) = (me.clone(), sock.clone());
    thread::spawn(move || {
        let mut sig = 0;
        // SAFETY: waits on the set blocked above.
        unsafe { libc::sigwait(&set, &mut sig) };
        me2.shutdown(&sock2);
    });
    // Delegates that were working or idle when the daemon stopped come back on their sessions.
    for d in delegates::list(&me.paths).values() {
        if !matches!(d.state.as_str(), "working" | "idle") {
            continue;
        }
        let Some(del) = me.get(Path::new(&d.repo), &d.slug) else {
            continue;
        };
        let me = me.clone();
        thread::spawn(move || {
            let _op = lock(&del.op);
            if del.st().alive {
                return;
            }
            if let Err(e) = me.revive(&del) {
                me.set_state(&del, &mut del.st(), "gone", Some(format!("{e:#}")));
            }
        });
    }
    eprintln!("coop daemon: listening on {}", sock.display());
    for stream in listener.incoming().flatten() {
        let me = me.clone();
        thread::spawn(move || me.serve(stream));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_comes_from_frontmatter() {
        assert_eq!(agent_of("---\nagent: pi\n---\n# x\n"), "pi");
        assert_eq!(agent_of("---\nagent: omp\n---\n"), "omp");
        assert_eq!(agent_of("# no frontmatter\nagent: pi\n"), "omp");
    }

    #[test]
    fn resume_flags_per_host() {
        assert_eq!(session_args("pi", Some("x")), ["--session", "x"]);
        assert_eq!(session_args("omp", Some("x")), ["--resume", "x"]);
        assert_eq!(session_args("omp", Some("")), ["--continue"]);
        assert!(session_args("omp", None).is_empty());
    }
}
