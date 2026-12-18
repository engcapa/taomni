/**
 * Pure projection reducer for `browser://change` events (contract §1).
 *
 * Ordering rules enforced here:
 *  - a snapshot replaces the projection only when its revision is newer;
 *  - non-snapshot events with an older or duplicate revision are dropped;
 *  - an old `navId` for an existing tab is dropped without applying stale state;
 *  - a revision gap asks the caller to re-read `browser_snapshot` instead of
 *    applying a delta it cannot trust.
 */
import type {
  BrowserChange,
  BrowserDownloadDelta,
  BrowserFindDelta,
  BrowserNoticeDelta,
  BrowserSnapshot,
  BrowserTab,
  BrowserTabSnapshot,
} from "../ipc/browser";

export interface BrowserProjection {
  revision: number;
  snapshot: BrowserSnapshot | null;
  find: BrowserFindDelta | null;
}

export type BrowserChangeOutcome =
  | { action: "ignore" }
  | { action: "refresh" }
  | {
      action: "apply";
      projection: BrowserProjection;
      refreshAfter?: boolean;
      notice?: BrowserNoticeDelta;
    };

export function activeTabOf(snapshot: BrowserSnapshot | null | undefined): BrowserTab | null {
  if (!snapshot) return null;
  const activeId = snapshot.group.activeTabId;
  if (activeId) {
    const tab = snapshot.group.tabs.find((item) => item.id === activeId);
    if (tab) return tab;
  }
  return snapshot.group.tabs[0] ?? null;
}

export function orderedTabs(snapshot: BrowserSnapshot | null | undefined): BrowserTab[] {
  if (!snapshot) return [];
  return [...snapshot.group.tabs].sort((a, b) => a.order - b.order);
}

function sortTabs(tabs: BrowserTab[]): BrowserTab[] {
  return [...tabs].sort((a, b) => a.order - b.order);
}

/** Drop find state that no longer belongs to the visible tab/navigation. */
export function reconcileFind(find: BrowserFindDelta | null, snapshot: BrowserSnapshot | null): BrowserFindDelta | null {
  if (!find || !snapshot) return null;
  const tab = snapshot.group.tabs.find((item) => item.id === find.tabId);
  if (!tab) return null;
  if (tab.navId !== find.navId) return null;
  if (tab.phase === "blank" || tab.phase === "failed" || tab.phase === "crashed") return null;
  if (snapshot.group.activeTabId && snapshot.group.activeTabId !== find.tabId) return null;
  return find;
}

function asSnapshot(value: unknown): BrowserSnapshot | null {
  if (!value || typeof value !== "object") return null;
  const candidate = value as Partial<BrowserSnapshot>;
  if (typeof candidate.revision !== "number") return null;
  if (!candidate.group || !Array.isArray(candidate.group.tabs)) return null;
  if (!Array.isArray(candidate.downloads) || !Array.isArray(candidate.offers) || !Array.isArray(candidate.decisions)) return null;
  return candidate as BrowserSnapshot;
}

function asTab(value: unknown): BrowserTabSnapshot | null {
  if (!value || typeof value !== "object") return null;
  const candidate = value as Partial<BrowserTabSnapshot>;
  if (typeof candidate.id !== "string" || typeof candidate.navId !== "number") return null;
  if (typeof candidate.phase !== "string" || typeof candidate.order !== "number") return null;
  return candidate as BrowserTabSnapshot;
}

function applyDownloadDelta(snapshot: BrowserSnapshot, delta: BrowserDownloadDelta): BrowserSnapshot {
  let downloads = snapshot.downloads;
  let offers = snapshot.offers;
  let decisions = snapshot.decisions;
  if (delta.task) {
    const task = delta.task;
    const existing = downloads.find((item) => item.id === task.id);
    // Download tasks carry their own `version`; out-of-order progress is dropped.
    if (existing && typeof task.version === "number" && typeof existing.version === "number" && task.version < existing.version) {
      // stale task delta: ignore it, keep other fields of the event.
    } else {
      downloads = existing
        ? downloads.map((item) => (item.id === task.id ? task : item))
        : [task, ...downloads];
    }
  }
  if (delta.removedTaskId) {
    downloads = downloads.filter((item) => item.id !== delta.removedTaskId);
  }
  if (delta.offer) {
    const offer = delta.offer;
    offers = offers.some((item) => item.offerId === offer.offerId)
      ? offers.map((item) => (item.offerId === offer.offerId ? offer : item))
      : [...offers, offer];
  }
  if (delta.removedOfferId) {
    offers = offers.filter((item) => item.offerId !== delta.removedOfferId);
  }
  if (delta.decision) {
    const decision = delta.decision;
    decisions = decisions.some((item) => item.decisionId === decision.decisionId)
      ? decisions.map((item) => (item.decisionId === decision.decisionId ? decision : item))
      : [...decisions, decision];
  }
  if (delta.removedDecisionId) {
    decisions = decisions.filter((item) => item.decisionId !== delta.removedDecisionId);
  }
  return { ...snapshot, downloads, offers, decisions };
}

