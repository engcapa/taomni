import type {BrowserSnapshot} from "../lib/ipc/browser";
import type {BrowserNoticeItem} from "./browserStoreTypes";

const LIMIT = 8;
type Scope = NonNullable<BrowserNoticeItem["documentScope"]>;
function sameScope(a: Scope | undefined, b: Scope | undefined): boolean {
  return !!a && !!b && a.group === b.group && a.window === b.window && a.epoch === b.epoch && a.nav === b.nav;
}

/** Presentation only: never consume, recreate, approve or transfer a pending native decision. */
export function deliverNotice(existing: BrowserNoticeItem[], entry: BrowserNoticeItem, snapshot: BrowserSnapshot | null, epoch: number) {
  const passiveLocal = entry.code === "local-address-scope" && entry.detailId === "local-address-scope"
    && !entry.origin && !entry.action && !!entry.tabId;
  const tab = snapshot?.group.tabs.find(t=>t.id===entry.tabId && t.kind==="web");
  const scope = snapshot && tab && Number.isSafeInteger(tab.navId)
    ? {group:snapshot.group.id, window:snapshot.group.windowLabel, epoch, nav:tab.navId} : undefined;
  if (scope) entry={...entry,documentScope:scope};
  if (passiveLocal && scope) {
    const matching = existing.find(n=>n.code===entry.code && n.detailId===entry.detailId && n.tabId===entry.tabId
      && !n.action && !n.origin && sameScope(n.documentScope,scope));
    if (matching) {
      const next = existing.map(n=>n===matching?{...n, occurrences:Math.min(999,(n.occurrences ?? 1)+1),
        createdAt:Math.max(n.createdAt,entry.createdAt)}:n);
      return {id:matching.id, notices:next};
    }
    entry={...entry,occurrences:1};
  } else if (!passiveLocal) {
    const duplicate=existing.find(n=>n.code===entry.code && n.tabId===entry.tabId && n.detailId===entry.detailId
      && n.action===entry.action && n.origin===entry.origin
      && (sameScope(n.documentScope,scope) || (!entry.action && !entry.tabId && !n.documentScope && !scope))
      && entry.createdAt>=n.createdAt && entry.createdAt-n.createdAt<2000);
    if (duplicate) return {id:duplicate.id,notices:existing};
  }
  return {id:entry.id,notices:[...existing.slice(1-LIMIT),entry]};
}
