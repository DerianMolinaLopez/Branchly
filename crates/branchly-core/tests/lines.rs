//! Acting on single lines of a diff, and ignoring files.
mod common;

use branchly_core::domain::{HunkRef, IgnoreScope, LineKind, LineSelection, SelectedLine};
use branchly_core::services::StagingService;
use branchly_core::{ErrorCode, Result};
use common::{TestRepo, lines};

/// Picks the changed lines whose text is in `wanted`, written as in a diff
/// (`+text` or `-text`), from hunk `hunk`.
fn select(
    repo: &TestRepo,
    path: &str,
    staged: bool,
    hunk: usize,
    wanted: &[&str],
) -> LineSelection {
    let diff = repo
        .with(|ctx| StagingService::new(ctx).diff(path, staged))
        .unwrap();
    let data = &diff.hunks[hunk];
    let lines: Vec<SelectedLine> = data
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            let sign = match l.kind {
                LineKind::Added => '+',
                LineKind::Deleted => '-',
                LineKind::Context => ' ',
            };
            wanted.contains(&format!("{sign}{}", l.content).as_str())
        })
        .map(|(i, l)| SelectedLine {
            index: i as u32,
            content: l.content.clone(),
        })
        .collect();
    assert_eq!(lines.len(), wanted.len(), "lines not found in {data:?}");
    LineSelection {
        hunk: HunkRef::of(hunk as u32, data),
        lines,
    }
}

fn stage(repo: &TestRepo, path: &str, hunk: usize, wanted: &[&str]) {
    let selection = select(repo, path, false, hunk, wanted);
    repo.with(|ctx| StagingService::new(ctx).stage_lines(path, &selection))
        .unwrap();
}

fn unstage(repo: &TestRepo, path: &str, wanted: &[&str]) {
    let selection = select(repo, path, true, 0, wanted);
    repo.with(|ctx| StagingService::new(ctx).unstage_lines(path, &selection))
        .unwrap();
}

fn discard(repo: &TestRepo, path: &str, wanted: &[&str]) -> Result<()> {
    let selection = select(repo, path, false, 0, wanted);
    repo.with(|ctx| StagingService::new(ctx).discard_lines(path, &selection))
}

