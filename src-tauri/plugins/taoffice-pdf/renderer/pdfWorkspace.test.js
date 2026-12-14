import { afterEach, expect, it, vi } from "vitest";
import { pdfWorkspace } from "./pdfWorkspace.js";

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

it("keeps the canvas hidden until the latest same-named PDF activation has replied", async () => {
  const requests = [];
  const port = { postMessage: (message) => requests.push(message), close: vi.fn() };
  vi.stubGlobal("MessageChannel", class {
    port1 = port;
    port2 = {};
  });
  vi.stubGlobal("fetch", vi.fn(async () => ({
    ok: true,
    arrayBuffer: async () => new ArrayBuffer(1),
  })));
  const source = () => ({
    name: "report.pdf",
    read: vi.fn(async () => ({ size: 1, arrayBuffer: async () => new ArrayBuffer(1) })),
  });
  const surface = document.body.appendChild(document.createElement("div"));
  const workspace = pdfWorkspace(surface);
  const firstSource = source();
  const onFirstStatus = vi.fn();
  const first = workspace.attach(firstSource, onFirstStatus);
  const wrapper = surface.firstElementChild;
  const frame = wrapper.querySelector("iframe");
  const nextRequest = async (type, doc) => {
    await vi.waitFor(() => expect(requests.length).toBeGreaterThan(0));
    const request = requests.shift();
    expect(request).toMatchObject(doc === undefined ? { type } : { type, doc });
    return request;
  };
  const reply = (request, doc) => port.onmessage({ data: { type: "reply", request: request.request, doc } });
  const hidden = () => expect(wrapper.style.opacity).toBe("0");
  const phase = (value) => expect(wrapper.dataset.phase).toBe(value);

  first.select(true);
  await vi.waitFor(() => expect(firstSource.read).toHaveBeenCalledOnce());
  window.dispatchEvent(new MessageEvent("message", {
    source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
  }));
  void port.onmessage({ data: { type: "connected" } });
  await reply(await nextRequest("start"));
  const firstOpen = await nextRequest("open");
  await reply(firstOpen, 11);
  await reply(await nextRequest("activate", 11));
  phase("ready");

  const second = workspace.attach(source(), vi.fn());
  second.select(true);
  const secondOpen = await nextRequest("open");
  expect(secondOpen.key).not.toBe(firstOpen.key);
  first.select(true);
  hidden();
  expect(requests).toHaveLength(0);
  await reply(secondOpen, 12);
  const firstActivation = await nextRequest("activate", 11);

  second.select(true);
  const secondActivation = await nextRequest("activate", 12);
  first.select(true);
  const finalActivation = await nextRequest("activate", 11);
  await reply(firstActivation);
  hidden();
  await reply(secondActivation);
  hidden();
  await reply(finalActivation);
  expect(wrapper.style.opacity).toBe("1");
  phase("ready");
  expect(onFirstStatus).toHaveBeenLastCalledWith({ phase: "ready", message: "" });
  expect(surface.querySelectorAll("iframe")).toHaveLength(1);

  const onLockedStatus = vi.fn();
  const locked = workspace.attach({ ...source(), name: "locked.pdf" }, onLockedStatus);
  locked.select(true);
  const lockedOpen = await nextRequest("open");
  await reply(lockedOpen, null);
  expect(onLockedStatus).toHaveBeenLastCalledWith({ phase: "locked", message: "" });
  hidden();

  first.select(true);
  await reply(await nextRequest("activate", 11));
  phase("ready");
  await expect(locked.unlock("wrong tab")).resolves.toBe(false);
  expect(requests).toHaveLength(0);

  locked.select(true);
  const wrong = locked.unlock("wrong password");
  const attempt = await nextRequest("unlock");
  expect(attempt).toMatchObject({ key: lockedOpen.key, password: "wrong password" });
  await reply(attempt, null);
  await expect(wrong).resolves.toBe(false);
  expect(onLockedStatus).toHaveBeenCalledWith({ passwordRejected: true });
  hidden();

  const opened = locked.unlock("correct password");
  await reply(await nextRequest("unlock"), 13);
  await reply(await nextRequest("activate", 13));
  await expect(opened).resolves.toBe(true);
  phase("ready");
  locked.close();
  await reply(await nextRequest("close", 13));
  second.close();
  await reply(await nextRequest("close", 12));
  first.close();
  expect(surface.querySelector("iframe")).toBeNull();
  expect(port.close).toHaveBeenCalledOnce();
});

