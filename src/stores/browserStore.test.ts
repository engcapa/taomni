import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  BrowserApplyResult,
  BrowserChange,
  BrowserMount,
  BrowserOpenRequestEvent,
  BrowserSnapshot,
  BrowserTab,
} from "../lib/ipc/browser";
import type {
  IdentityActivateResult,
  IdentityApplyResult,
  IdentityDirectorySnapshot,
} from "../lib/ipc/browserIdentity";

const harness = vi.hoisted(() => {
  const order: string[] = [];
  const handlers: {
    change?: (change: BrowserChange) => void;
    openRequest?: (event: BrowserOpenRequestEvent) => void;
    preferences?: (event: { revision: number }) => void;
    identityChange?: (event: { revision: number }) => void;
  } = {};
  const state = {
    mount: null as BrowserMount | null,
    applyResult: { accepted: true, revision: 5 } as BrowserApplyResult,
    applyError: null as unknown,
    snapshotResult: null as BrowserSnapshot | null,
    openCalls: [] as unknown[],
    applyCalls: [] as { action: unknown; baseRevision: number; leaseId: string; epoch: number }[],
    identityDirectory: {
      identities: [],
      defaultId: "idn-default",
      revision: 2,
    } as IdentityDirectorySnapshot,
    identityListCalls: 0,
    identityApplyResult: {
      accepted: true,
      conflict: false,
      requestId: "req-identity",
      directory: { identities: [], defaultId: "idn-default", revision: 3 },
    } as IdentityApplyResult,
    identityActivateCalls: [] as unknown[],
  };
  return { order, handlers, state };
});

vi.mock("../lib/ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/ipc/browser")>();
  return {
    ...actual,
    browserOpen: vi.fn(async (args: unknown) => {
      harness.order.push("open");
      harness.state.openCalls.push(args);
      if (!harness.state.mount) throw { code: "UNAVAILABLE", retryable: true };
      return harness.state.mount;
    }),
    browserApply: vi.fn(async (args: { action: unknown; baseRevision: number; leaseId: string; epoch: number }) => {
      harness.state.applyCalls.push(args);
      if (harness.state.applyError) throw harness.state.applyError;
      return harness.state.applyResult;
    }),
    browserSnapshot: vi.fn(async () => harness.state.snapshotResult),
    browserRelease: vi.fn(async () => {
      harness.order.push("release");
    }),
    browserTransferTake: vi.fn(async () => null),
    listenBrowserChanges: vi.fn(async (handler: (change: BrowserChange) => void) => {
      harness.order.push("listen-change");
      harness.handlers.change = handler;
      return () => {
        harness.handlers.change = undefined;
      };
    }),
    listenBrowserOpenRequests: vi.fn(async (handler: (event: BrowserOpenRequestEvent) => void) => {
      harness.order.push("listen-open");
      harness.handlers.openRequest = handler;
      return () => {
        harness.handlers.openRequest = undefined;
      };
    }),
    listenBrowserPreferences: vi.fn(async (handler: (event: { revision: number }) => void) => {
      harness.order.push("listen-prefs");
      harness.handlers.preferences = handler;
      return () => {
        harness.handlers.preferences = undefined;
      };
    }),
  };
});

vi.mock("../lib/ipc/browserIdentity", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/ipc/browserIdentity")>();
  return {
    ...actual,
    browserIdentityDraft: vi.fn(async()=>{}),
    browserIdentityList: vi.fn(async () => {
      harness.state.identityListCalls += 1;
      return harness.state.identityDirectory;
    }),
    browserIdentityApply: vi.fn(async () => harness.state.identityApplyResult),
    browserIdentityActivate: vi.fn(async (args: unknown) => {
      harness.state.identityActivateCalls.push(args);
      const current = harness.state.mount;
      if (!current) throw { code: "UNAVAILABLE", retryable: true };
      return {
        requestId: (args as { requestId: string }).requestId,
        binding: {
          mountId: current.leaseId,
          leaseId: "lease-identity",
          epoch: current.epoch,
          windowLabel: "main",
          groupId: current.groupId,
          generation: "gen-1",
          context: {
            kind: "regular",
            contextId: "regular-idn-work",
            generation: "gen-1",
            identityId: (args as { identityId: string }).identityId,
          },
        },
        snapshot: current.snapshot,
      } as IdentityActivateResult;
    }),
    listenBrowserIdentityChanges: vi.fn(async (handler: (event: { revision: number }) => void) => {
      harness.order.push("listen-identity");
      harness.handlers.identityChange = handler;
      return () => {
        harness.handlers.identityChange = undefined;
      };
    }),
  };
});

