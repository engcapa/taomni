import React from "react";
import { act, fireEvent, render, waitFor } from "@testing-library/react";
import { afterAll, beforeAll, expect, it, vi } from "vitest";

let Viewer, LegacyViewer;

class TestMessageChannel {
  port1 = { close: vi.fn(), postMessage: vi.fn() };
  port2 = { postMessage: (data) => this.port1.onmessage({ data }) };
}

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React, i18n: { useLocale: () => ({ locale: "en" }) } });
  vi.stubGlobal("MessageChannel", TestMessageChannel);
  const { craftViewer } = await import("./CraftViewer.jsx");
  Viewer = craftViewer({ name: "DeckCraft", extension: "pptx" });
  LegacyViewer = craftViewer({ name: "DeckCraft", extension: "pptx", convert: vi.fn() });
});

afterAll(() => vi.unstubAllGlobals());

function mountViewer(source, DocumentViewer = Viewer) {
  const result = render(<DocumentViewer document={source} active />);
  const { container } = result;
  const frame = container.querySelector("iframe");
  const phase = () => container.querySelector("[data-testid=taoffice-craft]").dataset.phase;
  const connect = vi.spyOn(frame.contentWindow, "postMessage").mockImplementation(() => {});
  window.dispatchEvent(new MessageEvent("message", {
    source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
  }));
  const [, , [port]] = connect.mock.calls[0];
  const receive = (message) => act(async () => { port.postMessage(message); });
  return { ...result, frame, phase, receive };
}

it("keeps a cancelled pristine conversion clean and releases edited drafts only after a copy is written", async () => {
  const release = vi.fn();
  const source = {
    extension: "odp",
    name: "review.odp",
    trackDraft: vi.fn(() => release),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("/documents/review-copy.pptx"),
    saveOriginal: vi.fn(),
  };
  const { phase, receive, getByRole, getByTestId } = mountViewer(source, LegacyViewer);
  const save = (value) => receive({ type: "saveDocument", name: "review.pptx", bytes: Uint8Array.of(value).buffer });
  await receive({ type: "opened" });
  expect(getByTestId("taoffice-craft-conversion").textContent).toContain("Imported ODP as PPTX");
  const copy = getByRole("button", { name: "Save PPTX copy…" });
  fireEvent.click(copy);
  expect(copy.disabled).toBe(true);
  await save(1);
  expect(phase()).toBe("ready");
  expect(source.trackDraft).not.toHaveBeenCalled();
  expect(copy.disabled).toBe(false);

  await receive({ type: "edited" });
  expect(phase()).toBe("dirty");
  fireEvent.click(copy);
  await save(2);
  expect(source.saveCopy.mock.calls).toEqual([[Uint8Array.of(1)], [Uint8Array.of(2)]]);
  expect(source.saveOriginal).not.toHaveBeenCalled();
  expect(release).toHaveBeenCalledOnce();
  expect(phase()).toBe("saved");
  expect(getByTestId("taoffice-craft-conversion-output").textContent).toBe("Saved copy review-copy.pptx");
});

it("keeps an original's draft after writing a copy and commits the same snapshot when closing", async () => {
  const data = Uint8Array.of(80, 75);
  const release = vi.fn();
  const source = {
    extension: "pptx",
    name: "review.pptx",
    trackDraft: vi.fn(() => release),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("revised.pptx"),
    saveOriginal: vi.fn(async ({ requestId, revision }) => ({ requestId, revision })),
  };
  const { phase, receive, unmount } = mountViewer(source);
  try {
    await receive({ type: "opened" });
    await waitFor(() => expect(phase()).toBe("ready"));
    await receive({ type: "edited" });
    await waitFor(() => expect(source.trackDraft).toHaveBeenCalledTimes(1));
    for (let copy = 1; copy <= 2; copy++) {
      await receive({ type: "saveDocument", name: source.name, bytes: data.buffer, saveAs: true });
      await waitFor(() => expect(source.saveCopy).toHaveBeenCalledTimes(copy));
      await waitFor(() => expect(phase()).toBe("dirty"));
    }
    expect(release).not.toHaveBeenCalled();
    await act(async () => {
      expect(await source.trackDraft.mock.calls[0][0].save()).toBe(true);
    });
    expect(source.saveOriginal).toHaveBeenCalledWith(expect.objectContaining({ bytes: data }));
    expect(release).toHaveBeenCalledTimes(1);
    expect(phase()).toBe("saved");
  } finally {
    unmount();
  }
});