it("rebuilds a failed shared runtime without closing either attachment and keeps the canvas after a language failure", async () => {
  const requests = [];
  const ports = [];
  vi.stubGlobal("MessageChannel", class {
    port1 = { postMessage: (message) => requests.push(message), close: vi.fn() };
    port2 = {};
    constructor() { ports.push(this.port1); }
  });
  vi.stubGlobal("fetch", vi.fn()
    .mockResolvedValueOnce({ ok: false })
    .mockResolvedValue({ ok: true, arrayBuffer: async () => new ArrayBuffer(1) }));
  const surface = document.body.appendChild(document.createElement("div"));
  const workspace = pdfWorkspace(surface);
  const source = {
    name: "report.pdf",
    read: async () => ({ size: 1, arrayBuffer: async () => new ArrayBuffer(1) }),
  };
  const notices = [vi.fn(), vi.fn()];
  const first = workspace.attach(source, notices[0]);
  const second = workspace.attach(source, notices[1]);
  const connect = () => {
    window.dispatchEvent(new MessageEvent("message", {
      source: surface.querySelector("iframe").contentWindow, origin: "null", data: "taoffice-craft-ready",
    }));
    return ports.at(-1).onmessage({ data: { type: "connected" } });
  };
  const reply = async (type, value = {}) => {
    await vi.waitFor(() => expect(requests[0]?.type).toBe(type));
    const request = requests.shift().request;
    await ports.at(-1).onmessage({ data: { type: "reply", request, ...value } });
  };
  try {
    second.select(true);
    const failedFrame = surface.querySelector("iframe");
    await connect();
    await vi.waitFor(() => {
      for (const notify of notices) expect(notify).toHaveBeenLastCalledWith({
        phase: "failed", message: "Could not read the signed PDF runtime.",
      });
    });
    expect(failedFrame.isConnected).toBe(false);
    expect(ports[0].close).toHaveBeenCalledOnce();
    second.retryOpen();
    second.retryOpen();
    void connect();
    await reply("start");
    await reply("open", { doc: 12 });
    await reply("activate");
    expect(surface.querySelectorAll("iframe")).toHaveLength(1);
    second.language("zh-CN");
    await reply("language", { message: "Dictionary unavailable" });
    expect(notices[1]).toHaveBeenLastCalledWith({ runtimeError: "Dictionary unavailable" });
    expect(surface.firstElementChild.dataset.phase).toBe("ready");
    expect(surface.firstElementChild.inert).toBe(false);

    first.select(true);
    first.retryOpen();
    await reply("open", { doc: 13 });
    await reply("activate");
    expect(surface.querySelectorAll("iframe")).toHaveLength(1);
    expect(ports).toHaveLength(2);
  } finally {
    first.close();
    second.close();
  }
});

async function openPdf(overrides) {
  const requests = [];
  const port = { postMessage: (message) => requests.push(message), close: vi.fn() };
  vi.stubGlobal("MessageChannel", class { port1 = port; port2 = {}; });
  vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, arrayBuffer: async () => new ArrayBuffer(1) })));
  const release = vi.fn();
  const source = {
    name: "report.pdf",
    read: async () => ({ size: 1, arrayBuffer: async () => new ArrayBuffer(1) }),
    trackDraft: vi.fn(() => release),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("edited.pdf"),
    ...overrides,
  };
  const surface = document.body.appendChild(document.createElement("div"));
  const notify = vi.fn();
  const entry = pdfWorkspace(surface).attach(source, notify);
  entry.select(true);
  const frame = surface.querySelector("iframe");
  const receive = (data) => port.onmessage({ data });
  const next = async (type) => {
    await vi.waitFor(() => expect(requests.length).toBeGreaterThan(0));
    const request = requests.shift();
    expect(request.type).toBe(type);
    return request;
  };
  const reply = (request, doc) => receive({ type: "reply", request: request.request, doc });
  window.dispatchEvent(new MessageEvent("message", {
    source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
  }));
  void receive({ type: "connected" });
  await reply(await next("start"));
  const open = await next("open");
  await reply(open, 11);
  await reply(await next("activate"));
  return {
    requests, next, reply, receive, open, source, entry, notify, release, port, frame,
    phase: () => surface.firstElementChild.dataset.phase,
    state: (dirty, revision) => receive({ type: "states", docs: [{ key: open.key, dirty, revision }] }),
    deliver: (revision, bytes, copy = false) => receive({ type: "savedBytes", key: open.key, revision, bytes, copy }),
  };
}

