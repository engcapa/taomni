import React from "react";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, expect, it, vi } from "vitest";

let Viewer, LegacyViewer, GridViewer;

class TestMessageChannel {
  port1 = { close: vi.fn(), postMessage: vi.fn() };
  port2 = { postMessage: (data) => this.port1.onmessage({ data }), sent: this.port1.postMessage };
}

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React, i18n: { useLocale: () => ({ locale: "en" }) } });
  vi.stubGlobal("MessageChannel", TestMessageChannel);
  const { craftViewer } = await import("./CraftViewer.jsx");
  Viewer = craftViewer({ name: "DeckCraft", extension: "pptx" });
  LegacyViewer = craftViewer({ name: "DeckCraft", extension: "pptx", convert: vi.fn() });
  GridViewer = craftViewer({ name: "GridCraft", extension: "xlsx" });
});

afterEach(cleanup);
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
  return { ...result, frame, phase, receive, sent: port.sent };
}

function deckMessages({ receive, sent }) {
  const docUid = 21;
  return {
    edit: (epoch) => receive({ type: "documentState", docUid, epoch, dirty: true }),
    save: (epoch, bytes, options) => receive({ type: "saveDocument", docUid, epoch,
      name: "review.pptx", bytes: bytes.buffer, ...options }),
    confirm: async (epoch) => {
      await waitFor(() => expect(sent.mock.calls.at(-1)?.[0]).toMatchObject({ type: "saveAck", docUid, epoch }));
      const [{ id }] = sent.mock.calls.at(-1);
      await receive({ type: "saveConfirmed", id, clean: true });
    },
  };
}

it("keeps a single picture chooser bound to the active writable presentation", async () => {
  const picture = new File(["image"], "photo.png", { type: "image/png" });
  let finish;
  const choosePicture = vi.fn().mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }))
    .mockResolvedValueOnce(null).mockRejectedValueOnce(new Error("Cannot open the picture"));
  const source = { name: "review.pptx", extension: "pptx", trackDraft: vi.fn(), saveCopy: vi.fn(), choosePicture };
  const { receive, sent, phase } = mountViewer(source);
  const request = (id) => receive({ type: "choosePicture", id });
  await receive({ type: "opened" });
  await request(1);
  await request(2);
  expect(choosePicture).toHaveBeenCalledTimes(1);
  expect(sent).toHaveBeenCalledWith({ type: "pictureChosen", id: 2, file: null });
  await act(async () => finish(picture));
  const [chosen] = sent.mock.calls.at(-1);
  expect(chosen.type).toBe("pictureChosen");
  expect(chosen.id).toBe(1);
  expect(chosen.file).toBe(picture);
  await request(3);
  await request(4);
  expect(sent.mock.calls.slice(-2).map(([data]) => data)).toEqual([
    { type: "pictureChosen", id: 3, file: null }, { type: "pictureChosen", id: 4, file: null },
  ]);
  expect(phase()).toBe("ready");
});

it("does not ask a read-only presentation to choose a picture", async () => {
  const choosePicture = vi.fn();
  const readOnly = mountViewer({ name: "review.pptx", extension: "pptx", readOnly: true, choosePicture });
  await readOnly.receive({ type: "opened" });
  await readOnly.receive({ type: "choosePicture", id: 5 });
  expect(choosePicture).not.toHaveBeenCalled();
});

it("waits for the matching workbook acknowledgement and guards subsequent edits until save or full undo", async () => {
  const release = vi.fn();
  const source = {
    extension: "xlsx", name: "ledger.xlsx",
    trackDraft: vi.fn(() => release),
    saveOriginal: vi.fn(async (request) => request),
    saveCopy: vi.fn(),
  };
  const { phase, receive, sent } = mountViewer(source, GridViewer);
  const state = (epoch, dirty) => receive({ type: "documentState", docUid: 10, epoch, dirty });
  const save = (epoch) => receive({ type: "saveDocument", docUid: 10, epoch,
    name: source.name, bytes: Uint8Array.of(epoch).buffer });
  const confirm = async (epoch, clean) => {
    const request = sent.mock.calls.findLast(([data]) => data.type === "saveAck")?.[0];
    expect(request).toMatchObject({ epoch, docUid: 10 });
    await receive({ type: "saveConfirmed", id: request.id, clean });
  };
  await receive({ type: "opened" });
  await state(1, true);
  await save(1);
  expect(release).not.toHaveBeenCalled();
  await state(2, true);
  await confirm(1, false);
  expect(phase()).toBe("dirty");
  expect(release).not.toHaveBeenCalled();
  await save(2);
  await confirm(2, true);
  expect(phase()).toBe("saved");
  expect(release).toHaveBeenCalledOnce();

  await state(3, false);
  await state(4, true);
  expect(source.trackDraft).toHaveBeenCalledTimes(2);
  await state(5, false);
  expect(phase()).toBe("ready");
  expect(release).toHaveBeenCalledTimes(2);
});

