import { expect, it, vi } from "vitest";
import { connectCraft, detectCraftInputScripts, dispatchCraftEditCommand, loadCraftFonts } from "./craftFrame.js";
import { connectCraftDocumentOpen, connectCraftPicturePicker } from "./craftDocumentOpen.js";

it("routes only picture inputs once, including when rfd has lost transient activation", async () => {
  const port = { postMessage: vi.fn() };
  const canvas = document.createElement("canvas");
  const reply = connectCraftPicturePicker(port, canvas);
  const overlay = document.createElement("div");
  overlay.id = "rfd-overlay";
  const input = document.createElement("input");
  input.id = "rfd-input";
  input.type = "file";
  overlay.append(input);
  input.accept = ".pptx,.odp";
  document.body.append(overlay);
  await Promise.resolve();
  expect(port.postMessage).not.toHaveBeenCalled();
  overlay.remove();
  input.accept = ".png,.jpeg,.jpg";
  document.body.append(overlay);
  await Promise.resolve();
  expect(port.postMessage).toHaveBeenCalledWith({ type: "choosePicture", id: 1 });
  expect(input.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }))).toBe(false);
  expect(port.postMessage).toHaveBeenCalledTimes(1);
  const cancelled = vi.fn();
  input.addEventListener("cancel", cancelled);
  reply({ id: 2, file: null });
  expect(cancelled).not.toHaveBeenCalled();
  reply({ id: 1, file: null });
  expect(cancelled).toHaveBeenCalledTimes(1);
  overlay.remove();
});

it("shares font requests across groups and loads up to four together", async () => {
  const pending = new Map();
  const load = vi.fn((family, style) => new Promise((resolve) => {
    expect(style).toBe("regular");
    pending.set(family, resolve);
  }));
  const complete = loadCraftFonts({
    families: ["A", "B", "C", "D", "E"],
    fallbacks: [["B", "F"], ["C", "G"]],
  }, load);
  expect([...pending.keys()]).toEqual(["A", "B", "C", "D"]);
  pending.get("A")(true);
  await vi.waitFor(() => expect(pending.has("E")).toBe(true));
  pending.get("B")(false);
  pending.get("C")(true);
  pending.get("D")(true);
  pending.get("E")(true);
  await vi.waitFor(() => expect(pending.has("F")).toBe(true));
  pending.get("F")(true);
  await complete;
  expect(load.mock.calls.map(([family]) => family)).toEqual(["A", "B", "C", "D", "E", "F"]);
});

it("loads styles only for resolved families after reserving the regular font budget", async () => {
  const load = vi.fn(async (family, style) => family !== "Unavailable" && style !== "italic");
  await loadCraftFonts({
    families: ["Unavailable", "Microsoft YaHei"],
    fallbacks: [["Unavailable", "Microsoft YaHei", "Noto Sans CJK SC"]],
    styles: ["bold", "italic", "boldItalic"],
  }, load);
  expect(load.mock.calls).toEqual([
    ["Unavailable", "regular"], ["Microsoft YaHei", "regular"],
    ["Microsoft YaHei", "bold"], ["Microsoft YaHei", "italic"], ["Microsoft YaHei", "boldItalic"],
  ]);
});