it("isolates exportError from saveError, stops remaining batch choosers on cancel or error, and never triggers saveOriginal", async () => {
  let finishPart1;
  const saveOriginal = vi.fn(async ({ revision, requestId }) => ({ revision, requestId }));
  const saveCopy = vi.fn()
    .mockImplementationOnce(() => new Promise((resolve) => { finishPart1 = resolve; }))
    .mockRejectedValueOnce(Error("Export failed"))
    .mockResolvedValue("third.pdf");
  const { entry, receive, open, requests, state, notify, phase } = await openPdf({ saveOriginal, saveCopy });
  try {
    await vi.waitFor(() => expect(phase()).toBe("ready"));
    await state(true, 1);
    const pdfBytes = () => new Uint8Array([37, 80, 68, 70, 45, 49]).buffer;
    const batchPart = (batchId, index, count, name, extra = {}) => receive({
      type: "exportPdf",
      batchId,
      key: open.key,
      doc: 11,
      revision: 1,
      index,
      count,
      name,
      bytes: pdfBytes(),
      ...extra,
    });

    // Invalid export names and stale tabs are rejected into exportError, never saveError.
    await batchPart("bad-1", 0, 1, "../invalid.pdf");
    await batchPart("bad-2", 0, 1, "report.pdf");
    await receive({ type: "exportPdf", key: "closed-tab", name: "stale.pdf", bytes: pdfBytes() });
    expect(saveCopy).not.toHaveBeenCalled();
    expect(notify).toHaveBeenCalledWith({ exportError: "Invalid PDF export." });
    expect(notify).not.toHaveBeenCalledWith(expect.objectContaining({ saveError: expect.anything() }));

    // Batch 1: part 1 succeeds, part 2 fails -> part 3 is NOT prompted, exportError is set, saveError stays clean.
    await batchPart("batch-err", 0, 3, "first.pdf");
    await batchPart("batch-err", 1, 3, "second.pdf");
    await batchPart("batch-err", 2, 3, "third.pdf");
    expect(saveCopy).toHaveBeenCalledTimes(1);
    finishPart1("/out/first.pdf");
    await vi.waitFor(() => expect(saveCopy).toHaveBeenCalledTimes(2));
    await vi.waitFor(() => expect(notify).toHaveBeenCalledWith(expect.objectContaining({
      exportError: "Export failed",
      exportStatus: { completed: 1, total: 3, state: "failed" },
    })));
    expect(saveCopy.mock.calls.map(([, options]) => options.pdfExportName)).toEqual(["first.pdf", "second.pdf"]);
    expect(notify).not.toHaveBeenCalledWith(expect.objectContaining({ saveError: expect.anything() }));
    expect(saveOriginal).not.toHaveBeenCalled();
    expect(phase()).toBe("dirty");

    // Batch 2: cancelling part 1 stops part 2 immediately.
    saveCopy.mockResolvedValueOnce(null).mockResolvedValueOnce("/out/should-not-run.pdf");
    await batchPart("batch-cancel-1", 0, 2, "c1.pdf", { deleteAfter: true });
    await batchPart("batch-cancel-1", 1, 2, "c2.pdf", { deleteAfter: true });
    await vi.waitFor(() => expect(notify).toHaveBeenCalledWith({
      exportStatus: { completed: 0, total: 2, state: "cancelled" },
    }));
    expect(saveCopy).toHaveBeenCalledTimes(3);
    expect(requests.some((r) => r.type === "confirmExportDelete")).toBe(false);
    expect(requests.some((r) => r.type === "cancelExportBatch" && r.batchId === "batch-cancel-1")).toBe(true);
    requests.length = 0;

    // Batch 3: cancelling part 2 keeps part 1 count and stops part 3 without deleting pages.
    saveCopy.mockReset();
    saveCopy.mockResolvedValueOnce("/out/p1.pdf").mockResolvedValueOnce(null);
    await batchPart("batch-cancel-2", 0, 3, "p1.pdf", { deleteAfter: true });
    await batchPart("batch-cancel-2", 1, 3, "p2.pdf", { deleteAfter: true });
    await batchPart("batch-cancel-2", 2, 3, "p3.pdf", { deleteAfter: true });
    await vi.waitFor(() => expect(notify).toHaveBeenCalledWith({
      exportStatus: { completed: 1, total: 3, state: "cancelled" },
    }));
    expect(saveCopy).toHaveBeenCalledTimes(2);
    expect(requests.some((r) => r.type === "confirmExportDelete")).toBe(false);
    expect(requests.some((r) => r.type === "cancelExportBatch" && r.batchId === "batch-cancel-2")).toBe(true);
    expect(saveOriginal).not.toHaveBeenCalled();
  } finally {
    entry.close();
  }
});

