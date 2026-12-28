import { useState, type ReactNode } from 'react';
import { Button } from '@/ui';
import type { DialogRequest } from './store';

export type Props<K extends DialogRequest['kind']> = {
  request: Extract<DialogRequest, { kind: K }>;
  onClose: () => void;
};

export function DialogForm({
  onSubmit,
  children,
}: {
  onSubmit: () => Promise<void>;
  children: (busy: boolean) => ReactNode;
}) {
  const [busy, setBusy] = useState(false);
  const handle = async (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setBusy(true);
    try {
      await onSubmit();
    } finally {
      setBusy(false);
    }
  };
  return (
    <form id="dialog-form" onSubmit={(e) => void handle(e)} className="flex flex-col gap-4">
      {children(busy)}
    </form>
  );
}

export function Footer({
  onClose,
  label,
  disabled,
}: {
  onClose: () => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <>
      <Button variant="ghost" onClick={onClose}>
        Cancelar
      </Button>
      <Button type="submit" form="dialog-form" variant="primary" disabled={disabled}>
        {label}
      </Button>
    </>
  );
}
