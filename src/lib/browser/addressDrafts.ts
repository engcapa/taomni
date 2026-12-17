import type { BrowserSnapshot } from "../ipc/browser";
import { peekOrTakeAddressDraftForTransfer } from "./localHtmlTransferState";

/** Absorb handed-off address drafts once when moved tabs appear in a snapshot. */
export function withTransferredAddressDrafts(
  base: Readonly<Record<string, string>>,
  snapshot: BrowserSnapshot | null,
): Record<string, string> {
  if (!snapshot) return base as Record<string, string>;
  let next: Record<string, string> | null = null;
  for (const tab of snapshot.group.tabs) {
    const text = peekOrTakeAddressDraftForTransfer(tab.id, base[tab.id] !== undefined, {
      windowLabel: snapshot.group.windowLabel,
      groupId: snapshot.group.id,
    });
    if (text === null) continue;
    next ??= { ...base };
    next[tab.id] = text;
  }
  return next ?? (base as Record<string, string>);
}