import {
  applyBrowserAction,
  applyLocalOpenGrant,
  browserOcclude,
  browserReleaseOcclusion,
  inFlightDownloadCount,
  installBrowserOcclusionObserver,
  mountBrowser,
  refreshBrowserSnapshot,
  releaseBrowser,
  reportBrowserLayout,
  resetBrowserStoreForTests,
  selectInFlightDownloadCount,
  setBrowserWindowHidden,
  tabShowsNativeView,
  useBrowserStore,
} from "./browserStore";
import type { BrowserBinding } from "../lib/ipc/browserIdentity";
import { BROWSER_PREFERENCES_CHANGED_EVENT } from "../lib/settingsNavigation";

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

function binding(overrides: Partial<BrowserBinding> = {}): BrowserBinding {
  return {
    mountId: "mount-main-1",
    leaseId: "lease-1",
    epoch: 7,
    windowLabel: "main",
    groupId: "group-main",
    generation: "gen-1",
    context: {
      kind: "regular",
      contextId: "regular-idn-default",
      generation: "gen-1",
      identityId: "idn-default",
    },
    ...overrides,
  };
}

function mount(overrides: Partial<BrowserSnapshot> = {}): BrowserMount {
  return {
    leaseId: "lease-1",
    epoch: 7,
    groupId: "group-main",
    caps: {
      isolated: false,
      routes: ["app"],
      persistentSites: false,
      liveMove: true,
      find: true,
      downloadKinds: ["managed-get"],
      engine: "test",
      limitations: [],
    },
    snapshot: snapshot(overrides),
  };
}

function emitChange(change: Partial<BrowserChange>): void {
  harness.handlers.change?.({
    epoch: 7,
    groupId: "group-main",
    revision: 6,
    kind: "tab",
    tabId: "tab-1",
    navId: 2,
    delta: tab(),
    ...change,
  } as BrowserChange);
}

