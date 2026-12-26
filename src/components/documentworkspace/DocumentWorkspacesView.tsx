import { useExplorerDetachHost } from "../explorer/explorerDetachHost";
import { WorkspaceMenu, WorkspaceToolbarContext } from "./WorkspaceFileSlot";
import { WorkspaceToolbar } from "./WorkspaceToolbar";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { FilePlus, FolderOpen, Loader2 } from "lucide-react";
import { IconButton } from "../ui/IconButton";
import { useViewerLabels } from "../viewer/viewerLabels";
import { documentWorkspaceName, type DocumentWorkspace } from "../../lib/documentWorkspaces";
import { activeFileWorkspaceTab, useExplorerStore } from "../../stores/explorerStore";
import { ViewerShell } from "../viewer/ViewerShell";
import { chooseWorkspaceDocument } from "../../lib/openFile/chooseWorkspaceDocument";
import { createWorkspaceDocument, workspaceCreateType } from "../../lib/openFile/createWorkspaceDocument";

export function DocumentWorkspacesView({ workspace }: { workspace?: DocumentWorkspace }) {
  const detachHost = useExplorerDetachHost((state) => state.host);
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
  const restore = useRef<{ trigger: HTMLButtonElement; generation: number } | null>(null);
  useLayoutEffect(() => {
    if (busy) return;
    // A native picker can return before React has re-enabled the toolbar.
    const target = restore.current;
    restore.current = null;
    if (!target || target.generation !== generation.current || !target.trigger.isConnected) return;
    const document = target.trigger.ownerDocument;
    if (document.activeElement === document.body) target.trigger.focus();
  }, [busy]);
  const [failure, setFailure] = useState<{ workspace: DocumentWorkspace; message: string }>();
  const name = workspace && documentWorkspaceName(workspace);

  async function run(owner: Exclude<DocumentWorkspace, "notepad">, trigger: HTMLButtonElement, create: boolean) {
    if (pending.current) return;
    const requestGeneration = generation.current;
    const current = () => scope.current === owner && generation.current === requestGeneration;
    pending.current = true;
    setBusy(true);
    setFailure(undefined);
    try {
      if (create) {
        const state = useExplorerStore.getState();
        const activeTab = state.tabs.find((tab) => tab.id === activeFileWorkspaceTab(state, owner));
        await createWorkspaceDocument(owner, trigger, current, label, { nearPath: activeTab?.fileViewer?.path });
      } else {
        await chooseWorkspaceDocument(owner, trigger, current, label);
      }
    } catch (error) {
      if (current()) setFailure({ workspace: owner, message: error instanceof Error ? error.message : String(error) });
    } finally {
      pending.current = false;
      if (current()) restore.current = { trigger, generation: requestGeneration };
      setBusy(false);
    }
  }

  const office = workspace && workspace !== "notepad" ? workspace : undefined;
  const creatable = Boolean(office && workspaceCreateType(office));
  const newButton = office && creatable && <IconButton label={label("新建文件", "New file")}
    className="taomni-btn" data-variant="ghost" data-testid="taoffice-new-file" disabled={busy} aria-busy={busy || undefined}
    onClick={(event) => void run(office, event.currentTarget, true)}>
    <FilePlus size={16} aria-hidden="true" />
  </IconButton>;
  const openButton = office && <>
    {newButton}
    <IconButton label={label("打开文件", "Open file")}
      className="taomni-btn" data-variant="ghost" data-testid="taoffice-open-file" disabled={busy} aria-busy={busy || undefined}
      onClick={(event) => void run(office, event.currentTarget, false)}>
      {busy ? <Loader2 size={16} aria-hidden="true" className="animate-spin" /> : <FolderOpen size={16} aria-hidden="true" />}
    </IconButton>
  </>;
  const actions = office ? {
    attach: setToolbarSlot,
    busy,
    open: (trigger: HTMLButtonElement) => void run(office, trigger, false),
    create: creatable ? (trigger: HTMLButtonElement) => void run(office, trigger, true) : undefined,
    close: active ? () => useExplorerStore.getState().closeTab(active) : undefined,
    windows: tabs.filter((tab) => tab.fileWorkspace === office).map((tab) => ({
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
          <ViewerShell onChildClose={() => useExplorerStore.getState().closeTab(id)} viewer={fileViewer} detachHost={fileWorkspace === workspace && id === active ? detachHost : null}
            active={fileWorkspace === workspace && id === active}
            pdfSurface={fileWorkspace === "taoffice-pdf" ? pdfSurface : null}
            workspaceTab={fileWorkspace && fileWorkspace !== "notepad" ? { id, workspace: fileWorkspace } : undefined}
            host={fileWorkspace === "notepad" ? "notepad" : undefined} />
        </WorkspaceToolbarContext.Provider>
      </div>)}
      <div ref={setPdfSurface} hidden={workspace !== "taoffice-pdf"}
        className="pdf-workspace-surface pointer-events-none relative min-h-0 flex-1 empty:hidden" />
    </div>
  </section>;
}
