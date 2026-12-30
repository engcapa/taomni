import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import {
  editorGeneration, enterNotesEditor, reserveNotesCommit, useNotesEditorPending,
} from "./notesEditorOwnership";

function OrdinaryEditor() {
  return useNotesEditorPending() ? <p role="status">Waiting</p> : <textarea aria-label="Editor" defaultValue="Unsent" />;
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("a mounted editor always wins and an editor opening and closing invalidates any earlier observation", () => {
  const observed = editorGeneration()!;
  const first = render(<OrdinaryEditor />);
  const other = render(<OrdinaryEditor />);
  expect(editorGeneration()).toBeNull();
  expect(reserveNotesCommit(observed, Date.now() + 1000)).toBeNull();
  expect(screen.getAllByRole("textbox")).toHaveLength(2);
  other.unmount();
  expect(editorGeneration()).toBeNull();
  expect(screen.getByRole("textbox")).toHaveValue("Unsent");
  first.unmount();
  expect(editorGeneration()).not.toBe(observed);
  expect(reserveNotesCommit(observed, Date.now() + 1000)).toBeNull();
});

it("only a brand new mount waits for SQLite readback and then owns its independent input", () => {
  const reservation = reserveNotesCommit(editorGeneration()!, Date.now() + 2000)!;
  render(<OrdinaryEditor />);
  expect(screen.getByRole("status")).toHaveTextContent("Waiting");
  expect(enterNotesEditor()).toBeNull();
  act(() => reservation.release());
  expect(screen.getByRole("textbox")).toHaveValue("Unsent");
  expect(editorGeneration()).toBeNull();
  reservation.release();
  expect(editorGeneration()).toBeNull();
});

it("expiry releases a newly arriving editor even when an independent IPC reply was lost", () => {
  vi.useFakeTimers();
  const epoch = editorGeneration()!;
  expect(reserveNotesCommit(epoch, Date.now())).toBeNull();
  expect(reserveNotesCommit(epoch, Date.now() + 61_000)).toBeNull();
  const lease = reserveNotesCommit(epoch, Date.now() + 1000)!;
  render(<OrdinaryEditor />);
  expect(screen.queryByRole("textbox")).toBeNull();
  act(() => vi.advanceTimersByTime(2000));
  expect(lease.held()).toBe(false);
  expect(screen.getByRole("textbox")).toHaveValue("Unsent");
});

it("a pending floating-window launch also prevents a replacement and cannot double release", () => {
  const original = editorGeneration()!;
  const release = enterNotesEditor()!;
  expect(reserveNotesCommit(original, Date.now() + 1000)).toBeNull();
  release();
  const after = editorGeneration()!;
  release();
  expect(editorGeneration()).toBe(after);
  expect(after).not.toBe(original);
  expect(reserveNotesCommit(original, Date.now() + 1000)).toBeNull();
});
