//! Watches open repositories and tells the frontend what changed.
//!
//! Events are debounced (so a `git checkout` touching thousands of files
//! produces a single notification), classified by [`ChangeClassifier`] and
//! dropped when they only touch ignored files or Git internals.

use std::path::Path;
use std::time::Duration;

use branchly_core::watch::{ChangeClassifier, ChangeSet};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, NoCache, new_debouncer_opt};
use tauri::AppHandle;
use tauri_specta::Event;

use crate::events::RepoChanged;

const DEBOUNCE: Duration = Duration::from_millis(300);

/// Stops watching when dropped.
///
/// Uses [`NoCache`] on purpose. The library's default outside Linux walks the
/// whole tree when the watch starts and opens every file, ignored ones
/// included, to read its id, which made opening a repository slow on Windows.
/// Those ids only serve to pair both halves of a rename into one event, and
/// [`ChangeClassifier`] looks at each path on its own.
pub struct RepoWatcher {
    _debouncer: Debouncer<RecommendedWatcher, NoCache>,
}

impl RepoWatcher {
    /// Watches `workdir` and emits [`RepoChanged`] to the frontend.
    pub fn start(app: AppHandle, repo_id: String, workdir: &Path) -> notify::Result<Self> {
        Self::watch(workdir, move |changes| {
            let _ = RepoChanged {
                repo_id: repo_id.clone(),
                changes,
            }
            .emit(&app);
        })
    }

    fn watch(
        workdir: &Path,
        on_change: impl Fn(ChangeSet) + Send + 'static,
    ) -> notify::Result<Self> {
        let classifier = ChangeClassifier::new(workdir);
        let git_dir = classifier.git_dir().to_path_buf();
        let handler = move |result: DebounceEventResult| {
            let Ok(events) = result else { return };
            let mut changes = ChangeSet::default();
            for event in &events {
                if event.kind.is_access() {
                    continue;
                }
                for path in &event.paths {
                    changes.merge(classifier.classify(path));
                }
            }
            if !changes.is_empty() {
                on_change(changes);
            }
        };
        let mut debouncer = new_debouncer_opt::<_, RecommendedWatcher, _>(
            DEBOUNCE,
            None,
            handler,
            NoCache::new(),
            notify::Config::default(),
        )?;
        debouncer.watch(workdir, RecursiveMode::Recursive)?;
        // A linked worktree keeps its git dir outside the working tree.
        if !git_dir.starts_with(workdir) {
            debouncer.watch(&git_dir, RecursiveMode::Recursive)?;
        }
        Ok(Self {
            _debouncer: debouncer,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    use super::*;

    /// Merges notifications until `done` accepts them or five seconds pass.
    fn wait_for(rx: &Receiver<ChangeSet>, done: impl Fn(ChangeSet) -> bool) -> ChangeSet {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = ChangeSet::default();
        while !done(seen) {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(changes) => seen.merge(changes),
                Err(_) => break,
            }
        }
        seen
    }

    #[test]
    fn reports_edits_renames_and_index_changes_but_not_ignored_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            let status = Command::new("git").current_dir(root).args(args).status();
            assert!(status.unwrap().success(), "git {args:?}");
        };
        git(&["init", "--quiet"]);
        fs::write(root.join(".gitignore"), "ignored/\n").unwrap();
        fs::create_dir(root.join("ignored")).unwrap();
        fs::write(root.join("a.txt"), "a").unwrap();

        let (tx, rx) = channel();
        let _watcher = RepoWatcher::watch(root, move |changes| {
            let _ = tx.send(changes);
        })
        .unwrap();

        fs::write(root.join("a.txt"), "b").unwrap();
        assert!(wait_for(&rx, |c| c.workdir).workdir, "edit");

        // Drain what is left of the edit before checking the next change.
        while rx.recv_timeout(DEBOUNCE * 3).is_ok() {}
        fs::rename(root.join("a.txt"), root.join("b.txt")).unwrap();
        assert!(wait_for(&rx, |c| c.workdir).workdir, "rename");

        while rx.recv_timeout(DEBOUNCE * 3).is_ok() {}
        fs::write(root.join("ignored/out.o"), "x").unwrap();
        assert!(rx.recv_timeout(DEBOUNCE * 4).is_err(), "ignored file");

        git(&["add", "b.txt"]);
        assert!(wait_for(&rx, |c| c.index).index, "index");
    }
}
