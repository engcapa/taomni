import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  canSwitchEditorToCode,
  clampTextLocation,
  captureGroupOpenScope,
  clearWorkspaceOpenSequences,
  isGroupOpenSequenceCurrent,
  nextGroupOpenSequence,
  normalizeLocationFromLsp,
  openWorkspaceDocument,
  registerWorkspaceDocumentOpener,
  resolveEditor,
  setFallbackWorkspaceOpener,
  setWorkspaceAvailabilityCheck,
  type EditorKind,
} from "./editorRouting";
import { openFile } from "./index";
import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";

describe("editorRouting — §2.1 & §3.2 table-driven resolution", () => {
  it.each<{ path: string; expected: EditorKind; canCode: boolean; isProjectXml?: boolean; hasDirtyTextDraft?: boolean }>([
    { path: "/atlas/src/main.ts", expected: "code", canCode: true },
    { path: "/atlas/src/lib.rs", expected: "code", canCode: true },
    { path: "/atlas/Makefile", expected: "code", canCode: true },
    { path: "/atlas/package.json", expected: "notepad", canCode: true },
    { path: "/atlas/settings.yaml", expected: "notepad", canCode: true },
    { path: "/atlas/Cargo.toml", expected: "notepad", canCode: true },
    { path: "/atlas/pom.xml", expected: "notepad", canCode: true, isProjectXml: false },
    { path: "/atlas/.env.local", expected: "notepad", canCode: true },
    { path: "/atlas/.gitignore", expected: "notepad", canCode: true },
    { path: "/atlas/README", expected: "notepad", canCode: true },
    { path: "/atlas/LICENSE", expected: "notepad", canCode: true },
    { path: "/atlas/README.md", expected: "markdown", canCode: true },
    { path: "/atlas/CHANGELOG.markdown", expected: "markdown", canCode: true },
    { path: "/atlas/notes.mdown", expected: "markdown", canCode: true },
    { path: "/atlas/data.csv", expected: "table", canCode: true, hasDirtyTextDraft: false },
    { path: "/atlas/data.tsv", expected: "table", canCode: true, hasDirtyTextDraft: false },
    { path: "/atlas/data.csv", expected: "notepad", canCode: true, hasDirtyTextDraft: true },
    { path: "/atlas/docs/guide.pdf", expected: "module", canCode: false },
    { path: "/atlas/docs/budget.xlsx", expected: "module", canCode: false },
    { path: "/atlas/docs/deck.pptx", expected: "module", canCode: false },
    { path: "/atlas/docs/plan.xml", expected: "module", canCode: false, isProjectXml: true },
    { path: "/atlas/index.html", expected: "html", canCode: true },
    { path: "/atlas/logo.svg", expected: "image", canCode: true },
    { path: "/atlas/bundle.zip", expected: "archive", canCode: false },
  ])("resolves $path -> $expected (canSwitchToCode=$canCode)", ({ path, expected, canCode, isProjectXml, hasDirtyTextDraft }) => {
    const res = resolveEditor({ path, isProjectXml, hasDirtyTextDraft });
    expect(res.editor).toBe(expected);
    expect(res.canSwitchToCode).toBe(canCode);
    expect(res.unsupportedBinary).toBeUndefined();
  });

  it("honors explicit Code Editor override only for text-readable files and rejects binary/office/archive", () => {
    expect(resolveEditor({ path: "/atlas/package.json", explicitEditor: "code" }).editor).toBe("code");
    expect(resolveEditor({ path: "/atlas/Cargo.toml", explicitEditor: "code" }).editor).toBe("code");
    expect(resolveEditor({ path: "/atlas/README.md", explicitEditor: "code" }).editor).toBe("code");
    // Office/PDF/Archive/Binary cannot be switched into Code Editor.
    expect(resolveEditor({ path: "/atlas/docs/guide.pdf", explicitEditor: "code" }).editor).toBe("module");
    expect(resolveEditor({ path: "/atlas/bundle.zip", explicitEditor: "code" }).editor).toBe("archive");
    const bin = resolveEditor({ path: "/atlas/firmware.bin", explicitEditor: "code" });
    expect(bin.unsupportedBinary).toBe(true);
    expect(bin.canSwitchToCode).toBe(false);
    expect(bin.availableActions).toEqual(["open-system", "reveal-explorer"]);
    expect(canSwitchEditorToCode("binary")).toBe(false);
    expect(canSwitchEditorToCode("text", true)).toBe(false);
  });

  it("exposes install/enable/retry actions when a TaOffice provider is unavailable", () => {
    const res = resolveEditor({
      path: "/atlas/docs/guide.pdf",
      providerAvailable: false,
      providerUnavailableReason: "taoffice-pdf is disabled",
    });
    expect(res.editor).toBe("module");
    expect(res.providerUnavailableReason).toBe("taoffice-pdf is disabled");
    expect(res.availableActions).toContain("enable-module");
    expect(res.availableActions).toContain("retry");
  });

  it("converts 0-based LSP locations to 1-based UTF-16 and clamps out-of-range locations", () => {
    expect(normalizeLocationFromLsp({ line: 0, character: 0 })).toEqual({ kind: "text", line: 1, column: 1 });
    expect(normalizeLocationFromLsp({ line: 4, character: 2 }, { line: 4, character: 9 })).toEqual({
      kind: "text",
      line: 5,
      column: 3,
      endLine: 5,
      endColumn: 10,
    });
    const clamped = clampTextLocation({ kind: "text", line: 99, column: 50 }, "first\nsecond");
    expect(clamped.clamped).toBe(true);
    expect(clamped.location).toEqual({ kind: "text", line: 2, column: 7 });
  });

  it("tracks per-group monotonic request sequences independently", () => {
    clearWorkspaceOpenSequences("ws-seq");
    const s1 = nextGroupOpenSequence("ws-seq", "primary");
    const earlier = captureGroupOpenScope("ws-seq", "primary");
    const s2 = nextGroupOpenSequence("ws-seq", "primary");
    expect(earlier()).toBe(true);
    const sOther = nextGroupOpenSequence("ws-seq", "secondary");
    expect(isGroupOpenSequenceCurrent("ws-seq", "primary", s1)).toBe(false);
    expect(isGroupOpenSequenceCurrent("ws-seq", "primary", s2)).toBe(true);
    expect(isGroupOpenSequenceCurrent("ws-seq", "secondary", sOther)).toBe(true);
    clearWorkspaceOpenSequences("ws-seq");
    expect(earlier()).toBe(false);
    nextGroupOpenSequence("ws-seq", "primary");
    expect(earlier()).toBe(false);
    expect(captureGroupOpenScope("ws-seq", "primary")()).toBe(true);
    clearWorkspaceOpenSequences("ws-seq");
  });
});

