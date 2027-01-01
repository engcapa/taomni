import { beforeEach, describe, expect, it } from "vitest";
import {
  clearPendingLocalHtml, convertLegacyExplorerTabs, convertLegacyViewerTabs, enqueuePendingLocalHtml,
  isRetiredPreviewViewer, PENDING_LOCAL_HTML_EVENT, PENDING_LOCAL_HTML_KEY, readPendingLocalHtml, removePendingLocalHtml,
} from "./localHtmlRecovery";
import { defaultWorkspaceLayoutSnapshot } from "../../components/editor/workspace/workspaceLayoutPersistence";
import { createSingleLeafLayout } from "../../components/editor/workspace/recursiveLayoutTree";
import { layoutEntries, mixedLayoutKey, readMixedLayout, writeMixedLayout } from "../../components/editor/workspace/documents/mixedLayout";
import { planWorkspaceRestore } from "../../components/editor/workspace/workspaceRestoreModel";
import type { Tab } from "../../types";

function viewerTab(id: string, path: string, extra: Partial<NonNullable<Tab["fileViewer"]>> = {}): Tab {
  return {
    id, type: "file-viewer", title: path.split("/").pop() ?? path, closable: true,
    fileViewer: { path, kind: "html", mode: "taomni", source: "local", ...extra },
  };
}

beforeEach(() => { localStorage.clear(); });

describe("legacy HTML preview detection", () => {
  it("treats only non-source/notepad HTML viewer records as live previews", () => {
    expect(isRetiredPreviewViewer({ kind: "html", mode: "taomni" })).toBe(true);
    expect(isRetiredPreviewViewer({ kind: "html" })).toBe(true);
    expect(isRetiredPreviewViewer({ kind: "html", mode: "source" })).toBe(false);
    expect(isRetiredPreviewViewer({ kind: "html", mode: "notepad" })).toBe(false);
    expect(isRetiredPreviewViewer({ kind: "markdown" })).toBe(false);
    expect(isRetiredPreviewViewer(undefined)).toBe(false);
  });
});

describe("legacy viewer tab conversion (taomni.viewer.tabs.v1)", () => {
  it("converts local HTML preview tabs to pending references and keeps source drafts on the original chain", () => {
    const converted = convertLegacyViewerTabs({
      tabs: [
        viewerTab("preview", "/docs/page.html"),
        viewerTab("source", "/docs/src.html", { mode: "source" }),
        viewerTab("draft", "/docs/draft.html", { mode: "notepad", kind: "text" }),
        viewerTab("temp", "/tmp/attachment.html", { source: "remote-temp", readOnlyReason: "Read-only copy" }),
        { id: "note", type: "file-viewer", title: "note.txt", closable: true, fileViewer: { path: "/docs/note.txt", kind: "text", source: "local" } },
      ],
      activeTabId: "preview",
    });
    expect(converted.pending).toEqual([expect.objectContaining({
      docKey: "/docs/page.html", path: "/docs/page.html", name: "page.html", source: "local", origin: "viewer-tabs",
    })]);
    // The temporary HTML copy is skipped (never a durable reference).
    expect(converted.pending.some((ref) => ref.path === "/tmp/attachment.html")).toBe(false);
    expect(converted.snapshot.tabs.map((tab) => tab.id)).toEqual(["source", "draft", "note"]);
    expect(converted.snapshot.tabs[0].fileViewer?.mode).toBe("source");
    // Active selection falls back to a surviving tab instead of a removed one.
    expect(converted.snapshot.activeTabId).toBe("source");
    expect(converted.changed).toBe(true);
  });

  it("deduplicates pending references by document identity and drops malformed records", () => {
    const converted = convertLegacyViewerTabs({
      tabs: [
        viewerTab("a", "/docs/page.html"),
        viewerTab("b", "/docs/./page.html"),
        { id: "bad", type: "file-viewer", title: "x", closable: true, fileViewer: { path: "/x.bin", kind: "binary" } },
        null,
      ],
      activeTabId: "a",
    });
    expect(converted.pending).toHaveLength(2);
    expect(converted.snapshot.tabs).toEqual([]);
    expect(converted.snapshot.activeTabId).toBeNull();
    const raw = JSON.stringify({
      tabs: [viewerTab("a", "/docs/page.html"), viewerTab("b", "/docs/page.html"), viewerTab("c", "/docs/other.html")],
      activeTabId: "a",
    });
    // convertLegacyViewerTabs itself preserves order; the pending store dedupes.
    expect(convertLegacyViewerTabs(JSON.parse(raw)).pending).toHaveLength(3);
  });

  it("leaves snapshots without HTML previews untouched", () => {
    const snapshot = { tabs: [viewerTab("source", "/docs/src.html", { mode: "source" })], activeTabId: "source" };
    expect(convertLegacyViewerTabs(snapshot)).toMatchObject({ snapshot, pending: [], changed: false });
  });
});