it("confirms delete-after-export only when all parts succeed on the unchanged active document and skips read-only/legacy/browser exports", async () => {
  const pdfBytes = () => new Uint8Array([37, 80, 68, 70, 45, 49]).buffer;
  const saveCopy = vi.fn().mockResolvedValue("/out/saved.pdf");
  const { entry, receive, open, next, reply, requests, state, notify } = await openPdf({ saveCopy });
  try {
    await state(true, 5);
    // 1) All parts succeed with matching revision -> confirmExportDelete fires once; duplicate part ignored.
    await receive({ type: "exportPdf", batchId: "ok-1", key: open.key, doc: 11, revision: 5, index: 0, count: 2, name: "part1.pdf", deleteAfter: true, bytes: pdfBytes() });
    await receive({ type: "exportPdf", batchId: "ok-1", key: open.key, doc: 11, revision: 5, index: 0, count: 2, name: "part1.pdf", deleteAfter: true, bytes: pdfBytes() });
    await receive({ type: "exportPdf", batchId: "ok-1", key: open.key, doc: 11, revision: 5, index: 1, count: 2, name: "part2.pdf", deleteAfter: true, bytes: pdfBytes() });
    const confirm = await next("confirmExportDelete");
    expect(confirm).toMatchObject({ doc: 11, revision: 5, batchId: "ok-1" });
    await reply(confirm, true);
    expect(saveCopy).toHaveBeenCalledTimes(2);

    // 2) Editing the document while the chooser is open prevents confirmExportDelete.
    let finishExport;
    saveCopy.mockImplementationOnce(() => new Promise((resolve) => { finishExport = resolve; }));
    await receive({ type: "exportPdf", batchId: "edited-race", key: open.key, doc: 11, revision: 5, index: 0, count: 1, name: "extract.pdf", deleteAfter: true, bytes: pdfBytes() });
    await vi.waitFor(() => expect(finishExport).toBeTypeOf("function"));
    await state(true, 6);
    finishExport("/out/extract.pdf");
    const cancelled = await next("cancelExportBatch");
    expect(cancelled).toMatchObject({ batchId: "edited-race" });
    await reply(cancelled, true);
    expect(requests.some((r) => r.type === "confirmExportDelete")).toBe(false);

    // 3) Switching away while chooser is open records the saved part, stops part 2, and prevents deletion.
    let finishBeforeSwitch;
    saveCopy.mockImplementationOnce(() => new Promise((resolve) => { finishBeforeSwitch = resolve; }));
    await receive({ type: "exportPdf", batchId: "switch-race", key: open.key, doc: 11, revision: 6, index: 0, count: 2, name: "s1.pdf", deleteAfter: true, bytes: pdfBytes() });
    await receive({ type: "exportPdf", batchId: "switch-race", key: open.key, doc: 11, revision: 6, index: 1, count: 2, name: "s2.pdf", deleteAfter: true, bytes: pdfBytes() });
    await vi.waitFor(() => expect(finishBeforeSwitch).toBeTypeOf("function"));
    entry.select(false);
    finishBeforeSwitch("/out/s1.pdf");
    await vi.waitFor(() => expect(notify).toHaveBeenCalledWith({ exporting: false }));
    expect(saveCopy).toHaveBeenCalledTimes(4);
    expect(requests.some((r) => r.type === "confirmExportDelete")).toBe(false);
  } finally {
    entry.close();
  }

  // 4) Read-only PDF reports explicit exportError and never invokes saveCopy.
  const roSaveCopy = vi.fn();
  const ro = await openPdf({ readOnly: true, saveCopy: roSaveCopy });
  try {
    await ro.receive({ type: "exportPdf", batchId: "ro-1", key: ro.open.key, doc: 11, revision: 0, index: 0, count: 1, name: "ro.pdf", bytes: pdfBytes() });
    expect(roSaveCopy).not.toHaveBeenCalled();
    expect(ro.notify).toHaveBeenCalledWith({ exportError: "This PDF is read-only and cannot be exported." });
  } finally {
    ro.entry.close();
  }

  // 5) Browser download-only mode allows pure export without confirming page deletion.
  const dlSaveCopy = vi.fn().mockResolvedValue("dl.pdf");
  const dl = await openPdf({ downloadOnly: true, saveCopy: dlSaveCopy });
  try {
    await dl.receive({ type: "exportPdf", batchId: "dl-1", key: dl.open.key, doc: 11, revision: 0, index: 0, count: 1, name: "dl.pdf", deleteAfter: true, bytes: pdfBytes() });
    await vi.waitFor(() => expect(dlSaveCopy).toHaveBeenCalledTimes(1));
    const cancelMsg = await dl.next("cancelExportBatch");
    expect(cancelMsg).toMatchObject({ batchId: "dl-1" });
    await dl.reply(cancelMsg, true);
    expect(dl.requests.some((r) => r.type === "confirmExportDelete")).toBe(false);
  } finally {
    dl.entry.close();
  }
});

