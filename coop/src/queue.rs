//! The task queue: registered repos, their task files, and the commands that read and move them.

use crate::consts::{CAP, Paths, QUIET_SECONDS, STATES, is_slug, task_slug};
use crate::delegates::{self, Delegate};
use crate::git::{committed, default_branch, ensure_excluded, git, merged};
use crate::text::{
    lines, load_json, open_item, py_json, read_text_arg, report_counts, set_section, sources,
    split_lines, strip, write_atomic,
};
use crate::watch::{log_event, now_secs};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The ticket shape a new task starts from.
const TEMPLATE: &str = include_str!("../../omp/skills/coopdinator/ticket-template.md");

pub fn repos(paths: &Paths) -> Vec<PathBuf> {
    let list = load_json(&paths.repos).unwrap_or_default();
    let list = list.as_array().map(Vec::as_slice).unwrap_or_default();
    // Collecting the components normalizes the path as Python's Path does ("a/" is "a").
    list.iter()
        .filter_map(Value::as_str)
        .map(|p| Path::new(p).components().collect())
        .collect()
}

pub fn name(repo: &Path) -> String {
    repo.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn expand_user(arg: &str) -> PathBuf {
    match (arg.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(arg),
    }
}

/// Python's non-strict `Path.resolve()`: symlinks resolved, a missing path made absolute.
fn resolve(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// A registered repo, by folder name or by a path inside it.
pub fn resolve_repo(paths: &Paths, arg: &str) -> Result<PathBuf> {
    let mut path = expand_user(arg);
    if path.is_dir() {
        path = PathBuf::from(git(&resolve(&path), &["rev-parse", "--show-toplevel"])?);
    }
    repos(paths)
        .into_iter()
        .find(|r| *r == path || r.file_name().is_some_and(|n| n == arg))
        .ok_or_else(|| anyhow!("{arg}: not a registered repo (coop repo add <path>)"))
}

pub fn tasks_dir(repo: &Path) -> PathBuf {
    repo.join(".agent").join("tasks")
}

pub fn task_files(repo: &Path, state: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(tasks_dir(repo).join(state))
        .into_iter()
        .flatten();
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(task_slug)
                .is_some()
        })
        .collect();
    files.sort();
    files
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn locate(repo: &Path, slug: &str) -> Option<(&'static str, PathBuf)> {
    STATES.into_iter().find_map(|state| {
        let p = tasks_dir(repo).join(state).join(format!("{slug}.md"));
        p.exists().then_some((state, p))
    })
}

pub fn find_task(repo: &Path, slug: &str) -> Result<(&'static str, PathBuf)> {
    locate(repo, slug).ok_or_else(|| anyhow!("{}/{slug}: no such task", name(repo)))
}

pub fn check_slug(slug: &str) -> Result<()> {
    if !is_slug(slug) {
        bail!("{slug}: slug must match ^[a-z0-9][a-z0-9-]{{0,31}}$");
    }
    Ok(())
}

/// The task's delegate, unless it is working: then the task must wait.
fn refuse_if_working(paths: &Paths, repo: &Path, slug: &str) -> Result<Option<Delegate>> {
    let key = (repo.to_string_lossy().into_owned(), slug.to_owned());
    let term = delegates::list(paths).remove(&key);
    if let Some(t) = term.as_ref().filter(|t| t.state == "working") {
        bail!(
            "{}/{slug}: its delegate {} is working; wait until it stops",
            name(repo),
            t.address
        );
    }
    Ok(term)
}

pub fn move_task(repo: &Path, slug: &str, to: &str) -> Result<PathBuf> {
    let (state, path) = find_task(repo, slug)?;
    if state == to {
        return Ok(path);
    }
    let dest = tasks_dir(repo).join(to).join(format!("{slug}.md"));
    fs::create_dir_all(tasks_dir(repo).join(to))?;
    fs::rename(&path, &dest)?;
    if to == "done" {
        mark_source_done(repo, &dest)?;
    }
    Ok(dest)
}

/// A task filed from tasks/todo.md cites its item on a 'Source: tasks/todo.md: <item>' line.
fn mark_source_done(repo: &Path, task: &Path) -> Result<()> {
    let text = fs::read_to_string(task)?;
    let todo = repo.join("tasks").join("todo.md");
    let Some(item) = sources(&text).next().map(strip) else {
        return Ok(());
    };
    if !todo.exists() {
        return Ok(());
    }
    let todo_text = fs::read_to_string(&todo)?;
    let lines = split_lines(&todo_text);
    let hit = lines.iter().enumerate().find_map(|(i, line)| {
        let (head, text, tail) = open_item(line)?;
        (strip(text) == item).then(|| (i, format!("{head}[x] {text}{tail}")))
    });
    match hit {
        Some((i, checked)) => {
            let out = lines[..i].concat() + &checked + &lines[i + 1..].concat();
            write_atomic(&todo, &out)?;
        }
        None => eprintln!(
            "warning: '{item}' not found unchecked in {}",
            todo.display()
        ),
    }
    Ok(())
}

pub fn cmd_repo(paths: &Paths, action: &str, path: &str) -> Result<()> {
    if action == "ls" {
        for r in repos(paths) {
            println!("{}", r.display());
        }
        return Ok(());
    }
    let repo = PathBuf::from(git(
        &resolve(&expand_user(path)),
        &["rev-parse", "--show-toplevel"],
    )?);
    let known: Vec<String> = repos(paths)
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect();
    let repo_str = repo.to_string_lossy().into_owned();
    if action == "add" {
        for s in STATES {
            fs::create_dir_all(tasks_dir(&repo).join(s))?;
        }
        ensure_excluded(&repo)?;
        default_branch(&repo)?;
        if !known.contains(&repo_str) {
            let list = json!(known.into_iter().chain([repo_str]).collect::<Vec<_>>());
            write_atomic(&paths.repos, &(py_json(&list, true) + "\n"))?;
        }
        println!("{}: registered", repo.display());
    } else {
        let list = json!(
            known
                .into_iter()
                .filter(|r| *r != repo_str)
                .collect::<Vec<_>>()
        );
        write_atomic(&paths.repos, &(py_json(&list, true) + "\n"))?;
        println!("{}: unregistered (its .agent/tasks stay)", repo.display());
    }
    Ok(())
}

/// Replaces the first line that starts with `prefix` (after a newline) by `new`.
fn replace_line(text: &str, prefix: &str, new: &str) -> String {
    let Some(start) = text.find(&format!("\n{prefix}")).map(|i| i + 1) else {
        return text.to_owned();
    };
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    format!("{}{new}{}", &text[..start], &text[end..])
}

/// A new task file: the ticket template with its agent, the slug as title, the request as
/// "What to build" and, for a tasks/todo.md item, its Source line under Notes.
fn ticket(agent: &str, slug: &str, request: &str, from_todo: Option<&str>) -> String {
    let body = replace_line(TEMPLATE, "agent:", &format!("agent: {agent}"));
    let body = set_section(
        &replace_line(&body, "# ", &format!("# {slug}")),
        "What to build",
        request,
    );
    match from_todo {
        Some(item) => set_section(
            &body,
            "Notes",
            &format!("Source: tasks/todo.md: {}", strip(item)),
        ),
        None => body,
    }
}

/// A verifier's slug: `v-<slug>`, or for a long slug its first 25 characters and a hash, so it
/// stays within the 32-character limit and two long slugs sharing a prefix don't collide.
pub fn verifier_slug(slug: &str) -> String {
    if slug.len() <= 30 {
        return format!("v-{slug}");
    }
    let hash = slug.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    format!("v-{}-{:04x}", &slug[..25], hash & 0xffff)
}

pub fn cmd_add(
    paths: &Paths,
    repo: &str,
    slug: &str,
    agent: &str,
    from_todo: Option<&str>,
    verify: bool,
    text: &[String],
) -> Result<()> {
    let repo = resolve_repo(paths, repo)?;
    check_slug(slug)?;
    let (slug, target) = match verify {
        true => (verifier_slug(slug), Some(slug)),
        false => (slug.to_owned(), None),
    };
    if let Some((state, _)) = locate(&repo, &slug) {
        bail!("{}/{slug} already exists in {state}/", name(&repo));
    }
    let mut body = ticket(agent, &slug, &read_text_arg(text)?, from_todo);
    if let Some(target) = target {
        body = set_section(&body, "Notes", &format!("Verifies: coop/{target}"));
    }
    write_atomic(
        &tasks_dir(&repo).join("todo").join(format!("{slug}.md")),
        &body,
    )?;
    println!("{}/{slug}: filed in todo/", name(&repo));
    Ok(())
}

pub fn cmd_brief(paths: &Paths, repo: &str, slug: &str, text: &[String]) -> Result<()> {
    let repo = resolve_repo(paths, repo)?;
    check_slug(slug)?;
    let (state, task) = find_task(&repo, slug)?;
    if state != "todo" {
        bail!("{}/{slug} is in {state}/, not todo/", name(&repo));
    }
    let old = fs::read_to_string(&task)?;
    write_atomic(&task, &set_section(&old, "Brief", &read_text_arg(text)?))?;
    println!("{}/{slug}: Brief written", name(&repo));
    Ok(())
}

pub fn cmd_end(paths: &Paths, repo: &str, slug: &str) -> Result<()> {
    let repo = resolve_repo(paths, repo)?;
    check_slug(slug)?;
    let Some(term) = refuse_if_working(paths, &repo, slug)? else {
        bail!("{}/{slug}: no live delegate", name(&repo));
    };
    term.end(paths)?;
    println!(
        "{}/{slug}: delegate {} ended; coop resume brings its session back",
        name(&repo),
        term.address
    );
    Ok(())
}

pub fn cmd_move(paths: &Paths, repo: &str, slug: &str, state: &str) -> Result<()> {
    let repo = resolve_repo(paths, repo)?;
    check_slug(slug)?;
    refuse_if_working(paths, &repo, slug)?;
    if state == "done" && committed(&repo, slug) && !merged(&repo, slug, &default_branch(&repo)?)? {
        bail!(
            "{}/{slug}: coop/{slug} has commits that are not merged; merge it first \
             (after a squash or rebase merge, delete the branch)",
            name(&repo)
        );
    }
    let dest = move_task(&repo, slug, state)?;
    log_event(
        paths,
        json!({"kind": "moved", "repo": repo.to_string_lossy(), "slug": slug, "to": state}),
    )?;
    println!(
        "{}/{slug}: now in {state}/ ({})",
        name(&repo),
        dest.display()
    );
    Ok(())
}

/// Open tasks/todo.md items no task cites yet: candidates for coop add --from-todo.
pub fn cmd_scan(paths: &Paths) -> Result<()> {
    for repo in repos(paths) {
        let todo = repo.join("tasks").join("todo.md");
        if !todo.exists() {
            continue;
        }
        let mut filed = HashSet::new();
        for p in STATES.into_iter().flat_map(|s| task_files(&repo, s)) {
            filed.extend(sources(&fs::read_to_string(p)?).map(|m| strip(m).to_owned()));
        }
        for line in lines(&fs::read_to_string(&todo)?) {
            if let Some((_, item, _)) = open_item(line)
                && !filed.contains(strip(item))
            {
                println!("{}: {}", todo.display(), strip(item));
            }
        }
    }
    Ok(())
}

pub struct Row {
    pub repo: String,
    pub slug: String,
    pub state: &'static str,
    pub file: PathBuf,
    /// The delegate's address and state.
    pub delegate: Option<(String, String)>,
    pub counts: [usize; 3],
}

pub fn fleet(paths: &Paths, dels: &BTreeMap<(String, String), Delegate>) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for r in repos(paths) {
        let repo = r.to_string_lossy().into_owned();
        for state in STATES {
            for file in task_files(&r, state) {
                let slug = stem(&file);
                let delegate = dels
                    .get(&(repo.clone(), slug.clone()))
                    .map(|d| (d.address.clone(), d.state.clone()));
                let counts = report_counts(&fs::read_to_string(&file)?);
                rows.push(Row {
                    repo: repo.clone(),
                    slug,
                    state,
                    file,
                    delegate,
                    counts,
                });
            }
        }
    }
    Ok(rows)
}

