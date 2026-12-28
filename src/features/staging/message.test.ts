import { describe, expect, it } from 'vitest';
import { composeMessage, parseAuthor, splitMessage } from './message';

describe('commit messages', () => {
  it('composes summary and description separated by a blank line', () => {
    expect(composeMessage({ summary: ' Fix bug ', description: '' })).toBe('Fix bug');
    expect(composeMessage({ summary: 'Fix bug', description: 'Details\nmore' })).toBe(
      'Fix bug\n\nDetails\nmore',
    );
  });

  it('round-trips through split', () => {
    const message = 'Add login\n\nUses OAuth.\nCloses #12';
    expect(composeMessage(splitMessage(message))).toBe(message);
    expect(splitMessage('Only summary')).toEqual({ summary: 'Only summary', description: '' });
  });
});

describe('co-authors', () => {
  const ana = 'Ana Gil <ana@x.y>';

  it('go in a last block of trailers', () => {
    expect(composeMessage({ summary: 'Fix', description: '', coAuthors: [ana] })).toBe(
      `Fix\n\nCo-authored-by: ${ana}`,
    );
    expect(composeMessage({ summary: 'Fix', description: 'Why', coAuthors: [ana] })).toBe(
      `Fix\n\nWhy\n\nCo-authored-by: ${ana}`,
    );
  });

  it('join the trailers already written, without repeating anyone', () => {
    const description = `Why\n\nSigned-off-by: Bo <b@c.d>\nCo-authored-by: ${ana}`;
    expect(composeMessage({ summary: 'Fix', description, coAuthors: [ana, 'Leo <l@x.y>'] })).toBe(
      `Fix\n\n${description}\nCo-authored-by: Leo <l@x.y>`,
    );
  });

  it('need a name and an address', () => {
    expect(parseAuthor('  Ana Gil   <ana@x.y> ')).toBe(ana);
    for (const text of ['Ana', '<ana@x.y>', 'Ana <ana>', 'Ana <ana@x.y> x']) {
      expect(parseAuthor(text)).toBeNull();
    }
  });
});
