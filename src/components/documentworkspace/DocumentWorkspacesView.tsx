import { WorkspaceMenu, WorkspaceToolbarContext } from "./WorkspaceFileSlot";
import { WorkspaceToolbar } from "./WorkspaceToolbar";
import { useMemo, useRef, useState } from "react";
import { FolderOpen, Loader2 } from "lucide-react";
import { IconButton } from "../ui/IconButton";
import { useViewerLabels } from "../viewer/viewerLabels";
import { documentWorkspaceName, type DocumentWorkspace } from "../../lib/documentWorkspaces";
import { activeFileWorkspaceTab, useExplorerStore } from "../../stores/explorerStore";
import { ViewerShell } from "../viewer/ViewerShell";
import { openFile } from "../../lib/openFile";
import { officialDocumentFormats } from "../../lib/openFile/documentFormats";
import { documentProvider } from "../../lib/openFile/documentProvider";
import { isProjectXml } from "../../lib/openFile/projectXml";
import { selectOnePath } from "../../lib/ipc/files";

export function DocumentWorkspacesView({ workspace }: { workspace?: DocumentWorkspace }) {
  const allTabs = useExplorerStore((state) => state.tabs);
  const tabs = useMemo(() => allTabs.filter((tab) => tab.fileWorkspace), [allTabs]);
  const active = useExplorerStore((state) => activeFileWorkspaceTab(state, workspace));
  const label = useViewerLabels();
  const scope = useRef<DocumentWorkspace | undefined>(workspace);
  const generation = useRef(0);
  if (scope.current !== workspace) {
    scope.current = workspace;
    generation.current++;
  }
  const [toolbarSlot, setToolbarSlot] = useState<HTMLSpanElement | null>(null);
  const [pdfSurface, setPdfSurface] = useState<HTMLDivElement | null>(null);
  const pending = useRef(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<{ workspace: DocumentWorkspace; message: string }>();
  const name = workspace && documentWorkspaceName(workspace);

  async function choose(owner: Exclude<DocumentWorkspace, "notepad">, trigger: HTMLButtonElement) {
    if (pending.current) return;
    const requestGeneration = generation.current;
    const current = () => scope.current === owner && generation.current === requestGeneration;
    pending.current = true;
    setBusy(true);
    setFailure(undefined);
    try {
      const extensions = Array.from(officialDocumentFormats)
        .filter(([, provider]) => provider.slug === owner)
        .map(([extension]) => extension);
      if (owner === "taoffice-project") extensions.push("xml");
      const title = label("打开文件", "Open file");
      const path = await selectOnePath({ title, filters: extensions.length ? [{ name: documentWorkspaceName(owner), extensions }] : undefined });
      if (!path || !current()) return;
      const projectXml = owner === "taoffice-project" && await isProjectXml(path);
      if (!current()) return;
      if (documentProvider(path, projectXml, owner === "taoffice-image")?.slug !== owner) {
        throw new Error(label("此工作区不支持所选文件。", "This workspace does not support the selected file."));
      }
      await openFile(path, { context: "document-workspace", mode: "taoffice" });
    } catch (error) {
      if (current()) setFailure({ workspace: owner, message: error instanceof Error ? error.message : String(error) });
    } finally {
      pending.current = false;
      setBusy(false);
      requestAnimationFrame(() => {
        if (current() && trigger.isConnected && document.activeElement === document.body) trigger.focus();
      });
    }
  }

  const openButton = workspace && workspace !== "notepad" && <IconButton label={label("打开文件", "Open file")}
    className="taomni-btn" data-variant="ghost" data-testid="taoffice-open-file" disabled={busy} aria-busy={busy || undefined}
    onClick={(event) => void choose(workspace, event.currentTarget)}>
    {busy ? <Loader2 size={16} aria-hidden="true" className="animate-spin" /> : <FolderOpen size={16} aria-hidden="true" />}
  </IconButton>;
  const actions = workspace && workspace !== "notepad" ? {
    attach: setToolbarSlot,
    busy,
    open: (trigger: HTMLButtonElement) => void choose(workspace, trigger),
    close: active ? () => useExplorerStore.getState().closeTab(active) : undefined,
    windows: tabs.filter((tab) => tab.fileWorkspace === workspace).map((tab) => ({
      label: tab.title, checked: tab.id === active, role: "menuitemradio" as const,
      onClick: () => useExplorerStore.getState().setActiveTab(tab.id),
    })),
    openButton,
  } : null;
  return <section data-testid="document-workspace" data-workspace={workspace} aria-label={name}
    hidden={!workspace} className="document-workspaces min-w-0 min-h-0 flex-1 flex-col" style={{ display: workspace ? "flex" : "none" }}>
    {workspace && workspace !== "notepad" && !toolbarSlot && <WorkspaceToolbar workspace={workspace}>
      <WorkspaceMenu key={workspace} actions={actions} />{openButton}
    </WorkspaceToolbar>}
    {failure?.workspace === workspace && failure && <p role="alert" className="px-2 py-1">{failure.message}</p>}
    <div className="relative flex min-w-0 min-h-0 flex-1 flex-col">
      {tabs.map(({ id, fileViewer, fileWorkspace }) => fileViewer && <div key={id} className="file-workspace-pane absolute inset-0"
        hidden={fileWorkspace !== workspace || id !== active}>
        <WorkspaceToolbarContext.Provider value={workspace !== "notepad" && fileWorkspace === workspace && id === active ? actions : null}>
          <ViewerShell viewer={fileViewer} active={fileWorkspace === workspace && id === active}
            pdfSurface={fileWorkspace === "taoffice-pdf" ? pdfSurface : null}
            host={fileWorkspace === "notepad" ? "notepad" : undefined} />
        </WorkspaceToolbarContext.Provider>
      </div>)}
      <div ref={setPdfSurface} hidden={workspace !== "taoffice-pdf"}
        className="pdf-workspace-surface pointer-events-none relative min-h-0 flex-1 empty:hidden" />
    </div>
  </section>;
}
