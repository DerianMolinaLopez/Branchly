import type { CommitDraft } from '@/stores/drafts';

/** Conventional soft limit for the first line of a commit message. */
export const SUMMARY_SOFT_LIMIT = 72;

const TRAILER = /^[A-Za-z][\w-]*: \S/;

/**
 * Joins summary and description with the blank line Git expects, and adds the
 * co-authors as trailers: a last block of its own, or part of the one the
 * description already ends with.
 */
export function composeMessage(
  draft: Pick<CommitDraft, 'summary' | 'description'> & Partial<Pick<CommitDraft, 'coAuthors'>>,
): string {
  const summary = draft.summary.trim();
  const description = draft.description.trim();
  const message = description ? `${summary}\n\n${description}` : summary;
  const trailers = (draft.coAuthors ?? [])
    .map((author) => `Co-authored-by: ${author}`)
    .filter((line) => !description.includes(line));
  if (trailers.length === 0) return message;
  const lastBlock = description.split(/\n\s*\n/).pop() ?? '';
  const endsWithTrailers =
    description !== '' && lastBlock.split('\n').every((line) => TRAILER.test(line));
  return `${message}${endsWithTrailers ? '\n' : '\n\n'}${trailers.join('\n')}`;
}

/** Accepts `Name <email>` as typed by the user, or null when incomplete. */
export function parseAuthor(text: string): string | null {
  const match = /^([^<>\n]+?)\s*<([^<>\s@]+@[^<>\s@]+)>$/.exec(text.trim());
  return match ? `${match[1]} <${match[2]}>` : null;
}

/** Splits a full commit message back into summary and description. */
export function splitMessage(message: string): Pick<CommitDraft, 'summary' | 'description'> {
  const [summary = '', ...rest] = message.trim().split('\n');
  return { summary: summary.trim(), description: rest.join('\n').trim() };
}