describe("browserStore", () => {
  beforeEach(() => {
    resetBrowserStoreForTests();
    harness.order.length = 0;
    harness.state.mount = mount();
    harness.state.applyResult = { accepted: true, revision: 5 };
    harness.state.applyError = null;
    harness.state.snapshotResult = null;
    harness.state.openCalls = [];
    harness.state.applyCalls = [];
    harness.state.identityListCalls = 0;
    harness.state.identityActivateCalls = [];
    harness.state.identityDirectory = { identities: [], defaultId: "idn-default", revision: 2 };
  });

  afterEach(() => {
    resetBrowserStoreForTests();
    vi.restoreAllMocks();
  });

  it("recovers only the owned handoff announced after Core sampled mount.pendingHandoffs", async () => {
    const { browserOpen, browserTransferTake } = await import("../lib/ipc/browser");
    const take = vi.mocked(browserTransferTake).mockResolvedValue({ "tab-1": "draft.example/only-local" });
    const prepared = { ...mount(), pendingHandoffs: ["also-in-snapshot"] };
    vi.mocked(browserOpen).mockImplementationOnce(async () => {
      const address = (id: string, extra: Partial<BrowserChange> = {}) =>
        emitChange({ kind: "address", delta: { transferId: id }, ...extra });
      address("early");
      address("early");
      address("also-in-snapshot");
      address("wrong-group", { groupId: "other" });
      address("wrong-epoch", { epoch: 8 });
      address("no-group", { groupId: "" });
      address("bad-payload", { delta: null });
      expect(take).not.toHaveBeenCalled();
      return prepared;
    });
    await mountBrowser();
    expect(take.mock.calls.map(([args]) => args.transferId).sort()).toEqual(["also-in-snapshot", "early"]);
    for (const [args] of take.mock.calls) expect(args).toMatchObject({ leaseId: "lease-1", epoch: 7 });
    expect(useBrowserStore.getState().addressDrafts["tab-1"]).toBe("draft.example/only-local");
    const old = harness.handlers.change!;
    await releaseBrowser();
    await mountBrowser();
    take.mockClear();
    old({ kind: "address", groupId: "group-main", epoch: 7, revision: 7, delta: { transferId: "old-listener" } });
    expect(take).not.toHaveBeenCalled();
  });

  it("subscribes to changes and open requests before calling browser_open", async () => {
    const result = await mountBrowser();
    expect(result?.leaseId).toBe("lease-1");
    expect(harness.order.indexOf("listen-change")).toBeGreaterThanOrEqual(0);
    expect(harness.order.indexOf("listen-open")).toBeGreaterThanOrEqual(0);
    expect(harness.order.indexOf("listen-change")).toBeLessThan(harness.order.indexOf("open"));
    expect(harness.order.indexOf("listen-open")).toBeLessThan(harness.order.indexOf("open"));
    const state = useBrowserStore.getState();
    expect(state.status).toBe("ready");
    expect(state.epoch).toBe(7);
    expect(state.revision).toBe(5);
    expect(state.snapshot?.group.tabs).toHaveLength(1);
  });

  it("shows the native page when a new navigation omits the previous download policy error", async () => {
    await mountBrowser();
    const active = () => useBrowserStore.getState().snapshot!.group.tabs[0];
    emitChange({ revision: 6, delta: tab({
      phase: "failed", error: { code: "POLICY_DENIED", retryable: false },
    }) });
    expect(tabShowsNativeView(active())).toBe(false);
    emitChange({ revision: 7, navId: 3, delta: tab({ navId: 3, phase: "loading" }) });
    expect(active().error).toBeUndefined();
    expect(tabShowsNativeView(active())).toBe(true);
    emitChange({ revision: 8, navId: 3, delta: tab({ navId: 3, phase: "ready" }) });
    expect(tabShowsNativeView(active())).toBe(true);
  });

  it("drops stale epochs, duplicate revisions and superseded navigations, and re-reads on gaps", async () => {
    await mountBrowser();
    // Old epoch ignored.
    emitChange({ epoch: 6, revision: 6, delta: tab({ title: "Stale epoch" }) });
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Page A");
    // Duplicate/older revision ignored.
    emitChange({ revision: 5, delta: tab({ title: "Duplicate" }) });
    emitChange({ revision: 4, delta: tab({ title: "Older" }) });
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Page A");
    // Next revision applies.
    emitChange({ revision: 6, delta: tab({ title: "Page A loaded" }) });
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Page A loaded");
    expect(useBrowserStore.getState().revision).toBe(6);
    // Gap triggers a snapshot re-read.
    harness.state.snapshotResult = snapshot({ revision: 9, group: { ...snapshot().group, tabs: [tab({ title: "Resynced" })] } });
    emitChange({ revision: 8, delta: tab({ title: "Gap delta" }) });
    await vi.waitFor(() => expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Resynced"));
    expect(useBrowserStore.getState().revision).toBe(9);
    // Late event from a superseded navigation does not overwrite the tab.
    emitChange({ revision: 10, navId: 1, delta: tab({ navId: 1, title: "Old nav" }) });
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Resynced");
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].navId).toBe(2);
  });

  it("revokes the lease before clearing listeners on release", async () => {
    await mountBrowser();
    await releaseBrowser();
    expect(harness.order.at(-1)).toBe("release");
    expect(harness.handlers.change).toBeUndefined();
    expect(harness.handlers.openRequest).toBeUndefined();
    expect(useBrowserStore.getState().status).toBe("idle");
    expect(useBrowserStore.getState().leaseId).toBeNull();
  });

  it("reports layout with independent sequence and hides it on occlusion", async () => {
    await mountBrowser();
    harness.state.applyCalls = [];
    reportBrowserLayout({ x: 10, y: 40, width: 800, height: 600 }, true);
    await vi.waitFor(() => expect(harness.state.applyCalls.some((call) => (call.action as { type: string }).type === "layout")).toBe(true));
    const first = harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "layout").at(-1)!;
    expect(first.action).toMatchObject({ type: "layout", visible: true, rect: { x: 10, y: 40, width: 800, height: 600 } });
    expect((first.action as { layoutSeq: number }).layoutSeq).toBeGreaterThan(0);

    const release = browserOcclude();
    await vi.waitFor(() => {
      const layouts = harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "layout");
      expect(layouts.at(-1)?.action).toMatchObject({ type: "layout", visible: false });
    });
    const seqAtOcclusion = (harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "layout").at(-1)!.action as { layoutSeq: number }).layoutSeq;
    release();
    await vi.waitFor(() => {
      const layouts = harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "layout");
      expect(layouts.at(-1)?.action).toMatchObject({ type: "layout", visible: true });
      expect((layouts.at(-1)!.action as { layoutSeq: number }).layoutSeq).toBeGreaterThan(seqAtOcclusion);
    });
    browserReleaseOcclusion();
    // Hidden window also hides the native view.
    setBrowserWindowHidden(true);
    await vi.waitFor(() => {
      const layouts = harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "layout");
      expect(layouts.at(-1)?.action).toMatchObject({ type: "layout", visible: false });
    });
    setBrowserWindowHidden(false);
    // Error/unmount state: surface reports invisible.
    reportBrowserLayout({ x: 0, y: 0, width: 100, height: 100 }, false);
    await vi.waitFor(() => {
      const layouts = harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "layout");
      expect(layouts.at(-1)?.action).toMatchObject({ type: "layout", visible: false });
    });
  });

  it("detects DOM overlays as occlusions and restores after they close", async () => {
    const stop = installBrowserOcclusionObserver(document);
    document.body.innerHTML = "";
    await mountBrowser();
    const menu = document.createElement("div");
    menu.setAttribute("data-taomni-context-menu", "");
    menu.setAttribute("role", "menu");
    document.body.appendChild(menu);
    await vi.waitFor(() => expect(useBrowserStore.getState().shellOcclusionCount).toBeGreaterThan(0));
    menu.remove();
    await vi.waitFor(() => expect(useBrowserStore.getState().shellOcclusionCount).toBe(0));
    stop();
  });

  it("reports a refused, unknown, or missing history submission only on the original active document", async () => {
    await mountBrowser();
    const req = { type: "back", tabId: "tab-1" } as const;
    for (const result of [{ accepted: false, revision: 5 }, { accepted: true, revision: 5 }]) {
      harness.state.applyResult = result;
      const before = useBrowserStore.getState().notices.length;
      await applyBrowserAction(req);
      expect(useBrowserStore.getState().notices.slice(before)).toMatchObject([
        { code: "history-unconfirmed", tabId: req.tabId },
      ]);
      useBrowserStore.getState().dismissNotice(useBrowserStore.getState().notices.at(-1)!.id);
    }
    harness.state.applyError = { code: "UNAVAILABLE", retryable: false, detailId: "history-target-unavailable" };
    await expect(applyBrowserAction(req)).rejects.toMatchObject({ code: "UNAVAILABLE" });
    expect(useBrowserStore.getState().notices.at(-1)).toMatchObject({ code: "history-not-submitted", tabId: req.tabId });
    expect(harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "back")).toHaveLength(3);
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].committedUrl).toBe("https://example.test/a");
  });

  it.each(["epoch", "tab", "document"] as const)("does not attach a late history failure to a replacement %s", async (change) => {
    await mountBrowser();
    const { browserApply } = await import("../lib/ipc/browser");
    let reject!: (failure: unknown) => void;
    vi.mocked(browserApply).mockImplementationOnce(() => new Promise((_resolve, fail) => { reject = fail; }));
    const pending = applyBrowserAction({ type: "forward", tabId: "tab-1" });
    const original = useBrowserStore.getState();
    const snap = original.snapshot!;
    if (change === "epoch") useBrowserStore.setState({ epoch: original.epoch + 1 });
    else {
      const t = tab(change === "tab" ? { id: "replacement" } : { navId: 77 });
      useBrowserStore.setState({ snapshot: { ...snap, group: { ...snap.group, activeTabId: t.id, tabs: [t] } } });
    }
    reject({ code: "UNAVAILABLE", retryable: false, detailId: "history-not-submitted" });
    await expect(pending).rejects.toMatchObject({ code: "UNAVAILABLE" });
    expect(useBrowserStore.getState().notices).toEqual(original.notices);
  });

  it("pushes a notice and rejects when an action fails", async () => {
    await mountBrowser();
    harness.state.applyError = { code: "PROXY_FAILED", retryable: true };
    await expect(
      applyBrowserAction({ type: "navigate", tabId: "tab-1", url: "https://example.test/b" }),
    ).rejects.toMatchObject({ code: "PROXY_FAILED" });
    const notices = useBrowserStore.getState().notices;
    expect(notices).toHaveLength(1);
    expect(notices[0].code).toBe("proxy-failed");
    // Silent actions (layout/focus) never create notices.
    await expect(applyBrowserAction({ type: "focus", target: "page" })).rejects.toMatchObject({ code: "PROXY_FAILED" });
    expect(useBrowserStore.getState().notices).toHaveLength(1);
  });

  it("refreshes the snapshot when an apply is rejected as a conflicted baseRevision", async () => {
    await mountBrowser();
    harness.state.applyResult = { accepted: false, revision: 8 };
    harness.state.snapshotResult = snapshot({ revision: 8, group: { ...snapshot().group, tabs: [tab({ title: "Fresh" })] } });
    const result = await applyBrowserAction({ type: "close", tabId: "tab-1" });
    expect(result.accepted).toBe(false);
    await vi.waitFor(() => expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Fresh"));
  });

  it("counts in-flight downloads only for active states", () => {
    const base = snapshot();
    const task = (id: string, state: string) => ({
      id,
      fileName: `${id}.bin`,
      state: state as never,
      receivedBytes: 0,
      totalBytes: 10,
      percent: 0,
      verifier: { kind: "none" as const },
      canPause: false,
      canResume: false,
      canCancel: false,
      canRetry: false,
      canCleanup: false,
      route: "app",
      routeChanged: false,
      restarted: false,
      createdAt: 0,
      updatedAt: 0,
      version: 1,
    });
    const snap = { ...base, downloads: [task("a", "downloading"), task("b", "paused"), task("c", "completed"), task("d", "failed"), task("e", "verifying")] };
    expect(inFlightDownloadCount(snap)).toBe(3);
    expect(selectInFlightDownloadCount({ ...useBrowserStore.getState(), snapshot: snap })).toBe(3);
    expect(inFlightDownloadCount(null)).toBe(0);
  });

  it("queues one-time local grants until the lease is mounted, then drains once", async () => {
    harness.state.mount = null;
    await mountBrowser(); // error state, mount failed
    expect(useBrowserStore.getState().status).toBe("error");
    const queued = await applyLocalOpenGrant("grant-1", { requestId: "open-1" });
    expect(queued).toBeNull();
    harness.state.mount = mount({ group: { id: "group-main", windowLabel: "main", activeTabId: "tab-local", tabs: [tab({ id: "tab-local", kind: "local", title: "report.html", committedUrl: null, phase: "blank", local: { path: "/tmp/report.html", name: "report.html", allowScripts: true, allowNetwork: false, needsOpen: true, documentGeneration: 0, source: "local" } })] } });
    harness.state.applyResult = { accepted: true, revision: 6, result: { tabId: "tab-local", local: { name: "report.html" } } };
    await mountBrowser();
    await vi.waitFor(() => expect(harness.state.applyCalls.some((call) => (call.action as { type: string }).type === "local.open")).toBe(true));
    const localCalls = harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "local.open");
    expect(localCalls).toHaveLength(1);
    expect(localCalls[0].action).toMatchObject({ type: "local.open", grantId: "grant-1" });
    // A duplicate grant is ignored.
    await applyLocalOpenGrant("grant-1", { requestId: "open-1" });
    expect(harness.state.applyCalls.filter((call) => (call.action as { type: string }).type === "local.open")).toHaveLength(1);
  });

  it("applies local.open when browser://open-request targets this window", async () => {
    await mountBrowser();
    harness.state.applyResult = { accepted: true, revision: 6, result: { tabId: "tab-1" } };
    harness.handlers.openRequest?.({ operationId: "op-1", groupId: "group-main", resource: { kind: "local", grantId: "grant-2" }, mode: "open" });
    await vi.waitFor(() => expect(harness.state.applyCalls.some((call) => (call.action as { type: string }).type === "local.open")).toBe(true));
    expect(harness.state.applyCalls.find((call) => (call.action as { type: string }).type === "local.open")?.action).toMatchObject({ type: "local.open", grantId: "grant-2" });
  });

  it("rebroadcasts preference revisions as a DOM event for settings and links", async () => {
    await mountBrowser();
    const listener = vi.fn();
    window.addEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, listener);
    harness.handlers.preferences?.({ revision: 4 });
    expect(listener).toHaveBeenCalledTimes(1);
    window.removeEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, listener);
  });

  it("updates snapshot on the snapshot event and ignores unknown groups", async () => {
    await mountBrowser();
    const fresh = snapshot({ revision: 6, group: { id: "group-main", windowLabel: "main", activeTabId: "tab-2", tabs: [tab({ id: "tab-2", title: "Tab 2" })] } });
    emitChange({ kind: "snapshot", revision: 6, delta: fresh });
    expect(useBrowserStore.getState().snapshot?.group.activeTabId).toBe("tab-2");
    emitChange({ kind: "snapshot", revision: 7, groupId: "group-other", delta: { ...fresh, revision: 7 } });
    expect(useBrowserStore.getState().revision).toBe(6);
    // refreshBrowserSnapshot accepts newer snapshots only.
    harness.state.snapshotResult = snapshot({ revision: 7, group: { ...snapshot().group, tabs: [tab({ title: "Refreshed" })] } });
    await refreshBrowserSnapshot();
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Refreshed");
  });

  it("keeps the new mount when the previous release finishes late", async () => {
    const { browserRelease } = await import("../lib/ipc/browser");
    await mountBrowser();
    let finishRelease!: () => void;
    vi.mocked(browserRelease).mockImplementationOnce(
      () => new Promise<void>((resolve) => { finishRelease = resolve; }),
    );
    const leave = releaseBrowser();
    harness.state.mount = { ...mount(), leaseId: "lease-2", epoch: 8 };
    const enter = mountBrowser();
    finishRelease();
    await leave;
    const next = await enter;
    const current = useBrowserStore.getState();
    expect({
      returned: next?.leaseId,
      current: current.leaseId,
      status: current.status,
    }).toEqual({ returned: "lease-2", current: "lease-2", status: "ready" });
  });

  it("completes release safely when the lease revoke is rejected", async () => {
    const { browserRelease } = await import("../lib/ipc/browser");
    await mountBrowser();
    vi.mocked(browserRelease).mockRejectedValueOnce({ code: "STALE_OWNER", retryable: false });
    await expect(releaseBrowser()).resolves.toBeUndefined();
    expect(harness.handlers.change).toBeUndefined();
    expect(harness.handlers.openRequest).toBeUndefined();
    expect(useBrowserStore.getState().status).toBe("idle");
    expect(useBrowserStore.getState().leaseId).toBeNull();
  });

  it("supports repeated leave and enter cycles without reusing stale state", async () => {
    const first = await mountBrowser();
    expect(first?.leaseId).toBe("lease-1");
    await releaseBrowser();
    harness.state.mount = { ...mount(), leaseId: "lease-2", epoch: 8 };
    const second = await mountBrowser();
    expect(second?.leaseId).toBe("lease-2");
    expect(useBrowserStore.getState().epoch).toBe(8);
    await releaseBrowser();
    harness.state.mount = { ...mount(), leaseId: "lease-3", epoch: 9 };
    const third = await mountBrowser();
    expect(third?.leaseId).toBe("lease-3");
    const state = useBrowserStore.getState();
    expect({ status: state.status, leaseId: state.leaseId, epoch: state.epoch }).toEqual({
      status: "ready",
      leaseId: "lease-3",
      epoch: 9,
    });
  });

  it("drops a late browser_open from an old mount without clearing new listeners", async () => {
    const { browserOpen, browserRelease } = await import("../lib/ipc/browser");
    let finishOpen!: (value: BrowserMount) => void;
    vi.mocked(browserOpen).mockImplementationOnce(
      () => new Promise<BrowserMount>((resolve) => { finishOpen = resolve; }),
    );
    const firstMount = mountBrowser();
    await vi.waitFor(() => expect(harness.order.filter((item) => item === "listen-open")).toHaveLength(1));
    await releaseBrowser();
    expect(useBrowserStore.getState().status).toBe("idle");
    harness.state.mount = { ...mount(), leaseId: "lease-2", epoch: 8 };
    const second = await mountBrowser();
    expect(second?.leaseId).toBe("lease-2");
    const releaseMock = vi.mocked(browserRelease);
    releaseMock.mockClear();
    finishOpen({ ...mount(), leaseId: "lease-old", epoch: 7 });
    await expect(firstMount).resolves.toBeNull();
    expect(releaseMock).toHaveBeenCalledWith("lease-old", 7);
    expect(harness.handlers.change).toBeTypeOf("function");
    expect(useBrowserStore.getState().leaseId).toBe("lease-2");
    // The new subscription still updates the snapshot.
    emitChange({ epoch: 8, revision: 6, delta: tab({ title: "After late open" }) });
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("After late open");
  });

  it("drops events from an old epoch while new epoch events still update content", async () => {
    await mountBrowser();
    const oldChange = harness.handlers.change;
    await releaseBrowser();
    harness.state.mount = {
      ...mount(),
      leaseId: "lease-2",
      epoch: 8,
      snapshot: snapshot({ revision: 12, group: { ...snapshot().group, tabs: [tab({ title: "Fresh mount" })] } }),
    };
    await mountBrowser();
    const currentChange = harness.handlers.change;
    expect(currentChange).toBeTypeOf("function");
    expect(currentChange).not.toBe(oldChange);
    // A late event delivered to the old subscription must not apply.
    oldChange?.({ epoch: 7, groupId: "group-main", revision: 13, kind: "tab", tabId: "tab-1", navId: 3, delta: tab({ title: "Old epoch" }) });
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("Fresh mount");
    emitChange({ epoch: 8, revision: 13, delta: tab({ title: "New epoch" }) });
    expect(useBrowserStore.getState().snapshot?.group.tabs[0].title).toBe("New epoch");
    expect(useBrowserStore.getState().revision).toBe(13);
  });

  it("ignores duplicate, stale and cross-window identity-change events and refreshes on newer revisions", async () => {
    harness.state.mount = { ...mount(), binding: binding() };
    await mountBrowser();
    await vi.waitFor(() => expect(useBrowserStore.getState().identityRevision).toBe(2));
    expect(harness.handlers.identityChange).toBeTypeOf("function");
    harness.state.identityListCalls = 0;
    harness.handlers.identityChange?.({ revision: 2 });
    harness.handlers.identityChange?.({ revision: 1 });
    expect(useBrowserStore.getState().identityRevision).toBe(2);
    expect(harness.state.identityListCalls).toBe(0);
    harness.state.identityDirectory = {
      identities: [{ id: "idn-b", name: "B", state: "active", isDefault: true, revision: 1 }],
      defaultId: "idn-b",
      revision: 4,
    };
    harness.handlers.identityChange?.({ revision: 4 });
    await vi.waitFor(() => expect(useBrowserStore.getState().identityRevision).toBe(4));
    expect(harness.state.identityListCalls).toBe(1);
    expect(useBrowserStore.getState().identityDirectory?.defaultId).toBe("idn-b");
    // A binding bound to another window must not accept this window's event.
    await releaseBrowser();
    harness.state.identityDirectory = { identities: [], defaultId: "idn-default", revision: 4 };
    harness.state.mount = {
      ...mount(),
      leaseId: "lease-other",
      binding: binding({ leaseId: "lease-other", windowLabel: "browser-2" }),
    };
    await mountBrowser();
    await vi.waitFor(() => expect(useBrowserStore.getState().identityRevision).toBe(4));
    harness.state.identityListCalls = 0;
    harness.state.identityDirectory = { identities: [], defaultId: "idn-default", revision: 5 };
    harness.handlers.identityChange?.({ revision: 5 });
    await Promise.resolve();
    expect(useBrowserStore.getState().identityRevision).toBe(4);
    expect(harness.state.identityListCalls).toBe(0);
  });

  it("keeps original snapshot and binding while identity activation is pending or fails", async () => {
    harness.state.mount = { ...mount(), binding: binding() };
    await mountBrowser();
    await vi.waitFor(() => expect(useBrowserStore.getState().identityRevision).toBe(2));
    const { browserIdentityActivate } = await import("../lib/ipc/browserIdentity");
    let resolveActivation!: (value: IdentityActivateResult) => void;
    vi.mocked(browserIdentityActivate).mockImplementationOnce(
      () => new Promise<IdentityActivateResult>((resolve) => { resolveActivation = resolve; }),
    );
    const activation = useBrowserStore.getState().activateIdentity("idn-work", { requestId: "req-act-1" });
    await vi.waitFor(() => expect(useBrowserStore.getState().identitySwitch?.targetIdentityId).toBe("idn-work"));
    const pendingState = useBrowserStore.getState();
    expect(pendingState.leaseId).toBe("lease-1");
    expect(pendingState.snapshot?.group.tabs[0].title).toBe("Page A");
    expect(pendingState.identityBinding?.context.identityId).toBe("idn-default");
    harness.state.applyCalls = [];
    await applyBrowserAction({ type: "focus", target: "chrome" });
    expect(harness.state.applyCalls[0]?.leaseId).toBe("lease-1");
    resolveActivation({
      requestId: "req-act-1",
      binding: binding({
        leaseId: "lease-2",
        context: {
          kind: "regular",
          contextId: "regular-idn-work",
          generation: "gen-1",
          identityId: "idn-work",
        },
      }),
      snapshot: snapshot({
        revision: 6,
        group: { id: "group-main", windowLabel: "main", activeTabId: "tab-1", tabs: [tab({ title: "Work Page" })] },
      }),
    });
    await activation;
    const active = useBrowserStore.getState();
    expect(active.leaseId).toBe("lease-2");
    expect(active.identityBinding?.context.identityId).toBe("idn-work");
    expect(active.snapshot?.group.tabs[0].title).toBe("Work Page");
    expect(active.identitySwitch).toBeNull();

    await releaseBrowser();
    harness.state.mount = { ...mount(), binding: binding() };
    await mountBrowser();
    vi.mocked(browserIdentityActivate).mockRejectedValueOnce({
      code: "UNAVAILABLE",
      retryable: true,
      detailId: "identity-init-failed",
      requestId: "req-act-fail",
    });
    await expect(
      useBrowserStore.getState().activateIdentity("idn-work", { requestId: "req-act-fail" }),
    ).rejects.toMatchObject({ detailId: "identity-init-failed", requestId: "req-act-fail" });
    const failed = useBrowserStore.getState();
    expect(failed.status).toBe("ready");
    expect(failed.leaseId).toBe("lease-1");
    expect(failed.snapshot?.group.tabs[0].title).toBe("Page A");
    expect(failed.identityBinding?.context.identityId).toBe("idn-default");
    expect(failed.identityError?.requestId).toBe("req-act-fail");
    harness.state.applyCalls = [];
    await applyBrowserAction({ type: "focus", target: "chrome" });
    expect(harness.state.applyCalls[0]?.leaseId).toBe("lease-1");
  });

  it("re-reads the directory when identity apply reports a conflict", async () => {
    await mountBrowser();
    harness.state.identityApplyResult = {
      accepted: false,
      conflict: true,
      requestId: "req-conflict",
      directory: { identities: [], defaultId: "idn-default", revision: 3 },
    };
    harness.state.identityDirectory = { identities: [], defaultId: "idn-default", revision: 4 };
    harness.state.identityListCalls = 0;
    const result = await useBrowserStore.getState().applyIdentityAction({ type: "create", name: "Work" });
    expect(result.conflict).toBe(true);
    expect(harness.state.identityListCalls).toBe(1);
    expect(useBrowserStore.getState().identityRevision).toBe(4);
  });
});
