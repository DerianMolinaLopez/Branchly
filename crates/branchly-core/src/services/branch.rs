use super::{
    CheckoutTarget, Context, UndoAction, expect_no_operation, validate_branch_name, validate_sha,
};
use crate::domain::{
    Branch, BranchDeletion, CleanupFailure, CleanupOutcome, MergeOptions, MergeOutcome, Mutation,
    ReplayOutcome, StaleBranch, StaleReason, short_sha,
};
use crate::error::{Error, Result};

/// Long-lived branches, never offered for clean-up even when merged.
const PERMANENT_BRANCHES: [&str; 9] = [
    "main",
    "master",
    "trunk",
    "dev",
    "develop",
    "development",
    "staging",
    "release",
    "production",
];

pub struct BranchService<'a>(Context<'a>);

impl<'a> BranchService<'a> {
    pub fn new(ctx: Context<'a>) -> Self {
        Self(ctx)
    }

    pub fn list(&self) -> Result<Vec<Branch>> {
        self.0.repo.branches()
    }

    /// Creates `name` at `start` (default: HEAD), optionally checking it out.
    pub fn create(
        &self,
        name: &str,
        start: Option<&str>,
        checkout: bool,
    ) -> Result<Mutation<Branch>> {
        validate_branch_name(name)?;
        let repo = self.0.repo;
        let _guard = self.0.session.write_guard();
        let target = match start {
            Some(start) => {
                validate_sha(start)?;
                repo.resolve_commit(start)?
            }
            None => repo
                .head()?
                .target
                .ok_or_else(|| Error::invalid("Haz el primer commit antes de crear ramas"))?,
        };
        let previous = self.checkout_target()?;
        repo.create_branch(name, &target)?;
        let full_name = format!("refs/heads/{name}");
        let delete = UndoAction::DeleteRef {
            label: format!("Crear la rama «{name}»"),
            full_name,
            expected: target.clone(),
        };
        let undo = if checkout {
            if let Err(err) = repo.checkout_branch(name) {
                let _ = repo.delete_branch(name);
                return Err(err);
            }
            UndoAction::Sequence {
                label: format!("Crear y cambiar a «{name}»"),
                steps: vec![
                    UndoAction::Checkout {
                        label: String::new(),
                        target: previous,
                        expected_head: Some(target.clone()),
                    },
                    delete,
                ],
            }
        } else {
            delete
        };
        let branch = self.find_local(name)?;
        Ok(Mutation {
            value: branch,
            undo: self.0.session.record_undo(Some(undo)),
        })
    }

    /// Checks out a local branch.
    pub fn checkout(&self, name: &str) -> Result<Mutation<()>> {
        validate_branch_name(name)?;
        let repo = self.0.repo;
        let _guard = self.0.session.write_guard();
        let previous = self.checkout_target()?;
        if previous == CheckoutTarget::Branch(name.to_owned()) {
            return Ok(Mutation {
                value: (),
                undo: None,
            });
        }
        repo.checkout_branch(name)?;
        let undo = UndoAction::Checkout {
            label: format!("Cambiar a «{name}»"),
            target: previous,
            expected_head: repo.head()?.target,
        };
        Ok(Mutation {
            value: (),
            undo: self.0.session.record_undo(Some(undo)),
        })
    }

