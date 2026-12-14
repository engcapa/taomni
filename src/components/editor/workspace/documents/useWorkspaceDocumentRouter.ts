import { useCallback, useEffect, useMemo, useRef } from "react";
import { fileOpenWorkspaceId } from "../../../../lib/fileOpenContext";
import {
  clearWorkspaceOpenSequences,
  registerWorkspaceDocumentOpener,
  setFallbackWorkspaceOpener,
  setWorkspaceAvailabilityCheck,
  type WorkspaceOpenRequest,
} from "../../../../lib/openFile/editorRouting";
import { useWorkspacePlatformStore } from "../../../../stores/workspacePlatformStore";
import {
  createWorkspaceDocumentOpener,
  type WorkspaceCodeFileOpener,
} from "./workspaceOpenService";

// Wire platform availability + headless fallback once at module load.
setWorkspaceAvailabilityCheck({
  exists: (workspaceId) => Boolean(useWorkspacePlatformStore.getState().getWorkspace(workspaceId)),
});
setFallbackWorkspaceOpener(createWorkspaceDocumentOpener());

export function useWorkspaceDocumentRouter(
  workspaceInstanceId: string,
  adapter: WorkspaceCodeFileOpener,
) {
  const currentAdapter = useRef(adapter);
  currentAdapter.current = adapter;
  const opener = useMemo(
    () => createWorkspaceDocumentOpener({
      openCodeFile: (...args) => currentAdapter.current.openCodeFile(...args),
      revealCodeLocation: (...args) => currentAdapter.current.revealCodeLocation?.(...args),
      getRoots: () => currentAdapter.current.getRoots(),
      getTabPolicy: () => currentAdapter.current.getTabPolicy?.(),
      onActivateFile: (ref) => currentAdapter.current.onActivateFile?.(ref),
    }),
    [workspaceInstanceId],
  );

  useEffect(() => {
    const workspaceId = fileOpenWorkspaceId(workspaceInstanceId);
    if (!workspaceId) return undefined;
    const unregister = registerWorkspaceDocumentOpener(workspaceId, opener);
    return () => {
      unregister();
      clearWorkspaceOpenSequences(workspaceInstanceId);
    };
  }, [workspaceInstanceId, opener]);

  const openDocument = useCallback(
    (request: Omit<WorkspaceOpenRequest, "workspaceId" | "workspaceInstanceId"> & { workspaceId?: string }) => {
      const workspaceId = request.workspaceId ?? fileOpenWorkspaceId(workspaceInstanceId) ?? "";
      return opener({
        ...request,
        workspaceId,
        workspaceInstanceId,
      });
    },
    [opener, workspaceInstanceId],
  );

  return { openDocument, opener };
}
