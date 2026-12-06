import { readFileSync } from "node:fs";
import React from "react";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const canvas = vi.hoisted(() => ({ read: vi.fn(), send: vi.fn(), opened: vi.fn() }));

vi.mock("./useDrawioCanvas.js", () => ({
  useDrawioCanvas({ input, onEvent }) {
    const frame = React.useRef(null);
    React.useEffect(() => {
      canvas.opened(input);
      onEvent({ type: "loaded", xml: input.xml });
    }, [input]);
    return { frame, read: canvas.read, send: canvas.send };
  },
}));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

it("retains a label edit discovered during a language switch until it is saved", async () => {
  vi.stubGlobal("__taomniHost", { React });
  const { DrawioEditor } = await import("./DrawioEditor.jsx");
  const original = readFileSync("qa-ui-auto-tests/fixtures/taoffice/visio-editable.drawio", "utf8");
  const changed = original.replace("Routing intake", "Edited intake");
  canvas.read.mockResolvedValue({ xml: changed });
  const source = {
    name: "routing.drawio",
    read: async () => ({ size: original.length, text: async () => original }),
    saveCopy: vi.fn(),
    saveOriginal: vi.fn(async ({ requestId, revision }) => ({ requestId, revision })),
    trackDraft: vi.fn(() => vi.fn()),
  };
  const label = (_, english) => english;
  const { findByTitle, findByTestId, getByRole, queryByTestId, rerender } =
    render(<DrawioEditor source={source} label={label} locale="en" />);
  const frame = await findByTitle("draw.io diagram editor");
  await waitFor(() => expect(getByRole("button", { name: "Save" })).toBeEnabled());

  rerender(<DrawioEditor source={source} label={label} locale="zh-CN" />);
  await findByTestId("taoffice-drawio-language-pending");
  expect(canvas.opened).toHaveBeenCalledOnce();
  expect(frame.inert).toBe(false);
  expect(source.saveOriginal).not.toHaveBeenCalled();

  fireEvent.click(getByRole("button", { name: "Save" }));
  await findByTitle("draw.io 图形编辑器");
  await waitFor(() => expect(canvas.opened).toHaveBeenLastCalledWith(
    expect.objectContaining({ xml: changed, locale: "zh-CN" }),
  ));
  expect(queryByTestId("taoffice-drawio-language-pending")).toBeNull();
  expect(source.saveOriginal).toHaveBeenCalledOnce();
  expect(source.saveCopy).not.toHaveBeenCalled();
});

it("hands a conflicted close save over to the diagram and keeps the draft after copying", async () => {
  vi.stubGlobal("__taomniHost", { React });
  const { DrawioEditor } = await import("./DrawioEditor.jsx");
  const original = readFileSync("qa-ui-auto-tests/fixtures/taoffice/visio-editable.drawio", "utf8");
  const changed = original.replace("Routing intake", "Edited intake");
  canvas.read.mockResolvedValue({ xml: changed });
  const write = Promise.withResolvers();
  const source = {
    name: "routing.drawio",
    read: async () => ({ size: original.length, text: async () => original }),
    saveOriginal: vi.fn(() => write.promise),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("routing-copy.drawio"),
    openDiskVersion: vi.fn(),
    revealSaveConflict: vi.fn(),
    trackDraft: vi.fn(() => vi.fn()),
  };
  const { findByTitle, findByTestId, getByRole, getByTestId, queryByTestId } =
    render(<DrawioEditor source={source} label={(_, english) => english} locale="en" />);
  const frame = await findByTitle("draw.io diagram editor");
  const save = getByRole("button", { name: "Save" });
  await waitFor(() => expect(save).toBeEnabled());
  save.focus();
  fireEvent.click(save);
  await waitFor(() => expect(source.saveOriginal).toHaveBeenCalledOnce());
  const handOffConflict = vi.fn(() => true);
  await act(async () => {
    const closing = source.trackDraft.mock.lastCall[0].save({ handOffConflict });
    write.reject(new Error("conflict: Disk changed"));
    await expect(closing).resolves.toBe(false);
  });

  expect(handOffConflict).toHaveBeenCalledOnce();
  expect(source.revealSaveConflict).toHaveBeenCalledOnce();
  await findByTestId("taoffice-document-save-conflict");
  await waitFor(() => expect(getByTestId("taoffice-document-conflict-view")).toHaveFocus());
  const copy = getByRole("button", { name: "Save a copy…" });
  fireEvent.click(copy);
  await waitFor(() => expect(copy).toBeEnabled());
  expect(queryByTestId("taoffice-document-save-conflict")).toBeInTheDocument();
  fireEvent.click(copy);
  await waitFor(() => expect(queryByTestId("taoffice-document-save-conflict")).toBeNull());
  await waitFor(() => expect(frame).toHaveFocus());
  expect(source.saveCopy).toHaveBeenCalledTimes(2);
  expect(new TextDecoder().decode(source.saveCopy.mock.lastCall[0])).toBe(changed);
  expect(getByTestId("taoffice-drawio-editor")).toHaveAttribute("data-dirty", "true");
  expect(canvas.send).not.toHaveBeenCalled();
});
