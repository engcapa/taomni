import { nextBrowserRequestId, type BrowserTab } from "../../lib/ipc/browser";
import { runBrowserAction, useBrowserStore } from "../../stores/browserStore";

/** Typing into a blank placeholder can claim it just before Enter reaches
 * Core. Only an explicit revision conflict guarantees nothing was loaded.
 * Keep the request id so Core can also deduplicate the retry. */
export async function navigateFromAddress(tab: BrowserTab, url: string, current: () => boolean) {
  const before = useBrowserStore.getState();
  const action = { type: "navigate", tabId: tab.id, url } as const;
  const requestId = nextBrowserRequestId("navigate");
  const result = await runBrowserAction(action, { requestId });
  if (!result || result.accepted || result.revision <= before.revision
    || tab.phase !== "blank" || !current()) return;

  // applyBrowserAction refreshes on conflict. Do not replay a stale command
  // if that refresh failed, or ownership or the visible document changed.
  const after = useBrowserStore.getState();
  const group = after.snapshot?.group;
  if (!before.leaseId || after.status !== "ready" || after.revision < result.revision
    || after.leaseId !== before.leaseId || after.epoch !== before.epoch
    || after.groupId !== before.groupId || group?.activeTabId !== tab.id) return;
  const target = group.tabs.find((item) => item.id === tab.id);
  if (target?.kind !== "web" || target.phase !== "blank" || target.navId !== tab.navId) return;
  await runBrowserAction(action, { requestId });
}
