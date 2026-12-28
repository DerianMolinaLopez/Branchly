use super::{Context, validate_path, validate_paths};
use std::io::Write;
use std::path::Path;

use crate::domain::{FileDiff, HunkRef, IgnoreScope, LineSelection, WorkingTreeStatus};
use crate::error::{Error, Result};
use crate::git::HunkAction;

pub struct StagingService<'a>(Context<'a>);

impl<'a> StagingService<'a> {
    pub fn new(ctx: Context<'a>) -> Self {
        Self(ctx)
    }

    pub fn status(&self) -> Result<WorkingTreeStatus> {
        self.0.repo.status()
    }

    pub fn diff(&self, path: &str, staged: bool) -> Result<FileDiff> {
        validate_path(path)?;
        self.0.repo.working_file_diff(path, staged)
    }

    pub fn stage(&self, paths: &[String]) -> Result<()> {
        validate_paths(paths)?;
        let _guard = self.0.session.write_guard();
        self.0.repo.stage_paths(paths)
    }

    pub fn unstage(&self, paths: &[String]) -> Result<()> {
        validate_paths(paths)?;
        let _guard = self.0.session.write_guard();
        self.0.repo.unstage_paths(paths)
    }

    /// Stages every unstaged change. Conflicted files are left alone: they
    /// must be resolved explicitly.
    pub fn stage_all(&self) -> Result<()> {
        let _guard = self.0.session.write_guard();
        let status = self.0.repo.status()?;
        let paths: Vec<String> = status.unstaged.into_iter().map(|f| f.path).collect();
        if paths.is_empty() {
            return Ok(());
        }
        self.0.repo.stage_paths(&paths)
    }

    pub fn unstage_all(&self) -> Result<()> {
        let _guard = self.0.session.write_guard();
        let status = self.0.repo.status()?;
        let mut paths: Vec<String> = Vec::new();
        for file in status.staged {
            paths.extend(file.old_path);
            paths.push(file.path);
        }
        if paths.is_empty() {
            return Ok(());
        }
        self.0.repo.unstage_paths(&paths)
    }

    /// Reverts unstaged changes to the given files; untracked files are deleted.
    pub fn discard(&self, paths: &[String]) -> Result<()> {
        validate_paths(paths)?;
        let _guard = self.0.session.write_guard();
        self.0.repo.discard_paths(paths)
    }

    pub fn discard_all(&self) -> Result<()> {
        let _guard = self.0.session.write_guard();
        let status = self.0.repo.status()?;
        let paths: Vec<String> = status.unstaged.into_iter().map(|f| f.path).collect();
        if paths.is_empty() {
            return Ok(());
        }
        self.0.repo.discard_paths(&paths)
    }

    pub fn stage_hunk(&self, path: &str, hunk: HunkRef) -> Result<()> {
        self.hunk(path, hunk, HunkAction::Stage)
    }

    pub fn unstage_hunk(&self, path: &str, hunk: HunkRef) -> Result<()> {
        self.hunk(path, hunk, HunkAction::Unstage)
    }

    pub fn discard_hunk(&self, path: &str, hunk: HunkRef) -> Result<()> {
        self.hunk(path, hunk, HunkAction::Discard)
    }

    pub fn stage_lines(&self, path: &str, selection: &LineSelection) -> Result<()> {
        self.lines(path, selection, HunkAction::Stage)
    }

    pub fn unstage_lines(&self, path: &str, selection: &LineSelection) -> Result<()> {
        self.lines(path, selection, HunkAction::Unstage)
    }

    pub fn discard_lines(&self, path: &str, selection: &LineSelection) -> Result<()> {
        self.lines(path, selection, HunkAction::Discard)
    }

    /// Adds a rule for an untracked file to the `.gitignore` at the root and
    /// returns the rule.
    pub fn ignore(&self, path: &str, scope: IgnoreScope) -> Result<String> {
        validate_path(path)?;
        let rule = ignore_rule(path, scope)?;
        let _guard = self.0.session.write_guard();
        let file = self.0.repo.workdir().join(".gitignore");
        let current = match std::fs::read(&file) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err.into()),
        };
        let eol = if current.windows(2).any(|w| w == b"\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut addition = String::new();
        if !current.is_empty() && !current.ends_with(b"\n") {
            addition.push_str(eol);
        }
        addition.push_str(&rule);
        addition.push_str(eol);
        // Appending never puts the existing rules at risk.
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)?
            .write_all(addition.as_bytes())?;
        Ok(rule)
    }

    fn lines(&self, path: &str, selection: &LineSelection, action: HunkAction) -> Result<()> {
        validate_path(path)?;
        let _guard = self.0.session.write_guard();
        self.0.repo.apply_lines(path, selection, action)
    }

    fn hunk(&self, path: &str, hunk: HunkRef, action: HunkAction) -> Result<()> {
        validate_path(path)?;
        let _guard = self.0.session.write_guard();
        self.0.repo.apply_hunk(path, hunk, action)
    }
}

fn ignore_rule(path: &str, scope: IgnoreScope) -> Result<String> {
    Ok(match scope {
        IgnoreScope::File => format!("/{}", escape_pattern(path)),
        IgnoreScope::Folder => {
            let (folder, _) = path
                .rsplit_once('/')
                .ok_or_else(|| Error::invalid("El archivo está en la raíz del repositorio"))?;
            format!("/{}/", escape_pattern(folder))
        }
        IgnoreScope::Extension => {
            let extension = Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .ok_or_else(|| Error::invalid("El archivo no tiene extensión"))?;
            format!("*.{}", escape_pattern(extension))
        }
    })
}

/// Makes gitignore take `text` literally. Every rule starts with `/` or `*`,
/// so a leading `#` or `!` needs no escaping.
fn escape_pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '?' | '[' | ']') {
            out.push('\\');
        }
        out.push(c);
    }
    // Git drops unescaped spaces at the end of a rule.
    let kept = out.trim_end_matches(' ').len();
    let spaces = out.len() - kept;
    out.truncate(kept);
    out.push_str(&"\\ ".repeat(spaces));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignore_rules_are_literal() {
        let rule = |path, scope| ignore_rule(path, scope).unwrap();
        assert_eq!(rule("a/b[1].log", IgnoreScope::File), "/a/b\\[1\\].log");
        assert_eq!(rule("a/b/c.log", IgnoreScope::Folder), "/a/b/");
        assert_eq!(rule("a/b.tar.gz", IgnoreScope::Extension), "*.gz");
        assert_eq!(rule("end ", IgnoreScope::File), "/end\\ ");
        assert!(ignore_rule("root.txt", IgnoreScope::Folder).is_err());
        assert!(ignore_rule(".env", IgnoreScope::Extension).is_err());
    }
}
