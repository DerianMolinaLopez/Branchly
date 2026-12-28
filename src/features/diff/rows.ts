import type { DiffLine, FileDiff, LineSelection } from '@/api';

export type UnifiedRow =
  | { type: 'hunk'; hunk: number; header: string }
  /** `index` is the position of the line in its hunk. */
  | { type: 'line'; hunk: number; line: DiffLine; index: number };

/** A line of the side-by-side view with its position in the hunk. */
export interface PlacedLine {
  line: DiffLine;
  index: number;
}

export type SplitRow =
  | { type: 'hunk'; hunk: number; header: string }
  | { type: 'pair'; hunk: number; left: PlacedLine | null; right: PlacedLine | null };

export function unifiedRows(diff: FileDiff): UnifiedRow[] {
  const rows: UnifiedRow[] = [];
  diff.hunks.forEach((hunk, index) => {
    rows.push({ type: 'hunk', hunk: index, header: hunk.header });
    hunk.lines.forEach((line, i) => rows.push({ type: 'line', hunk: index, line, index: i }));
  });
  return rows;
}

/**
 * Side-by-side rows: context lines appear on both sides; a run of deletions
 * followed by additions is paired line by line, so a modified line sits next
 * to its new version.
 */
export function splitRows(diff: FileDiff): SplitRow[] {
  const rows: SplitRow[] = [];
  diff.hunks.forEach((hunk, index) => {
    rows.push({ type: 'hunk', hunk: index, header: hunk.header });
    let deleted: PlacedLine[] = [];
    let added: PlacedLine[] = [];
    const flush = () => {
      const count = Math.max(deleted.length, added.length);
      for (let i = 0; i < count; i++) {
        rows.push({ type: 'pair', hunk: index, left: deleted[i] ?? null, right: added[i] ?? null });
      }
      deleted = [];
      added = [];
    };
    hunk.lines.forEach((line, i) => {
      const placed = { line, index: i };
      if (line.kind === 'deleted') {
        if (added.length > 0) flush();
        deleted.push(placed);
      } else if (line.kind === 'added') {
        added.push(placed);
      } else {
        flush();
        rows.push({ type: 'pair', hunk: index, left: placed, right: placed });
      }
    });
    flush();
  });
  return rows;
}

function isChange(row: UnifiedRow | SplitRow): boolean {
  if (row.type === 'hunk') return false;
  if (row.type === 'line') return row.line.kind !== 'context';
  return row.left?.line.kind !== 'context' || row.right?.line.kind !== 'context';
}

/** Index of the first row of every contiguous block of changes. */
export function changeBlocks(rows: (UnifiedRow | SplitRow)[]): number[] {
  const starts: number[] = [];
  let inBlock = false;
  rows.forEach((row, i) => {
    const change = isChange(row);
    if (change && !inBlock) starts.push(i);
    inBlock = change;
  });
  return starts;
}

/** Longest line, in characters, to size the horizontally scrollable area. */
export function longestLine(diff: FileDiff): number {
  let max = 0;
  for (const hunk of diff.hunks) {
    for (const line of hunk.lines) max = Math.max(max, expandTabs(line.content).length);
  }
  return max;
}

export function expandTabs(text: string, size = 4): string {
  return text.includes('\t') ? text.replace(/\t/g, ' '.repeat(size)) : text;
}

/** Changed lines picked in one hunk; `anchor` is where a range starts. */
export interface PickedLines {
  hunk: number;
  lines: ReadonlySet<number>;
  anchor: number;
}

/**
 * Adds or removes a line. With `range`, adds every change between the last
 * line picked and this one. Picking in another hunk starts over, because git
 * applies one hunk at a time.
 */
export function pickLine(
  diff: FileDiff,
  picked: PickedLines | null,
  hunk: number,
  index: number,
  range: boolean,
): PickedLines | null {
  if (picked?.hunk !== hunk) return { hunk, lines: new Set([index]), anchor: index };
  const lines = new Set(picked.lines);
  if (range) {
    const [from, to] = [Math.min(picked.anchor, index), Math.max(picked.anchor, index)];
    diff.hunks[hunk]?.lines.forEach((line, i) => {
      if (i >= from && i <= to && line.kind !== 'context') lines.add(i);
    });
  } else if (!lines.delete(index)) {
    lines.add(index);
  }
  return lines.size > 0 ? { hunk, lines, anchor: index } : null;
}

/** The request the backend expects for the picked lines. */
export function lineSelection(diff: FileDiff, picked: PickedLines): LineSelection | null {
  const hunk = diff.hunks[picked.hunk];
  if (!hunk) return null;
  return {
    hunk: {
      index: picked.hunk,
      oldStart: hunk.oldStart,
      oldLines: hunk.oldLines,
      newStart: hunk.newStart,
      newLines: hunk.newLines,
    },
    lines: hunk.lines.flatMap((line, index) =>
      picked.lines.has(index) ? [{ index, content: line.content }] : [],
    ),
  };
}
