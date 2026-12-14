import { useEffect, useState } from "react";
import { GitBranch, X } from "lucide-react";
import { gitProbePath } from "../../lib/git";
import { IconButton } from "../ui/IconButton";
import { useViewerLabels } from "../viewer/viewerLabels";
import { GitPanel } from "./GitPanel";

export function GitSidebar({ path, repoRoot, active, onShow, onPreview, previewActive }: {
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
  if (!root) return null;
  if (expanded !== root) return <IconButton type="button" label={label("显示 Git 侧栏", "Show Git sidebar")}
    data-testid="git-sidebar-show" className="absolute right-2 top-16 z-[var(--taomni-z-sticky)] bg-[var(--taomni-quick-bg)]"
    onClick={() => { onShow?.(); setExpanded(root); }}><GitBranch /></IconButton>;
  return <aside data-testid="git-sidebar" data-repo={root} className="flex h-full shrink-0 flex-col overflow-hidden border-l border-[var(--taomni-divider)]"
    style={{ width: "min(48%, 760px)" }}>
    <header className="flex h-8 shrink-0 items-center justify-between px-2">
      <span className="truncate" title={root}>Git · {root}</span>
      {onPreview && <button className="taomni-btn" type="button" data-testid="git-sidebar-preview"
        onClick={() => { setExpanded(""); onPreview(); }}>{label("预览", "Preview")}</button>}
      <IconButton type="button" data-testid="git-sidebar-hide" label={label("收起", "Collapse")}
        onClick={() => setExpanded("")}><X /></IconButton>
    </header>
    <div className="min-h-0 flex-1 overflow-auto">
      <div className="h-full min-w-[580px]"><GitPanel key={root} compact embedded visible={active} repoRoot={root} /></div>
    </div>
  </aside>;
}
