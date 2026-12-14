import { create } from "zustand";

// Only the active Explorer viewer may put a control in the window's tab strip.
// React 19 cleans up the old ref when the strip changes surface.
export const useExplorerDetachHost = create<{ host: HTMLElement | null }>(() => ({ host: null }));

export function registerExplorerDetachHost(host: HTMLSpanElement | null) {
  if (!host) return;
  useExplorerDetachHost.setState({ host });
  return () => {
    if (useExplorerDetachHost.getState().host === host) {
      useExplorerDetachHost.setState({ host: null });
    }
  };
}
