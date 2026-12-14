import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { embeddedNotepadViewKey, hasEmbeddedNotepadCommands } from "../../../lib/notepad/host/embeddedCommands";
import type { ViewerDocument } from "../../../lib/viewer";
import {
  selectDocumentViewStatus,
  useWorkspaceDocumentViewStatusStore,
} from "../../../stores/codeWorkspace/documentViewStatus";
import { useDocumentStore } from "../../../stores/documentStore";
import { resetNotepadPreferences } from "../../../stores/notepadPreferences";
import { useNotepadStore } from "../../../stores/notepadStore";
import { NotepadEditor } from "../NotepadEditor";

function makeDoc(overrides: Partial<ViewerDocument> = {}): ViewerDocument {
  return {
    key: "/atlas/package.json",
    path: "/atlas/package.json",
    kind: "text",
    content: "{\n  \"name\": \"atlas\"\n}\n",
    savedContent: "{\n  \"name\": \"atlas\"\n}\n",
    savedHash: "h1",
    encoding: "UTF-8",
    savedEncoding: "UTF-8",
    bom: false,
    savedBom: false,
    eol: "LF",
    savedEol: "LF",
    originalLineEndings: ["\n"],
    dirty: false,
    mtime: 1,
    size: 24,
    readOnly: false,
    loading: false,
    saving: false,
    large: false,
    truncated: false,
    revision: 1,
    chunkOffset: 0,
    nextOffset: 0,
    eof: true,
    ...overrides,
  };
}

const view = { workspaceInstanceId: "ws-np", groupId: "g-right", viewId: "view-pkg" };

describe("NotepadEditor embedded in a Code Workspace group (TASK-05 / Scheme B)", () => {
  beforeEach(() => {
    localStorage.clear();
    resetNotepadPreferences();
    useDocumentStore.setState({ documents: {}, closeRequest: undefined, draftError: undefined });
    useNotepadStore.setState({ docs: {}, results: [], resultsTitle: "", compare: null });
    useWorkspaceDocumentViewStatusStore.setState({ byKey: {} });
  });

  afterEach(() => {
    cleanup();
  });

  it("keeps the full standalone shell: status bar and in-tab split stay available", () => {
    const doc = makeDoc();
    useDocumentStore.setState({ documents: { [doc.key]: doc } });
    render(<NotepadEditor document={doc} onError={vi.fn()} onCursorChange={vi.fn()} />);

    expect(screen.getByTestId("notepad-status-bar")).toBeInTheDocument();
    expect(screen.getByTestId("notepad-tool-split")).toBeInTheDocument();
    expect(screen.getByTestId("notepad-menubar")).toBeInTheDocument();
    expect(screen.getByTestId("notepad-toolbar").getAttribute("data-embedded")).toBeNull();
  });

  it("drops the duplicate status bar and in-tab split, keeps Notepad menu and save, and publishes workspace status", async () => {
    const doc = makeDoc({ dirty: true, content: "{\n  \"name\": \"atlas\",\n}\n" });
    useDocumentStore.setState({ documents: { [doc.key]: doc } });
    const { unmount } = render(
      <NotepadEditor
        document={doc}
        workspaceId="ws-1"
        embeddedInWorkspace
        workspaceView={view}
        onError={vi.fn()}
        onCursorChange={vi.fn()}
      />,
    );

    expect(screen.queryByTestId("notepad-status-bar")).toBeNull();
    expect(screen.queryByTestId("notepad-tool-split")).toBeNull();
    expect(screen.queryByTestId("notepad-tool-sync-scroll")).toBeNull();
    // Notepad-specific entries (encoding, syntax, tools) stay reachable from its single menu button.
    expect(screen.getByTestId("notepad-main-menu")).toBeInTheDocument();
    expect(screen.getByTestId("viewer-save")).toBeInTheDocument();
    expect(screen.getByTestId("notepad-toolbar").getAttribute("data-embedded")).toBe("true");

    await waitFor(() => {
      const status = selectDocumentViewStatus(
        useWorkspaceDocumentViewStatusStore.getState(),
        view.workspaceInstanceId,
        view.groupId,
        view.viewId,
      );
      expect(status).toMatchObject({
        docKey: doc.key,
        line: 1,
        column: 1,
        encoding: "UTF-8",
        eol: "LF",
        languageId: "JSON",
        dirty: true,
        readOnly: false,
      });
    });
    const viewKey = embeddedNotepadViewKey(view.workspaceInstanceId, view.groupId, view.viewId);
    expect(hasEmbeddedNotepadCommands(viewKey)).toBe(true);

    act(() => unmount());
    // A closed view never leaves stale status or a dangling command target.
    expect(selectDocumentViewStatus(
      useWorkspaceDocumentViewStatusStore.getState(),
      view.workspaceInstanceId,
      view.groupId,
      view.viewId,
    )).toBeNull();
    expect(hasEmbeddedNotepadCommands(viewKey)).toBe(false);
  });

  it("delegates the Notepad split command to the workspace layout when embedded", async () => {
    const doc = makeDoc();
    useDocumentStore.setState({ documents: { [doc.key]: doc } });
    const onDelegateSplit = vi.fn();
    render(
      <NotepadEditor
        document={doc}
        workspaceId="ws-1"
        embeddedInWorkspace
        workspaceView={view}
        onDelegateSplit={onDelegateSplit}
        onError={vi.fn()}
        onCursorChange={vi.fn()}
      />,
    );
    const { executeEmbeddedNotepadCommand } = await import("../../../lib/notepad/host/embeddedCommands");
    await act(async () => {
      await executeEmbeddedNotepadCommand(
        embeddedNotepadViewKey(view.workspaceInstanceId, view.groupId, view.viewId),
        "view.toggleSplit",
      );
    });
    await waitFor(() => expect(onDelegateSplit).toHaveBeenCalledWith("right"));
    expect(useNotepadStore.getState().docs[doc.key]?.split ?? false).toBe(false);
  });
});
