import { act, cleanup } from "@testing-library/react";
import { foldedRanges } from "@codemirror/language";
import { Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, expect, it, vi } from "vitest";
import { CodeMirrorHost } from "./CodeMirrorHost";
import { documentTextIdentity } from "./host/viewState";
import { renderEditor } from "./tests/codeMirrorHost/harness";
import type { PersistedEditorViewState } from "./workspaceLayoutPersistence";
import { WorkspaceDocumentTransactionOwner } from "./workspaceDocumentTransactionOwner";

afterEach(cleanup);

it("folds imports once the loading document arrives without replacing its editor", () => {
  const doc = "package demo;\nimport a.B;\nimport c.D;\nclass Demo {}\n";
  const rendered = renderEditor("", vi.fn(), {
    fileKey: "imports", path: "Demo.java", documentReady: false, readOnly: true,
  });
  const view = viewIn(rendered.container);
  rendered.rerender(<CodeMirrorHost {...rendered.props} doc={doc} documentReady readOnly={false} />);
  expect(viewIn(rendered.container)).toBe(view);
  expect(foldedRanges(view.state).size).toBe(1);
  expect(rendered.onChange).not.toHaveBeenCalled();
});

it("keeps explicitly expanded imports expanded after a delayed read", () => {
  const doc = "import a.B;\nimport c.D;\nclass Demo {}\n";
  const rendered = renderEditor("", vi.fn(), {
    fileKey: "imports", path: "Demo.java", documentReady: false, readOnly: true,
    initialViewState: {
      mainSelection: { anchor: 0, head: 0 }, selections: [], scrollTop: 0,
      folds: [], importsExpanded: true,
    },
  });
  rendered.rerender(<CodeMirrorHost {...rendered.props} doc={doc} documentReady readOnly={false} />);
  expect(foldedRanges(viewIn(rendered.container).state).size).toBe(0);
});

const text = Text.of(Array.from({ length: 60 }, (_, index) => `line ${index + 1} contents`));

function snapshot(line: number): PersistedEditorViewState {
  const offset = text.line(line).from;
  return {
    mainSelection: { anchor: offset, head: offset },
    selections: [],
    scrollTop: 300,
    folds: [{ from: text.line(12).from, to: text.line(15).to }],
    textIdentity: documentTextIdentity(text),
  };
}

function viewIn(container: HTMLElement): EditorView {
  return EditorView.findFromDOM(container.querySelector<HTMLElement>(".cm-editor")!)!;
}

it("waits for a slow shared file before restoring each split's own snapshot", async () => {
  const owner = new WorkspaceDocumentTransactionOwner();
  const primaryState = vi.fn();
  const secondaryState = vi.fn();
  const primary = renderEditor("", vi.fn(), {
    fileKey: "long", path: "Long.java", viewId: "primary", transactionOwner: owner,
    documentReady: false, readOnly: true, initialViewState: snapshot(41), onViewStateChange: primaryState,
  });
  const secondary = renderEditor("", vi.fn(), {
    fileKey: "long", path: "Long.java", viewId: "secondary", transactionOwner: owner,
    documentReady: false, readOnly: true, initialViewState: snapshot(6), onViewStateChange: secondaryState,
  });
  const primaryView = viewIn(primary.container);
  const secondaryView = viewIn(secondary.container);
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 200)); });
  expect(primaryState).not.toHaveBeenCalled();
  expect(secondaryState).not.toHaveBeenCalled();
  primary.rerender(<CodeMirrorHost {...primary.props} doc={text.toString()} documentRevision={1} documentReady readOnly={false} />);
  secondary.rerender(<CodeMirrorHost {...secondary.props} doc={text.toString()} documentRevision={1} documentReady readOnly={false} />);
  expect(viewIn(primary.container)).toBe(primaryView);
  expect(viewIn(secondary.container)).toBe(secondaryView);
  expect(primaryView.state.selection.main.head).toBe(text.line(41).from);
  expect(secondaryView.state.selection.main.head).toBe(text.line(6).from);
  expect(foldedRanges(primaryView.state).size).toBe(1);
  expect(foldedRanges(secondaryView.state).size).toBe(1);
  expect(primary.onChange).not.toHaveBeenCalled();
  expect(secondary.onChange).not.toHaveBeenCalled();
  act(() => primaryView.dispatch({ selection: { anchor: text.line(20).from } }));
  primary.rerender(<CodeMirrorHost {...primary.props} doc={text.toString()} documentRevision={2} documentReady readOnly={false} initialViewState={snapshot(50)} />);
  expect(primaryView.state.selection.main.head).toBe(text.line(20).from);
});

