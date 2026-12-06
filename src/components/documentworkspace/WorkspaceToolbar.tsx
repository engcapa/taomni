import type { ReactNode } from "react";
import { useViewerLabels } from "../viewer/viewerLabels";
import { documentWorkspaceName, type DocumentWorkspace } from "../../lib/documentWorkspaces";

export function WorkspaceToolbar({ workspace, children }: {
  workspace: Exclude<DocumentWorkspace, "notepad">; children: ReactNode;
}) {
  const label = useViewerLabels();
  return <div className="workspace-fallback-toolbar flex shrink-0 flex-wrap items-center gap-1 border-b border-[var(--taomni-divider)] px-2 py-1"
    role="group" aria-label={label("快速访问工具栏", "Quick Access Toolbar")} data-testid="taoffice-workspace-toolbar">
    {children}
    <span className="ml-2 text-ui-body font-semibold">{documentWorkspaceName(workspace)}</span>
  </div>;
}