it("opens the original save conflict dialog and keeps the draft through preview and copy retries", async () => {
  const data = Uint8Array.of(80, 75);
  const release = vi.fn();
  const source = {
    extension: "pptx",
    name: "review.pptx",
    trackDraft: vi.fn(() => release),
    saveOriginal: vi.fn().mockRejectedValue("conflict: The document was replaced or modified on disk"),
    openDiskVersion: vi.fn().mockResolvedValue(undefined),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockRejectedValueOnce(new Error("Disk full"))
      .mockResolvedValueOnce("revised.pptx"),
  };
  const { frame, phase, receive, findByRole, getByRole, queryByRole, unmount } = mountViewer(source);
  const save = () => receive({ type: "saveDocument", name: source.name, bytes: data.buffer });
  try {
    await receive({ type: "opened" });
    await receive({ type: "edited" });
    frame.focus();
    await save();
    const dialog = await findByRole("dialog", { name: "The disk version has changed" });
    expect(document.activeElement).toBe(getByRole("button", { name: "View disk version" }));
    fireEvent.keyDown(dialog, { key: "Escape", isComposing: true });
    expect(dialog.open).toBe(true);
    fireEvent.keyDown(dialog, { key: "Escape" });
    await waitFor(() => expect(queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(frame);

    await save();
    fireEvent.click(getByRole("button", { name: "View disk version" }));
    await waitFor(() => expect(queryByRole("dialog")).toBeNull());
    expect(source.openDiskVersion).toHaveBeenCalledTimes(1);
    expect(release).not.toHaveBeenCalled();

    await save();
    const copy = getByRole("button", { name: "Save a copy…" });
    fireEvent.click(copy);
    await waitFor(() => expect(copy.disabled).toBe(false));
    expect(queryByRole("dialog")).not.toBeNull();
    fireEvent.click(copy);
    expect((await findByRole("alert")).textContent).toContain("Disk full");
    fireEvent.click(copy);
    await waitFor(() => expect(queryByRole("dialog")).toBeNull());
    expect(source.saveCopy.mock.calls).toEqual([[data], [data], [data]]);
    expect(source.saveOriginal).toHaveBeenCalledTimes(3);
    expect(release).not.toHaveBeenCalled();
    expect(phase()).toBe("dirty");
    expect(document.activeElement).toBe(frame);
  } finally {
    unmount();
  }
});

it("leaves a delayed conflict in its tab without moving focus from another control", async () => {
  let rejectSave;
  const source = {
    extension: "pptx",
    name: "review.pptx",
    trackDraft: vi.fn(() => vi.fn()),
    saveOriginal: vi.fn(() => new Promise((_resolve, reject) => { rejectSave = reject; })),
    openDiskVersion: vi.fn(),
    saveCopy: vi.fn(),
  };
  const { frame, receive, getByRole, queryByRole, unmount } = mountViewer(source);
  const outside = document.createElement("button");
  document.body.appendChild(outside);
  try {
    await receive({ type: "opened" });
    frame.focus();
    await receive({ type: "saveDocument", name: source.name, bytes: Uint8Array.of(80, 75).buffer });
    outside.focus();
    await act(async () => { rejectSave(new Error("conflict: File changed")); });
    expect(document.activeElement).toBe(outside);
    expect(queryByRole("dialog")).toBeNull();
    fireEvent.click(getByRole("button", { name: "Resolve save conflict…" }));
    expect(getByRole("dialog")).toBeDefined();
  } finally {
    outside.remove();
    unmount();
  }
});
