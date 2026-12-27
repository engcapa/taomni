import type { BrowserAction, BrowserDownloadDelta, BrowserSnapshot } from "../../lib/ipc/browser";
import type { BrowserStubState } from "./browserStubState";

// Older preview records belonged to the single main window. Never infer a
// successor from the currently focused tab or broadcast to every renderer.
export const downloadOwner = (state: BrowserStubState, id: string): string =>
  state.downloadOwners?.[id] ?? "main";

export function setDownloadOwner(state: BrowserStubState, id: string, owner: string): void {
  (state.downloadOwners ??= {})[id] = owner;
}

export function transferDownloadOwners(state: BrowserStubState, source: string, target: string): void {
  for (const id of liveIds(state)) {
    if (downloadOwner(state, id) === source) setDownloadOwner(state, id, target);
  }
}

function liveIds(state: BrowserStubState): Set<string> {
  return new Set([
    ...state.downloads.map((v) => v.id), ...state.offers.map((v) => v.offerId),
    ...state.decisions.map((v) => v.decisionId),
  ]);
}

export function pruneDownloadOwners(state: BrowserStubState): void {
  const live = liveIds(state);
  for (const id of Object.keys(state.downloadOwners ?? {})) {
    if (!live.has(id)) delete state.downloadOwners![id];
  }
}

export function windowDownloads(state: BrowserStubState, owner: string):
Pick<BrowserSnapshot, "downloads" | "offers" | "decisions"> {
  return {
    downloads: state.downloads.filter((t) => downloadOwner(state, t.id) === owner).map((t) => ({ ...t })),
    offers: state.offers.filter((o) => downloadOwner(state, o.offerId) === owner).map((o) => ({ ...o })),
    decisions: state.decisions.filter((d) => downloadOwner(state, d.decisionId) === owner).map((d) => ({ ...d })),
  };
}

export function downloadDeltaOwner(state: BrowserStubState, delta: BrowserDownloadDelta): string | undefined {
  const ids = [delta.task?.id, delta.offer?.offerId, delta.decision?.decisionId, delta.removedOfferId,
    delta.removedTaskId, delta.removedDecisionId].filter((v): v is string => !!v);
  const owners = new Set(ids.map((id) => downloadOwner(state, id)));
  return owners.size === 1 ? owners.values().next().value : undefined;
}

export function downloadActionOwner(state: BrowserStubState, action: BrowserAction): string | undefined {
  if (!action.type.startsWith("download.")) return undefined;
  if ("taskId" in action) return downloadOwner(state, action.taskId);
  if ("offerId" in action) return downloadOwner(state, action.offerId);
  if ("decisionId" in action) return downloadOwner(state, action.decisionId);
  return undefined;
}
