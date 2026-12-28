import { Copy, ExternalLink, EyeOff, FolderOpen, History, ScanText } from 'lucide-react';
import { stagingApi, systemApi, type IgnoreScope } from '@/api';
import { copyText } from '@/lib/clipboard';
import { splitPath } from '@/lib/path';
import { runAction } from '@/features/repo/actions';
import { useWorkspace } from '@/stores/workspace';
import { ContextMenuItem, ContextMenuSeparator, ContextMenuSub, toast } from '@/ui';

/** Context-menu items shared by every file list. */
export function FileMenuItems({
  repoId,
  path,
  exists = true,
  untracked = false,
}: {
  repoId: string;
  path: string;
  exists?: boolean;
  /** Offers to add the file to `.gitignore`. */
  untracked?: boolean;
}) {
  const setCenter = useWorkspace((s) => s.setCenter);
  const fail = (error: unknown) => {
    toast.error('No se pudo abrir', {
      description: error instanceof Error ? error.message : String(error),
    });
  };
  return (
    <>
      <ContextMenuItem
        icon={<History />}
        onSelect={() => {
          setCenter(repoId, { kind: 'history', path });
        }}
      >
        Ver historial del archivo
      </ContextMenuItem>
      <ContextMenuItem
        icon={<ScanText />}
        disabled={!exists}
        onSelect={() => {
          setCenter(repoId, { kind: 'blame', path });
        }}
      >
        Ver blame
      </ContextMenuItem>
      <ContextMenuSeparator />
      <ContextMenuItem
        icon={<ExternalLink />}
        disabled={!exists}
        onSelect={() => void systemApi.openInEditor(repoId, path).catch(fail)}
      >
        Abrir en el editor
      </ContextMenuItem>
      <ContextMenuItem
        icon={<FolderOpen />}
        disabled={!exists}
        onSelect={() => void systemApi.reveal(repoId, path).catch(fail)}
      >
        Mostrar en la carpeta
      </ContextMenuItem>
      <ContextMenuItem icon={<Copy />} onSelect={() => void copyText(path)}>
        Copiar ruta
      </ContextMenuItem>
      {untracked && <IgnoreMenu repoId={repoId} path={path} />}
    </>
  );
}

function IgnoreMenu({ repoId, path }: { repoId: string; path: string }) {
  const { dir, name } = splitPath(path);
  const dot = name.lastIndexOf('.');
  const extension = dot > 0 && dot < name.length - 1 ? name.slice(dot) : null;
  const ignore = (scope: IgnoreScope) =>
    void runAction(repoId, () => stagingApi.ignore(repoId, path, scope), {
      success: (rule) => `Se añadió ${rule} a .gitignore`,
      errorTitle: 'No se pudo editar .gitignore',
    });
  return (
    <>
      <ContextMenuSeparator />
      <ContextMenuSub icon={<EyeOff />} label="Ignorar">
        <ContextMenuItem
          onSelect={() => {
            ignore('file');
          }}
        >
          Este archivo
        </ContextMenuItem>
        {dir && (
          <ContextMenuItem
            onSelect={() => {
              ignore('folder');
            }}
          >
            La carpeta {dir}
          </ContextMenuItem>
        )}
        {extension && (
          <ContextMenuItem
            onSelect={() => {
              ignore('extension');
            }}
          >
            Todos los archivos {extension}
          </ContextMenuItem>
        )}
      </ContextMenuSub>
    </>
  );
}
