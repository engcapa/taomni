import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { ViewerCloseDialog } from "./ViewerDialogs";
import { useDocumentStore } from "../../stores/documentStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useNotepadStore } from "../../stores/notepadStore";
import { notepadBackupPrune, notepadBackupWrite, viewerSaveAs } from "../../lib/notepad/ipc";

vi.mock("../../lib/ipc/files", async (original) => ({
  ...await original<typeof import("../../lib/ipc/files")>(),
  getHomeDir: vi.fn(async () => "/home/qa"),
  selectSaveFilePath: vi.fn(async () => null),
}));

vi.mock("../../lib/notepad/ipc", async (original) => ({
  ...await original<typeof import("../../lib/notepad/ipc")>(),
  notepadBackupWrite: vi.fn(async ({ content, ...entry }) => ({
    ...entry, id: entry.docId, size: content.length, updatedAt: 1,
  })),
  notepadBackupPrune: vi.fn(async () => {}),
  viewerSaveAs: vi.fn(async ({ path, content }: { path: string; content: string }) => ({
    path,
    hash: "saved-hash",
    size: content.length,
    mtime: 42,
  })),
}));

const untitledPath = "untitled:dialog-test-1";

function seedUntitledTab(content = "draft body", options: { id?: string; fileWorkspace?: "notepad" } = {}) {
  useDocumentStore.getState().createUntitled(untitledPath, { content });
  useNotepadStore.getState().ensureDoc(untitledPath, "Untitled 1");
  useExplorerStore.getState().openTab({
    id: options.id ?? "explorer-untitled-tab",
    type: "file-viewer",
    title: "Untitled 1",
    closable: true,
    ...(options.fileWorkspace ? { fileWorkspace: options.fileWorkspace } : {}),
    fileViewer: { path: untitledPath, kind: "text", mode: "notepad", source: "local", untitled: true, title: "Untitled 1" },
  });
}

afterEach(() => cleanup());

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  useDocumentStore.setState({ documents: {}, moduleDrafts: {}, closeRequest: undefined, draftError: undefined });
  useNotepadStore.setState({ docs: {} });
  useExplorerStore.setState({ tabs: [], activeTabId: null, activeDocumentTabs: {} });
});

