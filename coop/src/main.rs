//! coop: the coopdinator's task queue and delegate fleet.
//!
//! Each registered repo keeps its tasks in <repo>/.agent/tasks/{todo,doing,review,done}/<slug>.md:
//! the folder is the state, the file holds the request, a "## Brief" and the delegate's "## Report".
//! A delegate (omp or pi) works in the worktree <repo>/.wt/<slug> on branch coop/<slug>; coop daemon
//! runs it and describes it in <state dir>/delegates/<repo-name>__<slug>.json, which is all the
//! other commands read of it.

mod client;
mod consts;
mod daemon;
mod delegates;
mod git;
mod queue;
mod text;
mod watch;

use clap::{Parser, Subcommand, ValueEnum};
use consts::Paths;
use serde_json::json;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "coop",
    about = "coop: the coopdinator's task queue and delegate fleet."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Clone, ValueEnum)]
enum RepoAction {
    Add,
    Rm,
    Ls,
}

#[derive(Subcommand)]
enum Command {
    /// register repos: add|rm <path>, ls
    Repo {
        action: RepoAction,
        #[arg(default_value = ".")]
        path: String,
    },
    /// file a task in todo/ (text from args, or stdin with - or nothing)
    Add {
        repo: String,
        slug: String,
        /// the tasks/todo.md item it comes from (checked when done)
        #[arg(long, value_name = "ITEM")]
        from_todo: Option<String>,
        /// who works it
        #[arg(long, value_parser = ["omp", "pi"], default_value = "omp")]
        agent: String,
        /// file the read-only verifier of <slug> instead (slug v-<slug>, shortened when long)
        #[arg(long)]
        verify: bool,
        text: Vec<String>,
    },
    /// write a task's ## Brief (from args or stdin)
    Brief {
        repo: String,
        slug: String,
        text: Vec<String>,
    },
    /// todo -> doing: worktree, branch coop/<slug>, a delegate on a fresh session
    Start { repo: String, slug: String },
    /// bring back an ended or gone delegate with its session
    Resume {
        repo: String,
        slug: String,
        #[arg(long)]
        message: Option<String>,
    },
    /// stop a quiet delegate (its session stays resumable)
    End { repo: String, slug: String },
    /// move a task between states (never while its delegate works)
    Move {
        repo: String,
        slug: String,
        #[arg(value_parser = consts::STATES)]
        state: String,
    },
    /// tasks and delegates (refreshes the sidebar labels)
    Ls {
        #[arg(long)]
        json: bool,
        /// include done/
        #[arg(long)]
        all: bool,
    },
    /// merged review tasks -> done, end quiet delegates, list removable worktrees
    Sweep {
        #[arg(long)]
        dry_run: bool,
    },
    /// block until the coordinator has something to act on, print it, exit
    Watch {
        /// seconds; 0 waits forever
        #[arg(long, default_value_t = 0)]
        timeout: u64,
        /// keep watching: one JSON line per event, then the fleet's counts
        #[arg(long, conflicts_with = "timeout")]
        follow: bool,
        /// the coordinator session following: its delegates' events come here, not to main
        #[arg(long, requires = "follow", value_parser = owner_id)]
        owner: Option<String>,
    },
    /// open tasks/todo.md items no task cites yet
    Scan,
    /// leave a note that wakes the coordinator (cron jobs)
    Note { text: Vec<String> },
    /// check that coop daemon is up and show the fleet
    Up,
    /// hold the delegates (foreground; run by the systemd user service)
    Daemon,
    /// send a message to a task's delegate: steers a working turn, else starts one (text from args or stdin)
    Send {
        repo: String,
        slug: String,
        text: Vec<String>,
    },
    /// take a task's delegate over in this terminal; quitting hands it back
    Attach { repo: String, slug: String },
    /// a delegate ends its turn: write its ## Report (from args or stdin) and set done|blocked
    Report {
        #[arg(value_parser = ["done", "blocked"])]
        status: String,
        text: Vec<String>,
    },
}

impl Command {
    fn name(&self) -> &'static str {
        match self {
            Command::Repo { .. } => "repo",
            Command::Add { .. } => "add",
            Command::Brief { .. } => "brief",
            Command::Start { .. } => "start",
            Command::Resume { .. } => "resume",
            Command::End { .. } => "end",
            Command::Move { .. } => "move",
            Command::Ls { .. } => "ls",
            Command::Sweep { .. } => "sweep",
            Command::Watch { .. } => "watch",
            Command::Scan => "scan",
            Command::Note { .. } => "note",
            Command::Up => "up",
            Command::Daemon => "daemon",
            Command::Send { .. } => "send",
            Command::Attach { .. } => "attach",
            Command::Report { .. } => "report",
        }
    }
}

fn run(cmd: Command) -> anyhow::Result<()> {
    let name = cmd.name();
    // Delegates run with COOP_DELEGATE=1: they may file work, read the queue and report, never steer it.
    let delegate = std::env::var_os("COOP_DELEGATE").is_some_and(|v| !v.is_empty());
    if delegate && !["add", "ls", "scan", "note", "report"].contains(&name) {
        anyhow::bail!("coop {name} is the coordinator's; a delegate writes its Report instead");
    }
    let paths = Paths::from_env()?;
    match cmd {
        Command::Repo { action, path } => {
            let action = action.to_possible_value().expect("no skipped variants");
            queue::cmd_repo(&paths, action.get_name(), &path)
        }
        Command::Add {
            repo,
            slug,
            from_todo,
            agent,
            verify,
            text,
        } => queue::cmd_add(
            &paths,
            &repo,
            &slug,
            &agent,
            from_todo.as_deref(),
            verify,
            &text,
        ),
        Command::Brief { repo, slug, text } => queue::cmd_brief(&paths, &repo, &slug, &text),
        Command::Start { repo, slug } => {
            client::cmd_delegate(&paths, "start", &repo, &slug, json!({}))
        }
        Command::Resume {
            repo,
            slug,
            message,
        } => client::cmd_delegate(&paths, "resume", &repo, &slug, json!({"message": message})),
        Command::End { repo, slug } => queue::cmd_end(&paths, &repo, &slug),
        Command::Move { repo, slug, state } => queue::cmd_move(&paths, &repo, &slug, &state),
        Command::Ls { json, all } => queue::cmd_ls(&paths, json, all),
        Command::Sweep { dry_run } => queue::cmd_sweep(&paths, dry_run),
        Command::Watch {
            follow: true,
            owner,
            ..
        } => watch::cmd_watch_follow(&paths, owner.as_deref()),
        Command::Watch { timeout, .. } => watch::cmd_watch(&paths, timeout),
        Command::Scan => queue::cmd_scan(&paths),
        Command::Note { text } => watch::cmd_note(&paths, &text),
        Command::Up => client::cmd_up(&paths),
        Command::Daemon => daemon::cmd_daemon(paths),
        Command::Send { repo, slug, text } => client::cmd_send(&paths, &repo, &slug, &text),
        Command::Attach { repo, slug } => client::cmd_attach(&paths, &repo, &slug),
        Command::Report { status, text } => client::cmd_report(&paths, &status, &text),
    }
}

fn owner_id(s: &str) -> Result<String, String> {
    if watch::is_owner_id(s) {
        Ok(s.to_owned())
    } else {
        Err("not [A-Za-z0-9._-]+".to_owned())
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("coop: {e:#}");
            ExitCode::FAILURE
        }
    }
}
