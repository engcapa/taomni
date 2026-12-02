import { WorkspaceRibbonTabs } from "./WorkspaceRibbonTabs";
import type { ReactNode } from "react";
import { Crop, ListPlus, Play, Redo2, RotateCcw, Save, Search, SkipBack, Undo2, ZoomIn, type LucideIcon } from "lucide-react";
import { Button } from "../ui/Button";
import { useViewerLabels } from "../viewer/viewerLabels";
import { documentWorkspaceName, type DocumentWorkspace } from "../../lib/documentWorkspaces";

type Command = readonly [LucideIcon, string, string];
const edit: readonly Command[] = [[Save, "保存", "Save"], [Undo2, "撤销", "Undo"], [Redo2, "重做", "Redo"]];
const zoom: Command = [ZoomIn, "放大", "Zoom in"];
const find: Command = [Search, "查找", "Find"];
const commands: Record<Exclude<DocumentWorkspace, "notepad">, readonly Command[]> = {
  "taoffice-word": edit,
  "taoffice-excel": edit,
  "taoffice-ppt": edit,
  "taoffice-pdf": [edit[0], find, zoom],
  "taoffice-project": [[ListPlus, "添加任务", "Add task"], edit[0]],
  "taoffice-visio": [edit[0], find, zoom],
  "taoffice-image": [[RotateCcw, "向左旋转", "Rotate left"], [Crop, "裁剪", "Crop"]],
  "taoffice-video": [[Play, "播放", "Play"], [SkipBack, "快退", "Seek backward"]],
};

export function WorkspaceToolbar({ workspace, children }: {
  workspace: Exclude<DocumentWorkspace, "notepad">; children: ReactNode;
}) {
  const label = useViewerLabels();
  return <><div className="flex flex-wrap items-center gap-1 border-b border-[var(--taomni-divider)] px-2 py-1"
    role="group" aria-label={label("快速访问工具栏", "Quick Access Toolbar")} data-testid="taoffice-workspace-toolbar">
    {children}
    {commands[workspace].map(([Icon, zh, en]) => <Button key={en} variant="ghost" disabled
      aria-label={label(zh, en)} title={label(zh, en)}><Icon size={15} aria-hidden="true" /></Button>)}
    <span className="ml-2 text-ui-body font-semibold">{documentWorkspaceName(workspace)}</span>
  </div>
    <WorkspaceRibbonTabs key={workspace} workspace={workspace} />
  </>;
}
