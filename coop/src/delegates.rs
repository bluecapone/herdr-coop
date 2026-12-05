//! The delegate fleet as `coop daemon` describes it: one JSON file per delegate,
//! `<state dir>/delegates/<repo-name>__<slug>.json` =
//! `{"repo", "slug", "agent", "session_id", "pid", "state", "since", "report"}`.
//! A file in state `gone` is a delegate whose process exited; ending a delegate removes its file.

use crate::consts::Paths;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::{fs, io};

#[derive(Deserialize)]
pub struct Delegate {
    pub repo: String,
    pub slug: String,
    /// working | idle | done | blocked | error | gone
    pub state: String,
    /// The delegate's last report, set when it finishes (done) or needs someone (blocked).
    pub report: Option<String>,
    /// The file's stem, `<repo-name>__<slug>`: what events and messages call the delegate.
    #[serde(skip)]
    pub address: String,
    #[serde(skip)]
    file: PathBuf,
}

impl Delegate {
    /// Ends the delegate: its file goes, and the daemon stops its process.
    pub fn end(&self) -> io::Result<()> {
        match fs::remove_file(&self.file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Live delegates (every state but `gone`) by (repo, slug). Files that do not parse are skipped.
pub fn list(paths: &Paths) -> BTreeMap<(String, String), Delegate> {
    let entries = fs::read_dir(paths.state_dir.join("delegates"))
        .into_iter()
        .flatten();
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|file| {
            let mut d: Delegate = serde_json::from_str(&fs::read_to_string(&file).ok()?).ok()?;
            d.address = file.file_stem()?.to_string_lossy().into_owned();
            d.file = file;
            (d.state != "gone").then(|| ((d.repo.clone(), d.slug.clone()), d))
        })
        .collect()
}