it("keeps a cancelled pristine conversion clean and releases edited drafts only after a copy is written", async () => {
  const release = vi.fn();
  const source = {
    extension: "odp",
    name: "review.odp",
    trackDraft: vi.fn(() => release),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("/documents/review-copy.pptx"),
    saveOriginal: vi.fn(),
  };
  const viewer = mountViewer(source, LegacyViewer);
  const { phase, receive, sent, getByRole, getByTestId } = viewer;
  const deck = deckMessages(viewer);
  await receive({ type: "opened" });
  expect(getByTestId("taoffice-craft-conversion").textContent).toContain("Imported ODP as PPTX");
  const copy = getByRole("button", { name: "Save PPTX copy…" });
  fireEvent.click(copy);
  expect(copy.disabled).toBe(true);
  await deck.save(1, Uint8Array.of(1));
  expect(phase()).toBe("ready");
  expect(sent).toHaveBeenLastCalledWith({ type: "saveCancelled", docUid: 21, epoch: 1 });
  expect(source.trackDraft).not.toHaveBeenCalled();
  expect(copy.disabled).toBe(false);

  await deck.edit(2);
  expect(phase()).toBe("dirty");
  fireEvent.click(copy);
  await deck.save(2, Uint8Array.of(2));
  expect(phase()).toBe("saving");
  expect(release).not.toHaveBeenCalled();
  await deck.confirm(2);
  expect(source.saveCopy.mock.calls).toEqual([[Uint8Array.of(1)], [Uint8Array.of(2)]]);
  expect(source.saveOriginal).not.toHaveBeenCalled();
  expect(release).toHaveBeenCalledOnce();
  expect(phase()).toBe("saved");
  expect(getByTestId("taoffice-craft-conversion-output").textContent).toBe("Saved copy review-copy.pptx");
});