/// The staged content, byte for byte.
fn index(repo: &TestRepo, path: &str) -> String {
    let out = std::process::Command::new("git")
        .current_dir(repo.path())
        .args(["cat-file", "blob", &format!(":{path}")])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

fn edited(before: &str, after: &str) -> TestRepo {
    let repo = TestRepo::with_commit();
    repo.write("f.txt", before);
    repo.commit_all("Add f");
    repo.write("f.txt", after);
    repo
}

#[test]
fn stages_only_the_chosen_lines() {
    let repo = edited("a\nb\nc\n", "a\nB\nc\nd\n");
    stage(&repo, "f.txt", 0, &["+d"]);
    assert_eq!(index(&repo, "f.txt"), "a\nb\nc\nd\n");
    // Half of a modification: the old line stays next to the new one.
    stage(&repo, "f.txt", 0, &["+B"]);
    assert_eq!(index(&repo, "f.txt"), "a\nb\nB\nc\nd\n");
    stage(&repo, "f.txt", 0, &["-b"]);
    assert_eq!(index(&repo, "f.txt"), repo.read("f.txt"));
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  f.txt");
}

#[test]
fn acts_on_the_right_hunk() {
    let after = lines(30)
        .replace("line 2\n", "")
        .replace("line 28\n", "line 28\nextra\nmore\n");
    let repo = edited(&lines(30), &after);
    stage(&repo, "f.txt", 1, &["+more"]);
    assert_eq!(
        index(&repo, "f.txt"),
        lines(30).replace("line 28\n", "line 28\nmore\n")
    );
}

#[test]
fn unstages_only_the_chosen_lines() {
    let repo = edited("a\nb\nc\n", "a\nB\nc\nd\n");
    repo.git(&["add", "f.txt"]);
    unstage(&repo, "f.txt", &["+d"]);
    assert_eq!(index(&repo, "f.txt"), "a\nB\nc\n");
    unstage(&repo, "f.txt", &["-b", "+B"]);
    assert_eq!(index(&repo, "f.txt"), "a\nb\nc\n");
    assert_eq!(repo.read("f.txt"), "a\nB\nc\nd\n");
}

#[test]
fn discards_only_the_chosen_lines() {
    let repo = edited("a\nb\nc\n", "a\nB\nc\nd\n");
    discard(&repo, "f.txt", &["-b", "+B"]).unwrap();
    assert_eq!(repo.read("f.txt"), "a\nb\nc\nd\n");
    assert_eq!(index(&repo, "f.txt"), "a\nb\nc\n");
}

#[test]
fn copes_with_files_without_a_final_newline() {
    let repo = edited("a\nb", "a\nb\nc");
    stage(&repo, "f.txt", 0, &["+c"]);
    assert_eq!(index(&repo, "f.txt"), "a\nb\nc");

    let repo = edited("a\nb", "a\nx\ny\n");
    stage(&repo, "f.txt", 0, &["+y"]);
    assert_eq!(index(&repo, "f.txt"), "a\nb\ny\n");
}

#[test]
fn keeps_windows_line_endings() {
    // Stored as they are…
    let repo = edited("a\r\nb\r\n", "a\r\nB\r\nc\r\n");
    stage(&repo, "f.txt", 0, &["+c"]);
    assert_eq!(index(&repo, "f.txt"), "a\r\nb\r\nc\r\n");

    // …and converted by git (core.autocrlf, the default on Windows).
    let repo = TestRepo::with_commit();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write("f.txt", "a\r\nb\r\n");
    repo.commit_all("Add f");
    repo.write("f.txt", "a\r\nB\r\nc\r\n");
    stage(&repo, "f.txt", 0, &["+c"]);
    assert_eq!(index(&repo, "f.txt"), "a\nb\nc\n");
    discard(&repo, "f.txt", &["-b", "+B"]).unwrap();
    assert_eq!(repo.read("f.txt"), "a\r\nb\r\nc\r\n");
}

#[test]
fn new_files_can_be_staged_in_part() {
    let repo = TestRepo::with_commit();
    repo.write("new.txt", "one\ntwo\n");
    stage(&repo, "new.txt", 0, &["+two"]);
    assert_eq!(index(&repo, "new.txt"), "two\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "AM new.txt");
    unstage(&repo, "new.txt", &["+two"]);
    assert_eq!(repo.git(&["status", "--porcelain"]), "?? new.txt");
    discard(&repo, "new.txt", &["+one"]).unwrap();
    assert_eq!(repo.read("new.txt"), "two\n");
}

#[test]
fn remaining_changes_of_the_same_size_stay_visible() {
    // Swapping equal-length lines leaves the index entry with the same size
    // as the file, so only its times could tell them apart.
    let repo = edited("a\nb\n", "x\ny\n");
    repo.git(&["add", "f.txt"]);
    unstage(&repo, "f.txt", &["-a", "+x"]);
    assert_eq!(index(&repo, "f.txt").len(), repo.read("f.txt").len());
    assert_eq!(repo.git(&["status", "--porcelain"]), "MM f.txt");
}

#[test]
fn a_stale_selection_is_rejected() {
    let repo = edited("a\nb\nc\n", "a\nB\nc\n");
    let selection = select(&repo, "f.txt", false, 0, &["+B"]);
    // Same shape, other content.
    repo.write("f.txt", "a\nX\nc\n");
    for discard in [false, true] {
        let err = repo
            .with(|ctx| {
                let service = StagingService::new(ctx);
                if discard {
                    service.discard_lines("f.txt", &selection)
                } else {
                    service.stage_lines("f.txt", &selection)
                }
            })
            .unwrap_err();
        assert_eq!(err.code(), ErrorCode::StaleDiff);
    }
    assert_eq!(repo.read("f.txt"), "a\nX\nc\n");
    assert_eq!(index(&repo, "f.txt"), "a\nb\nc\n");
}

#[test]
fn ignored_files_disappear_from_the_status() {
    let repo = TestRepo::with_commit();
    repo.write(".gitignore", "target/");
    repo.write("logs/a [1].log", "x\n");
    repo.write("logs/b.log", "x\n");
    repo.write("other/c.log", "x\n");
    let ignore = |path: &str, scope| {
        repo.with(|ctx| StagingService::new(ctx).ignore(path, scope))
            .unwrap()
    };
    let untracked = || {
        let status = repo.with(|ctx| StagingService::new(ctx).status()).unwrap();
        status
            .unstaged
            .into_iter()
            .map(|f| f.path)
            .collect::<Vec<_>>()
    };
    ignore("logs/a [1].log", IgnoreScope::File);
    assert_eq!(untracked(), [".gitignore", "logs/b.log", "other/c.log"]);
    ignore("logs/b.log", IgnoreScope::Folder);
    assert_eq!(untracked(), [".gitignore", "other/c.log"]);
    ignore("other/c.log", IgnoreScope::Extension);
    assert_eq!(untracked(), [".gitignore"]);
    assert_eq!(
        repo.read(".gitignore"),
        "target/\n/logs/a \\[1\\].log\n/logs/\n*.log\n"
    );
}
