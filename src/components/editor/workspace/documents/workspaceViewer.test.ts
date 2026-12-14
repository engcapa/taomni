import { afterEach, expect, it, vi } from "vitest";
import { trackModuleDocumentDraft } from "../../../../lib/openFile/closeGuard";
import type { WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import { createWorkspaceViewer, guardWorkspaceViewerClose } from "./workspaceViewer";

const path = "/atlas/book.xlsx";
const entry: WorkspaceGroupEntry = {
  entryKey: "root:atlas:book.xlsx",
  ref: { kind: "root", rootId: "atlas", path: "book.xlsx" },
  docKey: path,
  path,
  title: "book.xlsx",
  subtitle: path,
  editor: "module",
  fileKind: "document",
};

afterEach(() => useDocumentStore.setState({ closeRequest: undefined, moduleDrafts: {} }));

it("protects the workbook writer even when a separate read-only group remains", async () => {
  const owner = createWorkspaceViewer(entry, "atlas", "primary");
  trackModuleDocumentDraft({ path, owner, save: vi.fn(), discard: vi.fn() });
  expect(guardWorkspaceViewerClose(entry, "atlas", "copy", true)).toBeUndefined();
  expect(guardWorkspaceViewerClose(entry, "other", "primary", false)).toBeUndefined();
  expect(useDocumentStore.getState().closeRequest).toBeUndefined();
  const closing = guardWorkspaceViewerClose(entry, "atlas", "primary", true);
  const request = useDocumentStore.getState().closeRequest;
  expect(request?.paths).toEqual([path]);
  request?.cancel?.();
  await expect(closing).resolves.toBe(false);
  expect(useDocumentStore.getState().moduleDrafts[path].owner).toBe(owner);
});

it("does not apply a workspace close decision to a standalone writer at the same path", () => {
  const owner = { ...createWorkspaceViewer(entry, "atlas", "primary") };
  trackModuleDocumentDraft({ path, owner, save: vi.fn(), discard: vi.fn() });
  expect(guardWorkspaceViewerClose(entry, "atlas", "primary", false)).toBeUndefined();
  expect(useDocumentStore.getState().closeRequest).toBeUndefined();
});
