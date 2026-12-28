import {
  branchesApi,
  commitsApi,
  remotesApi,
  stashApi,
  type GitError,
  type CommitSummary,
  type MergeOptions,
  type MergeOutcome,
  type Mutation,
  type ReplayOutcome,
} from '@/api';
import { confirm } from '@/features/dialogs/confirm';
import { openDialog, type IntegrationStrategy } from '@/features/dialogs/store';
import { runAction, runRemote } from '@/features/repo/actions';
import { showChanges } from '@/features/repo/navigation';
import { toast } from '@/ui/toast';

/** Offers to stash local changes when a checkout would overwrite them. */
function stashAndRetry(
  repoId: string,
  retry: () => Promise<unknown>,
  before = 'cambiar de rama',
  label = 'Stash y cambiar',
) {
  return (error: GitError): boolean => {
    if (error.code !== 'WOULD_OVERWRITE_CHANGES') return false;
    toast.error('Tus cambios locales se sobrescribirían', {
      description: `Confirma, descarta o guarda los cambios en el stash antes de ${before}.`,
      action: {
        label,
        onClick: () => {
          void runAction(repoId, () => stashApi.save(repoId, null, true), {
            success: null,
            errorTitle: 'No se pudo guardar el stash',
          }).then((stash) => (stash ? retry() : undefined));
        },
      },
    });
    return true;
  };
}

export function checkoutBranch(repoId: string, name: string): Promise<unknown> {
  const run = (): Promise<unknown> =>
    runAction(repoId, () => branchesApi.checkout(repoId, name), {
      success: `Cambiaste a «${name}»`,
      errorTitle: `No se pudo cambiar a «${name}»`,
      onError: stashAndRetry(repoId, () => run()),
    });
  return run();
}

export function checkoutRemoteBranch(repoId: string, name: string): Promise<unknown> {
  const run = (): Promise<unknown> =>
    runAction(repoId, () => branchesApi.checkoutRemote(repoId, name), {
      success: `Cambiaste a «${name.slice(name.indexOf('/') + 1)}»`,
      errorTitle: `No se pudo cambiar a «${name}»`,
      onError: stashAndRetry(repoId, () => run()),
    });
  return run();
}

export function checkoutCommit(repoId: string, sha: string): Promise<unknown> {
  const run = (): Promise<unknown> =>
    runAction(repoId, () => branchesApi.checkoutCommit(repoId, sha), {
      success: `HEAD separado en ${sha.slice(0, 7)}`,
      errorTitle: 'No se pudo hacer checkout del commit',
      onError: stashAndRetry(repoId, () => run()),
    });
  return run();
}

export async function deleteBranch(repoId: string, name: string): Promise<void> {
  const ok = await confirm({
    title: `Eliminar la rama «${name}»`,
    description: 'Se elimina la rama local. Podrás deshacerlo justo después.',
    confirmLabel: 'Eliminar rama',
  });
  if (!ok) return;
  await runAction(repoId, () => branchesApi.remove(repoId, name, false), {
    success: `Rama «${name}» eliminada`,
    errorTitle: `No se pudo eliminar «${name}»`,
    onError: async (error) => {
      if (error.code !== 'BRANCH_NOT_MERGED') return false;
      const force = await confirm({
        title: `«${name}» no está fusionada`,
        description: 'La rama tiene commits que no están en la rama actual ni en su rama remota.',
        consequences: [`Los commits que solo existen en «${name}»`],
        confirmLabel: 'Eliminar de todos modos',
      });
      if (force) {
        await runAction(repoId, () => branchesApi.remove(repoId, name, true), {
          success: `Rama «${name}» eliminada`,
        });
      }
      return true;
    },
  });
}

export async function deleteRemoteBranch(repoId: string, name: string): Promise<void> {
  const ok = await confirm({
    title: `Eliminar «${name}» del remoto`,
    description:
      'La rama se borra del servidor para todos los colaboradores. Esta acción no se puede deshacer desde Branchly.',
    consequences: [`La rama remota ${name}`],
    confirmLabel: 'Eliminar del remoto',
  });
  if (!ok) return;
  await runRemote(
    repoId,
    (opId, onProgress) => remotesApi.deleteBranch(repoId, name, opId, onProgress),
    {
      kind: 'remote',
      label: `Eliminando ${name}…`,
      done: `Rama remota ${name} eliminada`,
    },
  );
}

