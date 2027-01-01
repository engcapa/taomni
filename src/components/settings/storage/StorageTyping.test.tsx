import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { EditorView } from "@codemirror/view";
import { afterEach, expect, it, vi } from "vitest";
import { storage, type Revision, type Space } from "../../../lib/storage";
import { deferred } from "../../../test/backupHarness";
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

it.each(["Seed", "First"])("keeps First over %s when a peer updates between Fi and rst in CodeMirror", async (initial) => {
  const space: Space = { id: "s", available: true, connection: "c", folder: "", protection: "encrypted" };
  const version: Revision = {
    id: "initial", object: "file", path: "first.txt", parents: [], size: initial.length,
    change: { kind: "save" }, writer: "local", created: 1, deleted: false,
  };
  const newer = { ...version, id: "remote", writer: "peer", parents: [version.id] };
  const peer = deferred<string>();
  vi.spyOn(storage, "status").mockResolvedValue({ active: null } as never);
  vi.spyOn(storage, "list").mockResolvedValue({ heads: [newer], pending: [] });
  const read = vi.spyOn(storage, "readText").mockResolvedValueOnce(initial).mockReturnValueOnce(peer.promise);
  const save = vi.spyOn(storage, "saveText").mockRejectedValueOnce("STALE_BASE")
    .mockResolvedValueOnce({ ...version, id: "copy", object: "other", path: "copy.txt" });
  const source = { target: document.createElement("button"), path: version.path, cloud: { space, version } };
  const health = { heads: [newer.id], conflicts: 0, pending: 0, error: null };
  render(<StorageTextEditor source={source} health={health} close={vi.fn()} />);
  const pane = await screen.findByTestId("storage-editor-pane");
  const view = EditorView.findFromDOM(pane.querySelector(".cm-content")!)!;
  await waitFor(() => expect(read).toHaveBeenCalledTimes(2));
  act(() => view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: "Fi" }, userEvent: "input.type" }));
  await act(async () => peer.resolve("PeerChange"));
  await screen.findByTestId("storage-editor-peer");
  expect(view.state.doc.toString()).toBe("Fi");
  act(() => view.dispatch({ changes: { from: 2, insert: "rst" }, userEvent: "input.type" }));
  expect(screen.getByTestId("storage-editor-save")).toBeEnabled();
  expect(view.state.doc.toString()).toBe("First");
  fireEvent.click(screen.getByTestId("storage-editor-save"));
  await screen.findByRole("alert");
  expect(save).toHaveBeenCalledWith(space.id, version.path, "First", version, expect.any(String));
  expect(view.state.doc.toString()).toBe("First");
  fireEvent.click(screen.getByTestId("storage-editor-copy"));
  fireEvent.change(screen.getByTestId("storage-editor-path"), { target: { value: "copy.txt" } });
  fireEvent.click(screen.getByTestId("storage-editor-save"));
  await waitFor(() => expect(save).toHaveBeenLastCalledWith(space.id, "copy.txt", "First", null, expect.any(String)));
});