describe("legacy Explorer tab conversion", () => {
  const explorer: Tab = { id: "files", type: "file-browser", title: "docs", closable: true, fileBrowser: { initialPath: "/docs", explorer: true } };
  it("preserves Explorer selection/directory and converts HTML viewers into pending references", () => {
    const converted = convertLegacyExplorerTabs({
      tabs: [explorer, viewerTab("html", "/docs/page.html"), viewerTab("temp", "/tmp/a.html", { source: "mail-attachment" }), viewerTab("draft", "/docs/src.html", { mode: "source" })],
      activeTabId: "html",
      foreground: { kind: "main" as const, tabId: "html" },
      activeDocumentTabs: { notepad: "html" },
    });
    expect(converted.changed).toBe(true);
    expect(converted.snapshot.tabs.map((tab) => tab.id)).toEqual(["files", "draft"]);
    expect(converted.snapshot.tabs[0].fileBrowser?.initialPath).toBe("/docs");
    expect(converted.snapshot.activeTabId).toBe("files");
    expect(converted.snapshot.foreground).toBeNull();
    expect(converted.snapshot.activeDocumentTabs).toEqual({});
    expect(converted.pending).toEqual([expect.objectContaining({ path: "/docs/page.html", origin: "explorer-tabs" })]);
    expect(converted.pending.some((ref) => ref.path === "/tmp/a.html")).toBe(false);
  });

  it("leaves non-HTML Explorer snapshots untouched", () => {
    const snapshot = { tabs: [explorer], activeTabId: "files" };
    expect(convertLegacyExplorerTabs(snapshot)).toMatchObject({ snapshot, pending: [], changed: false });
  });
});

describe("pending local reference store", () => {
  it("never revives temporary sources or persists old capability fields during a later merge", () => {
    const ref = {
      docKey: "/docs/a.html", path: "/docs/a.html", name: "a.html", source: "local" as const,
      origin: "viewer-tabs" as const, addedAt: 123, readOnlyReason: "Read only",
    };
    const raw = JSON.stringify([
      { ...ref, token: "retired", grantId: "retired", allowNetwork: true, allowScripts: true },
      ...["remote-temp", "mail-attachment", "unknown"].map((source) => ({
        ...ref, docKey: "/" + source, path: "/" + source + ".htm", source,
      })),
    ]);
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, raw);
    expect(readPendingLocalHtml()).toEqual([ref]);
    expect(localStorage.getItem(PENDING_LOCAL_HTML_KEY)).toBe(raw);
    expect(enqueuePendingLocalHtml([ref])).toBe(true);
    expect(JSON.parse(localStorage.getItem(PENDING_LOCAL_HTML_KEY)!)).toEqual([ref]);
  });

  it("dedupes by document identity, removes items and reports storage failures without throwing", () => {
    const ref = (path: string, origin: "viewer-tabs" | "explorer-tabs" = "viewer-tabs") => ({
      docKey: path, path, name: path.split("/").pop()!, source: "local" as const, origin, addedAt: 1,
    });
    expect(enqueuePendingLocalHtml([ref("/docs/a.html"), ref("/docs/a.html"), ref("/docs/b.html", "explorer-tabs")])).toBe(true);
    expect(readPendingLocalHtml().map((item) => item.path)).toEqual(["/docs/a.html", "/docs/b.html"]);
    expect(enqueuePendingLocalHtml([ref("/docs/a.html"), ref("/docs/c.html")])).toBe(true);
    expect(readPendingLocalHtml().map((item) => item.path)).toEqual(["/docs/a.html", "/docs/b.html", "/docs/c.html"]);
    removePendingLocalHtml("/docs/b.html");
    expect(readPendingLocalHtml().map((item) => item.path)).toEqual(["/docs/a.html", "/docs/c.html"]);
    clearPendingLocalHtml();
    expect(readPendingLocalHtml()).toEqual([]);
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, "{bad");
    expect(readPendingLocalHtml()).toEqual([]);
  });
});

