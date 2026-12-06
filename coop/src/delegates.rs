//! The delegate fleet as `coop daemon` describes it: one JSON file per delegate,
//! `<state dir>/delegates/<repo-name>__<slug>.json` =
//! `{"repo", "slug", "agent", "session_id", "pid", "state", "since", "report"}`, plus `"owner"`
//! and `"terminal"` (the coordinator session that last gave it work, and its Herdr terminal)
//! when a coordinator started it.
//! The daemon is the files' only writer. A file in state `gone` is a delegate whose process
//! exited and could not be restarted; ending a delegate stops its process and removes its file.

use crate::client;
use crate::consts::Paths;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;

#[derive(Deserialize)]
pub struct Delegate {
    pub repo: String,
    pub slug: String,
    /// working | idle | done | blocked | error | gone
    pub state: String,
    /// The delegate's last report, set when it finishes (done) or needs someone (blocked), or
    /// why its turn failed (error).
    pub report: Option<String>,
    /// The coordinator session that last gave it work; its watcher gets its events.
    pub owner: Option<String>,
    /// The file's stem, `<repo-name>__<slug>`: what events and messages call the delegate.
    #[serde(skip)]
    pub address: String,
}

impl Delegate {
    /// Ends the delegate: the daemon stops its process and removes its file.
    pub fn end(&self, paths: &Paths) -> anyhow::Result<()> {
        let req = json!({"cmd": "end", "repo": self.repo, "slug": self.slug});
        client::request(paths, &req).map(drop)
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
            (d.state != "gone").then(|| ((d.repo.clone(), d.slug.clone()), d))
        })
        .collect()
}
