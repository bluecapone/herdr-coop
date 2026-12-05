//! The git calls coop makes on a registered repo.

use crate::consts::EXCLUDES;
use crate::text::{lines, strip, write_atomic};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

/// `git -C <repo> <args>`; its stdout, stripped. An error carries git's stderr.
pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            strip(&String::from_utf8_lossy(&out.stderr))
        );
    }
    Ok(strip(&String::from_utf8_lossy(&out.stdout)).to_owned())
}

/// Like `git`, but a failure is an empty answer.
pub fn git_or_empty(repo: &Path, args: &[&str]) -> String {
    git(repo, args).unwrap_or_default()
}

pub fn default_branch(repo: &Path) -> Result<String> {
    let head = git_or_empty(
        repo,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    );
    if !head.is_empty() {
        return Ok(head.strip_prefix("origin/").unwrap_or(&head).to_owned());
    }
    for name in ["main", "master"] {
        let r = format!("refs/heads/{name}");
        if !git_or_empty(repo, &["rev-parse", "--verify", "--quiet", &r]).is_empty() {
            return Ok(name.to_owned());
        }
    }
    bail!("{}: no origin/HEAD, main or master", repo.display())
}

/// coop/<slug> got a commit. A branch nobody committed to is an ancestor of the default branch too,
/// so its reflog must show a commit beyond its creation.
pub fn committed(repo: &Path, slug: &str) -> bool {
    let branch = format!("refs/heads/coop/{slug}");
    lines(&git_or_empty(repo, &["log", "-g", "--format=%H", &branch])).count() >= 2
}

/// coop/<slug> got commits and they are in the default branch, locally or on origin (merged on the forge).
pub fn merged(repo: &Path, slug: &str, base: &str) -> Result<bool> {
    let branch = format!("refs/heads/coop/{slug}");
    if !committed(repo, slug) {
        return Ok(false);
    }
    git_or_empty(repo, &["fetch", "--quiet", "origin", base]);
    for target in [
        format!("refs/heads/{base}"),
        format!("refs/remotes/origin/{base}"),
    ] {
        if git_or_empty(repo, &["rev-parse", "--verify", "--quiet", &target]).is_empty() {
            continue;
        }
        let ancestor = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["merge-base", "--is-ancestor", &branch, &target])
            .status()?;
        if ancestor.success() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The repo's .git/info/exclude lists the folders coop writes.
pub fn ensure_excluded(repo: &Path) -> Result<()> {
    let mut exclude = PathBuf::from(git(repo, &["rev-parse", "--git-path", "info/exclude"])?);
    if !exclude.is_absolute() {
        exclude = repo.join(exclude);
    }
    let text = std::fs::read_to_string(&exclude).unwrap_or_default();
    let mut have: Vec<&str> = lines(&text).collect();
    let missing: Vec<&str> = EXCLUDES.into_iter().filter(|e| !have.contains(e)).collect();
    if !missing.is_empty() {
        have.extend(missing);
        write_atomic(&exclude, &(have.join("\n") + "\n"))?;
    }
    Ok(())
}
