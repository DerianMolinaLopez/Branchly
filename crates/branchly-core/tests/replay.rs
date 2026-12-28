//! Cherry-pick, revert, rebase and squash merges.
mod common;

use branchly_core::ErrorCode;
use branchly_core::domain::{
    ConflictSide, MergeOptions, MergeOutcome, Mutation, ReplayOutcome, RepoState,
};
use branchly_core::services::{BranchService, CommitService, ConflictService, UndoService};
use common::TestRepo;

/// `feature` has two commits on top of the first one; `main` has its own.
fn diverged() -> TestRepo {
    let repo = TestRepo::with_commit();
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("a.txt", "a\n");
    repo.commit_all("Add a");
    repo.write("b.txt", "b\n");
    repo.commit_all("Add b");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("main.txt", "m\n");
    repo.commit_all("Main work");
    repo
}

/// Both branches edit README.md; `feature` does it in two commits.
fn conflicting() -> TestRepo {
    let repo = TestRepo::with_commit();
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("README.md", "# One\n");
    repo.commit_all("One");
    repo.write("README.md", "# Two\n");
    repo.commit_all("Two");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("README.md", "# Main\n");
    repo.commit_all("Main edit");
    repo
}

fn cherry_pick(repo: &TestRepo, rev: &str) -> branchly_core::Result<Mutation<ReplayOutcome>> {
    let sha = repo.git(&["rev-parse", rev]);
    repo.with(|ctx| CommitService::new(ctx).cherry_pick(&sha))
}

fn revert(repo: &TestRepo, rev: &str) -> branchly_core::Result<Mutation<ReplayOutcome>> {
    let sha = repo.git(&["rev-parse", rev]);
    repo.with(|ctx| CommitService::new(ctx).revert(&sha))
}

fn rebase(repo: &TestRepo, onto: &str) -> branchly_core::Result<Mutation<ReplayOutcome>> {
    repo.with(|ctx| BranchService::new(ctx).rebase(onto))
}

fn squash(repo: &TestRepo, source: &str) -> branchly_core::Result<Mutation<MergeOutcome>> {
    let options = MergeOptions {
        squash: Some("All of feature".into()),
        ..Default::default()
    };
    repo.with(|ctx| BranchService::new(ctx).merge(source, options))
}

fn undo(repo: &TestRepo, id: u32) {
    repo.with(|ctx| UndoService::new(ctx).undo(id)).unwrap();
}

fn state(repo: &TestRepo) -> RepoState {
    use branchly_core::git::GitRepository;
    repo.repo().state().unwrap()
}

#[test]
fn cherry_pick_copies_one_commit_and_can_be_undone() {
    let repo = diverged();
    let before = repo.head();
    let picked = cherry_pick(&repo, "feature").unwrap();
    assert_eq!(picked.value, ReplayOutcome::Done { head: repo.head() });
    assert!(repo.file("b.txt").exists());
    assert!(!repo.file("a.txt").exists());
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Add b");
    undo(&repo, picked.undo.unwrap().id);
    assert_eq!(repo.head(), before);
    assert!(!repo.file("b.txt").exists());
}

#[test]
fn replaying_what_is_already_there_changes_nothing() {
    let repo = diverged();
    cherry_pick(&repo, "feature").unwrap();
    let before = repo.head();
    let again = cherry_pick(&repo, "feature").unwrap();
    assert_eq!(again.value, ReplayOutcome::UpToDate);
    assert!(again.undo.is_none());

    revert(&repo, "HEAD").unwrap();
    let reverted = repo.head();
    assert_eq!(
        revert(&repo, &before).unwrap().value,
        ReplayOutcome::UpToDate
    );
    assert_eq!(repo.head(), reverted);
    assert_eq!(state(&repo), RepoState::Clean);
}

