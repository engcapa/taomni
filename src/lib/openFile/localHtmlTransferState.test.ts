import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  consumeLocalHtmlTransferRetention,
  prepareLocalHtmlTransfer,
  loadLocalHtmlUiState,
  resetLocalHtmlTabUiState,
  resetLocalHtmlTransferStateForTests,
  retainLocalHtmlForTransfer,
  saveLocalHtmlUiState,
  stashLocalHtmlTransferUiState,
  takeLocalHtmlTransferUiState,
} from "./localHtmlTransferState";

beforeEach(() => {
  resetLocalHtmlTransferStateForTests();
});

afterEach(() => {
  resetLocalHtmlTransferStateForTests();
});

describe("local HTML transfer state", () => {
  it("hands device/zoom/split/console visibility to the target window without tokens or console output", () => {
    const state = loadLocalHtmlUiState("tab-1");
    const legacy = { ...state, lastToken: "session-secret" };
    saveLocalHtmlUiState("tab-1", {
      ...legacy,
      device: "tablet",
      zoom: 150,
      split: true,
      showConsole: true,
      consoleEntries: [{ id: 1, level: "warn", message: "secret" }],
      history: { entries: ["sub/two.html"], index: 0 },
      lastGeneration: 37,
    });
    expect(loadLocalHtmlUiState("tab-1")).not.toHaveProperty("lastToken");
    expect(loadLocalHtmlUiState("tab-1").lastGeneration).toBe(37);
    stashLocalHtmlTransferUiState(["tab-1"]);

    // The target window has no in-memory state yet, so it consumes the stash.
    resetLocalHtmlTabUiState();
    const target = loadLocalHtmlUiState("tab-1");
    expect(target).toMatchObject({ device: "tablet", zoom: 150, split: true, showConsole: true });
    expect(target.consoleEntries).toEqual([]);
    expect(target.history).toEqual({ entries: [], index: -1 });
    expect(target.lastGeneration).toBe(0);
    expect(target).not.toHaveProperty("lastToken");
    // The stash is consumed once.
    expect(takeLocalHtmlTransferUiState("tab-1")).toBeNull();
  });

  it("ignores malformed or expired handoff entries", () => {
    localStorage.setItem(
      "taomni.browser.localHtmlTransfer.v1",
      JSON.stringify({
        "tab-1": { device: "tablet", zoom: 150, split: true, showConsole: true, expiresAt: Date.now() - 1 },
        "tab-2": { device: "giant", zoom: 999, split: "yes", showConsole: 1, expiresAt: Date.now() + 10_000 },
      }),
    );
    expect(takeLocalHtmlTransferUiState("tab-1")).toBeNull();
    expect(takeLocalHtmlTransferUiState("tab-2")).toBeNull();
    const state = loadLocalHtmlUiState("tab-1");
    expect(state).toMatchObject({ device: "desktop", zoom: 100, split: false, showConsole: false });
  });


  it("retains a temporary source copy only for the tab that transferred", () => {
    const release = retainLocalHtmlForTransfer([
      { id: "tab-1", path: "/tmp/report.html" },
      { id: "tab-2", path: "/tmp/other.html" },
    ]);
    expect(consumeLocalHtmlTransferRetention("tab-1", "/tmp/report.html")).toBe(true);
    expect(consumeLocalHtmlTransferRetention("tab-1", "/tmp/report.html")).toBe(false);
    expect(consumeLocalHtmlTransferRetention("tab-2", "/tmp/other.html")).toBe(true);
    release();
    expect(consumeLocalHtmlTransferRetention("tab-2", "/tmp/other.html")).toBe(false);
  });

  it("drops retention markers when a transfer fails before commit", () => {
    const release = retainLocalHtmlForTransfer([{ id: "tab-1", path: "/tmp/report.html" }]);
    release();
    expect(consumeLocalHtmlTransferRetention("tab-1", "/tmp/report.html")).toBe(false);
  });
});

describe("local HTML transfer ownership", () => {
  it("does not revoke a newer retention for the same tab and temporary file", () => {
    const tab = { id: "same", path: "/tmp/same.html" };
    const releaseFirst = retainLocalHtmlForTransfer([tab]);
    retainLocalHtmlForTransfer([tab]);
    releaseFirst();
    expect(consumeLocalHtmlTransferRetention(tab.id, tab.path)).toBe(true);
    expect(consumeLocalHtmlTransferRetention(tab.id, tab.path)).toBe(false);
  });

  it("uses the original tab identity even if the caller mutates the transfer array", () => {
    const original = { id: "first", path: "/tmp/first.html" };
    const other = { id: "second", path: "/tmp/second.html" };
    const tabs = [original];
    const release = retainLocalHtmlForTransfer(tabs);
    retainLocalHtmlForTransfer([other]);
    tabs[0] = other;
    release();
    expect(consumeLocalHtmlTransferRetention(original.id, original.path)).toBe(false);
    expect(consumeLocalHtmlTransferRetention(other.id, other.path)).toBe(true);
  });

  it("does not interpret object properties or unbounded deadlines as handoff entries", () => {
    expect(takeLocalHtmlTransferUiState("constructor")).toBeNull();
    localStorage.setItem("taomni.browser.localHtmlTransfer.v1", JSON.stringify({
      old: { device: "tablet", zoom: 100, split: true, showConsole: false, expiresAt: Date.now() + 86400000 },
    }));
    expect(takeLocalHtmlTransferUiState("old")).toBeNull();
  });

  it("preserves the current route when trimming a long in-memory history", () => {
    const state = loadLocalHtmlUiState("doc");
    const entries = Array.from({ length: 140 }, (_, i) => `page-${i}.html`);
    for (const index of [0, 89, 139]) {
      saveLocalHtmlUiState("doc", { ...state, history: { entries, index } });
      const restored = loadLocalHtmlUiState("doc").history;
      expect(restored.entries).toHaveLength(100);
      expect(restored.entries[restored.index]).toBe(entries[index]);
    }
  });
});

describe("local HTML move rollback", () => {
  it("removes the cancelled view and retention without revoking the next move", () => {
    const tab = { id: "doc", path: "/tmp/doc.htm" };
    const state = loadLocalHtmlUiState(tab.id);
    const cancel = prepareLocalHtmlTransfer([tab]);
    cancel();
    expect(takeLocalHtmlTransferUiState(tab.id)).toBeNull();
    expect(consumeLocalHtmlTransferRetention(tab.id, tab.path)).toBe(false);

    const obsolete = prepareLocalHtmlTransfer([tab]);
    saveLocalHtmlUiState(tab.id, { ...state, device: "mobile", zoom: 75 });
    const latest = prepareLocalHtmlTransfer([tab]);
    obsolete();
    obsolete();
    expect(takeLocalHtmlTransferUiState(tab.id)).toEqual({
      device: "mobile", zoom: 75, split: false, showConsole: false,
    });
    expect(consumeLocalHtmlTransferRetention(tab.id, tab.path)).toBe(true);
    latest();
    expect(takeLocalHtmlTransferUiState(tab.id)).toBeNull();
  });
});
