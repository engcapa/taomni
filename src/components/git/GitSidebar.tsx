import { createPortal } from "react-dom";
import { Group, Panel, Separator } from "react-resizable-panels";
import { loadResizableLayout, saveResizableLayout } from "../../lib/resizableLayout";
import { FloatingToolButton } from "../floating-toolbar/FloatingToolButton";
import { useEffect, useId, useState, type ReactNode } from "react";
import { GitBranch } from "lucide-react";
import { gitProbePath } from "../../lib/git";
import { PanelControls } from "../ui/PanelControls";
import { useViewerLabels } from "../viewer/viewerLabels";
import { GitPanel } from "./GitPanel";

export function GitSidebar({ path, repoRoot, active, onShow, onPreview, previewActive, children, toolbar, surface = "terminal" }: {
  children?: ReactNode;
  toolbar?: HTMLElement | null;
  surface?: "terminal" | "explorer" | "workspace";
  path?: string; repoRoot?: string; active: boolean; onShow?: () => void; onPreview?: () => void; previewActive?: boolean;
}) {
  const [probe, setProbe] = useState<{ path: string; root: string }>();
  const [expanded, setExpanded] = useState("");
  const label = useViewerLabels();
  useEffect(() => {
    if (!active || !path || repoRoot) return;
    let cancelled = false;
    let probeSeq = 0;
    const check = async () => {
      const seq = ++probeSeq;
      try {
        const result = await gitProbePath(path);
        if (!cancelled && seq === probeSeq) {
          setProbe(result.isRepo && result.repoRoot ? { path, root: result.repoRoot } : undefined);
        }
      } catch {
        if (!cancelled && seq === probeSeq) setProbe(undefined);
      }
    };
    void check();
    window.addEventListener("focus", check);
    return () => { cancelled = true; window.removeEventListener("focus", check); };
  }, [active, path, repoRoot]);
  const root = repoRoot || (probe && probe.path === path ? probe.root : "");
  useEffect(() => { if (previewActive) setExpanded(""); }, [previewActive]);
  const id = useId();
  const layoutId = `git-sidebar-${surface}`;
  const open = Boolean(root) && expanded === root;
  const toggle = () => {
    if (open) setExpanded("");
    else if (root) { onShow?.(); setExpanded(root); }
  };
  const showLabel = label("显示 Git 侧栏", "Show Git sidebar");
  const hideLabel = label("收起 Git 侧栏", "Hide Git sidebar");
  const hint = root ? (open ? hideLabel : showLabel) : label("当前目录不在 Git 仓库中", "The current folder is outside a Git repository");
  return <>
    {toolbar && createPortal(
      <button type="button" data-testid="git-sidebar-show" className={`ex-cbtn ${open ? "on" : ""}`}
        aria-pressed={open} aria-disabled={!root} title={hint} onClick={toggle}>
        <GitBranch aria-hidden="true" />Git<span className="sr-only">{hint}</span>
      </button>, toolbar)}
    <Group data-pane-owner="" id={id} orientation="horizontal" className="relative min-h-0 min-w-0 flex-1"
      defaultLayout={loadResizableLayout(layoutId, ["content", "git"])}
      onLayoutChanged={(layout) => { if (layout.git != null) saveResizableLayout(layoutId)(layout); }}>
      <Panel id="content" className="min-w-0" minSize="20%">
        <div className="relative flex h-full min-h-0 min-w-0">
          {children}
          {surface !== "explorer" && root && !open && (
            <FloatingToolButton onOpen={toggle} testId="git-sidebar-show" storageKey="taomni.git.floatingPosition"
              defaultY={0.55} label={showLabel} hint={label("点击显示 Git 侧栏，拖动调整位置", "Show Git sidebar or drag to reposition")}>
              <GitBranch size={14} aria-hidden="true" />
              <span className="text-ui-caption leading-3">Git</span>
            </FloatingToolButton>
          )}
        </div>
      </Panel>
      {open && <>
        <Separator data-git-sidebar-resize="true" aria-label={label("调整 Git 侧栏宽度", "Resize Git sidebar")}
          className="taomni-platform-resizer" />
        <Panel id="git" defaultSize="42%" minSize="280px" maxSize="80%">
          <aside data-expandable-pane="" data-testid="git-sidebar" data-repo={root} className="flex h-full min-w-0 flex-col overflow-hidden">
            <header className="flex h-8 shrink-0 items-center gap-2 px-2">
              <span className="min-w-0 flex-1 truncate" title={root}>Git · {root}</span>
              {onPreview && <button className="taomni-btn" type="button" data-testid="git-sidebar-preview"
                onClick={() => { setExpanded(""); onPreview(); }}>{label("预览", "Preview")}</button>}
              <PanelControls name="git-sidebar" close={{ id: "git-sidebar-hide", label: hideLabel, action: toggle }} />
            </header>
            <div className="min-h-0 min-w-0 flex-1">
              <GitPanel key={root} compact embedded visible={active} repoRoot={root} />
            </div>
          </aside>
        </Panel>
      </>}
    </Group>
  </>;
}