#[test]
fn revert_undoes_an_older_commit_and_a_merge() {
    let repo = diverged();
    let tip = repo.head();
    let reverted = revert(&repo, "HEAD").unwrap();
    assert!(!repo.file("main.txt").exists());
    undo(&repo, reverted.undo.unwrap().id);
    assert_eq!(repo.head(), tip);

    repo.git(&["merge", "-q", "--no-edit", "feature"]);
    revert(&repo, "HEAD").unwrap();
    assert!(repo.file("main.txt").exists());
    assert!(!repo.file("a.txt").exists());
}

#[test]
fn a_conflicting_cherry_pick_can_be_aborted_or_finished() {
    let repo = conflicting();
    let before = repo.head();
    let ReplayOutcome::Conflicts { files } = cherry_pick(&repo, "feature").unwrap().value else {
        panic!("expected conflicts");
    };
    assert_eq!(files[0].path, "README.md");
    assert_eq!(state(&repo), RepoState::CherryPicking);
    // Nothing else can start meanwhile.
    assert_eq!(
        revert(&repo, "HEAD").unwrap_err().code(),
        ErrorCode::InvalidInput
    );
    repo.with(|ctx| ConflictService::new(ctx).abort()).unwrap();
    assert_eq!((repo.head(), state(&repo)), (before, RepoState::Clean));

    cherry_pick(&repo, "feature").unwrap();
    repo.with(|ctx| ConflictService::new(ctx).resolve("README.md", ConflictSide::Theirs))
        .unwrap();
    let left = repo
        .with(|ctx| ConflictService::new(ctx).continue_operation())
        .unwrap();
    assert!(left.is_empty());
    assert_eq!(repo.read("README.md"), "# Two\n");
    assert_eq!(state(&repo), RepoState::Clean);
}

#[test]
fn keeping_the_current_version_everywhere_still_finishes() {
    for run in [cherry_pick, revert] {
        let repo = conflicting();
        let before = repo.head();
        // Reverting "One" conflicts on `main`, which never had it.
        run(&repo, "feature~1").unwrap();
        repo.with(|ctx| ConflictService::new(ctx).resolve("README.md", ConflictSide::Ours))
            .unwrap();
        repo.with(|ctx| ConflictService::new(ctx).continue_operation())
            .unwrap();
        assert_eq!((repo.head(), state(&repo)), (before, RepoState::Clean));
    }
}

#[test]
fn local_changes_are_never_overwritten() {
    let repo = conflicting();
    repo.write("README.md", "# Local\n");
    let before = repo.head();
    for result in [cherry_pick(&repo, "feature"), revert(&repo, "HEAD")] {
        assert_eq!(result.unwrap_err().code(), ErrorCode::WouldOverwriteChanges);
    }
    assert_eq!(
        rebase(&repo, "feature").unwrap_err().code(),
        ErrorCode::WouldOverwriteChanges
    );
    assert_eq!(repo.read("README.md"), "# Local\n");
    assert_eq!((repo.head(), state(&repo)), (before, RepoState::Clean));
}

#[test]
fn rebase_moves_the_branch_and_can_be_undone() {
    let repo = diverged();
    let main = repo.head();
    repo.git(&["checkout", "-q", "feature"]);
    let before = repo.head();
    let rebased = rebase(&repo, "main").unwrap();
    assert_eq!(rebased.value, ReplayOutcome::Done { head: repo.head() });
    assert_eq!(repo.git(&["rev-parse", "HEAD~2"]), main);
    assert_eq!(repo.git(&["branch", "--show-current"]), "feature");
    assert_eq!(
        rebase(&repo, "main").unwrap().value,
        ReplayOutcome::UpToDate
    );
    undo(&repo, rebased.undo.unwrap().id);
    assert_eq!(repo.head(), before);
    assert!(!repo.file("main.txt").exists());
}

