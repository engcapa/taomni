import { describe, expect, it } from "vitest";
import type {
  BrowserChange,
  BrowserDownloadTask,
  BrowserFindDelta,
  BrowserSnapshot,
  BrowserTab,
} from "../ipc/browser";
import {
  activeTabOf,
  projectionFromSnapshot,
  reconcileFind,
  reduceBrowserChange,
  type BrowserProjection,
} from "./browserChangeReducer";

function tab(overrides: Partial<BrowserTab> = {}): BrowserTab {
  return {
    id: "tab-1",
    kind: "web",
    order: 0,
    pinned: false,
    title: "Page A",
    committedUrl: "https://example.test/a",
    pendingUrl: null,
    navId: 2,
    phase: "ready",
    canGoBack: false,
    canGoForward: false,
    zoom: 1,
    ...overrides,
  };
}

function snapshot(overrides: Partial<BrowserSnapshot> = {}): BrowserSnapshot {
  return {
    revision: 5,
    group: { id: "group-main", windowLabel: "main", activeTabId: "tab-1", tabs: [tab()] },
    pendingRestore: null,
    downloads: [],
    offers: [],
    decisions: [],
    ...overrides,
  };
}

function projection(overrides: Partial<BrowserSnapshot> = {}, rev = 5): BrowserProjection {
  return projectionFromSnapshot(snapshot({ revision: rev, ...overrides }));
}

function change(overrides: Partial<BrowserChange>): BrowserChange {
  return {
    epoch: 7,
    groupId: "group-main",
    revision: 6,
    kind: "tab",
    tabId: "tab-1",
    navId: 2,
    delta: tab(),
    ...overrides,
  };
}

function downloadTask(overrides: Partial<BrowserDownloadTask> = {}): BrowserDownloadTask {
  return {
    id: "task-1",
    fileName: "guide.zip",
    state: "downloading",
    receivedBytes: 10,
    totalBytes: 100,
    percent: 10,
    verifier: { kind: "etag", value: "v1" },
    canPause: true,
    canResume: false,
    canCancel: true,
    canRetry: false,
    canCleanup: false,
    route: "app",
    routeChanged: false,
    restarted: false,
    createdAt: 1,
    updatedAt: 1,
    version: 1,
    ...overrides,
  };
}

