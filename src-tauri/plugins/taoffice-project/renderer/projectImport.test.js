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

  it("uses lease-scoped binary file transfers for MPX import without reading raw input into WebView", async () => {
    const output = new TextEncoder().encode("<Project/>");
    const readSpy = vi.fn();
    const release = vi.fn();
    const transfer = {
      write: vi.fn(),
      read: vi.fn(async () => output),
      release: vi.fn(),
    };
    const invoke = vi.fn(async (method) => {
      if (method === "project/convert-file") return { size: output.byteLength };
      throw new Error(`unexpected ${method}`);
    });
    const stagedSource = {
      extension: "mpx",
      read: readSpy,
      stageTransferInput: vi.fn(async () => ({ token: "tok-1", size: 42, release })),
    };

    const bytes = await readProject({ invoke, transfer }, stagedSource, signal());
    expect(bytes).toEqual(output);
    expect(readSpy).not.toHaveBeenCalled();
    expect(invoke).toHaveBeenCalledWith("project/convert-file", { token: "tok-1" }, expect.any(Object));
    expect(transfer.read).toHaveBeenCalledWith("tok-1", 512 * 1024 * 1024, expect.any(AbortSignal));
    expect(release).toHaveBeenCalledOnce();
  });

  it("uses binary transfer for MPP export and releases the lease on truncation or cancellation", async () => {
    const release = vi.fn();
    const transfer = {
      write: vi.fn(async () => ({ token: "tok-mpp", size: 10 })),
      read: vi.fn(async () => Uint8Array.of(0xd0, 0xcf)),
      release,
    };
    const invoke = vi.fn(async (method) => {
      if (method === "project/export-mpp-file") return { size: 2 };
      throw new Error(`unexpected ${method}`);
    });
    await expect(exportMpp({ invoke, transfer }, { xml: "<Project/>" }, signal()))
      .resolves.toEqual(Uint8Array.of(0xd0, 0xcf));
    expect(invoke).toHaveBeenCalledWith("project/export-mpp-file", { token: "tok-mpp" }, expect.any(Object));
    expect(release).toHaveBeenCalledWith("tok-mpp");

    release.mockClear();
    transfer.read.mockResolvedValueOnce(Uint8Array.of(0xd0));
    await expect(exportMpp({ invoke, transfer }, { xml: "<Project/>" }, signal()))
      .rejects.toThrow("incomplete");
    expect(release).toHaveBeenCalledWith("tok-mpp");

    release.mockClear();
    const controller = new AbortController();
    controller.abort();
    await expect(exportMpp({ invoke, transfer }, { xml: "<Project/>" }, controller.signal))
      .rejects.toThrow();
    expect(release).toHaveBeenCalledWith("tok-mpp");
  });
});
