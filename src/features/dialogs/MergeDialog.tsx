import { useState } from 'react';
import { checkoutBranch, mergeIntoCurrent, rebaseOnto } from '@/features/branches/actions';
import { useBranches, useCurrentBranch } from '@/features/repo/queries';
import { Checkbox, Dialog, Field, Input, SegmentedControl } from '@/ui';
import { DialogForm, Footer, type Props } from './form';
import type { IntegrationStrategy } from './store';

const STRATEGIES: { value: IntegrationStrategy; label: string }[] = [
  { value: 'merge', label: 'Fusionar' },
  { value: 'squash', label: 'Squash' },
  { value: 'rebase', label: 'Rebase' },
];

const TITLE: Record<IntegrationStrategy, string> = {
  merge: 'Fusionar ramas',
  squash: 'Fusionar en un solo commit',
  rebase: 'Hacer rebase',
};

function RefName({ name, accent = false }: { name: string; accent?: boolean }) {
  return (
    <code
      className={`rounded-chip bg-canvas px-1 font-mono text-sm ${accent ? 'text-accent' : 'text-fg'}`}
    >
      {name}
    </code>
  );
}

/** Brings `source` and `target` together: merge, squash or rebase. */
export function MergeDialog({ request, onClose }: Props<'merge'>) {
  const { repoId, source, target } = request;
  const current = useCurrentBranch(repoId);
  const branches = useBranches(repoId);
  const [strategy, setStrategy] = useState<IntegrationStrategy>(request.strategy ?? 'merge');
  const [noFf, setNoFf] = useState(false);
  const [message, setMessage] = useState(`Integrar ${source}`);

  // A merge moves the target and a rebase moves the source: whichever moves
  // must be a local branch.
  const isLocal = (name: string) => branches.data?.some((b) => !b.isRemote && b.name === name);
  const available = STRATEGIES.filter(({ value }) => isLocal(value === 'rebase' ? source : target));
  const moving = strategy === 'rebase' ? source : target;
  const needsCheckout = current?.name !== moving;
  const published = branches.data?.some((b) => !b.isRemote && b.name === source && b.upstream);

  const action = strategy === 'rebase' ? 'hacer rebase' : 'fusionar';
  const label = needsCheckout
    ? `Cambiar y ${action}`
    : action.charAt(0).toUpperCase() + action.slice(1);

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={TITLE[strategy]}
      width="sm"
      footer={
        <Footer
          onClose={onClose}
          label={label}
          disabled={strategy === 'squash' && message.trim() === ''}
        />
      }
    >
      <DialogForm
        onSubmit={async () => {
          onClose();
          if (needsCheckout) {
            const switched = await checkoutBranch(repoId, moving);
            if (!switched) return;
          }
          if (strategy === 'rebase') await rebaseOnto(repoId, source, target);
          else
            await mergeIntoCurrent(repoId, source, {
              noFf: strategy === 'merge' && noFf,
              squash: strategy === 'squash' ? message.trim() : null,
            });
        }}
      >
        {() => (
          <>
            {available.length > 1 && (
              <div>
                <SegmentedControl
                  label="Cómo integrar los cambios"
                  value={strategy}
                  onChange={setStrategy}
                  segments={available}
                />
              </div>
            )}
            <p className="text-base text-fg-secondary">
              {strategy === 'merge' && (
                <>
                  Fusionar <RefName name={source} accent /> en <RefName name={target} />.
                </>
              )}
              {strategy === 'squash' && (
                <>
                  Llevar todos los cambios de <RefName name={source} accent /> a{' '}
                  <RefName name={target} /> en un solo commit.
                </>
              )}
              {strategy === 'rebase' && (
                <>
                  Volver a aplicar los commits de <RefName name={source} accent /> encima de{' '}
                  <RefName name={target} />.
                </>
              )}
            </p>
            {needsCheckout && (
              <p className="text-sm text-fg-muted">
                Primero se cambiará a «{moving}», que no es la rama actual.
              </p>
            )}
            {strategy === 'merge' && (
              <Checkbox
                checked={noFf}
                onCheckedChange={setNoFf}
                label="Crear siempre un commit de merge (--no-ff)"
              />
            )}
            {strategy === 'squash' && (
              <Field
                label="Mensaje del commit"
                htmlFor="squash-message"
                hint={`Git no recordará que «${source}» está fusionada.`}
              >
                <Input
                  id="squash-message"
                  autoFocus
                  value={message}
                  onChange={(e) => {
                    setMessage(e.target.value);
                  }}
                />
              </Field>
            )}
            {strategy === 'rebase' && published && (
              <p className="rounded-control bg-warning-soft px-3 py-2 text-sm text-warning">
                «{source}» ya está publicada. El rebase reescribe sus commits: después necesitarás
                un push forzado, y quien trabaje en ella tendrá que actualizarse.
              </p>
            )}
          </>
        )}
      </DialogForm>
    </Dialog>
  );
}