it("acknowledges only the saved PDF revision and removes the guard after a later full undo", async () => {
  const { entry, source, release, next, reply, requests, state, deliver, phase } = await openPdf();
  try {
    await state(true, 1);
    await deliver(1, Uint8Array.of(1).buffer);
    await vi.waitFor(() => expect(phase()).toBe("dirty"));
    expect(release).not.toHaveBeenCalled();
    expect(requests).toHaveLength(0);

    const saved = entry.retrySave();
    const ack = await next("saveAck");
    expect(ack).toMatchObject({ doc: 11, revision: 1 });
    expect(release).not.toHaveBeenCalled();
    await state(false, 2);
    await reply(ack, true);
    await expect(saved).resolves.toBe(true);
    expect(release).toHaveBeenCalledOnce();

    await state(true, 3);
    expect(source.trackDraft).toHaveBeenCalledTimes(2);
    let cancel;
    source.saveCopy.mockImplementationOnce(() => new Promise((resolve) => { cancel = () => resolve(null); }));
    await deliver(3, Uint8Array.of(2).buffer);
    await vi.waitFor(() => expect(cancel).toBeTypeOf("function"));
    await state(false, 4);
    expect(release).toHaveBeenCalledOnce();
    cancel();
    await vi.waitFor(() => expect(phase()).toBe("ready"));
    expect(release).toHaveBeenCalledTimes(2);
    expect(requests).toHaveLength(0);
  } finally {
    entry.close();
  }
});

