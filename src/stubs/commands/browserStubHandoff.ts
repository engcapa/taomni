import { BROWSER_CHANGE_EVENT, type BrowserTransferOwner, type BrowserTransferTarget } from "../../lib/ipc/browser";
import { emitTo } from "../tauri-event";
import { stubTransferTerminals } from "./browserStubClose";
import type { BrowserStubState } from "./browserStubState";

interface Delivery {
  group: string;
  label: string;
  lease?: string;
  drafts: Record<string, string>;
  expires: number;
}

type Host = Window & { browserHandoffs?: Map<string, Delivery> };

// Preview popups have independent globals. Keep text in the same-origin
// opener, and send only the transfer id through the event transport.
export function previewMailbox(host: Host): Map<string, Delivery> {
  const main = (host.opener ?? host) as Host;
  const map = main.browserHandoffs ??= new Map<string, Delivery>();
  for (const [id, entry] of map) if (entry.expires <= Date.now()) map.delete(id);
  return map;
}

export function pendingHandoffs(label: string, group: string, lease: string): string[] {
  const ids: string[] = [];
  for (const [id, entry] of previewMailbox(window)) {
    if (entry.label !== label || entry.group !== group || (entry.lease && entry.lease !== lease)) continue;
    entry.lease = lease;
    ids.push(id);
  }
  return ids;
}

export function acknowledgeTransfer(
  state: BrowserStubState,
  label: string,
  { transferId, leaseId, epoch, drafts }: BrowserTransferOwner & { drafts: Record<string, string> },
): boolean {
  const terminal = stubTransferTerminals.get(transferId);
  if (!terminal?.committed || terminal.acknowledged || terminal.sourceWindow !== label
    || terminal.sourceLeaseId !== leaseId || terminal.sourceEpoch !== epoch
    || !terminal.targetWindow || !terminal.targetGroupId
    || state.leases[label]?.leaseId !== leaseId) return false;
  const target = terminal.targetWindow;
  const group = state.groups[target];
  if (group?.id !== terminal.targetGroupId || Object.keys(drafts).some((tab) =>
    !terminal.movedTabIds?.includes(tab) || !group.tabs.some((item) => item.id === tab))) return false;
  terminal.acknowledged = true;
  if (!Object.keys(drafts).length) return true;
  const lease = state.leases[target];
  const map = previewMailbox(window);
  map.set(transferId, { label: target, group: group.id, lease: lease?.leaseId, drafts, expires: Date.now() + 30_000 });
  const host = window.opener ?? window;
  host.setTimeout(() => map.delete(transferId), 30_000);
  if (lease) void emitTo(target, BROWSER_CHANGE_EVENT, {
    kind: "address", groupId: group.id, epoch: lease.epoch, revision: state.revision, delta: { transferId },
  });
  return true;
}

export function pendingAddressTransfer(state: BrowserStubState, label: string, target: BrowserTransferTarget) {
  const lease = state.leases[label];
  const group = state.groups[label];
  if (!lease || !group || lease.leaseId !== target.leaseId || lease.epoch !== target.epoch
    || lease.groupId !== target.groupId || group.id !== target.groupId || group.activeTabId !== target.tabId
    || !group.tabs.some(item => item.id === target.tabId && item.kind === "web")) return null;
  for (const [id, entry] of [...previewMailbox(window)].reverse()) {
    if (entry.label === label && entry.lease === lease.leaseId && entry.group === group.id
      && Object.hasOwn(entry.drafts, target.tabId)) return id;
  }
  return null;
}

export function takeTransfer(state: BrowserStubState, label: string, owner: BrowserTransferOwner) {
  const lease = state.leases[label];
  const map = previewMailbox(window);
  const entry = map.get(owner.transferId);
  if (!entry || !lease || lease.leaseId !== owner.leaseId || lease.epoch !== owner.epoch
    || entry.label !== label || entry.lease !== lease.leaseId || entry.group !== lease.groupId) return null;
  map.delete(owner.transferId);
  return Object.fromEntries(Object.entries(entry.drafts).filter(([id]) =>
    state.groups[label]?.tabs.some((tab) => tab.id === id)));
}