    /// Checks out a remote-tracking branch, creating (or reusing) the local
    /// branch that tracks it, like `git switch <name>` does.
    pub fn checkout_remote(&self, remote_branch: &str) -> Result<Mutation<()>> {
        let repo = self.0.repo;
        let branch = repo
            .branches()?
            .into_iter()
            .find(|b| b.is_remote && b.name == remote_branch)
            .ok_or_else(|| Error::NotFound(format!("la rama remota «{remote_branch}»")))?;
        let remote = branch.remote.clone().unwrap_or_default();
        let local = remote_branch
            .strip_prefix(&format!("{remote}/"))
            .unwrap_or(remote_branch)
            .to_owned();
        validate_branch_name(&local)?;
        if repo
            .reference_target(&format!("refs/heads/{local}"))?
            .is_some()
        {
            return self.checkout(&local);
        }

        let _guard = self.0.session.write_guard();
        let previous = self.checkout_target()?;
        repo.create_branch(&local, &branch.target)?;
        repo.set_upstream(&local, Some(remote_branch))?;
        if let Err(err) = repo.checkout_branch(&local) {
            let _ = repo.delete_branch(&local);
            return Err(err);
        }
        let undo = UndoAction::Sequence {
            label: format!("Cambiar a «{local}»"),
            steps: vec![
                UndoAction::Checkout {
                    label: String::new(),
                    target: previous,
                    expected_head: Some(branch.target.clone()),
                },
                UndoAction::DeleteRef {
                    label: String::new(),
                    full_name: format!("refs/heads/{local}"),
                    expected: branch.target,
                },
            ],
        };
        Ok(Mutation {
            value: (),
            undo: self.0.session.record_undo(Some(undo)),
        })
    }

