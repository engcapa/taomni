import { useMemo, useState } from "react";
import type { PlatformWorkspace } from "../../stores/workspacePlatformStore";
import type { WorkspaceCanvasLayout } from "../../stores/workspaceUiStore";

/** Keep the leading tabs in order and reserve the last slot for an overflow selection. */
export function useWorkspaceCanvasTabs(workspace: PlatformWorkspace | undefined, layout: WorkspaceCanvasLayout) {
  const tabs = workspace?.openTabs ?? [];
  const limit = layout === "single" ? 1 : layout === "split" ? 2 : 4;
  const [last, setLast] = useState<{ layout: WorkspaceCanvasLayout; id?: string }>({ layout });
  const activeIndex = tabs.findIndex((tab) => tab.id === workspace?.activeTabId);
  // Focusing a leading pane must not evict the other visible document.
  const retainedIndex = last.layout === layout ? tabs.findIndex((tab) => tab.id === last.id) : -1;
  const index = activeIndex >= limit - 1 ? activeIndex : retainedIndex;
  const overflow = index >= limit ? tabs[index] : undefined;
  if (last.layout !== layout || last.id !== overflow?.id) {
    setLast({ layout, id: overflow?.id });
  }
  return useMemo(() => overflow ? [...tabs.slice(0, limit - 1), overflow] : tabs.slice(0, limit),
    [tabs, limit, overflow]);
}
