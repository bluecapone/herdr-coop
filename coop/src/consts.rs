//! Constants and state paths shared by every command.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const STATES: [&str; 4] = ["todo", "doing", "review", "done"];
/// Delegates in doing/ at once, across repos.
pub const CAP: usize = 10;
/// An idle delegate older than this is ended by sweep (its session stays resumable).
pub const QUIET_SECONDS: u64 = 24 * 3600;
pub const POLL_SECONDS: u64 = 3;
/// Folders a repo's .git/info/exclude must list.
pub const EXCLUDES: [&str; 2] = [".agent/", ".wt/"];

/// `^[a-z0-9][a-z0-9-]{0,31}$`
pub fn is_slug(s: &str) -> bool {
    let b = s.as_bytes();
    let word = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    (1..=32).contains(&b.len()) && word(&b[0]) && b[1..].iter().all(|c| word(c) || *c == b'-')
}

/// The slug of a task file name (`<slug>.md`), if it is one.
pub fn task_slug(file_name: &str) -> Option<&str> {
    file_name.strip_suffix(".md").filter(|s| is_slug(s))
}

pub struct Paths {
    pub state_dir: PathBuf,
    pub repos: PathBuf,
    pub snapshot: PathBuf,
    pub events: PathBuf,
    pub notes: PathBuf,
}

impl Paths {
    /// `$XDG_STATE_HOME/coopdinator`, or `~/.local/state/coopdinator`.
    pub fn from_env() -> anyhow::Result<Self> {
        let home = std::env::home_dir().ok_or_else(|| anyhow::anyhow!("no home directory"))?;
        Ok(Self::new(std::env::var_os("XDG_STATE_HOME"), &home))
    }

    /// An empty XDG_STATE_HOME counts as unset, as the XDG spec says.
    pub fn new(xdg_state_home: Option<OsString>, home: &Path) -> Self {
        let base = match xdg_state_home {
            Some(x) if !x.is_empty() => PathBuf::from(x),
            _ => home.join(".local/state"),
        };
        let state_dir = base.join("coopdinator");
        Self {
            repos: state_dir.join("repos.json"),
            snapshot: state_dir.join("snapshot.json"),
            events: state_dir.join("events.jsonl"),
            notes: state_dir.join("notes"),
            state_dir,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        for ok in ["a", "0", "fix-login", "a-", &"a".repeat(32)] {
            assert!(is_slug(ok), "{ok}");
        }
        for bad in [
            "",
            "-a",
            "Fix",
            "a_b",
            "a.b",
            "a b",
            "a\n",
            "é",
            &"a".repeat(33),
        ] {
            assert!(!is_slug(bad), "{bad:?}");
        }
    }

    #[test]
    fn task_files() {
        assert_eq!(task_slug("fix-login.md"), Some("fix-login"));
        assert_eq!(task_slug("todo.md"), Some("todo"));
        assert_eq!(task_slug(".md"), None);
        assert_eq!(task_slug("fix-login.txt"), None);
        assert_eq!(task_slug("Fix.md"), None);
    }

    #[test]
    fn paths_default_to_home() {
        let p = Paths::new(None, Path::new("/home/u"));
        assert_eq!(p.state_dir, Path::new("/home/u/.local/state/coopdinator"));
        assert_eq!(
            p.repos,
            Path::new("/home/u/.local/state/coopdinator/repos.json")
        );
        assert_eq!(
            p.snapshot,
            Path::new("/home/u/.local/state/coopdinator/snapshot.json")
        );
        assert_eq!(
            p.events,
            Path::new("/home/u/.local/state/coopdinator/events.jsonl")
        );
        assert_eq!(p.notes, Path::new("/home/u/.local/state/coopdinator/notes"));
    }

    #[test]
    fn paths_honor_xdg_state_home() {
        let p = Paths::new(Some("/x/state".into()), Path::new("/home/u"));
        assert_eq!(p.state_dir, Path::new("/x/state/coopdinator"));
        assert_eq!(p.notes, Path::new("/x/state/coopdinator/notes"));
        let empty = Paths::new(Some("".into()), Path::new("/home/u"));
        assert_eq!(
            empty.state_dir,
            Path::new("/home/u/.local/state/coopdinator")
        );
    }
}
