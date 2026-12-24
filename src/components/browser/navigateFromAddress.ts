import { nextBrowserRequestId, type BrowserApplyResult, type BrowserTab } from "../../lib/ipc/browser";
import { runBrowserAction, useBrowserStore, type BrowserStoreState } from "../../stores/browserStore";

/** A completed IPC call can outlive the editing window, lease, identity or tab. */
export function stillOwnsAddress(before: BrowserStoreState, tabId: string): boolean {
  const now = useBrowserStore.getState();
  const group = now.snapshot?.group;
  return !!before.leaseId && now.status === "ready" && now.leaseId === before.leaseId
    && now.epoch === before.epoch && now.mountId === before.mountId
    && now.groupId === before.groupId && now.windowLabel === before.windowLabel
    && now.identityBinding === before.identityBinding && !now.identitySwitch
    && !!group && group.id === now.groupId && group.windowLabel === now.windowLabel
    && group.activeTabId === tabId;
}

export function stableAddressSource(tab: BrowserTab, source: BrowserTab | undefined): boolean {
  return !!source && source.kind === "web" && tab.kind === "web"
    && (tab.phase === "blank" || tab.phase === "ready") && source.phase === tab.phase
    && tab.pendingUrl === null && source.pendingUrl === null
    && source.committedUrl === tab.committedUrl && source.navId === tab.navId;
}

/** Reject missing, structured or in-flight outcomes. Only an exact Core
 * pre-mutation revision conflict can be retried against a newer projection. */
export function addressConflictRevision(
  tab: BrowserTab, before: BrowserStoreState, result: BrowserApplyResult | null, current: () => boolean,
): number | undefined {
  if (!result || result.accepted || result.operationId !== undefined || result.result !== undefined
    || result.revision <= before.revision || !current() || !stillOwnsAddress(before, tab.id)) return undefined;
  const after = useBrowserStore.getState();
  if (!after.snapshot || after.snapshot.revision < result.revision || after.revision !== after.snapshot.revision
    || !stableAddressSource(tab, before.snapshot?.group.tabs.find((item) => item.id === tab.id))
    || !stableAddressSource(tab, after.snapshot.group.tabs.find((item) => item.id === tab.id))) return undefined;
  return after.revision;
}

/** Only Core's exact pre-mutation revision conflict is retryable. A refusal containing
 * an operation/result, a missing reply, or a changed source is never a replay signal. */
export async function navigateFromAddress(tab: BrowserTab, url: string, current: () => boolean): Promise<boolean> {
  const before = useBrowserStore.getState();
  if (!stillOwnsAddress(before, tab.id)) return false;
  const action = { type: "navigate", tabId: tab.id, url } as const;
  const requestId = nextBrowserRequestId("navigate");
  const result = await runBrowserAction(action, { requestId, baseRevision: before.revision });
  if (!result || result.accepted) return result?.accepted === true;
  const revision = addressConflictRevision(tab, before, result, current);
  if (revision === undefined) return false;
  // Both projections still show the same committed page or the same blank placeholder.
  // Never recover a download, authorization failure, transport failure or in-flight load here.
  return (await runBrowserAction(action, { requestId, baseRevision: revision }))?.accepted === true;
}
