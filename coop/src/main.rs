//! coop: the coopdinator's task queue and delegate fleet.
//!
//! Each registered repo keeps its tasks in <repo>/.agent/tasks/{todo,doing,review,done}/<slug>.md:
//! the folder is the state, the file holds the request, a "## Brief" and the delegate's "## Report".
//! A delegate is an interactive omp in a Herdr terminal (labels coop.repo, coop.slug), working in
//! the worktree <repo>/.wt/<slug> on branch coop/<slug>. The coordinator is the terminal labelled
//! coop.role=coordinator (Hermes, profile coopdinator).

#[allow(dead_code, reason = "read once the handlers are ported")]
mod consts;

use clap::{Parser, Subcommand, ValueEnum};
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
#[expect(dead_code, reason = "fields are read once the handlers are ported")]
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
        text: Vec<String>,
    },
    /// write a task's ## Brief (from args or stdin)
    Brief {
        repo: String,
        slug: String,
        text: Vec<String>,
    },
    /// todo -> doing: worktree, branch coop/<slug>, delegate omp
    Start { repo: String, slug: String },
    /// relaunch an ended delegate with its omp session
    Resume {
        repo: String,
        slug: String,
        #[arg(long)]
        message: Option<String>,
    },
    /// end a quiet delegate's terminal (its session stays resumable)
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
    },
    /// open tasks/todo.md items no task cites yet
    Scan,
    /// leave a note that wakes the coordinator (cron jobs)
    Note { text: Vec<String> },
    /// start the coordinator terminal (Hermes, profile coopdinator) if it isn't running
    Up,
    /// run the coordinator daemon in the foreground
    Daemon,
    /// send a message to a task's delegate (text from args or stdin)
    Send {
        repo: String,
        slug: String,
        text: Vec<String>,
    },
    /// show a task's delegate terminal in Herdr
    Attach { repo: String, slug: String },
    /// write a task's ## Report (from args or stdin)
    Report {
        repo: String,
        slug: String,
        text: Vec<String>,
    },
}

fn run(cmd: Command) -> anyhow::Result<()> {
    let name = match cmd {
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
    };
    anyhow::bail!("{name}: not ported yet")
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
