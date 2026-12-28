import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { branchesApi, keys, type StaleBranch } from '@/api';
import { runAction } from '@/features/repo/actions';
import { formatRelative } from '@/lib/time';
import { Button, Checkbox, Dialog, EmptyState, SkeletonRows, toast } from '@/ui';

/** Lists branches that are probably no longer needed and deletes the chosen ones. */
export function CleanBranchesDialog({ repoId, onClose }: { repoId: string; onClose: () => void }) {
  const stale = useQuery({
    queryKey: keys.staleBranches(repoId),
    queryFn: () => branchesApi.stale(repoId),
  });
  // Only explicit choices are stored: merged branches start selected and the
  // ones that would lose commits do not.
  const [choices, setChoices] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState(false);
  const branches = stale.data ?? [];
  const isChosen = (branch: StaleBranch) => choices[branch.name] ?? branch.reason === 'merged';
  const chosen = branches.filter(isChosen);

  const remove = async () => {
    setBusy(true);
    const result = await runAction(
      repoId,
      () =>
        branchesApi.removeMany(
          repoId,
          chosen.map((b) => ({ name: b.name, expected: b.target })),
        ),
      {
        success: ({ value: { deleted } }) =>
          deleted.length === 0
            ? null
            : deleted.length === 1
              ? `Rama «${deleted[0]}» eliminada`
              : `${deleted.length} ramas eliminadas`,
        errorTitle: 'No se pudieron eliminar las ramas',
      },
    );
    setBusy(false);
    if (!result) return;
    const { failed } = result.value;
    if (failed.length > 0) {
      toast.error(`${failed.length} rama(s) no se eliminaron`, {
        description: failed.map((f) => `${f.name}: ${f.message}`).join('\n'),
      });
    }
    onClose();
  };

  const group = (reason: StaleBranch['reason'], title: string, hint: string) => {
    const items = branches.filter((b) => b.reason === reason);
    if (items.length === 0) return null;
    return (
      <fieldset className="flex flex-col gap-2">
        <legend className="text-base font-medium text-fg">{title}</legend>
        <p className="text-sm text-fg-muted">{hint}</p>
        {items.map((branch) => (
          <Checkbox
            key={branch.name}
            checked={isChosen(branch)}
            onCheckedChange={(checked) => {
              setChoices((c) => ({ ...c, [branch.name]: checked }));
            }}
            label={<span className="font-mono text-sm break-all">{branch.name}</span>}
            description={`${formatRelative(branch.timestamp)} · ${branch.summary}`}
          />
        ))}
      </fieldset>
    );
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Limpiar ramas"
      description="Solo se eliminan ramas locales. Podrás deshacerlo justo después."
      width="md"
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancelar
          </Button>
          <Button
            variant="danger"
            disabled={busy || chosen.length === 0}
            onClick={() => void remove()}
          >
            {chosen.length === 1 ? 'Eliminar 1 rama' : `Eliminar ${chosen.length} ramas`}
          </Button>
        </>
      }
    >
      {stale.isPending ? (
        <SkeletonRows count={4} />
      ) : stale.isError ? (
        <EmptyState
          tone="error"
          title="no se pudieron revisar las ramas"
          description={stale.error.message}
        />
      ) : branches.length === 0 ? (
        <EmptyState
          title="nada que limpiar"
          description="No hay ramas fusionadas ni eliminadas en el servidor. Haz fetch si esperabas ver alguna."
        />
      ) : (
        <div className="flex max-h-96 flex-col gap-5 overflow-y-auto">
          {group(
            'merged',
            'Ya fusionadas',
            'Todos sus commits están en la rama actual o en la principal.',
          )}
          {group(
            'upstreamGone',
            'Eliminadas en el servidor',
            'Tienen commits que no están en la rama principal. Es normal si se integraron con squash; compruébalo antes de eliminarlas.',
          )}
        </div>
      )}
    </Dialog>
  );
}