function mergeMessage(outcome: MergeOutcome, source: string): string | null {
  switch (outcome.type) {
    case 'upToDate':
      return 'Ya estaba al día: no hay nada que fusionar';
    case 'fastForward':
      return `Fusión rápida (fast-forward) de «${source}»`;
    case 'merged':
      return outcome.commit.parents.length > 1
        ? `«${source}» fusionada con un commit de merge`
        : `Cambios de «${source}» reunidos en el commit ${outcome.commit.shortId}`;
    case 'conflicts':
      return null;
  }
}

/** Merges `source` into the current branch, reporting conflicts. */
export async function mergeIntoCurrent(
  repoId: string,
  source: string,
  options: MergeOptions = { noFf: false, squash: null },
): Promise<void> {
  const result = await runAction<Mutation<MergeOutcome>>(
    repoId,
    () => branchesApi.merge(repoId, source, options),
    {
      success: (m) => mergeMessage(m.value, source),
      errorTitle: `No se pudo fusionar «${source}»`,
    },
  );
  if (result?.value.type === 'conflicts') {
    toast.error('La fusión tiene conflictos', {
      description: `${result.value.files.length} archivo(s) necesitan resolución. Resuélvelos en el panel de cambios.`,
    });
    showChanges(repoId);
  }
}

/** Opens the merge dialog (used by drag and drop and menus). */
export function requestMerge(
  repoId: string,
  source: string,
  target: string,
  strategy?: IntegrationStrategy,
): void {
  if (source === target) return;
  openDialog({ kind: 'merge', repoId, source, target, strategy });
}

/** Runs a cherry-pick, revert or rebase, reporting conflicts. */
async function replay(
  repoId: string,
  task: () => Promise<Mutation<ReplayOutcome>>,
  copy: { done: string; upToDate: string; conflicts: string; error: string; before: string },
): Promise<void> {
  const result = await runAction(repoId, task, {
    success: (m) =>
      m.value.type === 'done' ? copy.done : m.value.type === 'upToDate' ? copy.upToDate : null,
    errorTitle: copy.error,
    onError: stashAndRetry(
      repoId,
      () => replay(repoId, task, copy),
      copy.before,
      'Stash y continuar',
    ),
  });
  if (result?.value.type === 'conflicts') {
    toast.error(copy.conflicts, {
      description: `${result.value.files.length} archivo(s) necesitan resolución. Resuélvelos en el panel de cambios y pulsa «Continuar».`,
    });
    showChanges(repoId);
  }
}

export function cherryPick(repoId: string, commit: CommitSummary, branch: string): Promise<void> {
  return replay(repoId, () => commitsApi.cherryPick(repoId, commit.id), {
    done: `${commit.shortId} aplicado en «${branch}»`,
    upToDate: `«${branch}» ya tiene los cambios de ${commit.shortId}`,
    conflicts: 'El cherry-pick tiene conflictos',
    error: `No se pudo aplicar ${commit.shortId}`,
    before: 'aplicar el commit',
  });
}

export async function revertCommit(
  repoId: string,
  commit: CommitSummary,
  branch: string,
): Promise<void> {
  const isMerge = commit.parents.length > 1;
  const ok = await confirm({
    title: `Revertir ${commit.shortId}`,
    description: isMerge
      ? `Se crea en «${branch}» un commit que anula todo lo que trajo esta fusión. El historial no se modifica.`
      : `Se crea en «${branch}» un commit que anula los cambios de este. El historial no se modifica.`,
    confirmLabel: 'Revertir',
    tone: 'default',
  });
  if (!ok) return;
  await replay(repoId, () => commitsApi.revert(repoId, commit.id), {
    done: `${commit.shortId} revertido`,
    upToDate: `Los cambios de ${commit.shortId} ya no están: no hay nada que revertir`,
    conflicts: 'El revert tiene conflictos',
    error: `No se pudo revertir ${commit.shortId}`,
    before: 'revertir el commit',
  });
}

/** Replays the current branch on top of `onto`. */
export function rebaseOnto(repoId: string, branch: string, onto: string): Promise<void> {
  return replay(repoId, () => branchesApi.rebase(repoId, onto), {
    done: `«${branch}» está ahora sobre «${onto}»`,
    upToDate: `«${branch}» ya estaba sobre «${onto}»`,
    conflicts: 'El rebase tiene conflictos',
    error: `No se pudo hacer rebase sobre «${onto}»`,
    before: 'hacer rebase',
  });
}