#[test]
fn a_rebase_reports_every_stop() {
    let repo = conflicting();
    repo.git(&["checkout", "-q", "feature"]);
    let before = repo.head();
    assert!(matches!(
        rebase(&repo, "main").unwrap().value,
        ReplayOutcome::Conflicts { .. }
    ));
    let go_on = |text: &str| {
        repo.write("README.md", text);
        repo.with(|ctx| ConflictService::new(ctx).mark_resolved("README.md"))
            .unwrap();
        repo.with(|ctx| ConflictService::new(ctx).continue_operation())
            .unwrap()
    };
    // The second commit conflicts with the resolution of the first one.
    assert_eq!(go_on("# Main and one\n").len(), 1);
    assert_eq!(state(&repo), RepoState::Rebasing);
    assert!(go_on("# Main and two\n").is_empty());
    assert_eq!(state(&repo), RepoState::Clean);
    assert_eq!(repo.git(&["rev-list", "--count", "main..HEAD"]), "2");

    repo.git(&["reset", "-q", "--hard", &before]);
    rebase(&repo, "main").unwrap();
    repo.with(|ctx| ConflictService::new(ctx).abort()).unwrap();
    assert_eq!((repo.head(), state(&repo)), (before, RepoState::Clean));
}

#[test]
fn rebase_drops_commits_resolved_to_the_base() {
    let repo = conflicting();
    let main = repo.head();
    repo.git(&["checkout", "-q", "-b", "single", "feature~1"]);
    rebase(&repo, "main").unwrap();
    repo.with(|ctx| ConflictService::new(ctx).resolve("README.md", ConflictSide::Ours))
        .unwrap();
    repo.with(|ctx| ConflictService::new(ctx).continue_operation())
        .unwrap();
    assert_eq!((repo.head(), state(&repo)), (main, RepoState::Clean));
}

#[test]
fn squash_creates_one_regular_commit() {
    let repo = diverged();
    let before = repo.head();
    repo.write("notes.txt", "untracked\n");
    let merged = squash(&repo, "feature").unwrap();
    let MergeOutcome::Merged { commit } = merged.value else {
        panic!("expected a commit");
    };
    assert_eq!(commit.parents, std::slice::from_ref(&before));
    assert_eq!(commit.summary, "All of feature");
    assert!(repo.file("a.txt").exists() && repo.file("b.txt").exists());
    assert_eq!(
        squash(&repo, "feature").unwrap().value,
        MergeOutcome::UpToDate
    );
    std::fs::remove_file(repo.file("notes.txt")).unwrap();
    undo(&repo, merged.undo.unwrap().id);
    assert_eq!(repo.head(), before);
}

#[test]
fn a_failed_squash_leaves_no_trace() {
    let repo = conflicting();
    repo.write("other.txt", "committed\n");
    repo.commit_all("Other");
    repo.write("other.txt", "local edit\n");
    let before = repo.head();
    let error = squash(&repo, "feature").unwrap_err();
    assert!(error.to_string().contains("README.md"));
    assert_eq!(repo.head(), before);
    assert_eq!(repo.read("README.md"), "# Main\n");
    assert_eq!(repo.read("other.txt"), "local edit\n");
    assert!(!repo.file(".git/SQUASH_MSG").exists());
    assert_eq!(repo.git(&["status", "--porcelain"]), "M other.txt");

    // Staged work would end up inside the squash commit.
    repo.git(&["add", "other.txt"]);
    assert_eq!(
        squash(&repo, "feature").unwrap_err().code(),
        ErrorCode::WouldOverwriteChanges
    );
}

#[cfg(unix)]
#[test]
fn a_squash_rejected_by_a_hook_is_rolled_back() {
    use std::os::unix::fs::PermissionsExt;
    let repo = diverged();
    let hook = repo.file(".git/no-hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\necho nope >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let before = repo.head();
    assert!(squash(&repo, "feature").is_err());
    assert_eq!(repo.head(), before);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn rebasing_onto_a_branch_already_contained_keeps_the_merges() {
    let repo = diverged();
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "feature"]);
    let before = repo.head();
    assert_eq!(
        rebase(&repo, "feature").unwrap().value,
        ReplayOutcome::UpToDate
    );
    assert_eq!(repo.head(), before);
}