pub fn doing(rows: &[Row]) -> usize {
    rows.iter().filter(|r| r.state == "doing").count()
}

pub fn cmd_ls(paths: &Paths, as_json: bool, all: bool) -> Result<()> {
    let rows = fleet(paths, &delegates::list(paths))?;
    if as_json {
        let mut bases = BTreeMap::new();
        for r in &rows {
            if !bases.contains_key(&r.repo) {
                bases.insert(r.repo.clone(), default_branch(Path::new(&r.repo))?);
            }
        }
        let list: Vec<Value> = rows
            .iter()
            .map(|r| {
                let (terminal, status) = r.delegate.clone().unzip();
                let [questions, issues, findings] = r.counts;
                json!({
                    "repo": r.repo, "slug": r.slug, "state": r.state,
                    "file": r.file.to_string_lossy(), "terminal": terminal, "status": status,
                    "questions": questions, "issues": issues, "findings": findings,
                    "base": bases[&r.repo],
                    "worktree": Path::new(&r.repo).join(".wt").join(&r.slug).to_string_lossy(),
                })
            })
            .collect();
        println!("{}", py_json(&Value::Array(list), true));
        return Ok(());
    }
    let rows: Vec<Row> = rows
        .into_iter()
        .filter(|r| all || r.state != "done")
        .collect();
    if rows.is_empty() {
        println!("no tasks{}", if all { "" } else { " outside done/" });
    }
    for r in &rows {
        let who = r
            .delegate
            .as_ref()
            .map(|(t, s)| format!(" [{t} {s}]"))
            .unwrap_or_default();
        let [q, i, f] = r.counts;
        let rep = if q + i + f > 0 {
            format!(" asks={q} issues={i} finds={f}")
        } else {
            String::new()
        };
        println!(
            "{}/{}: {}{who}{rep}",
            name(Path::new(&r.repo)),
            r.slug,
            r.state
        );
    }
    println!("doing {}/{CAP}", doing(&rows));
    Ok(())
}

