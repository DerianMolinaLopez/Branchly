import { useQuery } from '@tanstack/react-query';
import { UserPlus, X } from 'lucide-react';
import { useState } from 'react';
import { graphApi, keys } from '@/api';
import { Button, Input } from '@/ui';
import { parseAuthor } from './message';

const MAX_SUGGESTIONS = 5;

/** Picks the people a commit is shared with, suggesting the repository's authors. */
export function CoAuthors({
  repoId,
  value,
  onChange,
}: {
  repoId: string;
  value: string[];
  onChange: (value: string[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState('');
  const authors = useQuery({
    queryKey: keys.authors(repoId),
    queryFn: () => graphApi.authors(repoId),
    enabled: open,
  });

  const query = text.trim().toLowerCase();
  const suggestions = (authors.data ?? [])
    .map((author) => parseAuthor(`${author.name} <${author.email}>`))
    .filter((a) => a !== null)
    .filter((a) => !value.includes(a) && a.toLowerCase().includes(query))
    .slice(0, MAX_SUGGESTIONS);

  const add = (author: string) => {
    if (!value.includes(author)) onChange([...value, author]);
    setText('');
    setOpen(false);
  };

  return (
    <div className="mt-2 flex flex-col gap-1.5">
      {value.length > 0 && (
        <ul className="flex flex-wrap gap-1" aria-label="Coautores">
          {value.map((author) => (
            <li
              key={author}
              title={author}
              className="inline-flex max-w-full items-center gap-1 rounded-chip border border-line bg-raised pl-1.5 text-sm text-fg-secondary"
            >
              <span className="truncate">{author.slice(0, author.lastIndexOf(' <'))}</span>
              <button
                type="button"
                aria-label={`Quitar a ${author}`}
                onClick={() => {
                  onChange(value.filter((a) => a !== author));
                }}
                className="rounded-chip p-1 text-fg-muted hover:text-danger [&_svg]:size-3"
              >
                <X />
              </button>
            </li>
          ))}
        </ul>
      )}
      {open ? (
        <div>
          <Input
            autoFocus
            icon={<UserPlus />}
            value={text}
            aria-label="Añadir coautor"
            placeholder="Nombre <correo>"
            onChange={(e) => {
              setText(e.target.value);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.stopPropagation();
                setOpen(false);
              } else if (e.key === 'Enter' && !e.ctrlKey && !e.metaKey) {
                e.preventDefault();
                const author = parseAuthor(text) ?? (query ? suggestions[0] : undefined);
                if (author) add(author);
              }
            }}
          />
          <ul className="mt-1" aria-label="Autores del repositorio">
            {suggestions.map((author) => (
              <li key={author}>
                <button
                  type="button"
                  onClick={() => {
                    add(author);
                  }}
                  className="w-full truncate rounded-chip px-2 py-1 text-left text-sm text-fg-secondary hover:bg-raised hover:text-fg focus-visible:bg-raised"
                >
                  {author}
                </button>
              </li>
            ))}
          </ul>
        </div>
      ) : (
        <Button
          size="sm"
          variant="ghost"
          className="self-start"
          icon={<UserPlus />}
          onClick={() => {
            setOpen(true);
          }}
        >
          Añadir coautor
        </Button>
      )}
    </div>
  );
}
