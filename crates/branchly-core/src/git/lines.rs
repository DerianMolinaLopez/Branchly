//! Staging, unstaging and discarding single lines.
//!
//! Instead of building a partial patch, the new content of the file is
//! assembled directly: one side of the diff is taken as the base and only the
//! selected lines change. Works on bytes, so encodings and line endings are
//! preserved.

use git2::{DiffLineType, Patch};

use crate::domain::LineKind;
use crate::error::{Error, Result};

struct RawLine {
    kind: LineKind,
    /// Includes the line terminator, if the line has one.
    content: Vec<u8>,
}

/// A hunk with the exact bytes of its lines, in the same order (and with the
/// same positions) as [`Hunk::lines`](crate::domain::Hunk::lines).
pub struct RawHunk {
    old: Side,
    new: Side,
    lines: Vec<RawLine>,
}

#[derive(Clone, Copy)]
struct Side {
    start: usize,
    count: usize,
}

impl Side {
    /// Number of lines before the hunk. An empty side points at the line
    /// *before* the hunk, a non-empty one at its first line.
    fn offset(self) -> usize {
        if self.count == 0 {
            self.start
        } else {
            self.start - 1
        }
    }
}

impl RawHunk {
    pub fn read(patch: &Patch<'_>, index: usize) -> Result<Self> {
        if index >= patch.num_hunks() {
            return Err(Error::StaleDiff);
        }
        let (hunk, count) = patch.hunk(index)?;
        let mut lines = Vec::with_capacity(count);
        for i in 0..count {
            let line = patch.line_in_hunk(index, i)?;
            let kind = match line.origin_value() {
                DiffLineType::Addition => LineKind::Added,
                DiffLineType::Deletion => LineKind::Deleted,
                DiffLineType::Context => LineKind::Context,
                _ => continue,
            };
            lines.push(RawLine {
                kind,
                content: line.content().to_vec(),
            });
        }
        Ok(Self {
            old: Side {
                start: hunk.old_start() as usize,
                count: hunk.old_lines() as usize,
            },
            new: Side {
                start: hunk.new_start() as usize,
                count: hunk.new_lines() as usize,
            },
            lines,
        })
    }

    /// `old` (the old side of the diff) with the selected changes applied.
    pub fn bring_in(&self, old: &[u8], selected: &[bool]) -> Result<Vec<u8>> {
        self.splice(old, self.old, LineKind::Deleted, selected)
    }

    /// `new` (the new side of the diff) with the selected changes reverted.
    pub fn take_out(&self, new: &[u8], selected: &[bool]) -> Result<Vec<u8>> {
        self.splice(new, self.new, LineKind::Added, selected)
    }

    /// Rewrites the hunk inside `base`. `present` is the kind of changed line
    /// that `base` contains: selecting one removes it, while selecting one of
    /// the other kind inserts it.
    fn splice(
        &self,
        base: &[u8],
        side: Side,
        present: LineKind,
        selected: &[bool],
    ) -> Result<Vec<u8>> {
        let base: Vec<&[u8]> = base.split_inclusive(|b| *b == b'\n').collect();
        let offset = side.offset();
        let end = offset + side.count;
        if end > base.len() || selected.len() > self.lines.len() {
            return Err(Error::StaleDiff);
        }
        // The diff is normalised; the file on disk may use CRLF.
        let crlf = base.iter().any(|l| l.ends_with(b"\r\n"))
            && !self.lines.iter().any(|l| l.content.ends_with(b"\r\n"));

        let mut out: Vec<Vec<u8>> = base[..offset].iter().map(|l| l.to_vec()).collect();
        let mut position = offset;
        for (i, line) in self.lines.iter().enumerate() {
            let selected = selected.get(i).copied().unwrap_or(false);
            if line.kind == LineKind::Context || line.kind == present {
                let current = base.get(position).ok_or(Error::StaleDiff)?;
                if text(current) != text(&line.content) {
                    return Err(Error::StaleDiff);
                }
                position += 1;
                if !selected {
                    out.push(current.to_vec());
                }
            } else if selected {
                let mut content = line.content.clone();
                if crlf && content.ends_with(b"\n") {
                    content.truncate(content.len() - 1);
                    content.extend_from_slice(b"\r\n");
                }
                out.push(content);
            }
        }
        if position != end {
            return Err(Error::StaleDiff);
        }
        out.extend(base[end..].iter().map(|l| l.to_vec()));

        // Only the last line of a file may lack a terminator.
        let last = out.len().saturating_sub(1);
        for line in &mut out[..last] {
            if !line.ends_with(b"\n") {
                line.extend_from_slice(if crlf { b"\r\n" } else { b"\n" });
            }
        }
        Ok(out.concat())
    }
}

/// A line without its terminator.
fn text(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}
