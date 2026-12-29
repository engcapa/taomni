/** A main group that has given away its last tab can already be receiving
 * the group back when the deferred navigation fires. Let Core choose the
 * winning lease under the same lock as the transfer. */
import type { BrowserStoreState } from "../../stores/browserStore";
import { browserRetireEmptyMain } from "../ipc/browser";
import { draftLocation, sameDraftLocation } from "./addressHandoffOwnership";

interface MainNavigation {
  activeSideTab: string;
  setActiveSideTab(tab: "sessions"): void;
}

const retiring = new Set<string>();
let incoming = 0;

export function noteMainBrowserOpen(): void {
  incoming++;
}

export async function retireEmptyMain(
  read: () => BrowserStoreState,
  navigation: () => MainNavigation,
): Promise<void> {
  const state = read();
  const { leaseId, epoch, groupId, windowLabel } = state;
  if (state.status !== "ready" || windowLabel !== "main" || !leaseId || !groupId || state.transfer
    || state.snapshot?.group.id !== groupId || state.snapshot.group.tabs.length
    || navigation().activeSideTab !== "browser" || retiring.has(leaseId)) return;
  const owner = draftLocation(state);
  const request = incoming;
  retiring.add(leaseId);
  try {
    const released = await browserRetireEmptyMain({ leaseId, epoch, groupId }).catch(() => false);
    const current = read();
    if (!sameDraftLocation(owner, current) || current.status !== "ready") return;
    if (released !== true) {
      // A returning group, a pending move or a lost response must never
      // cause an unconditional release of a different native owner.
      await current.refreshBrowserSnapshot();
      return;
    }
    // Detach listeners synchronously. The old lease was already released.
    // An open that raced the reply needs a fresh mount and measurement,
    // even if the foreground rail never changed.
    const reveal = request !== incoming || !!current.snapshot?.group.tabs.length;
    void current.releaseBrowser();
    const app = navigation();
    if (app.activeSideTab !== "browser") return;
    if (reveal) void read().mountBrowser();
    else app.setActiveSideTab("sessions");
  } finally {
    retiring.delete(leaseId);
  }
}
