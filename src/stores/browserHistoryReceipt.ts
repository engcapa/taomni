import type { BrowserAction, BrowserApplyResult } from "../lib/ipc/browser";
import type { BrowserStoreState } from "./browserStore";

type HistoryAction = Extract<BrowserAction, { type: "back" | "forward" }>;
type Owner = Pick<BrowserStoreState, "status" | "mountId" | "leaseId" | "epoch" | "windowLabel" | "groupId" | "identityBinding" | "snapshot">;

export function isHistoryAction(action: BrowserAction): action is HistoryAction {
  return action.type === "back" || action.type === "forward";
}

/** A reply is only a submission receipt, never proof of a document commit. */
export function confirmsHistoryRequest(reply: BrowserApplyResult): boolean {
  const meta = reply.result;
  return reply.accepted === true && typeof meta === "object" && meta !== null && "requested" in meta && meta.requested === true;
}

/** Never move a notice to the first remaining tab, a new generation, or the
 * next document in the same tab while the original SDK request was pending. */
export function ownsHistoryNotice(before: Owner, now: Owner, action: HistoryAction): boolean {
  if (before.status !== "ready" || now.status !== "ready" || !before.leaseId || !before.mountId ||
      before.leaseId !== now.leaseId || before.mountId !== now.mountId || before.epoch !== now.epoch ||
      before.groupId !== now.groupId || before.windowLabel !== now.windowLabel) return false;
  const oldBinding = before.identityBinding, newBinding = now.identityBinding;
  if (oldBinding?.generation !== newBinding?.generation || oldBinding?.context.contextId !== newBinding?.context.contextId ||
      oldBinding?.context.generation !== newBinding?.context.generation || oldBinding?.context.kind !== newBinding?.context.kind ||
      oldBinding?.context.identityId !== newBinding?.context.identityId) return false;
  const original = before.snapshot?.group, current = now.snapshot?.group;
  if (original?.id !== before.groupId || current?.id !== now.groupId ||
      original?.activeTabId !== action.tabId || current?.activeTabId !== action.tabId) return false;
  const previous = original?.tabs.find((t) => t.id === action.tabId), tab = current?.tabs.find((t) => t.id === action.tabId);
  return previous?.kind === "web" && tab?.kind === "web" && previous.navId === tab.navId &&
    previous.committedUrl === tab.committedUrl && previous.pendingUrl === tab.pendingUrl;
}
