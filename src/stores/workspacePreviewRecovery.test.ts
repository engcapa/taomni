import { afterEach, describe, expect, it, vi } from "vitest";
import { PENDING_LOCAL_HTML_EVENT, PENDING_LOCAL_HTML_KEY, readPendingLocalHtml } from "../lib/openFile/localHtmlRecovery";
import { createDefaultWorkspace, readPersistedPlatformState, type WorkspaceIsolatedTab } from "./workspacePlatformStore";
import {
  cancelWorkspacePlatformPersistence, persistWorkspacePlatformMetadata, PLATFORM_WORKSPACES_STORAGE_KEY,
} from "./workspacePlatformPersistence";

const key = PLATFORM_WORKSPACES_STORAGE_KEY;
const backup = key + ".beforeMixedEditors";

function seed() {
  localStorage.clear();
  const workspace = createDefaultWorkspace();
  const preview: WorkspaceIsolatedTab = {
    id: "retired", workspaceId: workspace.id, title: "report.html", kind: "viewer", closable: true, createdAt: 1,
    fileViewer: { path: "/docs/report.html", kind: "html", mode: "taomni", source: "local", readOnlyReason: "Protected" },
  };
  const source: WorkspaceIsolatedTab = {
    ...preview, id: "source", title: "draft.html",
    fileViewer: { path: "/docs/draft.html", kind: "html", mode: "source", source: "local" },
  };
  const temporary: WorkspaceIsolatedTab = {
    ...preview, id: "mail", fileViewer: { path: "/tmp/mail.html", kind: "html", source: "mail-attachment" },
  };
  const original = JSON.stringify({
    version: 1, activeWorkspaceId: workspace.id,
    workspaces: [{ ...workspace, activeTabId: preview.id, openTabs: [preview, source, temporary] }],
  });
  localStorage.setItem(key, original);
  return original;
}

afterEach(() => {
  cancelWorkspacePlatformPersistence();
  vi.restoreAllMocks();
  localStorage.clear();
});

function flush(state: ReturnType<typeof readPersistedPlatformState>) {
  persistWorkspacePlatformMetadata(state);
  window.dispatchEvent(new Event("pagehide"));
}

describe("workspace preview recovery when persistence is unavailable", () => {
  it.each([backup, PENDING_LOCAL_HTML_KEY])("keeps previews out of mounted hosts while %s cannot be written", (failedKey) => {
    const original = seed();
    const set = Storage.prototype.setItem;
    const busy = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
      if (name === failedKey) throw Error("full");
      set.call(this, name, value);
    });
    const state = readPersistedPlatformState();
    const workspace = state.workspaces[0];
    expect(workspace.openTabs.map((item) => item.id)).toEqual(["source"]);
    expect(workspace.openTabs[0].fileViewer?.mode).toBe("source");
    expect(workspace.activeTabId).toBe("source");
    expect(readPendingLocalHtml()).toEqual([]);
    flush(state);
    expect(localStorage.getItem(key)).toBe(original);
    busy.mockRestore();
    flush(state);
    expect(localStorage.getItem(backup)).toBe(original);
    expect(JSON.parse(localStorage.getItem(key)!).workspaces[0].openTabs.map((item: WorkspaceIsolatedTab) => item.id)).toEqual(["source"]);
    expect(readPendingLocalHtml()).toEqual([expect.objectContaining({
      origin: "workspace-tabs", path: "/docs/report.html", readOnlyReason: "Protected",
    })]);
    flush(state);
    expect(readPendingLocalHtml()).toHaveLength(1);
  });

  it("does not save an older snapshot over a profile loaded during retry", () => {
    seed();
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, "{}");
    const state = readPersistedPlatformState();
    const replacement = JSON.stringify({ workspaces: [], version: 1 });
    window.addEventListener(PENDING_LOCAL_HTML_EVENT, () => {
      localStorage.setItem(key, replacement);
      readPersistedPlatformState();
    }, { once: true });
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, "[]");
    flush(state);
    expect(localStorage.getItem(key)).toBe(replacement);
  });
});