describe("openWorkspaceDocument & openFile missing-workspace protection", () => {
  beforeEach(() => {
    localStorage.clear();
    useAppStore.setState({ tabs: [], activeTabId: null, activeSideTab: "home", codeWorkspaceByTab: {} });
    useExplorerStore.setState({ tabs: [], activeTabId: null, activeDocumentTabs: {} });
    useWorkspacePlatformStore.getState().reloadFromStorage();
    setWorkspaceAvailabilityCheck({
      exists: (id) => Boolean(useWorkspacePlatformStore.getState().getWorkspace(id)),
    });
  });

  afterEach(() => {
    setFallbackWorkspaceOpener(null);
  });

  it("rejects missing or closed workspace without stealing focus or opening standalone Notepad", async () => {
    const outcome = await openWorkspaceDocument({
      workspaceId: "closed-ws",
      workspaceInstanceId: "platform:closed-ws",
      target: { kind: "absolute", path: "/atlas/package.json" },
      origin: "tree",
    });
    expect(outcome).toEqual({
      kind: "failed",
      code: "workspace_unavailable",
      detail: "Workspace closed or unavailable",
      retryable: false,
    });

    await expect(
      openFile("/atlas/package.json", { context: "workspace-tree", workspaceId: "closed-ws" }),
    ).rejects.toThrow("Workspace closed or unavailable");
    expect(useAppStore.getState().activeSideTab).toBe("home");
    expect(useExplorerStore.getState().tabs).toHaveLength(0);
  });

  it("returns cancelled immediately when AbortSignal is already aborted", async () => {
    const controller = new AbortController();
    controller.abort();
    const outcome = await openWorkspaceDocument({
      workspaceId: "ws-1",
      workspaceInstanceId: "platform:ws-1",
      target: { kind: "absolute", path: "/atlas/package.json" },
      origin: "tree",
      signal: controller.signal,
    });
    expect(outcome).toEqual({ kind: "cancelled" });
  });

  it("routes openFile with workspaceId through registered workspace document opener", async () => {
    const ws = useWorkspacePlatformStore.getState().createWorkspace({ name: "Atlas", rootPath: "/atlas" });
    const spy = vi.fn(async () => ({
      kind: "opened" as const,
      docKey: "/atlas/package.json",
      viewId: "view:pkg:1",
      groupId: "primary",
    }));
    const unregister = registerWorkspaceDocumentOpener(ws.id, spy);
    try {
      const id = await openFile("/atlas/package.json", {
        context: "workspace-tree",
        workspaceId: ws.id,
        editor: "code",
        line: 5,
      });
      expect(id).toBe("view:pkg:1");
      expect(spy).toHaveBeenCalledTimes(1);
      expect(spy).toHaveBeenCalledWith(expect.objectContaining({
        workspaceId: ws.id,
        origin: "tree",
        editor: "code",
        location: { kind: "text", line: 5, column: 1 },
      }));
    } finally {
      unregister();
    }
  });
});
