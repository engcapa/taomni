import { useCallback, useEffect, useMemo } from "react";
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
  const opener = useMemo(
    () => createWorkspaceDocumentOpener(adapter),
    [
      adapter.openCodeFile,
      adapter.revealCodeLocation,
      adapter.getRoots,
      adapter.getTabPolicy,
      adapter.onActivateFile,
    ],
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