it("prioritizes explicit document family emphasis styles ahead of generic fallback styles", async () => {
  const order = [];
  const load = vi.fn(async (family, style) => {
    if (family === "DocBold" && style === "regular") {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    order.push(`${family}:${style}`);
    return true;
  });
  await loadCraftFonts({
    families: ["DocBold"],
    fallbacks: [["FallbackSans"]],
    styles: ["bold"],
  }, load);
  const boldCalls = order.filter((entry) => entry.endsWith(":bold"));
  expect(boldCalls).toEqual(["DocBold:bold", "FallbackSans:bold"]);
});

it("requests the first fonts during WASM startup and registers them before opening the file", async () => {
  const canvas = document.body.appendChild(document.createElement("canvas"));
  canvas.dataset.host = "page";
  const postMessage = vi.spyOn(window, "postMessage").mockImplementation(() => {});
  const port = { postMessage: vi.fn() };
  const fonts = {
    hasDocumentFont: vi.fn(() => false),
    addDocumentFont: vi.fn(() => 1),
  };
  vi.stubGlobal("connectCraftDocumentOpen", () => () => {});
  const inspect = async () => ({ name: "sample.docx" });
  vi.stubGlobal("wordcraft", { uiInspect: inspect, docInspect: inspect });
  const open = vi.fn();
  canvas.addEventListener("wordcraft:open", open);
  try {
    const init = vi.fn(async () => {
      expect(port.postMessage).toHaveBeenCalledWith({ type: "font", id: 1, family: "Office Sans", style: "regular" });
    });
    connectCraft("wordcraft", init, fonts);
    window.dispatchEvent(new MessageEvent("message", {
      source: window,
      data: "taoffice-craft-connect",
      ports: [port],
    }));
    await port.onmessage({ data: {
      type: "start", name: "sample.docx", bytes: new ArrayBuffer(1), wasm: new ArrayBuffer(1),
      fontPlan: { families: ["Office Sans"], fallbacks: [] },
    } });
    expect(init).toHaveBeenCalledOnce();
    const bytes = Uint8Array.of(5);
    await port.onmessage({ data: { type: "font", id: 1, bytes: bytes.buffer } });
    expect(fonts.hasDocumentFont).not.toHaveBeenCalled();
    expect(fonts.addDocumentFont).not.toHaveBeenCalled();
    canvas.dispatchEvent(new Event("wordcraft:ready"));
    await vi.waitFor(() => expect(port.postMessage).toHaveBeenCalledWith({ type: "opened" }));
    expect(open).toHaveBeenCalledOnce();
    expect(fonts.addDocumentFont).toHaveBeenCalledWith("Office Sans", bytes);
    expect(fonts.addDocumentFont.mock.invocationCallOrder[0]).toBeLessThan(open.mock.invocationCallOrder[0]);
  } finally {
    canvas.remove();
    performance.clearMarks("taoffice-document-font-prefetch");
    performance.clearMarks("taoffice-document-font");
    postMessage.mockRestore();
    vi.unstubAllGlobals();
  }
});

it("routes workspace new, close and switch events and syncs workspace documents to Craft", async () => {
  const port = { postMessage: vi.fn() };
  const update = connectCraftDocumentOpen(port);
  const ignoredClose = new CustomEvent("taoffice:close-document", { cancelable: true, detail: { all: false } });
  expect(window.dispatchEvent(ignoredClose)).toBe(true);
  // Without a workspace owner, New stays inside the editor.
  expect(window.dispatchEvent(new CustomEvent("taoffice:new-document", { cancelable: true }))).toBe(true);
  expect(port.postMessage).not.toHaveBeenCalled();

  update({ open: true, new: true, close: true, switch: true });
  expect(window.dispatchEvent(new CustomEvent("taoffice:new-document", { cancelable: true }))).toBe(false);
  const closeEvent = new CustomEvent("taoffice:close-document", { cancelable: true, detail: { all: true } });
  expect(window.dispatchEvent(closeEvent)).toBe(false);
  const switchEvent = new CustomEvent("taoffice:switch-document", { cancelable: true, detail: { id: "doc-2" } });
  expect(window.dispatchEvent(switchEvent)).toBe(false);
  expect(port.postMessage.mock.calls).toEqual([
    [{ type: "newDocument" }],
    [{ type: "closeDocument", all: true }],
    [{ type: "switchDocument", id: "doc-2" }],
  ]);
  update({ open: true, close: true, switch: true });
  expect(window.dispatchEvent(new CustomEvent("taoffice:new-document", { cancelable: true }))).toBe(true);
  expect(port.postMessage).toHaveBeenCalledTimes(3);

  const canvas = document.body.appendChild(document.createElement("canvas"));
  canvas.dataset.host = "page";
  const postMessage = vi.spyOn(window, "postMessage").mockImplementation(() => {});
  const framePort = { postMessage: vi.fn() };
  const execute = vi.fn(async () => ({}));
  vi.stubGlobal("connectCraftDocumentOpen", () => () => {});
  vi.stubGlobal("wordcraft", { uiInspect: async () => ({ name: "sample.docx" }), docInspect: async () => ({ name: "sample.docx" }), execute });
  try {
    connectCraft("wordcraft", async () => {}, null);
    window.dispatchEvent(new MessageEvent("message", { source: window, data: "taoffice-craft-connect", ports: [framePort] }));
    const initial = [{ id: "doc-1", title: "sample.docx", active: true, dirty: false }];
    await framePort.onmessage({ data: {
      type: "start", name: "sample.docx", bytes: new ArrayBuffer(1), wasm: new ArrayBuffer(1),
      fontPlan: { families: [], fallbacks: [] }, canNew: true, canClose: true, canSwitch: true, documents: initial,
    } });
    canvas.dispatchEvent(new Event("wordcraft:ready"));
    await vi.waitFor(() => expect(execute).toHaveBeenCalledWith("taoffice.workspaceDocuments", {
      documents: initial, canNew: true, canClose: true, canSwitch: true,
    }));
    const next = [...initial, { id: "doc-2", title: "other.docx", active: false, dirty: true }];
    await framePort.onmessage({ data: { type: "documents", documents: next } });
    expect(execute).toHaveBeenLastCalledWith("taoffice.workspaceDocuments", {
      documents: next, canNew: true, canClose: true, canSwitch: true,
    });
  } finally {
    canvas.remove();
    postMessage.mockRestore();
    vi.unstubAllGlobals();
  }
});

it("binds GridCraft workspace commands after the workbook exists and before reporting opened", async () => {
  const canvas = document.body.appendChild(document.createElement("canvas"));
  canvas.dataset.host = "page";
  const postMessage = vi.spyOn(window, "postMessage").mockImplementation(() => {});
  const framePort = { postMessage: vi.fn() };
  const execute = vi.fn(async () => ({}));
  const docInspect = vi.fn().mockRejectedValueOnce(new Error("no workbook open"))
    .mockResolvedValue({ name: "first.xlsx" });
  vi.stubGlobal("connectCraftDocumentOpen", () => () => {});
  vi.stubGlobal("gridcraft", { execute, docInspect });
  try {
    connectCraft("gridcraft", async () => {}, null);
    window.dispatchEvent(new MessageEvent("message", {
      source: window, data: "taoffice-craft-connect", ports: [framePort],
    }));
    await framePort.onmessage({ data: {
      type: "start", name: "first.xlsx", wasm: new ArrayBuffer(1), bytes: new ArrayBuffer(1),
    } });
    canvas.dispatchEvent(new Event("gridcraft:ready"));
    await vi.waitFor(() => expect(framePort.postMessage).toHaveBeenCalledWith({ type: "opened" }));
    expect(execute).toHaveBeenCalledExactlyOnceWith("taoffice.workspaceDocuments", expect.objectContaining({ canNew: true }));
    expect(execute.mock.invocationCallOrder[0]).toBeGreaterThan(docInspect.mock.invocationCallOrder[1]);
    expect(execute.mock.invocationCallOrder[0]).toBeLessThan(framePort.postMessage.mock.invocationCallOrder.at(-1));
  } finally {
    canvas.remove();
    postMessage.mockRestore();
    vi.unstubAllGlobals();
  }
});

it("dispatches macOS Edit Undo/Redo/SelectAll commands to the focused Craft target", () => {
  const canvas = document.body.appendChild(document.createElement("canvas"));
  const input = document.body.appendChild(document.createElement("input"));
  const events = [];
  const record = (target) => (event) => events.push({
    target, type: event.type, key: event.key, code: event.code, keyCode: event.keyCode,
    metaKey: event.metaKey, shiftKey: event.shiftKey,
  });
  canvas.addEventListener("keydown", record("canvas"));
  canvas.addEventListener("keyup", record("canvas"));
  input.addEventListener("keydown", record("input"));
  input.addEventListener("keyup", record("input"));
  try {
    expect(dispatchCraftEditCommand(canvas, "undo")).toBe(true);
    input.focus();
    expect(dispatchCraftEditCommand(canvas, "selectAll")).toBe(true);
    expect(dispatchCraftEditCommand(canvas, "redo")).toBe(true);
    expect(dispatchCraftEditCommand(canvas, "unknown")).toBe(false);
    expect(events).toEqual([
      { target: "canvas", type: "keydown", key: "z", code: "KeyZ", keyCode: 90, metaKey: true, shiftKey: false },
      { target: "canvas", type: "keyup", key: "z", code: "KeyZ", keyCode: 90, metaKey: true, shiftKey: false },
      { target: "input", type: "keydown", key: "a", code: "KeyA", keyCode: 65, metaKey: true, shiftKey: false },
      { target: "input", type: "keyup", key: "a", code: "KeyA", keyCode: 65, metaKey: true, shiftKey: false },
      { target: "input", type: "keydown", key: "z", code: "KeyZ", keyCode: 90, metaKey: true, shiftKey: true },
      { target: "input", type: "keyup", key: "z", code: "KeyZ", keyCode: 90, metaKey: true, shiftKey: true },
    ]);
  } finally {
    input.remove();
    canvas.remove();
  }
});

it("requests on-demand CJK script fallback fonts once per script on paste/IME input and triggers repaint", async () => {
  expect(detectCraftInputScripts("Ready after review")).toEqual([]);
  expect(detectCraftInputScripts("已审阅")).toEqual(["chinese"]);
  expect(detectCraftInputScripts("テスト한글")).toEqual(["korean", "japanese"]);

  const canvas = document.body.appendChild(document.createElement("canvas"));
  canvas.dataset.host = "page";
  const postMessage = vi.spyOn(window, "postMessage").mockImplementation(() => {});
  const port = { postMessage: vi.fn() };
  const fonts = {
    hasDocumentFont: vi.fn(() => false),
    addDocumentFont: vi.fn(() => 1),
  };
  const resize = vi.fn();
  window.addEventListener("resize", resize);
  vi.stubGlobal("connectCraftDocumentOpen", () => () => {});
  vi.stubGlobal("deckcraft", { docInspect: async () => ({ name: "review.pptx" }) });
  try {
    connectCraft("deckcraft", async () => {}, fonts);
    window.dispatchEvent(new MessageEvent("message", {
      source: window, data: "taoffice-craft-connect", ports: [port],
    }));
    await port.onmessage({ data: {
      type: "start", name: "review.pptx", bytes: new ArrayBuffer(1), wasm: new ArrayBuffer(1),
      fontPlan: { families: ["Arial"], fallbacks: [] },
    } });
    await port.onmessage({ data: { type: "font", id: 1, bytes: null } });
    canvas.dispatchEvent(new Event("deckcraft:ready"));
    await vi.waitFor(() => expect(port.postMessage).toHaveBeenCalledWith({ type: "opened" }));

    const paste = new Event("paste");
    Object.defineProperty(paste, "clipboardData", { value: { getData: () => "已审阅" } });
    window.dispatchEvent(paste);
    window.dispatchEvent(new CompositionEvent("compositionend", { data: "发言提纲" }));
    expect(port.postMessage.mock.calls.filter(([msg]) => msg.type === "scriptFallback")).toEqual([
      [{ type: "scriptFallback", script: "chinese" }],
    ]);

    const fontBytes = Uint8Array.of(9, 8, 7);
    await port.onmessage({ data: { type: "scriptFallback", family: "Noto Sans CJK SC", bytes: fontBytes.buffer } });
    expect(fonts.addDocumentFont).toHaveBeenCalledWith("Noto Sans CJK SC", fontBytes);
    expect(resize).toHaveBeenCalledOnce();
  } finally {
    window.removeEventListener("resize", resize);
    canvas.remove();
    performance.clearMarks("taoffice-document-font");
    postMessage.mockRestore();
    vi.unstubAllGlobals();
  }
});

it("hides rfd overlay, deduplicates settled picture inputs across body mutations, and cleans up on dispose", async () => {
  const port = { postMessage: vi.fn() };
  const canvas = document.body.appendChild(document.createElement("canvas"));
  const focusSpy = vi.spyOn(canvas, "focus").mockImplementation(() => {});
  const reply = connectCraftPicturePicker(port, canvas);
  const overlay = document.createElement("div");
  overlay.id = "rfd-overlay";
  const input = document.createElement("input");
  input.id = "rfd-input";
  input.type = "file";
  input.accept = ".png,.jpg";
  overlay.append(input);
  document.body.append(overlay);
  await Promise.resolve();

  expect(overlay.style.display).toBe("none");
  expect(overlay.getAttribute("aria-hidden")).toBe("true");
  expect(port.postMessage).toHaveBeenCalledTimes(1);
  expect(port.postMessage).toHaveBeenCalledWith({ type: "choosePicture", id: 1 });

  const cancelled = vi.fn();
  input.addEventListener("cancel", cancelled);
  reply({ id: 1, file: null });
  expect(cancelled).toHaveBeenCalledTimes(1);
  expect(focusSpy).toHaveBeenCalledTimes(1);

  const noise = document.createElement("div");
  document.body.append(noise);
  await Promise.resolve();
  expect(port.postMessage).toHaveBeenCalledTimes(1);

  overlay.remove();
  const overlay2 = document.createElement("div");
  overlay2.id = "rfd-overlay";
  const input2 = document.createElement("input");
  input2.id = "rfd-input";
  input2.type = "file";
  input2.accept = ".png,.jpg";
  overlay2.append(input2);
  document.body.append(overlay2);
  await Promise.resolve();
  expect(port.postMessage).toHaveBeenCalledTimes(2);
  expect(port.postMessage).toHaveBeenLastCalledWith({ type: "choosePicture", id: 2 });

  reply.dispose();
  overlay2.remove();
  noise.remove();
  const overlay3 = document.createElement("div");
  overlay3.id = "rfd-overlay";
  const input3 = document.createElement("input");
  input3.id = "rfd-input";
  input3.type = "file";
  input3.accept = ".png,.jpg";
  overlay3.append(input3);
  document.body.append(overlay3);
  await Promise.resolve();
  expect(port.postMessage).toHaveBeenCalledTimes(2);
  overlay3.remove();
  canvas.remove();
});

it("reports post-ready GridCraft document-list broadcast errors without fatal failure and allows retry", async () => {
  const canvas = document.body.appendChild(document.createElement("canvas"));
  canvas.dataset.host = "page";
  const postMessage = vi.spyOn(window, "postMessage").mockImplementation(() => {});
  const port = { postMessage: vi.fn() };
  vi.stubGlobal("connectCraftDocumentOpen", () => () => {});

  let failBroadcast = false;
  const execute = vi.fn(async (cmd) => {
    if (cmd === "taoffice.workspaceDocuments" && failBroadcast) {
      throw new Error("Transient document sync failure");
    }
    return { ok: true };
  });
  vi.stubGlobal("gridcraft", {
    docInspect: async () => ({ name: "budget.xlsx" }),
    execute,
  });

  try {
    connectCraft("gridcraft", async () => {}, null);
    window.dispatchEvent(new MessageEvent("message", {
      source: window, data: "taoffice-craft-connect", ports: [port],
    }));
    await port.onmessage({
      data: {
        type: "start",
        name: "budget.xlsx",
        bytes: new ArrayBuffer(1),
        wasm: new ArrayBuffer(1),
        documents: [{ id: "d1", title: "budget.xlsx", active: true, dirty: false }],
      },
    });
    canvas.dispatchEvent(new Event("gridcraft:ready"));
    await vi.waitFor(() => expect(port.postMessage).toHaveBeenCalledWith({ type: "opened" }));

    failBroadcast = true;
    await port.onmessage({
      data: {
        type: "documents",
        version: 2,
        documents: [{ id: "d1", title: "budget.xlsx", active: true, dirty: true }],
      },
    });
    await vi.waitFor(() =>
      expect(port.postMessage).toHaveBeenCalledWith(
        expect.objectContaining({
          type: "documentsError",
          version: 2,
          retryable: true,
        }),
      ),
    );
    expect(port.postMessage.mock.calls.filter(([msg]) => msg.type === "error")).toHaveLength(0);

    failBroadcast = false;
    await port.onmessage({
      data: {
        type: "documents",
        version: 3,
        documents: [{ id: "d1", title: "budget.xlsx", active: true, dirty: true }],
      },
    });
    await vi.waitFor(() =>
      expect(port.postMessage).toHaveBeenCalledWith({ type: "documentsSynced", version: 3 }),
    );
  } finally {
    canvas.remove();
    postMessage.mockRestore();
    vi.unstubAllGlobals();
  }
});
