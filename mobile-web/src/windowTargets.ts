import type { DesktopWindow } from "./api";

export interface TargetList {
  windows: DesktopWindow[];
  selected?: DesktopWindow | null;
}

function retired(item: DesktopWindow): boolean {
  const id = item.id.trim().toLowerCase();
  return id === "tauri:mobile-remote-browser" || id === "mobile-remote-browser"
    || item.kind.trim().toLowerCase() === "tauri_browser";
}

/** Older servers also enumerate the hosted window as an OS window.
 * Never substitute the next list entry for a target that disappeared. */
export function refreshTargets(incoming: DesktopWindow[], previous?: DesktopWindow | null): TargetList {
  const legacy = incoming.filter(retired);
  const duplicates = new Set<string>();
  const seen = new Set<string>();
  for (const { id } of incoming) {
    if (seen.has(id)) duplicates.add(id);
    seen.add(id);
  }
  const windows = incoming.filter(item => !retired(item) && !duplicates.has(item.id)
    && !(item.id.startsWith("win:") && legacy.some(old => old.pid === item.pid && old.title === item.title)));
  if (previous !== undefined) {
    const selected = previous && windows.find(item => item.id === previous.id && item.pid === previous.pid);
    return { windows, selected: selected ?? null };
  }
  const focused = incoming.find(item => item.focused);
  const selected = focused ? (windows.includes(focused) ? focused : null) : windows[0];
  return { windows, selected: selected ?? null };
}