describe("mixed workspace layout conversion", () => {
  function legacyRoot(id: string) {
    const key = "root:atlas:report.html";
    const ref = { kind: "root", rootId: "atlas", path: "report.html" } as const;
    const snapshot = defaultWorkspaceLayoutSnapshot();
    snapshot.layoutTreeV2 = createSingleLeafLayout("primary", [key], key);
    snapshot.editorGroups.primary = { openOrder: [key], activeKey: key, pinnedKeys: [key], previewKey: key };
    writeMixedLayout(id, snapshot, { [key]: { ref, editor: "html", readOnly: true } });
    return localStorage.getItem(mixedLayoutKey(id))!;
  }

  it("retires HTML from the last valid backup and keeps the damaged primary for diagnosis", () => {
    const key = mixedLayoutKey("recovered");
    const previous = legacyRoot("recovered");
    localStorage.setItem(key + ".previous", previous);
    localStorage.setItem(key, "broken");
    const restored = readMixedLayout("recovered", () => "/atlas/report.html")!;
    expect(restored.layoutRecovered).toBe(true);
    expect(restored.entries).toEqual({});
    expect(restored.editorGroups.primary).toMatchObject({ openOrder: [], pinnedKeys: [], activeKey: null, previewKey: null });
    expect(restored.layoutTreeV2).toMatchObject({ openFileKeys: [], activeKey: null });
    expect(readPendingLocalHtml()).toEqual([expect.objectContaining({
      origin: "workspace-layout", path: "/atlas/report.html", readOnlyReason: "Read only",
    })]);
    expect(localStorage.getItem(key + ".corrupt")).toBe("broken");
    expect(localStorage.getItem(key + ".previous")).toBe(previous);
    expect(localStorage.getItem(key)).not.toContain("report.html");
    expect(readMixedLayout("recovered")!.entries).toEqual({});
    expect(readPendingLocalHtml()).toHaveLength(1);
  });

  it("preserves unresolved and unwritable sources during autosave and retries once the root is available", () => {
    const key = mixedLayoutKey("retry");
    const original = legacyRoot("retry");
    expect(readMixedLayout("retry")!.entries).toEqual({});
    expect(() => writeMixedLayout("retry", defaultWorkspaceLayoutSnapshot(), {})).toThrow(/Unresolved/);
    expect(localStorage.getItem(key)).toBe(original);
    expect(readPendingLocalHtml()).toEqual([]);
    const resolve = () => "/atlas/report.html";
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, "{}");
    expect(readMixedLayout("retry", resolve)!.editorGroups.primary.openOrder).toEqual([]);
    expect(() => writeMixedLayout("retry", defaultWorkspaceLayoutSnapshot(), {}, resolve)).toThrow(/Pending/);
    expect(localStorage.getItem(key)).toBe(original);
    expect(localStorage.getItem(PENDING_LOCAL_HTML_KEY)).toBe("{}");
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, "[]");
    writeMixedLayout("retry", defaultWorkspaceLayoutSnapshot(), {}, resolve);
    expect(localStorage.getItem(key)).not.toContain("report.html");
    expect(readPendingLocalHtml()).toEqual([expect.objectContaining({ path: "/atlas/report.html" })]);
  });

  it("does not replace an imported layout when the pending list changes synchronously", () => {
    const key = mixedLayoutKey("incoming");
    legacyRoot("incoming");
    window.addEventListener(PENDING_LOCAL_HTML_EVENT, () => localStorage.setItem(key, "imported"), { once: true });
    expect(readMixedLayout("incoming", () => "/atlas/report.html")!.entries).toEqual({});
    expect(localStorage.getItem(key)).toBe("imported");
    expect(localStorage.getItem(key + ".previous")).toBeNull();
  });

  it("strips HTML entries, enqueues resolved pending refs, rewrites a valid layout and excludes them from restore", () => {
    const key = "root:atlas:report.html";
    const ref = { kind: "root", rootId: "atlas", path: "report.html" } as const;
    const snapshot = defaultWorkspaceLayoutSnapshot();
    snapshot.layoutTreeV2 = createSingleLeafLayout("primary", [key], key);
    snapshot.editorGroups.primary = { openOrder: [key], activeKey: key, pinnedKeys: [key], previewKey: null };
    // Simulate a layout written by the retired HTML preview implementation.
    writeMixedLayout("ws-1", snapshot, { [key]: { ref, editor: "html" } });
    const rawBefore = localStorage.getItem(mixedLayoutKey("ws-1"))!;
    expect(rawBefore).toContain('"editor":"html"');
    const cleaned = readMixedLayout("ws-1", (candidate) => candidate.kind === "root" ? `/atlas/${candidate.path}` : candidate.path)!;
    expect(cleaned.entries).toEqual({});
    expect(cleaned.editorGroups.primary.openOrder).toEqual([]);
    expect(cleaned.editorGroups.primary.activeKey).toBeNull();
    expect(cleaned.editorGroups.primary.pinnedKeys).toEqual([]);
    expect(localStorage.getItem(mixedLayoutKey("ws-1"))).not.toContain('"editor":"html"');
    expect(readPendingLocalHtml()).toEqual([expect.objectContaining({
      path: "/atlas/report.html", origin: "workspace-layout", docKey: "/atlas/report.html",
    })]);
    expect(planWorkspaceRestore(cleaned, []).activeTargets).toEqual([]);
    // A second read does not duplicate the pending reference.
    readMixedLayout("ws-1");
    expect(readPendingLocalHtml()).toHaveLength(1);
  });

  it("never writes HTML entries back into a layout even when entries still contain one", () => {
    const key = "loose:x";
    const ref = { kind: "loose", id: "x", path: "/docs/x.html" } as const;
    const snapshot = defaultWorkspaceLayoutSnapshot();
    snapshot.layoutTreeV2 = createSingleLeafLayout("primary", [key], key);
    snapshot.editorGroups.primary = { openOrder: [key], activeKey: key, pinnedKeys: [], previewKey: null };
    const entries = layoutEntries(snapshot.editorGroups, {
      [key]: { entryKey: key, ref, path: "/docs/x.html", docKey: "/docs/x.html", title: "x.html", subtitle: "x.html", editor: "html", viewIdByGroup: { primary: "v" } },
    });
    expect(entries).toEqual({});
  });

  it("skips HTML restore targets defensively and resolves root refs for pending paths", () => {
    const ref = { kind: "loose", id: "h", path: "/docs/h.html" } as const;
    const key = "loose:h";
    const snapshot = defaultWorkspaceLayoutSnapshot();
    snapshot.layoutTreeV2 = createSingleLeafLayout("primary", [key], key);
    snapshot.editorGroups.primary = { openOrder: [key], activeKey: key, pinnedKeys: [], previewKey: null };
    snapshot.entries = { [key]: { ref, editor: "html" } };
    expect(planWorkspaceRestore(snapshot, []).activeTargets).toEqual([]);
  });
});