it("writes the original through its lease and preserves edits when explicitly saving a copy", async () => {
  const saveOriginal = vi.fn(async ({ revision, requestId }) => ({ revision, requestId }));
  const saveCopy = vi.fn().mockResolvedValue("edited.pdf");
  const { entry, source, release, next, reply, requests, state, deliver, phase } = await openPdf({ saveOriginal, saveCopy });
  try {
    const bytes = Uint8Array.of(9).buffer;
    await state(true, 1);
    expect(source.trackDraft).toHaveBeenCalledWith(expect.objectContaining({ saveMode: "original" }));
    await deliver(1, bytes, true);
    await vi.waitFor(() => expect(saveCopy).toHaveBeenCalledWith(new Uint8Array(bytes)));
    await vi.waitFor(() => expect(phase()).toBe("dirty"));
    expect(saveOriginal).not.toHaveBeenCalled();
    expect(release).not.toHaveBeenCalled();
    expect(requests).toHaveLength(0);

    await deliver(1, bytes);
    const ack = await next("saveAck");
    expect(saveOriginal).toHaveBeenCalledWith({
      revision: expect.any(Number), requestId: expect.any(String), bytes: new Uint8Array(bytes),
    });
    expect(release).not.toHaveBeenCalled();
    await state(false, 2);
    await reply(ack, true);
    await vi.waitFor(() => expect(phase()).toBe("saved"));
    expect(release).toHaveBeenCalledOnce();
  } finally {
    entry.close();
  }
});

it("hands off an original-save conflict during close and retains the original draft after saving a copy", async () => {
  const saveOriginal = vi.fn().mockRejectedValue(new Error("conflict: The document was replaced"));
  const saveCopy = vi.fn().mockResolvedValue("conflict-copy.pdf");
  const revealSaveConflict = vi.fn();
  const { entry, source, next, reply, state, deliver, notify, release } = await openPdf({
    saveOriginal, saveCopy, openDiskVersion: vi.fn(), revealSaveConflict,
  });
  try {
    await state(true, 1);
    const [{ save }] = source.trackDraft.mock.calls[0];
    const handOffConflict = vi.fn(() => true);
    const closing = save({ handOffConflict });
    const request = await next("save");
    expect(request.copy).toBe(false);
    const bytes = Uint8Array.of(7).buffer;
    await deliver(1, bytes);
    await reply(request);
    await expect(closing).resolves.toBe(false);
    expect(handOffConflict).toHaveBeenCalledOnce();
    expect(revealSaveConflict).toHaveBeenCalledOnce();
    expect(notify).toHaveBeenCalledWith({ saveConflict: { returnFocus: null } });
    await expect(entry.saveCopy()).resolves.toBe(true);
    expect(saveCopy).toHaveBeenCalledWith(new Uint8Array(bytes));
    expect(saveOriginal).toHaveBeenCalledOnce();
    expect(release).not.toHaveBeenCalled();
  } finally {
    entry.close();
  }
});

it("keeps a draft when an edit returns to the old baseline during an original save", async () => {
  let confirmOriginal;
  const saveOriginal = vi.fn(({ revision, requestId }) => new Promise((resolve) => {
    confirmOriginal = () => resolve({ revision, requestId });
  }));
  const { entry, next, reply, state, deliver, release, phase } = await openPdf({ saveOriginal });
  try {
    await state(true, 1);
    await deliver(1, Uint8Array.of(9).buffer);
    await vi.waitFor(() => expect(confirmOriginal).toBeTypeOf("function"));
    await state(false, 2);
    confirmOriginal();
    await vi.waitFor(() => expect(phase()).toBe("dirty"));
    expect(release).not.toHaveBeenCalled();

    const saved = entry.retrySave();
    const request = await next("save");
    await deliver(2, Uint8Array.of(1).buffer);
    await reply(request);
    await vi.waitFor(() => expect(saveOriginal).toHaveBeenCalledTimes(2));
    confirmOriginal();
    await reply(await next("saveAck"), true);
    await expect(saved).resolves.toBe(true);
    expect(release).toHaveBeenCalledOnce();
  } finally {
    entry.close();
  }
});

