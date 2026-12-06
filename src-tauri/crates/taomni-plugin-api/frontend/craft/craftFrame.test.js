import { expect, it, vi } from "vitest";
import { connectCraft, loadCraftFonts } from "./craftFrame.js";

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
