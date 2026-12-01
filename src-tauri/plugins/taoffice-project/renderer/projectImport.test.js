import { Blob } from "node:buffer";
import { describe, expect, it, vi } from "vitest";
import { exportMpp, readProject } from "./projectImport.js";

const source = (extension, input) => ({ extension, read: async () => new Blob([input]) });
const signal = () => new AbortController().signal;

describe("Project import transfer", () => {
  it("passes XML directly to the renderer", async () => {
    const invoke = vi.fn();
    const bytes = await readProject({ invoke }, source("xml", "<Project/>"), signal());
    expect(new TextDecoder().decode(bytes)).toBe("<Project/>");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("transfers MPX input in order and releases the converted bytes", async () => {
    const result = "<Project/>";
    const invoke = vi.fn(async (method) => {
      if (method === "project/convert") return { size: result.length };
      if (method === "project/read") return { data: btoa(result) };
      return null;
    });
    const release = vi.fn();
    const deferCleanup = vi.fn(() => release);
    const bytes = await readProject({ invoke, deferCleanup }, source("mpx", Uint8Array.of(0x4d, 0x50)), signal());
    expect(new TextDecoder().decode(bytes)).toBe(result);
    const id = invoke.mock.calls[0][1].id;
    expect(invoke.mock.calls.map(([method, payload]) => [method, payload])).toEqual([
      ["project/begin", { id, size: 2 }],
      ["project/append", { id, offset: 0, data: "TVA=" }],
      ["project/convert", { id }],
      ["project/read", { id, offset: 0 }],
    ]);
    expect(deferCleanup).toHaveBeenCalledWith("project/close", { id });
    expect(release).toHaveBeenCalledOnce();
  });

  it("discards a truncated response and releases the failed transfer", async () => {
    const invoke = vi.fn(async (method) => {
      if (method === "project/convert") return { size: 10 };
      if (method === "project/read") return { data: btoa("<") };
      return null;
    });
    await expect(readProject({ invoke }, source("mpx", "MPX"), signal()))
      .rejects.toThrow("incomplete");
    expect(invoke).toHaveBeenLastCalledWith("project/close", { id: invoke.mock.calls[0][1].id });
  });

  it("routes binary output through the native exporter and rejects binary input", async () => {
    const invoke = vi.fn(async (method) => {
      if (method === "project/export-mpp") return { size: 2 };
      if (method === "project/read") return { data: "0M8=" };
      return null;
    });
    await expect(readProject({ invoke }, source("mpp", Uint8Array.of(0xd0, 0xcf)), signal())).rejects.toThrow("export");
    expect(invoke).not.toHaveBeenCalled();
    await expect(exportMpp({ invoke }, { xml: "<Project/>" }, signal())).resolves.toEqual(Uint8Array.of(0xd0, 0xcf));
  });
});