it("syncs workspace documents and routes close and switch requests for the active PDF tab", async () => {
  const closeDocument = vi.fn();
  const switchDocument = vi.fn();
  const { entry, port, next, reply, frame } = await openPdf({ closeDocument, switchDocument });
  try {
    const docs = [
      { id: "pdf-1", title: "report.pdf", active: true, dirty: false },
      { id: "pdf-2", title: "other.pdf", active: false, dirty: true },
    ];
    entry.documents(docs);
    const sync = await next("documents");
    expect(sync).toMatchObject({ type: "documents", documents: docs, canClose: true, canSwitch: true });
    await reply(sync);

    await port.onmessage({ data: { type: "switchDocument", id: "pdf-2" } });
    await port.onmessage({ data: { type: "closeDocument", all: false } });
    await port.onmessage({ data: { type: "closeDocument", all: true } });
    expect(switchDocument).toHaveBeenCalledWith("pdf-2");
    expect(closeDocument).toHaveBeenNthCalledWith(1, frame, false);
    expect(closeDocument).toHaveBeenNthCalledWith(2, frame, true);

    frame.tabIndex = 0;
    frame.focus();
    const routed = new CustomEvent("taoffice:craft-edit-command", { detail: { command: "undo" }, cancelable: true });
    window.dispatchEvent(routed);
    expect(routed.defaultPrevented).toBe(true);
    expect(await next("editCommand")).toEqual({ type: "editCommand", command: "undo" });
  } finally {
    entry.close();
  }
});

it("extracts a PDF font plan on open and serves budgeted host system fonts", async () => {
  const sample = new TextEncoder().encode("%PDF-1.7\n1 0 obj << /Type /Font /Subtype /Type0 /BaseFont /SimSun /CIDSystemInfo << /Ordering (GB1) >> >> endobj\n");
  const readSystemFont = vi.fn(async (family, style) => {
    if (family === "SimSun" && style === "regular") return Uint8Array.of(1, 2, 3, 4).buffer;
    if (family === "HugeFont") return new ArrayBuffer(96 << 20);
    return new ArrayBuffer(0);
  });
  const requests = [];
  const port = { postMessage: (message) => requests.push(message), close: vi.fn() };
  vi.stubGlobal("MessageChannel", class {
    port1 = port;
    port2 = {};
  });
  vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, arrayBuffer: async () => new ArrayBuffer(1) })));
  const surface = document.body.appendChild(document.createElement("div"));
  const workspace = pdfWorkspace(surface);
  const entry = workspace.attach({
    name: "cjk.pdf",
    read: async () => ({ size: sample.byteLength, arrayBuffer: async () => sample.slice().buffer }),
    readSystemFont,
  }, vi.fn());
  const frame = surface.querySelector("iframe");
  try {
    entry.select(true);
    window.dispatchEvent(new MessageEvent("message", { source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready" }));
    void port.onmessage({ data: { type: "connected" } });
    await vi.waitFor(() => expect(requests.some((m) => m.type === "start")).toBe(true));
    const startReq = requests.shift();
    port.onmessage({ data: { type: "reply", request: startReq.request } });
    await vi.waitFor(() => expect(requests.some((m) => m.type === "open")).toBe(true));
    const openReq = requests.shift();
    expect(openReq.fontPlan.families).toEqual(["SimSun"]);
    expect(openReq.fontPlan.fallbacks).toHaveLength(1);
    port.onmessage({ data: { type: "reply", request: openReq.request, doc: 21 } });
    await vi.waitFor(() => expect(requests.some((m) => m.type === "activate")).toBe(true));
    const actReq = requests.shift();
    port.onmessage({ data: { type: "reply", request: actReq.request } });

    await port.onmessage({ data: { type: "font", id: 1, family: "SimSun", style: "regular" } });
    await vi.waitFor(() => expect(requests.some((m) => m.type === "font" && m.id === 1)).toBe(true));
    const okFont = requests.shift();
    expect(okFont.bytes).toBeInstanceOf(ArrayBuffer);
    expect(okFont.bytes.byteLength).toBe(4);

    // Oversized face exceeding remaining budget (96 MiB - 4 bytes) is rejected with null.
    await port.onmessage({ data: { type: "font", id: 2, family: "HugeFont", style: "regular" } });
    await vi.waitFor(() => expect(requests.some((m) => m.type === "font" && m.id === 2)).toBe(true));
    const dropped = requests.shift();
    expect(dropped.bytes).toBeNull();
  } finally {
    entry.close();
  }
});