it("does not persist or cache a loading placeholder when switching away or unloading", () => {
  const onState = vi.fn();
  const rendered = renderEditor("", vi.fn(), {
    fileKey: "long", path: "Long.java", documentReady: false, readOnly: true,
    initialViewState: snapshot(41), onViewStateChange: onState,
  });
  act(() => window.dispatchEvent(new Event("beforeunload")));
  expect(onState).not.toHaveBeenCalled();
  rendered.rerender(<CodeMirrorHost {...rendered.props} fileKey="other" path="other.txt" doc="other" documentReady onViewStateChange={undefined} />);
  expect(onState).not.toHaveBeenCalled();
  rendered.rerender(<CodeMirrorHost {...rendered.props} doc={text.toString()} documentReady readOnly={false} />);
  expect(viewIn(rendered.container).state.selection.main.head).toBe(text.line(41).from);
  rendered.unmount();
  expect(onState).toHaveBeenLastCalledWith(expect.objectContaining({ mainSelection: snapshot(41).mainSelection }));
});

it("loads the retained HTML document after the user leaves its pending tab", () => {
  const owner = new WorkspaceDocumentTransactionOwner();
  owner.retainDocument("page");
  owner.retainDocument("notes");
  const source = "<!doctype html>\n<html>\n<head></head>\n<body>Ordinary HTML</body>\n</html>";
  const editor = renderEditor("", vi.fn(), {
    transactionOwner: owner, viewId: "primary", fileKey: "page", path: "page.html",
    retainedFileKeys: ["page", "notes"], documentReady: false, readOnly: true,
  });
  const view = viewIn(editor.container);
  const notes = { ...editor.props, fileKey: "notes", path: "notes.txt", doc: "Weekly notes", documentReady: true, readOnly: false };
  editor.rerender(<CodeMirrorHost {...notes} />);
  act(() => view.dispatch({ changes: { from: 12, insert: "!" }, selection: { anchor: 5 } }));
  const history = owner.getHistoryState("notes");
  expect(owner.getDocument("notes")).toBe("Weekly notes!");
  editor.rerender(<CodeMirrorHost {...editor.props} doc={source} documentReady readOnly={false} />);
  expect(viewIn(editor.container)).toBe(view);
  expect(view.state.doc.toString()).toBe(source);
  expect(owner.getDocument("page")).toBe(source);
  expect(owner.getHistoryState("page").canUndo).toBe(false);
  expect(owner.getRevision("page")).toBe(0);
  editor.rerender(<CodeMirrorHost {...notes} />);
  expect(view.state.doc.toString()).toBe("Weekly notes!");
  expect(view.state.selection.main.head).toBe(5);
  expect(owner.getHistoryState("notes")).toEqual(history);
  expect(editor.onChange).toHaveBeenCalledTimes(1);
});

it("does not give an empty loading placeholder a document lease or discard a different tab's selection", () => {
  const owner = new WorkspaceDocumentTransactionOwner();
  owner.retainDocument("notes");
  owner.retainDocument("page");
  const editor = renderEditor("hello", vi.fn(), {
    fileKey: "notes", path: "notes.txt", viewId: "primary", transactionOwner: owner,
    retainedFileKeys: ["notes", "page"],
  });
  const view = viewIn(editor.container);
  act(() => view.dispatch({ selection: { anchor: 4 } }));
  const page = { ...editor.props, fileKey: "page", path: "page.html", doc: "" };
  editor.rerender(<CodeMirrorHost {...page} documentReady={false} readOnly />);
  expect(owner.getDocument("page")).toBeNull();
  expect(view.state.readOnly).toBe(true);
  editor.rerender(<CodeMirrorHost {...page} documentReady />);
  expect(viewIn(editor.container)).toBe(view);
  expect(view.state.readOnly).toBe(false);
  expect(owner.getDocument("page")).toBe("");
  expect(owner.getHistoryState("page").canUndo).toBe(false);
  editor.rerender(<CodeMirrorHost {...editor.props} />);
  expect(view.state.selection.main.head).toBe(4);
  expect(editor.onChange).not.toHaveBeenCalled();
});

it("preserves a split's newer edits when the other pane finishes loading the same file", () => {
  const owner = new WorkspaceDocumentTransactionOwner();
  owner.retainDocument("shared");
  const base = { transactionOwner: owner, fileKey: "shared", path: "page.html" };
  const first = renderEditor("on disk", vi.fn(), { ...base, viewId: "primary" });
  const second = renderEditor("", vi.fn(), { ...base, viewId: "secondary", documentReady: false });
  const primary = viewIn(first.container);
  const secondary = viewIn(second.container);
  expect(secondary.state.readOnly).toBe(true);
  expect(secondary.state.doc.toString()).toBe("");
  act(() => primary.dispatch({ changes: { from: 7, insert: " + edit" } }));
  expect(secondary.state.doc.toString()).toBe("");
  const history = owner.getHistoryState("shared");
  second.rerender(<CodeMirrorHost {...second.props} doc="on disk" documentReady />);
  expect(viewIn(second.container)).toBe(secondary);
  expect(secondary.state.doc.toString()).toBe("on disk + edit");
  expect(primary.state.doc.toString()).toBe("on disk + edit");
  expect(owner.getDocument("shared")).toBe("on disk + edit");
  expect(owner.getHistoryState("shared")).toEqual(history);
  expect(second.onChange).not.toHaveBeenCalled();
  act(() => { owner.undo("shared", "other-pane"); });
  expect(secondary.state.doc.toString()).toBe("on disk");
  expect(primary.state.doc.toString()).toBe("on disk");
});
