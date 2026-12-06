import { readFileSync } from "node:fs";
import React from "react";
import { fireEvent, render, waitFor } from "@testing-library/react";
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

afterEach(() => vi.unstubAllGlobals());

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
