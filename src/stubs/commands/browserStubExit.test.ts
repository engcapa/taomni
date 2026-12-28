import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createTab, ensureGroup, loadState, resetBrowserStubForTests } from "./browserStubState";
import { stubExitCommit, stubExitPrepare } from "./browserStubExit";

const hidden = { tabId: "", path: "/reports/report.html", dirty: true, editVersion: 7 };

beforeEach(() => {
  localStorage.clear();
  resetBrowserStubForTests();
});
afterEach(resetBrowserStubForTests);

describe("transitional browser exit owner selection", () => {
  it("leaves an independent HTML editor to its own exit participant", () => {
    const state = loadState();
    ensureGroup(state, "main");
    const prepared = stubExitPrepare(state, [hidden]);
    expect(prepared.result).toMatchObject({ dirty: [], items: [] });
    expect(state.exitBatch?.docs).toEqual([]);
    expect(stubExitCommit(state, state.exitBatch!.operationId, [], []).result).toMatchObject({ mode: "confirmed" });
  });

  it("maps a suspended main editor to its actual local tab and requires the reviewed revision", () => {
    const state = loadState();
    const tab = createTab(state, { kind: "local" });
    tab.local = {
      path: hidden.path, name: "report.html", source: "local", allowScripts: false, allowNetwork: false,
      documentGeneration: 1, needsOpen: true,
    };
    ensureGroup(state, "main").tabs.push(tab);
    const prepared = stubExitPrepare(state, [hidden, { ...hidden, path: "/other.html" }]);
    expect(prepared.result).toMatchObject({
      dirty: [{ tabId: tab.id, path: hidden.path, editVersion: 7 }],
      items: [{ tabId: tab.id, doc: { path: hidden.path, dirty: true, editVersion: 7 } }],
    });
    const id = state.exitBatch!.operationId;
    expect(() => stubExitCommit(state, id, [], [])).toThrow();
    expect(() => stubExitCommit(state, id, [{ tabId: tab.id, editVersion: 8, decision: "discarded" }], [])).toThrow();
    expect(state.exitBatch).toBeUndefined();
  });

  it("rejects an explicit tab ID which cannot own that path", () => {
    const state = loadState();
    const tab = createTab(state);
    ensureGroup(state, "main").tabs.push(tab);
    expect(() => stubExitPrepare(state, [{ ...hidden, tabId: tab.id }])).toThrow();
    expect(state.exitBatch).toBeUndefined();
  });
});
