import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invokeBrowser, resetBrowserStubTimersForTests } from "./browser";
import { resetBrowserStubForTests } from "./browserStubState";
import { BROWSER_QA_SCENARIO_KEY } from "../../lib/browser/stubPage";
import type { BrowserAction, BrowserSnapshot } from "../../lib/ipc/browser";

interface MountResult {
  leaseId: string;
  epoch: number;
  groupId: string;
  snapshot: BrowserSnapshot;
}

const ORIGIN = "http://127.0.0.1:41234";

async function openMain(): Promise<MountResult> {
  return invokeBrowser<MountResult>("browser_open", { mountId: "mount-1", protocol: 1 });
}

async function apply(mount: MountResult, action: BrowserAction, baseRevision = 0) {
  return invokeBrowser<{ accepted: boolean; revision: number; result?: unknown }>("browser_apply", {
    leaseId: mount.leaseId,
    epoch: mount.epoch,
    baseRevision,
    requestId: `req-${Math.random().toString(36).slice(2)}`,
    action,
  });
}

function seedScenario(extra: Record<string, unknown> = {}): void {
  localStorage.setItem(BROWSER_QA_SCENARIO_KEY, JSON.stringify({
    version: 1,
    origin: ORIGIN,
    nonce: "nonce-1",
    download: { name: "browser-qa.bin", size: 4096, sha256: "abc123" },
    pages: {
      "/a": { title: "Page A", heading: "Page A", testid: "browser-site-page-a" },
      "/b": { title: "Page B", heading: "Page B", testid: "browser-site-page-b" },
      "/slow": { title: "Slow Page", heading: "Slow Page", testid: "browser-site-slow" },
      "/redirect": { title: "Redirect", heading: "Redirect", testid: "browser-site-redirect" },
      "/title-late": { title: "Lazy Title", heading: "Late Title", testid: "browser-site-title" },
      "/history": { title: "History Page", heading: "History Step 1", testid: "browser-site-history" },
      "/popup": { title: "Popup Page", heading: "Popup Page", testid: "browser-site-popup" },
    },
    ...extra,
  }));
}

describe("browser transfer and exit receipts", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-16T10:00:00Z"));
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
    seedScenario();
  });

  afterEach(() => {
    resetBrowserStubTimersForTests();
    vi.useRealTimers();
    resetBrowserStubForTests();
  });
  it("keeps native tab positions and selection when the second blank is pinned before transfer", async () => {
    const mount = await openMain();
    const read = () => invokeBrowser<BrowserSnapshot>("browser_snapshot", { leaseId: mount.leaseId, epoch: mount.epoch });
    await apply(mount, { type: "create", active: true }, mount.snapshot.revision);
    const initial = await read();
    const order = (s: BrowserSnapshot) => [...s.group.tabs].sort((a, b) => a.order - b.order).map(t => t.id);
    const original = order(initial);
    expect(original).toHaveLength(2);
    expect(initial.group.activeTabId).toBe(original[1]);
    for (const pinned of [true, false]) {
      const before = await read();
      await apply(mount, { type: "pin", tabId: original[1], pinned }, before.revision);
      const after = await read();
      expect(order(after)).toEqual(original);
      expect(after.group.activeTabId).toBe(original[1]);
      expect(after.group.tabs.find(t => t.id === original[1])?.pinned).toBe(pinned);
    }
  });

  it("E1 closes the detached group without starting a transfer", async () => {
    const previous = location.href;
    try {
      history.replaceState(null, "", "#browser=child6");
      const child = await openMain();
      const prepared = await apply(child, { type: "close.prepare", kind: "window", docs: [] });
      const { operationId } = prepared.result as { operationId: string };
      const committed = await apply(child, { type: "close.commit",
        operationId, decisions: [], confirmedLeave: [] });
      expect(committed.result).toMatchObject({ mode: "closed", merged: false, closing: true,
        closedTabs: child.snapshot.group.tabs.map((tab) => tab.id) });
      expect(committed.result).not.toHaveProperty("transferId");
    } finally {
      history.replaceState(null, "", previous);
    }
  });

  it("E2 rejects an unknown transfer.ready", async () => {
    const mount = await openMain();
    await expect(apply(mount, { type: "transfer.ready", transferId: "missing" }))
      .rejects.toMatchObject({ code: "STALE_OWNER" });
  });

  it("E3 accepts one ACK after dispatch, rejects a cancelled or duplicate ACK", async () => {
    const { finalizeStubExitOnExitApp } = await import("./browserStubExit");
    const prepare = async () => {
      const { result } = await invokeBrowser<{result: {operationId: string}}>("browser_exit_prepare", { docs: [] });
      const operationId = result.operationId;
      const commit = await invokeBrowser("browser_exit_commit", { operationId, decisions: [], confirmedLeave: [] });
      expect(commit).toMatchObject({ result: { mode: "confirmed" } });
      return operationId;
    };
    const ack = (operationId: string) => invokeBrowser("browser_exit_finalize_ack", { operationId });
    const first = await prepare();
    expect(await ack(first)).toMatchObject({ accepted: false });
    await invokeBrowser("browser_exit_cancel", { operationId: first });
    finalizeStubExitOnExitApp();
    expect(await ack(first)).toMatchObject({ accepted: false });
    const second = await prepare();
    finalizeStubExitOnExitApp();
    expect(await ack(second)).toMatchObject({ accepted: true });
    finalizeStubExitOnExitApp();
    expect(await ack(second)).toMatchObject({ accepted: false });
  });

  it("E4 refuses a stale finalized ACK after a day without a response", async () => {
    const { finalizeStubExitOnExitApp } = await import("./browserStubExit");
    const { result } = await invokeBrowser<{ result: { operationId: string } }>("browser_exit_prepare", { docs: [] });
    const operationId = result.operationId;
    await invokeBrowser("browser_exit_commit", { operationId, decisions: [], confirmedLeave: [] });
    finalizeStubExitOnExitApp();
    vi.setSystemTime(Date.now() + 86_400_000);
    expect(await invokeBrowser("browser_exit_finalize_ack", { operationId })).toMatchObject({ accepted: false });
  });

  it("E5 preserves the id through confirm and repeated confirm", async () => {
    seedScenario({ transferRequiresReload: true });
    const mount = await openMain();
    const tabIds = [mount.snapshot.group.tabs[0].id];
    const opened = vi.spyOn(window, "open").mockReturnValue(window);
    try {
      const prep = await apply(mount, { type: "transfer.prepare", tabIds, target: "detached", docs: [] });
      expect(prep.result).toMatchObject({ requiresReloadConfirm: true });
      const { transferId } = prep.result as { transferId: string };
      for (let n = 0; n < 2; n++) {
        const result = await apply(mount, { type: "transfer.confirm", transferId, confirmedLeave: [] });
        expect(result.result).toMatchObject({ transferId, committed: true, sourceLeaseId: mount.leaseId,
          sourceEpoch: mount.epoch, movedTabIds: tabIds, stayTabIds: [] });
      }
      expect(opened).toHaveBeenCalledTimes(1);
    } finally {
      opened.mockRestore();
    }
  });
});