function asFindDelta(value: unknown): BrowserFindDelta | null {
  if (!value || typeof value !== "object") return null;
  const candidate = value as Partial<BrowserFindDelta>;
  if (typeof candidate.tabId !== "string" || typeof candidate.navId !== "number") return null;
  if (typeof candidate.matches !== "number") return null;
  return candidate as BrowserFindDelta;
}

function advanceOnly(current: BrowserProjection, revision: number): BrowserChangeOutcome {
  return { action: "apply", projection: { ...current, revision } };
}

/**
 * Reduce one change against the current projection. Never mutates inputs.
 */
export function reduceBrowserChange(current: BrowserProjection, change: BrowserChange, currentEpoch: number, currentGroupId: string | null): BrowserChangeOutcome {
  if (change.epoch !== currentEpoch) return { action: "ignore" };
  if (currentGroupId && change.groupId && change.groupId !== currentGroupId) return { action: "ignore" };
  if (!current.snapshot) return { action: "refresh" };

  if (change.kind === "snapshot") {
    const next = asSnapshot(change.delta);
    if (!next) return { action: "refresh" };
    if (current.snapshot && next.revision <= current.revision) {
      // A snapshot at the same revision can still carry the initial state after
      // a remount; ignore it because the projection is already authoritative.
      return { action: "ignore" };
    }
    return {
      action: "apply",
      projection: {
        revision: next.revision,
        snapshot: next,
        find: reconcileFind(current.find, next),
      },
    };
  }

  // Download tasks, find results and notices have their own lifecycle and do
  // not participate in session revision ordering (design §5.1/§7): download
  // tasks use per-task `version`, find is transient UI state and notices can
  // repeat at the same session revision. Handle them before revision checks.
  if (change.kind === "download") {
    const delta = (change.delta ?? {}) as BrowserDownloadDelta;
    const snapshot = applyDownloadDelta(current.snapshot, delta);
    return {
      action: "apply",
      projection: {
        revision: Math.max(current.revision, change.revision),
        snapshot,
        find: current.find,
      },
    };
  }

  if (change.kind === "find") {
    const delta = asFindDelta(change.delta);
    if (!delta) return { action: "ignore" };
    const cleared = (delta.query ?? "") === "" && delta.matches === 0 && delta.current === 0;
    if (cleared) {
      // A clear for the active tab closes the find projection; a late clear
      // for another tab must not close the bar here.
      if (!current.find || current.find.tabId !== delta.tabId) return { action: "ignore" };
      return {
        action: "apply",
        projection: { revision: current.revision, snapshot: current.snapshot, find: null },
      };
    }
    if (!current.find) return { action: "ignore" };
    const tab = current.snapshot.group.tabs.find((item) => item.id === delta.tabId);
    if (!tab || tab.navId !== delta.navId) return { action: "ignore" };
    if (current.snapshot.group.activeTabId && current.snapshot.group.activeTabId !== delta.tabId) {
      return { action: "ignore" };
    }
    return {
      action: "apply",
      projection: {
        revision: current.revision,
        snapshot: current.snapshot,
        find: delta,
      },
    };
  }

  if (change.kind === "notice") {
    const delta = (change.delta ?? {}) as BrowserNoticeDelta;
    return {
      action: "apply",
      projection: { ...current },
      notice: delta,
    };
  }

  if (change.revision <= current.revision) {
    // Duplicate/older event, including the echo of our own apply.
    return { action: "ignore" };
  }
  if (change.revision > current.revision + 1) {
    // A revision went missing; re-read the snapshot rather than guessing.
    return { action: "refresh" };
  }

  if (change.kind === "tab") {
    const delta = asTab(change.delta);
    if (!delta) return { action: "refresh" };
    const tabId = change.tabId ?? delta.id;
    if (tabId !== delta.id) return { action: "refresh" };
    const existing = current.snapshot.group.tabs.find((tab) => tab.id === delta.id);
    if (!existing) return { action: "refresh" };
    if (change.navId !== undefined && delta.navId < existing.navId) {
      // Late event from a superseded navigation: advance revision but keep state.
      return advanceOnly(current, change.revision);
    }
    if (delta.navId < existing.navId) {
      return advanceOnly(current, change.revision);
    }
    // Both Core and the preview host send a full tab snapshot. Core omits
    // cleared optional fields, including the error that hides a failed WebView.
    const tabs = sortTabs(current.snapshot.group.tabs.map((tab) => (tab.id === delta.id ? delta : tab)));
    const snapshot: BrowserSnapshot = {
      ...current.snapshot,
      group: { ...current.snapshot.group, tabs },
    };
    return {
      action: "apply",
      projection: {
        revision: change.revision,
        snapshot,
        find: reconcileFind(current.find, snapshot),
      },
    };
  }

  // Unknown event kind: re-read rather than diverge.
  return { action: "refresh" };
}

/** Build a fresh projection from a snapshot read. */
export function projectionFromSnapshot(snapshot: BrowserSnapshot, find: BrowserFindDelta | null = null): BrowserProjection {
  return { revision: snapshot.revision, snapshot, find: reconcileFind(find, snapshot) };
}
