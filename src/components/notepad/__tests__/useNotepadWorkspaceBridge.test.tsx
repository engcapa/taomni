import { history, undo } from "@codemirror/commands";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useNotepadWorkspaceBridge, type NotepadRevealLocation } from "../useNotepadWorkspaceBridge";

const label = (_zh: string, en: string) => en;
const views: EditorView[] = [];

function makeView(doc: string): EditorView {
  const view = new EditorView({
    state: EditorState.create({ doc, extensions: [history()] }),
    parent: document.body,
  });
  views.push(view);
  return view;
}

afterEach(() => {
  while (views.length) views.pop()?.destroy();
});

function selectionOf(view: EditorView) {
  return { from: view.state.selection.main.from, to: view.state.selection.main.to };
}

describe("useNotepadWorkspaceBridge (TASK-05 reveal / TASK-10 JSON format)", () => {
  it("formats JSON as a single transaction so one Undo restores the exact original text", () => {
    const original = "{\"b\":2,\"a\":[1,2]}\n";
    const view = makeView(original);
    const { result } = renderHook(() => useNotepadWorkspaceBridge({
      path: "/atlas/package.json",
      content: original,
      readOnly: false,
      getActiveView: () => view,
      jumpToOffset: vi.fn(),
      onError: vi.fn(),
      label,
    }));

    act(() => result.current.handleFormatJson(result.current.revision));
    expect(view.state.doc.toString()).toBe("{\n  \"b\": 2,\n  \"a\": [\n    1,\n    2\n  ]\n}\n");

    undo(view);
    expect(view.state.doc.toString()).toBe(original);
  });

  it("drops a format request bound to an older revision and reports invalid JSON bilingually with a jump", () => {
    const view = makeView("{\"a\": }");
    const onError = vi.fn();
    const jumpToOffset = vi.fn();
    const { result, rerender } = renderHook(({ content }) => useNotepadWorkspaceBridge({
      path: "/atlas/package.json",
      content,
      readOnly: false,
      getActiveView: () => view,
      jumpToOffset,
      onError,
      label,
    }), { initialProps: { content: "{\"a\": 1}" } });

    const stale = result.current.revision;
    rerender({ content: "{\"a\": }" });
    act(() => result.current.handleFormatJson(stale));
    expect(onError).not.toHaveBeenCalled();
    expect(view.state.doc.toString()).toBe("{\"a\": }");

    act(() => result.current.handleFormatJson(result.current.revision));
    expect(onError).toHaveBeenCalledWith(expect.stringMatching(/^JSON syntax error \(Ln 1, Col \d+\)/));
    expect(jumpToOffset).toHaveBeenCalledWith(expect.any(Number), expect.any(Number), { preserveFocus: true });
  });

  it("does not format read-only documents", () => {
    const view = makeView("{\"a\":1}");
    const { result } = renderHook(() => useNotepadWorkspaceBridge({
      path: "/atlas/package.json",
      content: "{\"a\":1}",
      readOnly: true,
      getActiveView: () => view,
      jumpToOffset: vi.fn(),
      onError: vi.fn(),
      label,
    }));
    act(() => result.current.handleFormatJson());
    expect(view.state.doc.toString()).toBe("{\"a\":1}");
  });

  it("applies a reveal once, clamps out-of-range targets with a notice, and ignores an older late request", () => {
    const text = "line1\nline2\nline3\nline4\nline5 is here\n";
    const view = makeView(text);
    const jumpToOffset = vi.fn((from: number, to?: number) => {
      view.dispatch({ selection: { anchor: from, head: to ?? from } });
    });
    const onError = vi.fn();
    const onRevealApplied = vi.fn();
    const { rerender } = renderHook(({ reveal }: { reveal?: NotepadRevealLocation }) => useNotepadWorkspaceBridge({
      path: "/atlas/notes.txt",
      content: text,
      readOnly: false,
      revealLocation: reveal,
      onRevealApplied,
      getActiveView: () => view,
      jumpToOffset,
      onError,
      label,
    }), { initialProps: { reveal: { kind: "text", line: 5, column: 7, seq: 2 } as NotepadRevealLocation } });

    const line5 = view.state.doc.line(5);
    expect(selectionOf(view)).toEqual({ from: line5.from + 6, to: line5.from + 6 });
    expect(onRevealApplied).toHaveBeenCalledWith(2, false);
    expect(onError).not.toHaveBeenCalled();

    // Re-rendering with the same request (remount/restore) does not jump again.
    rerender({ reveal: { kind: "text", line: 5, column: 7, seq: 2 } });
    expect(jumpToOffset).toHaveBeenCalledTimes(1);

    // An older request that arrives late never moves the cursor back.
    rerender({ reveal: { kind: "text", line: 1, column: 1, seq: 1 } });
    expect(jumpToOffset).toHaveBeenCalledTimes(1);

    // A newer, out-of-range request is clamped and reported.
    rerender({ reveal: { kind: "text", line: 99, column: 99, seq: 3 } });
    expect(jumpToOffset).toHaveBeenCalledTimes(2);
    expect(onRevealApplied).toHaveBeenLastCalledWith(3, true);
    expect(onError).toHaveBeenLastCalledWith(expect.stringContaining("outside the file"));
  });
});
