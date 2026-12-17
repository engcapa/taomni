import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  consumeLocalHtmlTransferRetention,
  loadLocalHtmlUiState,
  resetLocalHtmlTabUiState,
  resetLocalHtmlTransferStateForTests,
  retainLocalHtmlForTransfer,
  saveLocalHtmlUiState,
  stashLocalHtmlTransferUiState,
  takeLocalHtmlTransferUiState,
  stashAddressDraftsForTransfer,
  peekOrTakeAddressDraftForTransfer,
  clearAddressDraftTransfer,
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
    saveLocalHtmlUiState("tab-1", {
      ...state,
      device: "tablet",
      zoom: 150,
      split: true,
      showConsole: true,
      consoleEntries: [{ id: 1, level: "warn", message: "secret" }],
      history: { entries: ["sub/two.html"], index: 0 },
      lastToken: "session-secret",
    });
    stashLocalHtmlTransferUiState(["tab-1"]);

    // The target window has no in-memory state yet, so it consumes the stash.
    resetLocalHtmlTabUiState();
    const target = loadLocalHtmlUiState("tab-1");
    expect(target).toMatchObject({ device: "tablet", zoom: 150, split: true, showConsole: true });
    expect(target.consoleEntries).toEqual([]);
    expect(target.history).toEqual({ entries: [], index: -1 });
    expect(target.lastToken).toBe("");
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


  it("hands over only moved address drafts once and clears them on rollback", () => {
    stashAddressDraftsForTransfer({ "tab-1": "draft.example", "tab-2": undefined });
    expect(peekOrTakeAddressDraftForTransfer("tab-1", true)).toBeNull();
    expect(peekOrTakeAddressDraftForTransfer("tab-1", false)).toBe("draft.example");
    expect(peekOrTakeAddressDraftForTransfer("tab-1", false)).toBeNull();
    expect(peekOrTakeAddressDraftForTransfer("tab-2", false)).toBeNull();
    stashAddressDraftsForTransfer({ "tab-1": "rollback.example" });
    clearAddressDraftTransfer(["tab-1"]);
    expect(peekOrTakeAddressDraftForTransfer("tab-1", false)).toBeNull();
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