describe("ViewerCloseDialog for untitled drafts", () => {
  it("shows the untitled title and supports cancel, discard, and keep draft", async () => {
    seedUntitledTab("keep or discard");
    render(<ViewerCloseDialog />);

    useExplorerStore.getState().closeTab("explorer-untitled-tab");
    expect(await screen.findByTestId("viewer-close-dialog")).toBeInTheDocument();
    expect(screen.getByTestId("viewer-close-dialog")).toHaveTextContent("Untitled 1");
    expect(screen.getByTestId("viewer-close-dialog")).not.toHaveTextContent(untitledPath);

    fireEvent.click(screen.getByTestId("viewer-close-cancel"));
    await waitFor(() => expect(screen.queryByTestId("viewer-close-dialog")).not.toBeInTheDocument());
    expect(useExplorerStore.getState().tabs).toHaveLength(1);

    useExplorerStore.getState().closeTab("explorer-untitled-tab");
    fireEvent.click(await screen.findByTestId("viewer-close-keep-draft"));
    await waitFor(() => expect(useExplorerStore.getState().tabs).toHaveLength(0));
    expect(notepadBackupWrite).toHaveBeenCalledWith(expect.objectContaining({ docId: untitledPath, content: "keep or discard" }));

    seedUntitledTab("throw away");
    useExplorerStore.getState().closeTab("explorer-untitled-tab");
    fireEvent.click(await screen.findByTestId("viewer-close-discard"));
    await waitFor(() => expect(useExplorerStore.getState().tabs).toHaveLength(0));
    expect(useDocumentStore.getState().documents[untitledPath]?.dirty).toBe(false);
    expect(notepadBackupPrune).toHaveBeenCalledWith(untitledPath);
  });

  it("prompts for Save As, Keep draft, Discard, and Cancel in the Tao Notepad workspace", async () => {
    seedUntitledTab("notepad body", { id: "notepad-untitled-tab", fileWorkspace: "notepad" });
    render(<ViewerCloseDialog />);

    useExplorerStore.getState().closeTab("notepad-untitled-tab");
    expect(await screen.findByTestId("viewer-close-dialog")).toBeInTheDocument();
    expect(screen.getByTestId("viewer-close-dialog")).toHaveTextContent("Untitled 1");

    fireEvent.click(screen.getByTestId("viewer-close-cancel"));
    await waitFor(() => expect(screen.queryByTestId("viewer-close-dialog")).not.toBeInTheDocument());
    expect(useExplorerStore.getState().tabs).toHaveLength(1);

    useExplorerStore.getState().closeTab("notepad-untitled-tab");
    fireEvent.click(await screen.findByTestId("viewer-close-save"));
    const input = await screen.findByTestId("notepad-save-as-input");
    fireEvent.change(input, { target: { value: "/home/qa/notepad-saved.txt" } });
    fireEvent.click(screen.getByTestId("notepad-save-as-confirm"));
    await waitFor(() => expect(useExplorerStore.getState().tabs).toHaveLength(0));
    expect(viewerSaveAs).toHaveBeenCalledWith(expect.objectContaining({
      path: "/home/qa/notepad-saved.txt",
      content: "notepad body",
      overwrite: false,
    }));
    expect(notepadBackupPrune).toHaveBeenCalledWith(untitledPath);

    seedUntitledTab("keep workspace body", { id: "notepad-keep-tab", fileWorkspace: "notepad" });
    useExplorerStore.getState().closeTab("notepad-keep-tab");
    fireEvent.click(await screen.findByTestId("viewer-close-keep-draft"));
    await waitFor(() => expect(useExplorerStore.getState().tabs).toHaveLength(0));
    expect(notepadBackupWrite).toHaveBeenCalledWith(expect.objectContaining({
      docId: untitledPath,
      content: "keep workspace body",
    }));

    seedUntitledTab("discard workspace body", { id: "notepad-discard-tab", fileWorkspace: "notepad" });
    useExplorerStore.getState().closeTab("notepad-discard-tab");
    fireEvent.click(await screen.findByTestId("viewer-close-discard"));
    await waitFor(() => expect(useExplorerStore.getState().tabs).toHaveLength(0));
  });

  it("opens Save As when saving an untitled draft and closes only after Save As confirms", async () => {
    seedUntitledTab("save me to disk");
    render(<ViewerCloseDialog />);

    useExplorerStore.getState().closeTab("explorer-untitled-tab");
    fireEvent.click(await screen.findByTestId("viewer-close-save"));
    const input = await screen.findByTestId("notepad-save-as-input");
    expect(input).toHaveValue("/home/qa/Untitled 1.txt");

    // Canceling Save As returns to the close prompt and leaves the tab open.
    fireEvent.keyDown(window, { key: "Escape" });
    expect(await screen.findByTestId("viewer-close-dialog")).toBeInTheDocument();
    expect(useExplorerStore.getState().tabs).toHaveLength(1);
    expect(viewerSaveAs).not.toHaveBeenCalled();

    // Confirming Save As writes the file, rekeys, prunes the untitled backup, and closes the tab.
    fireEvent.click(screen.getByTestId("viewer-close-save"));
    const inputAgain = await screen.findByTestId("notepad-save-as-input");
    fireEvent.change(inputAgain, { target: { value: "/home/qa/final-note.txt" } });
    fireEvent.click(screen.getByTestId("notepad-save-as-confirm"));

    await waitFor(() => expect(useExplorerStore.getState().tabs).toHaveLength(0));
    expect(viewerSaveAs).toHaveBeenCalledWith(expect.objectContaining({
      path: "/home/qa/final-note.txt",
      content: "save me to disk",
      overwrite: false,
    }));
    expect(notepadBackupPrune).toHaveBeenCalledWith(untitledPath);
    expect(useDocumentStore.getState().documents["/home/qa/final-note.txt"]?.dirty).toBe(false);
  });
});
