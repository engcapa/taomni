import { useRef } from "react";
import { useAppStore } from "../../stores/appStore";
import type { RecentWorkspace } from "../../types";

/** Keep Home mounted without rerendering hidden tabs on every file switch. */
export function useVisibleRecentWorkspaces(active: boolean, provided?: RecentWorkspace[]) {
  const last = useRef(provided ?? useAppStore.getState().recentWorkspaces);
  const visible = useAppStore((state) => active ? provided ?? state.recentWorkspaces : null);
  if (visible) last.current = visible;
  return last.current;
}
