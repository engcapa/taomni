import { beforeEach, describe, expect, it, vi } from "vitest";
const mocks = vi.hoisted(() => ({ create: vi.fn(), recognize: vi.fn(), terminate: vi.fn() }));
vi.mock("tesseract.js", () => ({ createWorker: mocks.create }));
import { recognizeOffline, recognizePrivate } from "./index";

const assets = "https://tauri.localhost/__taomni_plugins__/screenshot/0.1.2/frontend/screenshot-ocr/";

beforeEach(() => {
  vi.resetAllMocks();
  mocks.create.mockResolvedValue({ recognize: mocks.recognize, terminate: mocks.terminate });
  mocks.recognize.mockResolvedValue({ data: { text: "中文 English", tsv: "level\t..." } });
  mocks.terminate.mockResolvedValue(undefined);
});
describe("bundled offline OCR", () => {
  it("loads both languages exclusively from same-origin assets and always terminates", async () => {
    expect(await recognizeOffline("data:image/png;base64,test", assets)).toEqual({ text: "中文 English", tsv: "level\t...", langs: "bundled:eng+chi_sim" });
    const [languages, mode, options] = mocks.create.mock.calls[0];
    expect(languages).toEqual(["eng", "chi_sim"]); expect(mode).toBe(1);
    expect(options.workerPath).toBe(`${assets}worker.min.js`);
    expect(options.corePath).toBe(assets);
    expect(options.langPath).toBe(assets.slice(0, -1));
    expect(options.cacheMethod).toBe("none");
    expect(mocks.recognize).toHaveBeenCalledWith("data:image/png;base64,test", {}, { text: true, tsv: true });
    expect(mocks.terminate).toHaveBeenCalledOnce();
  });
  it("terminates when recognition fails", async () => {
    mocks.recognize.mockRejectedValue(new Error("bad PNG"));
    await expect(recognizeOffline("bad", assets)).rejects.toThrow("bad PNG");
    expect(mocks.terminate).toHaveBeenCalledOnce();
  });
  it("times out a hung initialization and terminates a late worker", async () => {
    vi.useFakeTimers();
    let resolve!: (worker: unknown) => void;
    mocks.create.mockReturnValue(new Promise((r) => { resolve = r; }));
    const result = expect(recognizeOffline("test", assets)).rejects.toThrow("timed out");
    await vi.advanceTimersByTimeAsync(90_001); await result;
    resolve({ recognize: mocks.recognize, terminate: mocks.terminate });
    await Promise.resolve(); await Promise.resolve();
    expect(mocks.terminate).toHaveBeenCalledOnce();
    vi.useRealTimers();
  });
});

const installed = assets.replace("0.1.2", "0.1.6");
// Only a synthetic minimal header is needed at the worker boundary.
function opaqueImage(type = 2) {
  const data = new Uint8Array(48);
  data.set([137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,3,0,0,0,1,8,type,0,0,0]);
  return "data:image/png;base64," + btoa(String.fromCharCode(...data));
}

describe("private desktop text recognition", () => {
  beforeEach(() => {
    vi.stubGlobal("location", new URL("https://tauri.localhost/"));
    return () => { vi.unstubAllGlobals(); vi.useRealTimers(); };
  });

  it("produces only text from bundled engines and asks for no geometry", async () => {
    const signal = new AbortController().signal;
    expect(await recognizePrivate(opaqueImage(), installed, signal)).toBe("中文 English");
    expect(mocks.recognize).toHaveBeenCalledWith(opaqueImage(), {}, { text: true, tsv: false });
    expect(mocks.create.mock.calls[0][2].workerPath).toBe(installed + "worker.min.js");
    expect(mocks.terminate).toHaveBeenCalledOnce();
  });

  it("refuses network inputs, changed asset origins and private images with alpha", async () => {
    const signal = new AbortController().signal;
    for (const base of [assets, installed + "?other", installed.replace("https:", "http:"),
      installed.replace("tauri.localhost", "example.invalid"), installed.replace("frontend", "../frontend")]) {
      await expect(recognizePrivate(opaqueImage(), base, signal)).rejects.toThrow();
    }
    for (const image of [opaqueImage(6), "https://example.invalid/img.png", "file:///tmp/img.png",
      "data:image/png;base64,MTIz", opaqueImage() + "\n"]) {
      await expect(recognizePrivate(image, installed, signal)).rejects.toThrow();
    }
    vi.stubGlobal("location", new URL("https://example.invalid/"));
    await expect(recognizePrivate(opaqueImage(), installed, signal)).rejects.toThrow();
    expect(mocks.create).not.toHaveBeenCalled();
  });

  it("does not release pixels when a worker initializes after a cancellation", async () => {
    const control = new AbortController();
    let done!: (worker: unknown) => void;
    mocks.create.mockReturnValue(new Promise((r) => { done = r; }));
    const result = recognizePrivate(opaqueImage(), installed, control.signal);
    control.abort();
    await expect(result).rejects.toThrow("cancelled");
    done({ recognize: mocks.recognize, terminate: mocks.terminate });
    await Promise.resolve();
    expect(mocks.recognize).not.toHaveBeenCalled();
    expect(mocks.terminate).toHaveBeenCalledOnce();
    await expect(recognizePrivate(opaqueImage(), installed, control.signal)).rejects.toThrow("cancelled");
    expect(mocks.create).toHaveBeenCalledOnce();
  });

  it("terminates an active worker once, even when it returns text later", async () => {
    let done!: (result: unknown) => void;
    mocks.recognize.mockReturnValue(new Promise((r) => { done = r; }));
    const control = new AbortController();
    const result = recognizePrivate(opaqueImage(), installed, control.signal);
    await Promise.resolve();
    expect(mocks.recognize).toHaveBeenCalledOnce();
    control.abort();
    await expect(result).rejects.toThrow("cancelled");
    done({ data: { text: "stale" } });
    await Promise.resolve();
    expect(mocks.terminate).toHaveBeenCalledOnce();
  });
});
