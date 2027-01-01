import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { EditorView } from "@codemirror/view";
import { afterEach, expect, it, vi } from "vitest";
import { storage, type Revision, type Space } from "../../../lib/storage";
import { StorageTextEditor } from "./StorageTextEditor";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("does not replay an earlier React render over the next CodeMirror transaction", async () => {
  const frames = new Map<number, FrameRequestCallback>();
  let index = 0;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frames.set(++index, callback);
    return index;
  });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => frames.delete(id));
  const space: Space = { id: "vault", available: true, connection: "f", folder: "root", protection: "encrypted" };
  const save = vi.spyOn(storage, "saveText").mockResolvedValue({ id: "v1", path: "race.txt" } as Revision);
  vi.spyOn(storage, "status").mockResolvedValue({ active: null } as never);
  render(<StorageTextEditor source={{ target: document.createElement("button"), path: "race.txt",
    cloud: { space, version: null } }} close={vi.fn()} />);
  const pane = screen.getByTestId("storage-editor-pane");
  const view = EditorView.findFromDOM(pane.querySelector(".cm-content")!)!;
  const append = (insert: string) => view.dispatch({
    changes: { from: view.state.doc.length, insert }, userEvent: "input.type",
  });
  act(() => append("Fi"));
  // Reproduce the observed WebKit ordering. The next character has arrived
  // in CodeMirror before React commits its state and a queued frame runs.
  act(() => {
    append("r");
    for (const [id, callback] of [...frames]) {
      if (frames.delete(id)) callback(performance.now());
    }
  });
  act(() => append("st"));
  expect(view.state.doc.toString()).toBe("First");
  fireEvent.click(screen.getByTestId("storage-editor-save"));
  await waitFor(() => expect(save).toHaveBeenCalledWith("vault", "race.txt", "First", null, expect.any(String)));
});