    /// Detaches HEAD at `sha`.
    pub fn checkout_commit(&self, sha: &str) -> Result<Mutation<()>> {
        validate_sha(sha)?;
        let repo = self.0.repo;
        let _guard = self.0.session.write_guard();
        let previous = self.checkout_target()?;
        let target = repo.resolve_commit(sha)?;
        repo.checkout_detached(&target)?;
        let undo = UndoAction::Checkout {
            label: format!("Checkout de {}", short_sha(&target)),
            target: previous,
            expected_head: Some(target),
        };
        Ok(Mutation {
            value: (),
            undo: self.0.session.record_undo(Some(undo)),
        })
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<Mutation<()>> {
        validate_branch_name(from)?;
        validate_branch_name(to)?;
        if from == to {
            return Ok(Mutation {
                value: (),
                undo: None,
            });
        }
        let _guard = self.0.session.write_guard();
        self.0.repo.rename_branch(from, to)?;
        let undo = UndoAction::RenameBranch {
            label: format!("Renombrar «{from}» a «{to}»"),
            from: to.to_owned(),
            to: from.to_owned(),
        };
        Ok(Mutation {
            value: (),
            undo: self.0.session.record_undo(Some(undo)),
        })
    }

    /// Deletes a local branch. Unless `force` is set, refuses to delete a
    /// branch whose commits are not reachable from HEAD or its upstream.
    pub fn delete(&self, name: &str, force: bool) -> Result<Mutation<()>> {
        validate_branch_name(name)?;
        let repo = self.0.repo;
        let _guard = self.0.session.write_guard();
        let branch = self.find_local(name)?;
        if branch.is_head {
            return Err(Error::UnsafeOperation(format!(
                "No puedes eliminar «{name}» porque es la rama actual"
            )));
        }
        if !force && !self.is_merged(&branch)? {
            return Err(Error::BranchNotMerged(name.to_owned()));
        }
        let target = repo.delete_branch(name)?;
        let undo = UndoAction::CreateRef {
            label: format!("Eliminar la rama «{name}»"),
            full_name: branch.full_name,
            target,
            upstream: branch.upstream,
        };
        Ok(Mutation {
            value: (),
            undo: self.0.session.record_undo(Some(undo)),
        })
    }

    /// Merges branch `source` (short name, local or remote) into HEAD.
    pub fn merge(&self, source: &str, options: MergeOptions) -> Result<Mutation<MergeOutcome>> {
        let repo = self.0.repo;
        let branch = repo
            .branches()?
            .into_iter()
            .find(|b| b.name == source)
            .ok_or_else(|| Error::NotFound(format!("la rama «{source}»")))?;
        if options
            .squash
            .as_deref()
            .is_some_and(|m| m.trim().is_empty())
        {
            return Err(Error::invalid("El mensaje del commit no puede estar vacío"));
        }
        let _guard = self.0.session.write_guard();
        let head = repo.head()?;
        let current = head
            .branch
            .filter(|_| !head.detached)
            .ok_or_else(|| Error::invalid("Cambia a una rama antes de fusionar"))?;
        if branch.is_head {
            return Err(Error::invalid(
                "No se puede fusionar una rama consigo misma",
            ));
        }
        let previous = head
            .target
            .ok_or_else(|| Error::invalid("Haz el primer commit antes de fusionar"))?;

        let outcome = repo.merge(&branch.name, &options)?;
        let undo = match &outcome {
            MergeOutcome::FastForward { head } => Some(head.clone()),
            MergeOutcome::Merged { commit } => Some(commit.id.clone()),
            MergeOutcome::UpToDate | MergeOutcome::Conflicts { .. } => None,
        }
        .map(|new_head| UndoAction::HardReset {
            label: format!("Fusionar «{source}» en «{current}»"),
            expected_head: new_head,
            restore: previous,
        });
        Ok(Mutation {
            value: outcome,
            undo: self.0.session.record_undo(undo),
        })
    }

    /// Replays the commits of the current branch on top of `onto` (short name,
    /// local or remote).
    pub fn rebase(&self, onto: &str) -> Result<Mutation<ReplayOutcome>> {
        let repo = self.0.repo;
        let branch = repo
            .branches()?
            .into_iter()
            .find(|b| b.name == onto)
            .ok_or_else(|| Error::NotFound(format!("la rama «{onto}»")))?;
        if !repo.has_identity() {
            return Err(Error::IdentityMissing);
        }
        let _guard = self.0.session.write_guard();
        expect_no_operation(repo)?;
        let head = repo.head()?;
        let current = head
            .branch
            .filter(|_| !head.detached)
            .ok_or_else(|| Error::invalid("Cambia a una rama antes de hacer rebase"))?;
        if branch.is_head {
            return Err(Error::invalid(
                "No se puede hacer rebase de una rama sobre sí misma",
            ));
        }
        let previous = head
            .target
            .ok_or_else(|| Error::invalid("Haz el primer commit antes de hacer rebase"))?;

        // Git would still rewrite the commits here to flatten any merge.
        let outcome = if repo.is_ancestor(&branch.target, &previous)? {
            ReplayOutcome::UpToDate
        } else {
            repo.rebase(&branch.full_name)?
        };
        let undo = match &outcome {
            ReplayOutcome::Done { head } => Some(UndoAction::HardReset {
                label: format!("Rebase de «{current}» sobre «{onto}»"),
                expected_head: head.clone(),
                restore: previous,
            }),
            ReplayOutcome::UpToDate | ReplayOutcome::Conflicts { .. } => None,
        };
        Ok(Mutation {
            value: outcome,
            undo: self.0.session.record_undo(undo),
        })
    }

    /// Local branches that are probably no longer needed: already merged into
    /// the current or the default branch, or deleted on the server.
    pub fn stale(&self) -> Result<Vec<StaleBranch>> {
        let repo = self.0.repo;
        let branches = repo.branches()?;
        let mut defaults: Vec<String> = Vec::new();
        for remote in repo.remotes()? {
            defaults.extend(repo.remote_default_branch(&remote.name)?);
        }
        let local_name = |remote_branch: &str| {
            remote_branch
                .split_once('/')
                .map(|(_, name)| name.to_owned())
        };
        let mut permanent: Vec<String> = defaults.iter().filter_map(|d| local_name(d)).collect();
        permanent.extend(PERMANENT_BRANCHES.map(str::to_owned));

        // What counts as "already merged".
        let mut bases: Vec<&str> = branches
            .iter()
            .filter(|b| {
                b.is_head
                    || defaults.contains(&b.name)
                    || (!b.is_remote && matches!(b.name.as_str(), "main" | "master"))
            })
            .map(|b| b.target.as_str())
            .collect();
        bases.sort_unstable();
        bases.dedup();

        let mut stale = Vec::new();
        for branch in &branches {
            if branch.is_remote || branch.is_head || permanent.contains(&branch.name) {
                continue;
            }
            let mut merged = false;
            for base in &bases {
                if repo.is_ancestor(&branch.target, base)? {
                    merged = true;
                    break;
                }
            }
            let reason = match (merged, branch.upstream_gone) {
                (true, _) => StaleReason::Merged,
                (false, true) => StaleReason::UpstreamGone,
                (false, false) => continue,
            };
            stale.push(StaleBranch {
                name: branch.name.clone(),
                target: branch.target.clone(),
                reason,
                summary: branch.summary.clone(),
                timestamp: branch.timestamp,
            });
        }
        Ok(stale)
    }

    /// Deletes several local branches at once, undoable as a whole. Each one
    /// must still point at the commit the user saw.
    pub fn delete_many(&self, deletions: &[BranchDeletion]) -> Result<Mutation<CleanupOutcome>> {
        for deletion in deletions {
            validate_branch_name(&deletion.name)?;
        }
        let repo = self.0.repo;
        let _guard = self.0.session.write_guard();
        let branches = repo.branches()?;
        let mut outcome = CleanupOutcome {
            deleted: Vec::new(),
            failed: Vec::new(),
        };
        let mut steps = Vec::new();
        for BranchDeletion { name, expected } in deletions {
            let found = branches.iter().find(|b| !b.is_remote && b.name == *name);
            let result = match found {
                None => Err(Error::NotFound(format!("la rama «{name}»"))),
                Some(b) if b.is_head => Err(Error::UnsafeOperation("Es la rama actual".to_owned())),
                Some(b) if b.target != *expected => Err(Error::UnsafeOperation(
                    "Tiene commits nuevos desde que se mostró la lista".to_owned(),
                )),
                Some(b) => repo
                    .delete_branch(name)
                    .map(|target| UndoAction::CreateRef {
                        label: String::new(),
                        full_name: b.full_name.clone(),
                        target,
                        upstream: b.upstream.clone(),
                    }),
            };
            match result {
                Ok(step) => {
                    steps.push(step);
                    outcome.deleted.push(name.clone());
                }
                Err(err) => outcome.failed.push(CleanupFailure {
                    name: name.clone(),
                    message: err.to_string(),
                }),
            }
        }
        let undo = (!steps.is_empty()).then(|| UndoAction::Sequence {
            label: format!("Eliminar {} rama(s)", steps.len()),
            steps,
        });
        Ok(Mutation {
            value: outcome,
            undo: self.0.session.record_undo(undo),
        })
    }

    fn find_local(&self, name: &str) -> Result<Branch> {
        self.0
            .repo
            .branches()?
            .into_iter()
            .find(|b| !b.is_remote && b.name == name)
            .ok_or_else(|| Error::NotFound(format!("la rama «{name}»")))
    }

    fn is_merged(&self, branch: &Branch) -> Result<bool> {
        let repo = self.0.repo;
        if let Some(head) = repo.head()?.target
            && repo.is_ancestor(&branch.target, &head)?
        {
            return Ok(true);
        }
        if let Some(upstream) = &branch.upstream
            && let Some(up) = repo.reference_target(&format!("refs/remotes/{upstream}"))?
        {
            return repo.is_ancestor(&branch.target, &up);
        }
        Ok(false)
    }

    fn checkout_target(&self) -> Result<CheckoutTarget> {
        let head = self.0.repo.head()?;
        match (head.branch, head.target) {
            (Some(branch), _) if !head.detached => Ok(CheckoutTarget::Branch(branch)),
            (_, Some(sha)) => Ok(CheckoutTarget::Detached(sha)),
            _ => Err(Error::invalid(
                "Haz el primer commit antes de cambiar de rama",
            )),
        }
    }
}