/// Merged review tasks go to done and their delegates end; quiet delegates end.
/// Worktrees and branches are only listed: removing them is the user's call.
pub fn cmd_sweep(paths: &Paths, dry_run: bool) -> Result<()> {
    let snap = load_json(&paths.snapshot).unwrap_or_default();
    let since = snap.get("since");
    let (dels, now, mut lines) = (delegates::list(paths), now_secs(), Vec::new());
    for repo in repos(paths) {
        let base = default_branch(&repo)?;
        for p in task_files(&repo, "review") {
            let slug = stem(&p);
            if !merged(&repo, &slug, &base)? {
                continue;
            }
            let term = dels.get(&(repo.to_string_lossy().into_owned(), slug.clone()));
            if term.is_some_and(|t| t.state == "working") {
                lines.push(format!(
                    "{}/{slug}: merged, but its delegate is working; left in review/",
                    name(&repo)
                ));
                continue;
            }
            if !dry_run {
                move_task(&repo, &slug, "done")?;
                if let Some(t) = term {
                    t.end(paths)?;
                }
            }
            let ended = term
                .map(|t| format!(", delegate {} ended", t.address))
                .unwrap_or_default();
            lines.push(format!(
                "{}/{slug}: merged into {base} -> done/{ended}",
                name(&repo)
            ));
        }
        for p in task_files(&repo, "done") {
            let slug = stem(&p);
            if repo.join(".wt").join(&slug).exists() {
                lines.push(format!(
                    "{}/{slug}: done; can go: git -C {} worktree remove .wt/{slug} && git -C {} branch -d coop/{slug}",
                    name(&repo),
                    repo.display(),
                    repo.display()
                ));
            }
        }
    }
    for ((repo, slug), term) in &dels {
        let key = format!("{}/{slug}", name(Path::new(repo)));
        let at = since.and_then(|s| s.get(&key)).and_then(Value::as_f64);
        let quiet = now - at.unwrap_or(now);
        if term.state != "working" && quiet > QUIET_SECONDS as f64 {
            if !dry_run {
                term.end(paths)?;
            }
            lines.push(format!(
                "{}/{slug}: quiet {:.0} h, delegate {} ended (coop resume brings it back)",
                name(Path::new(repo)),
                quiet / 3600.0,
                term.address
            ));
        }
    }
    println!(
        "{}",
        if lines.is_empty() {
            "nothing to sweep".to_owned()
        } else {
            lines.join("\n")
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_the_ticket_template() {
        let t = ticket("pi", "fix-it", "Make it work.\n", Some(" an item "));
        assert!(t.starts_with(
            "---\nagent: pi\n---\n\n# fix-it\n\n## What to build\nMake it work.\n\n## Acceptance"
        ));
        assert!(t.ends_with("## Notes\nSource: tasks/todo.md: an item\n"));
        assert_eq!(sources(&t).collect::<Vec<_>>(), ["an item"]);
        assert_eq!(sources(&ticket("omp", "x", "y", None)).count(), 0);
    }

    #[test]
    fn verifier_slugs_fit() {
        assert_eq!(verifier_slug("fix-it"), "v-fix-it");
        let long = "a-very-long-slug-that-hits-the-cap";
        let (a, b) = (verifier_slug(&long[..32]), verifier_slug(&long[..31]));
        assert!(is_slug(&a) && is_slug(&b) && a.len() == 32, "{a}");
        assert_ne!(a, b);
        assert!(a.starts_with("v-a-very-long-slug-that-hit-"), "{a}");
    }
}
