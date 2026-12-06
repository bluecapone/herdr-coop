//! The commands that go through `coop daemon`'s socket: one JSON request line, one answer line.

use crate::consts::Paths;
use crate::daemon::socket;
use crate::queue::{check_slug, cmd_ls, resolve_repo};
use crate::text::read_text_arg;
use crate::watch::{Watcher, live_watchers};
use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn connect(paths: &Paths) -> Result<UnixStream> {
    UnixStream::connect(socket(paths))
        .map_err(|_| anyhow!("coop daemon not running (systemctl --user start coop)"))
}

/// Sends one request on `stream` and returns the answer, or the daemon's error.
fn exchange(stream: &mut UnixStream, req: &Value) -> Result<Value> {
    writeln!(stream, "{req}")?;
    let mut line = String::new();
    BufReader::new(&*stream).read_line(&mut line)?;
    let answer: Value = serde_json::from_str(&line).context("coop daemon closed the connection")?;
    if answer["ok"] != true {
        bail!(
            "{}",
            answer["error"].as_str().unwrap_or("coop daemon refused")
        );
    }
    Ok(answer)
}

pub fn request(paths: &Paths, req: &Value) -> Result<Value> {
    exchange(&mut connect(paths)?, req)
}

/// A request on a task's delegate; prints the daemon's message. Run under a coordinator
/// session (an ancestor process hosts a live watcher), the request names it as the owner.
pub fn cmd_delegate(paths: &Paths, cmd: &str, repo: &str, slug: &str, extra: Value) -> Result<()> {
    let repo = resolve_repo(paths, repo)?;
    check_slug(slug)?;
    let mut req = json!({"cmd": cmd, "repo": repo, "slug": slug});
    if let (Some(req), Some(extra)) = (req.as_object_mut(), extra.as_object()) {
        req.extend(extra.clone());
    }
    if let Some((owner, w)) = owner(paths) {
        req["owner"] = json!(owner);
        req["terminal"] = json!(w.terminal);
    }
    let answer = request(paths, &req)?;
    println!("{}", answer["message"].as_str().unwrap_or_default());
    Ok(())
}

/// The live watcher whose host (the coordinator's omp) is an ancestor of this process.
fn owner(paths: &Paths) -> Option<(String, Watcher)> {
    let mut watchers: Vec<(String, Watcher)> = live_watchers(paths).into_iter().collect();
    let mut pid = std::os::unix::process::parent_id();
    while pid > 1 && !watchers.is_empty() {
        if let Some(i) = watchers.iter().position(|(_, w)| w.host == pid) {
            return Some(watchers.swap_remove(i));
        }
        // /proc/<pid>/stat: "<pid> (<comm>) <state> <ppid> ..."; comm may hold spaces or ')'
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        pid = stat
            .rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
    }
    None
}

pub fn cmd_send(paths: &Paths, repo: &str, slug: &str, text: &[String]) -> Result<()> {
    let text = read_text_arg(text)?;
    cmd_delegate(paths, "send", repo, slug, json!({"text": text}))
}

/// The delegate this process works for: `COOP_REPO`/`COOP_SLUG`, which the daemon sets, or
/// the worktree `<repo>/.wt/<slug>` the current directory is in.
fn whoami() -> Result<(PathBuf, String)> {
    if let (Some(repo), Some(slug)) = (
        std::env::var_os("COOP_REPO"),
        std::env::var("COOP_SLUG").ok(),
    ) {
        return Ok((repo.into(), slug));
    }
    let cwd = std::env::current_dir()?;
    cwd.ancestors()
        .find(|p| {
            p.parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n == ".wt")
        })
        .and_then(|wt| {
            let slug = wt.file_name()?.to_string_lossy().into_owned();
            Some((wt.parent()?.parent()?.to_path_buf(), slug))
        })
        .ok_or_else(|| {
            anyhow!("coop report runs inside a delegate (its worktree <repo>/.wt/<slug>)")
        })
}

pub fn cmd_report(paths: &Paths, status: &str, text: &[String]) -> Result<()> {
    let (repo, slug) = whoami()?;
    let text = read_text_arg(text)?;
    cmd_delegate(
        paths,
        "report",
        &repo.to_string_lossy(),
        &slug,
        json!({"status": status, "text": text}),
    )
}

/// Takes the delegate over in this terminal: the daemon aborts its turn and frees the session,
/// the host's TUI resumes it here, and quitting it hands the delegate back to the daemon.
pub fn cmd_attach(paths: &Paths, repo: &str, slug: &str) -> Result<()> {
    let repo = resolve_repo(paths, repo)?;
    check_slug(slug)?;
    let mut stream = connect(paths)?;
    let how = exchange(
        &mut stream,
        &json!({"cmd": "attach", "repo": repo, "slug": slug}),
    )?;
    let argv: Vec<&str> = how["argv"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| anyhow!("coop daemon sent no command"))?;
    let env = how["env"].as_object().cloned().unwrap_or_default();
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(how["cwd"].as_str().unwrap_or("."))
        .envs(env.iter().map(|(k, v)| (k, v.as_str().unwrap_or_default())));
    // SAFETY: signal() only, between fork and exec. The TUI gets the default handlers back
    // while this process ignores Ctrl-C and Ctrl-\: the terminal sends them to both, and this
    // process must outlive the TUI to hand the delegate back.
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGQUIT, libc::SIG_DFL);
            Ok(())
        });
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        libc::signal(libc::SIGQUIT, libc::SIG_IGN);
    }
    let ran = cmd.status();
    let back = exchange(&mut stream, &json!({"cmd": "reattach"}))?;
    ran.with_context(|| format!("cannot run {program}"))?;
    println!("{}", back["message"].as_str().unwrap_or_default());
    Ok(())
}

/// No terminals to open any more: the daemon must be up; then the fleet.
pub fn cmd_up(paths: &Paths) -> Result<()> {
    let pong = request(paths, &json!({"cmd": "ping"}))?;
    println!("coop daemon is up (pid {})", pong["pid"]);
    cmd_ls(paths, false, false)
}
