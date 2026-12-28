import { systemApi, type Forge, type WebPage } from '@/api';
import { toast } from '@/ui/toast';
import { useRemotes } from './queries';

const FORGE_NAME: Record<Forge, string> = {
  gitHub: 'GitHub',
  gitLab: 'GitLab',
  bitbucket: 'Bitbucket',
};

/** Name of the hosting service of the repository, or null when it has none known. */
export function useForge(repoId: string): string | null {
  const remotes = useRemotes(repoId);
  const known = remotes.data?.filter((r) => r.forge !== null) ?? [];
  const forge = (known.find((r) => r.name === 'origin') ?? known[0])?.forge;
  return forge ? FORGE_NAME[forge] : null;
}

/** GitLab calls them merge requests. */
export const pullRequestName = (forge: string) =>
  forge === 'GitLab' ? 'merge request' : 'pull request';

export function openWebPage(repoId: string, page: WebPage): void {
  systemApi.openWebPage(repoId, page).catch((error: unknown) => {
    toast.error('No se pudo abrir la página', {
      description: error instanceof Error ? error.message : String(error),
    });
  });
}
