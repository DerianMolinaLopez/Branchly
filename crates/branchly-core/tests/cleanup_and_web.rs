//! Clean-up of branches, pruning, web pages and authors.
mod common;

use branchly_core::ErrorCode;
use branchly_core::domain::{BranchDeletion, StaleReason, WebPage};
use branchly_core::git::{CancelToken, Operation};
use branchly_core::services::{BranchService, GraphService, RemoteService, UndoService};
use common::{TestRepo, git};
use tempfile::TempDir;

/// A clone whose `origin` is a local bare repository.
fn clone() -> (TempDir, TestRepo) {
    let seed = TestRepo::with_commit();
    let bare = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let bare_path = bare.path().to_str().unwrap();
    git(
        seed.path(),
        &["clone", "-q", "--bare", ".", &format!("{bare_path}/o.git")],
    );
    git(
        work.path(),
        &["clone", "-q", &format!("{bare_path}/o.git"), "."],
    );
    (bare, TestRepo::open(work))
}

fn branch_with_commit(repo: &TestRepo, name: &str) {
    repo.git(&["checkout", "-q", "-b", name, "main"]);
    repo.write(&format!("{name}.txt"), "x\n");
    repo.commit_all(name);
    repo.git(&["checkout", "-q", "main"]);
}

fn stale(repo: &TestRepo) -> Vec<(String, StaleReason)> {
    repo.with(|ctx| BranchService::new(ctx).stale())
        .unwrap()
        .into_iter()
        .map(|b| (b.name, b.reason))
        .collect()
}

#[test]
fn finds_merged_and_abandoned_branches_after_a_fetch() {
    let (bare, repo) = clone();
    for name in ["done", "squashed", "active"] {
        branch_with_commit(&repo, name);
    }
    repo.git(&["push", "-q", "-u", "origin", "squashed"]);
    repo.git(&["merge", "-q", "--no-edit", "done"]);
    repo.git(&["branch", "develop"]);
    git(
        &bare.path().join("o.git"),
        &["update-ref", "-d", "refs/heads/squashed"],
    );
    assert_eq!(stale(&repo), [("done".to_owned(), StaleReason::Merged)]);

    repo.with(|ctx| {
        RemoteService::new(ctx).fetch(&mut Operation::new(CancelToken::new(), &mut |_| {}))
    })
    .unwrap();
    assert_eq!(
        stale(&repo),
        [
            ("done".to_owned(), StaleReason::Merged),
            ("squashed".to_owned(), StaleReason::UpstreamGone)
        ]
    );
}

#[test]
fn an_explicit_prune_setting_is_respected() {
    let (bare, repo) = clone();
    repo.git(&["config", "fetch.prune", "false"]);
    repo.git(&["push", "-q", "origin", "main:gone"]);
    git(
        &bare.path().join("o.git"),
        &["update-ref", "-d", "refs/heads/gone"],
    );
    repo.with(|ctx| {
        RemoteService::new(ctx).fetch(&mut Operation::new(CancelToken::new(), &mut |_| {}))
    })
    .unwrap();
    assert!(repo.git(&["branch", "-r"]).contains("origin/gone"));
}

#[test]
fn deletes_several_branches_and_restores_them_together() {
    let repo = TestRepo::with_commit();
    for name in ["one", "two", "moved"] {
        branch_with_commit(&repo, name);
    }
    let deletion = |name: &str| BranchDeletion {
        name: name.to_owned(),
        expected: repo.git(&["rev-parse", name]),
    };
    let mut request = vec![
        deletion("one"),
        deletion("moved"),
        deletion("main"),
        deletion("two"),
    ];
    repo.git(&["branch", "-f", "moved", "main"]);
    // Its expectation is now out of date.
    request[1].expected = request[0].expected.clone();

    let result = repo
        .with(|ctx| BranchService::new(ctx).delete_many(&request))
        .unwrap();
    assert_eq!(result.value.deleted, ["one", "two"]);
    let failed: Vec<_> = result.value.failed.iter().map(|f| &f.name).collect();
    assert_eq!(failed, ["moved", "main"]);

    repo.with(|ctx| UndoService::new(ctx).undo(result.undo.unwrap().id))
        .unwrap();
    assert_eq!(
        repo.git(&["rev-parse", "one", "two"]),
        format!("{}\n{}", request[0].expected, request[3].expected)
    );
}

#[test]
fn web_pages_need_a_known_site_and_a_published_target() {
    let (_bare, repo) = clone();
    let url = |page: WebPage| repo.with(|ctx| RemoteService::new(ctx).web_url(&page));
    let commit = WebPage::Commit { sha: repo.head() };
    assert_eq!(
        url(commit.clone()).unwrap_err().code(),
        ErrorCode::InvalidInput
    );

    repo.git(&["remote", "set-url", "origin", "git@github.com:ana/app.git"]);
    assert_eq!(
        url(commit).unwrap(),
        format!("https://github.com/ana/app/commit/{}", repo.head())
    );
    for name in ["main", "origin/main"] {
        assert_eq!(
            url(WebPage::Branch { name: name.into() }).unwrap(),
            "https://github.com/ana/app/tree/main"
        );
    }

    branch_with_commit(&repo, "local");
    let local = repo.git(&["rev-parse", "local"]);
    for page in [
        WebPage::Commit { sha: local },
        WebPage::NewPullRequest {
            branch: "local".into(),
        },
    ] {
        assert!(url(page).unwrap_err().to_string().contains("haz push"));
    }
}

#[test]
fn authors_are_sorted_by_activity() {
    let repo = TestRepo::with_commit();
    repo.write("a", "1");
    repo.git(&["add", "a"]);
    repo.git(&["commit", "-q", "-m", "x", "--author", "Ana <ana@x.y>"]);
    repo.write("b", "1");
    repo.commit_all("mine");
    let authors = repo.with(|ctx| GraphService::new(ctx).authors()).unwrap();
    let emails: Vec<_> = authors.iter().map(|a| a.email.as_str()).collect();
    assert_eq!(emails, ["test@example.com", "ana@x.y"]);
}