describe("reduceBrowserChange", () => {
  it("ignores events from another epoch or group", () => {
    const current = projection();
    expect(reduceBrowserChange(current, change({ epoch: 6 }), 7, "group-main")).toEqual({ action: "ignore" });
    expect(reduceBrowserChange(current, change({ groupId: "group-other" }), 7, "group-main")).toEqual({ action: "ignore" });
  });

  it("applies newer snapshots and drops duplicate/older snapshots", () => {
    const current = projection();
    const newer = snapshot({ revision: 8, group: { ...snapshot().group, activeTabId: "tab-2", tabs: [tab({ id: "tab-2" })] } });
    const applied = reduceBrowserChange(current, change({ kind: "snapshot", revision: 8, delta: newer }), 7, "group-main");
    expect(applied.action).toBe("apply");
    if (applied.action === "apply") expect(applied.projection.revision).toBe(8);
    expect(reduceBrowserChange(current, change({ kind: "snapshot", revision: 5, delta: snapshot() }), 7, "group-main")).toEqual({ action: "ignore" });
    expect(reduceBrowserChange(current, change({ kind: "snapshot", revision: 4, delta: snapshot({ revision: 4 }) }), 7, "group-main")).toEqual({ action: "ignore" });
  });

  it("applies the next revision tab delta and advances the projected tab", () => {
    const current = projection();
    const next = tab({ title: "Page A loaded", phase: "ready" });
    const outcome = reduceBrowserChange(current, change({ revision: 6, delta: next }), 7, "group-main");
    expect(outcome.action).toBe("apply");
    if (outcome.action === "apply") {
      expect(outcome.projection.revision).toBe(6);
      expect(activeTabOf(outcome.projection.snapshot)?.title).toBe("Page A loaded");
    }
  });

  it("drops duplicate revisions and re-reads the snapshot on a revision gap", () => {
    const current = projection();
    expect(reduceBrowserChange(current, change({ revision: 5, delta: tab({ title: "stale" }) }), 7, "group-main")).toEqual({ action: "ignore" });
    expect(reduceBrowserChange(current, change({ revision: 3, delta: tab({ title: "older" }) }), 7, "group-main")).toEqual({ action: "ignore" });
    expect(reduceBrowserChange(current, change({ revision: 9, delta: tab() }), 7, "group-main")).toEqual({ action: "refresh" });
  });

  it("drops late events from a superseded navigation but advances the revision", () => {
    const current = projection({}, 5);
    const outcome = reduceBrowserChange(current, change({ revision: 6, navId: 1, delta: tab({ navId: 1, title: "Old nav" }) }), 7, "group-main");
    expect(outcome.action).toBe("apply");
    if (outcome.action === "apply") {
      expect(outcome.projection.revision).toBe(6);
      expect(activeTabOf(outcome.projection.snapshot)?.title).toBe("Page A");
      expect(outcome.projection.snapshot?.group.tabs[0].navId).toBe(2);
    }
  });

  it("re-reads when a tab delta references an unknown tab", () => {
    const current = projection();
    const outcome = reduceBrowserChange(current, change({ revision: 6, tabId: "ghost", delta: tab({ id: "ghost" }) }), 7, "group-main");
    expect(outcome).toEqual({ action: "refresh" });
  });

  it("applies download deltas without requiring revision continuity", () => {
    const current = projection({}, 5);
    const task = downloadTask({ version: 2, receivedBytes: 40, percent: 40 });
    // Same session revision as the projection: still applied (independent task version).
    const sameRevision = reduceBrowserChange(current, change({ kind: "download", revision: 5, delta: { task } }), 7, "group-main");
    expect(sameRevision.action).toBe("apply");
    if (sameRevision.action === "apply") {
      expect(sameRevision.projection.revision).toBe(5);
      expect(sameRevision.projection.snapshot?.downloads[0].receivedBytes).toBe(40);
    }
    // Arbitrary revision jumps (older new event) are accepted for downloads.
    const olderRevision = reduceBrowserChange(current, change({ kind: "download", revision: 2, delta: { task: downloadTask({ version: 2, receivedBytes: 60 }) } }), 7, "group-main");
    expect(olderRevision.action).toBe("apply");
    if (olderRevision.action === "apply") {
      expect(olderRevision.projection.snapshot?.downloads[0].receivedBytes).toBe(60);
      expect(olderRevision.projection.revision).toBe(5);
    }
  });

  it("drops out-of-order download task versions but keeps offers/decisions idempotent", () => {
    const base = projection({ downloads: [downloadTask({ version: 3, receivedBytes: 70 })] });
    const stale = reduceBrowserChange(base, change({
      kind: "download",
      revision: 5,
      delta: { task: downloadTask({ version: 2, receivedBytes: 20 }) },
    }), 7, "group-main");
    expect(stale.action).toBe("apply");
    if (stale.action === "apply") {
      expect(stale.projection.snapshot?.downloads[0].receivedBytes).toBe(70);
    }
    const removed = reduceBrowserChange(base, change({
      kind: "download",
      revision: 5,
      delta: { task: downloadTask({ version: 4, receivedBytes: 90 }), removedTaskId: "task-other" },
    }), 7, "group-main");
    expect(removed.action).toBe("apply");
    if (removed.action === "apply") {
      expect(removed.projection.snapshot?.downloads[0].receivedBytes).toBe(90);
    }
  });

  it("applies find results even after the session revision advanced, without bumping it", () => {
    const emptyFind: BrowserFindDelta = { tabId: "tab-1", navId: 2, query: "", matches: 0, current: 0, failed: false };
    const current: BrowserProjection = { ...projection({}, 9), find: emptyFind };
    const delta: BrowserFindDelta = { tabId: "tab-1", navId: 2, query: "page", matches: 3, current: 1, failed: false };
    const outcome = reduceBrowserChange(current, change({ kind: "find", revision: 9, tabId: "tab-1", navId: 2, delta }), 7, "group-main");
    expect(outcome.action).toBe("apply");
    if (outcome.action === "apply") {
      expect(outcome.projection.find).toEqual(delta);
      expect(outcome.projection.revision).toBe(9);
    }
    // A late find result for an old navigation is ignored.
    const staleNav = reduceBrowserChange(current, change({ kind: "find", revision: 9, tabId: "tab-1", navId: 1, delta: { ...delta, navId: 1 } }), 7, "group-main");
    expect(staleNav).toEqual({ action: "ignore" });
    // A clear closes the projection; a late result after closing does not reopen it.
    const clear: BrowserFindDelta = { tabId: "tab-1", navId: 2, query: "", matches: 0, current: 0, failed: false };
    const closed = reduceBrowserChange({ ...current, find: delta }, change({ kind: "find", revision: 9, tabId: "tab-1", navId: 2, delta: clear }), 7, "group-main");
    expect(closed.action).toBe("apply");
    if (closed.action === "apply") expect(closed.projection.find).toBeNull();
    const late = reduceBrowserChange({ ...current, find: null }, change({ kind: "find", revision: 9, tabId: "tab-1", navId: 2, delta }), 7, "group-main");
    expect(late).toEqual({ action: "ignore" });
  });

  it("clears find state when a tab navigates or closes", () => {
    const find: BrowserFindDelta = { tabId: "tab-1", navId: 2, query: "page", matches: 2, current: 1, failed: false };
    const current: BrowserProjection = { revision: 5, snapshot: snapshot(), find };
    const navigated = reduceBrowserChange(current, change({ revision: 6, navId: 3, delta: tab({ navId: 3, phase: "loading", pendingUrl: "https://example.test/b" }) }), 7, "group-main");
    expect(navigated.action).toBe("apply");
    if (navigated.action === "apply") expect(navigated.projection.find).toBeNull();

    expect(reconcileFind(find, snapshot({ group: { ...snapshot().group, activeTabId: "tab-1", tabs: [tab({ phase: "failed" })] } }))).toBeNull();
    expect(reconcileFind(find, snapshot({ group: { ...snapshot().group, activeTabId: "tab-2", tabs: [tab()] } }))).toBeNull();
    expect(reconcileFind(find, snapshot())).toEqual(find);
  });

  it("emits notices without bumping the session revision", () => {
    const current = projection({}, 9);
    const outcome = reduceBrowserChange(current, change({ kind: "notice", revision: 9, delta: { code: "popup-blocked", tabId: "tab-1" } }), 7, "group-main");
    expect(outcome.action).toBe("apply");
    if (outcome.action === "apply") {
      expect(outcome.notice).toEqual({ code: "popup-blocked", tabId: "tab-1" });
      expect(outcome.projection.revision).toBe(9);
      expect(outcome.projection.snapshot).toBe(current.snapshot);
    }
  });

  it("re-reads on unknown event kinds", () => {
    const current = projection();
    expect(reduceBrowserChange(current, change({ kind: "mystery", revision: 6, delta: {} }), 7, "group-main")).toEqual({ action: "refresh" });
  });
});