it.each(["save", "copy", "close", "edit", "retry"])("separates conversion intent and disk receipts: %s", async (intent) => {
  const source = {
    extension: "ppt", name: "review.ppt", trackDraft: vi.fn(() => vi.fn()),
    saveCopy: vi.fn().mockResolvedValue("C:/reports/revised.pptx"),
    openLastCopy: vi.fn().mockResolvedValue(undefined),
  };
  if (intent === "retry") source.openLastCopy.mockRejectedValueOnce(new Error("offline"));
  const viewer = mountViewer(source, LegacyViewer);
  const deck = deckMessages(viewer);
  await viewer.receive({ type: "opened" });
  await deck.edit(1);
  expect(viewer.getByTestId("taoffice-craft-source-name").textContent).toContain("review.ppt");
  let closing;
  if (intent === "close") act(() => { closing = source.trackDraft.mock.calls[0][0].save({}); });
  if (intent === "copy") fireEvent.click(viewer.getByTestId("taoffice-craft-save-conversion"));
  await deck.save(1, Uint8Array.of(9), { saveId: "stale" });
  expect(source.saveCopy).not.toHaveBeenCalled();
  await deck.save(1, Uint8Array.of(9));
  if (intent === "edit") await deck.edit(2);
  await deck.confirm(1);
  if (closing) expect(await closing).toBe(true);
  expect(source.openLastCopy).toHaveBeenCalledTimes(["save", "retry"].includes(intent) ? 1 : 0);
  expect(viewer.phase()).toBe(intent === "edit" ? "dirty" : "saved");
  expect(viewer.getByTestId("taoffice-craft-conversion-output").textContent).toContain("revised.pptx");
  if (intent === "retry") expect(viewer.getByRole("alert").textContent).toContain("offline");
  if (intent === "retry" || intent === "copy") {
    fireEvent.click(viewer.getByTestId("taoffice-craft-open-copy"));
    expect(source.openLastCopy).toHaveBeenCalledTimes(intent === "retry" ? 2 : 1);
  }
  expect(source.saveCopy).toHaveBeenCalledOnce();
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
  const viewer = mountViewer(source);
  const { phase, receive, sent, unmount } = viewer;
  const deck = deckMessages(viewer);
  try {
    await receive({ type: "opened" });
    await waitFor(() => expect(phase()).toBe("ready"));
    await deck.edit(1);
    await waitFor(() => expect(source.trackDraft).toHaveBeenCalledTimes(1));
    for (let copy = 1; copy <= 2; copy++) {
      await deck.save(1, data, { saveAs: true });
      await waitFor(() => expect(source.saveCopy).toHaveBeenCalledTimes(copy));
      await waitFor(() => expect(phase()).toBe("dirty"));
    }
    expect(release).not.toHaveBeenCalled();
    expect(sent.mock.calls.some(([message]) => message.type === "saveAck")).toBe(false);
    let closing;
    act(() => { closing = source.trackDraft.mock.calls[0][0].save(); });
    await deck.confirm(1);
    expect(await closing).toBe(true);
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
  const viewer = mountViewer(source);
  const { frame, phase, receive, findByRole, getByRole, queryByRole, unmount } = viewer;
  const deck = deckMessages(viewer);
  const save = () => deck.save(1, data);
  try {
    await receive({ type: "opened" });
    await deck.edit(1);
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
  const viewer = mountViewer(source);
  const { frame, receive, getByRole, queryByRole, unmount } = viewer;
  const deck = deckMessages(viewer);
  const outside = document.createElement("button");
  document.body.appendChild(outside);
  try {
    await receive({ type: "opened" });
    frame.focus();
    await deck.save(1, Uint8Array.of(80, 75));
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

it("moves a close-save conflict to the editor and restores focus to the frame", async () => {
  const source = {
    extension: "pptx",
    name: "review.pptx",
    trackDraft: vi.fn(() => vi.fn()),
    saveOriginal: vi.fn().mockRejectedValue(new Error("conflict: File changed")),
    openDiskVersion: vi.fn(),
    saveCopy: vi.fn(),
    revealSaveConflict: vi.fn(),
  };
  const viewer = mountViewer(source);
  const { frame, receive, findByRole, getByRole } = viewer;
  const deck = deckMessages(viewer);
  await receive({ type: "opened" });
  await deck.edit(1);
  const handOffConflict = vi.fn(() => true);
  let saving;
  act(() => { saving = source.trackDraft.mock.calls[0][0].save({ handOffConflict }); });
  await deck.save(1, Uint8Array.of(80, 75));
  expect(await saving).toBe(false);
  expect(handOffConflict).toHaveBeenCalledOnce();
  expect(source.revealSaveConflict).toHaveBeenCalledOnce();
  const dialog = await findByRole("dialog", { name: "The disk version has changed" });
  expect(document.activeElement).toBe(getByRole("button", { name: "View disk version" }));
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(document.activeElement).toBe(frame);
});

it("saves the newer edit before acknowledging a close requested during a write", async () => {
  let confirm;
  const release = vi.fn();
  const source = {
    extension: "pptx",
    name: "review.pptx",
    trackDraft: vi.fn(() => release),
    saveOriginal: vi.fn(async (request) => request).mockImplementationOnce((request) =>
      new Promise((resolve) => { confirm = () => resolve(request); })),
    saveCopy: vi.fn(),
  };
  const viewer = mountViewer(source);
  const { phase, receive, sent } = viewer;
  const deck = deckMessages(viewer);
  await receive({ type: "opened" });
  await deck.edit(1);
  await deck.save(1, Uint8Array.of(1));
  let closing;
  act(() => { closing = source.trackDraft.mock.calls[0][0].save({ handOffConflict: vi.fn() }); });
  await deck.edit(2);
  await act(async () => { confirm(); });
  expect(phase()).toBe("saving");
  expect(release).not.toHaveBeenCalled();
  expect(sent.mock.calls.some(([message]) => message.type === "saveAck")).toBe(false);
  await deck.save(2, Uint8Array.of(2));
  await deck.confirm(2);
  expect(await closing).toBe(true);
  expect(source.saveOriginal.mock.calls.map(([request]) => request.bytes[0])).toEqual([1, 2]);
  expect(release).toHaveBeenCalledOnce();
});

it("keeps the presentation revision and close guard through PDF export, cancellation, and failure", async () => {
  const release = vi.fn();
  const source = {
    extension: "pptx",
    name: "review.pptx",
    trackDraft: vi.fn(() => release),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockRejectedValueOnce(new Error("Disk full"))
      .mockResolvedValueOnce("review.pdf"),
    saveOriginal: vi.fn(),
    copyExtensions: ["pdf"],
  };
  const viewer = mountViewer(source);
  const { getByRole, queryByRole, phase, receive, sent } = viewer;
  const bytes = Uint8Array.from(new TextEncoder().encode("%PDF-1.7\n%%EOF")).buffer;
  const exportPdf = () => receive({ type: "exportDocument", name: "slide.pdf", bytes });
  await receive({ type: "opened" });
  await deckMessages(viewer).edit(1);
  await exportPdf();
  expect(queryByRole("alert")).toBeNull();
  await exportPdf();
  expect(getByRole("alert")).toHaveTextContent("Could not export the PDF. Disk full");
  fireEvent.click(getByRole("button", { name: "Dismiss" }));
  expect(queryByRole("alert")).toBeNull();
  await exportPdf();
  expect(source.saveCopy).toHaveBeenCalledTimes(3);
  expect(source.saveCopy).toHaveBeenLastCalledWith(new Uint8Array(bytes), { extension: "pdf" });
  expect(source.saveOriginal).not.toHaveBeenCalled();
  expect(release).not.toHaveBeenCalled();
  expect(phase()).toBe("dirty");
  expect(sent.mock.calls.some(([message]) => message.type === "saveAck")).toBe(false);
});

it("syncs workspace documents without restarting and routes close and switch requests only while active", async () => {
  const closeDocument = vi.fn();
  const switchDocument = vi.fn();
  const source = {
    extension: "pptx",
    name: "first.pptx",
    readOnly: true,
    closeDocument,
    switchDocument,
  };
  const initialDocs = [{ id: "tab-1", title: "first.pptx", active: true, dirty: false }];
  const updatedDocs = [
    { id: "tab-1", title: "first.pptx", active: true, dirty: false },
    { id: "tab-2", title: "second.pptx", active: false, dirty: true },
  ];
  const result = render(<Viewer document={source} active workspaceDocuments={initialDocs} />);
  const frame = result.container.querySelector("iframe");
  const connect = vi.spyOn(frame.contentWindow, "postMessage").mockImplementation(() => {});
  window.dispatchEvent(new MessageEvent("message", {
    source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
  }));
  const [, , [port]] = connect.mock.calls[0];
  const receive = (message) => act(async () => { port.postMessage(message); });
  await receive({ type: "opened" });

  result.rerender(<Viewer document={source} active workspaceDocuments={updatedDocs} />);
  expect(result.container.querySelector("iframe")).toBe(frame);
  expect(port.sent).toHaveBeenCalledWith({ type: "documents", version: 2, documents: updatedDocs });

  await receive({ type: "switchDocument", id: "tab-2" });
  await receive({ type: "closeDocument", all: false });
  expect(switchDocument).toHaveBeenCalledWith("tab-2");
  expect(closeDocument).toHaveBeenCalledWith(frame, false);

  result.rerender(<Viewer document={source} active={false} workspaceDocuments={updatedDocs} />);
  await receive({ type: "switchDocument", id: "tab-1" });
  await receive({ type: "closeDocument", all: false });
  expect(switchDocument).toHaveBeenCalledTimes(1);
  expect(closeDocument).toHaveBeenCalledTimes(1);
});

it("routes editor New to the workspace without replacing the open document, only while active", async () => {
  const createDocument = vi.fn(async () => {});
  const source = { extension: "xlsx", name: "benchi-openapi.xlsx", readOnly: true, createDocument };
  const result = render(<Viewer document={source} active />);
  const frame = result.container.querySelector("iframe");
  const connect = vi.spyOn(frame.contentWindow, "postMessage").mockImplementation(() => {});
  window.dispatchEvent(new MessageEvent("message", {
    source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
  }));
  const [, , [port]] = connect.mock.calls[0];
  const receive = (message) => act(async () => { port.postMessage(message); });
  await receive({ type: "newDocument" });
  expect(createDocument).not.toHaveBeenCalled();
  await receive({ type: "opened" });
  await receive({ type: "newDocument" });
  expect(createDocument).toHaveBeenCalledWith(frame);
  expect(result.container.querySelector("iframe")).toBe(frame);

  createDocument.mockRejectedValueOnce(new Error("Install TaOffice Excel from the module store."));
  await receive({ type: "newDocument" });
  expect(result.getByRole("alert").textContent).toBe("Install TaOffice Excel from the module store.");

  result.rerender(<Viewer document={source} active={false} />);
  await receive({ type: "newDocument" });
  expect(createDocument).toHaveBeenCalledTimes(2);
});

it("serves allowlisted on-demand CJK script fallback fonts once per script", async () => {
  const fontBytes = Uint8Array.of(1, 2, 3, 4).buffer;
  const readSystemFont = vi.fn(async (family) => (family === "Noto Sans CJK SC" ? fontBytes : null));
  const source = {
    extension: "pptx",
    name: "english-only.pptx",
    readOnly: true,
    readSystemFont,
  };
  const { receive, sent, unmount } = mountViewer(source);
  try {
    await receive({ type: "opened" });
    await receive({ type: "scriptFallback", script: "evil-probe" });
    expect(readSystemFont).not.toHaveBeenCalled();

    await receive({ type: "scriptFallback", script: "chinese" });
    expect(sent).toHaveBeenLastCalledWith(
      { type: "scriptFallback", family: "Noto Sans CJK SC", bytes: fontBytes },
      [fontBytes],
    );
    const callCount = readSystemFont.mock.calls.length;
    await receive({ type: "scriptFallback", script: "chinese" });
    expect(readSystemFont).toHaveBeenCalledTimes(callCount);
  } finally {
    unmount();
  }
});

it("returns focus to the conversion save action after cancel even when the editor frame holds focus", async () => {
  const source = {
    extension: "odp",
    name: "review.odp",
    trackDraft: vi.fn(() => vi.fn()),
    saveCopy: vi.fn().mockResolvedValueOnce(null),
    saveOriginal: vi.fn(),
  };
  const viewer = mountViewer(source, LegacyViewer);
  const { container, frame, receive, unmount } = viewer;
  const deck = deckMessages(viewer);
  try {
    await receive({ type: "opened" });
    const copy = container.querySelector('[data-testid="taoffice-craft-save-conversion"]');
    expect(copy).not.toBeNull();
    copy.focus();
    fireEvent.click(copy);
    expect(copy.disabled).toBe(true);
    // macOS WKWebView can leave focus on the editor frame after a native save sheet is dismissed.
    frame.focus();
    expect(document.activeElement).toBe(frame);
    await deck.save(1, Uint8Array.of(1));
    await waitFor(() => expect(copy.disabled).toBe(false));
    await waitFor(() => expect(document.activeElement).toBe(copy));
  } finally {
    unmount();
  }
});

it("charges identical TTC font payloads only once against the 96 MiB document font budget", async () => {
  const sharedTtc = new Uint8Array(40 << 20);
  sharedTtc[0] = 0x74;
  sharedTtc[sharedTtc.length >> 1] = 0x55;
  sharedTtc[sharedTtc.length - 1] = 0x99;
  const boldFace = new Uint8Array(30 << 20);
  boldFace[0] = 0x42;
  const readSystemFont = vi.fn(async (family, style) => {
    if (family === "SimSun" || family === "NSimSun") return sharedTtc.slice().buffer;
    if (family === "Microsoft YaHei" && style === "regular") {
      const regular = new Uint8Array(25 << 20);
      regular[0] = 0x52;
      return regular.buffer;
    }
    if (family === "Microsoft YaHei" && style === "bold") return boldFace.slice().buffer;
    return null;
  });
  const docZip = (await import("fflate")).zipSync({
    "ppt/slides/slide1.xml": (await import("fflate")).strToU8(
      `<a:p xmlns:a="urn:slide"><a:r><a:rPr b="1"><a:ea typeface="NSimSun"/></a:rPr><a:t>中文</a:t></a:r><a:r><a:rPr b="1"><a:ea typeface="Microsoft YaHei"/></a:rPr><a:t>粗体</a:t></a:r></a:p>`,
    ),
    "ppt/theme/theme1.xml": (await import("fflate")).strToU8(
      `<a:theme xmlns:a="urn:draw"><a:fontScheme><a:minorFont><a:font script="Hans" typeface="SimSun"/></a:minorFont></a:fontScheme></a:theme>`,
    ),
  });
  const fetchSpy = vi.spyOn(globalThis, "fetch").mockResolvedValue({
    ok: true,
    arrayBuffer: async () => new ArrayBuffer(4),
  });
  const source = {
    extension: "pptx",
    name: "bold.pptx",
    readOnly: true,
    read: async () => ({ size: docZip.byteLength, arrayBuffer: async () => docZip.slice().buffer }),
    readSystemFont,
  };
  const { receive, sent, unmount } = mountViewer(source);
  try {
    await receive({ type: "connected" });
    await waitFor(() => expect(sent.mock.calls.some(([msg]) => msg.type === "start")).toBe(true));
    await receive({ type: "font", id: 1, family: "NSimSun", style: "regular" });
    await receive({ type: "font", id: 2, family: "SimSun", style: "regular" });
    await receive({ type: "font", id: 3, family: "Microsoft YaHei", style: "regular" });
    await receive({ type: "font", id: 4, family: "Microsoft YaHei", style: "bold" });
    const responses = sent.mock.calls.filter(([msg]) => msg.type === "font").map(([msg]) => msg);
    expect(responses.find((msg) => msg.id === 1)?.bytes?.byteLength).toBe(40 << 20);
    expect(responses.find((msg) => msg.id === 2)?.bytes?.byteLength).toBe(40 << 20);
    expect(responses.find((msg) => msg.id === 3)?.bytes?.byteLength).toBe(25 << 20);
    expect(responses.find((msg) => msg.id === 4)?.bytes?.byteLength).toBe(30 << 20);
  } finally {
    fetchSpy.mockRestore();
    unmount();
  }
});

it("fails a stuck sandbox startup with a visible retry instead of freezing on the opening frame", async () => {
  localStorage.setItem("taomni.craftOpeningTimeoutMs", "250");
  try {
    const source = {
      extension: "xlsx", name: "ledger.xlsx",
      read: async () => new Blob(["x"]),
    };
    const { container, phase, unmount } = mountViewer(source, GridViewer);
    expect(phase()).toBe("opening");
    await waitFor(() => expect(phase()).toBe("failed"), { timeout: 3000 });
    expect(container.querySelector("[data-testid=taoffice-craft-failed]")).not.toBeNull();
    expect(container.querySelector("[data-testid=taoffice-craft-status]")?.textContent).toContain("timed out");
    const failedFrame = container.querySelector("iframe");
    fireEvent.click(container.querySelector("[data-testid=taoffice-craft-retry]"));
    expect(phase()).toBe("opening");
    expect(container.querySelector("iframe")).not.toBe(failedFrame);
    unmount();
  } finally {
    localStorage.removeItem("taomni.craftOpeningTimeoutMs");
  }
});

it("re-arms the opening watchdog on sandbox progress messages", async () => {
  localStorage.setItem("taomni.craftOpeningTimeoutMs", "250");
  vi.useFakeTimers();
  try {
    const source = {
      extension: "xlsx", name: "ledger.xlsx",
      read: async () => new Blob(["x"]),
    };
    const { phase, receive, unmount } = mountViewer(source, GridViewer);
    await act(async () => { vi.advanceTimersByTime(100); });
    expect(phase()).toBe("opening");
    await receive({ type: "starting" });
    await act(async () => { vi.advanceTimersByTime(100); });
    expect(phase()).toBe("opening");
    await act(async () => { vi.advanceTimersByTime(200); });
    expect(phase()).toBe("failed");
    unmount();
  } finally {
    vi.useRealTimers();
    localStorage.removeItem("taomni.craftOpeningTimeoutMs");
  }
});

it("only accepts a detached editor port from the current opaque sandbox", () => {
  const { container, unmount } = render(<Viewer document={{ name: "test.pptx" }} active />);
  const frame = container.querySelector("iframe");
  const port = new TestMessageChannel().port1;
  const ready = (source, origin) => window.dispatchEvent(new MessageEvent("message", {
    source, origin, data: "taoffice-craft-ready", ports: [port],
  }));
  ready(window, "null");
  ready(frame.contentWindow, "https://example.com");
  expect(port.onmessage).toBeUndefined();
  ready(frame.contentWindow, "null");
  expect(port.onmessage).toBeTypeOf("function");
  unmount();
  expect(port.close).toHaveBeenCalled();
});
