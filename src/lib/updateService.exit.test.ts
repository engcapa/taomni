import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DownloadEvent } from "@tauri-apps/plugin-updater";

const ctx = vi.hoisted(() => ({
  invoke: vi.fn(),
  close: vi.fn(),
  directInstall: vi.fn(),
  directDownload: vi.fn(),
  review: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: ctx.invoke,
  Channel: class { onmessage?: (event: DownloadEvent) => void; },
  Resource: class {
    readonly rid: number;
    constructor(rid: number) { this.rid = rid; }
    close() { return ctx.close(this.rid); }
  },
}));
vi.mock("@tauri-apps/plugin-updater", () => ({
  Update: class {
    rid: number;
    constructor(metadata: { rid: number }) { Object.assign(this, metadata); this.rid = metadata.rid; }
    close() { return ctx.close(this.rid); }
    download = ctx.directDownload;
    install = ctx.directInstall;
  },
}));
vi.mock("./openFile/documentExit", () => ({ prepareDocumentExitApproval: ctx.review }));
vi.mock("./runtime", () => ({ getAppPlatform: () => "linux", isTauriRuntime: () => true }));

import { checkForUpdate, downloadAndInstall } from "./updateService";

type DownloadRequest = {
  rid?: number;
  downloadRid?: number;
  operationId?: string;
  onEvent?: { onmessage: (event: DownloadEvent) => void };
};

describe("Core-authorized installers that exit during installation", () => {
  const metadata = { rid: 31, version: "2", currentVersion: "1", body: "QA", installOnExit: true };
  const approval = {
    operationId: () => "reviewed",
    isCurrent: vi.fn(),
    finalize: vi.fn(),
    release: vi.fn(),
  };

  beforeEach(() => {
    vi.resetAllMocks();
    approval.isCurrent.mockReturnValue(true);
    ctx.review.mockResolvedValue(approval);
    ctx.invoke.mockImplementation(async (command: string, args: DownloadRequest) => {
      if (command === "updater_check") return metadata;
      if (command === "updater_download_for_exit") {
        args.onEvent!.onmessage({ event: "Started", data: { contentLength: 17 } });
        args.onEvent!.onmessage({ event: "Progress", data: { chunkLength: 7 } });
        args.onEvent!.onmessage({ event: "Finished" });
        return 77;
      }
      if (command === "updater_install_on_exit") {
        if (!args.operationId) throw "browser-exit-approval-required";
        return;
      }
      throw new Error("Unexpected command " + command);
    });
  });

  it("downloads once and binds the approved retry to the original verified download", async () => {
    const progress = vi.fn();
    expect(await checkForUpdate()).toEqual({ version: "2", currentVersion: "1", notes: "QA" });
    await downloadAndInstall(undefined, progress);
    expect(progress).toHaveBeenCalledWith({ total: 17, downloaded: 7, percent: 41 });
    expect(ctx.invoke.mock.calls).toEqual([
      ["updater_check", { target: undefined }],
      ["updater_download_for_exit", { rid: 31, onEvent: expect.anything() }],
      ["updater_install_on_exit", { downloadRid: 77 }],
      ["updater_install_on_exit", { downloadRid: 77, operationId: "reviewed" }],
    ]);
    expect(ctx.directInstall).not.toHaveBeenCalled();
    expect(ctx.directDownload).not.toHaveBeenCalled();
    expect(approval.finalize).toHaveBeenCalledOnce();
    expect(approval.release).toHaveBeenCalledOnce();
    expect(ctx.close.mock.calls).toEqual([[77], [31]]);
  });

  it.each(["cancelled", "stale"])("cannot prepare capture or install after %s approval", async (reason) => {
    if (reason === "cancelled") ctx.review.mockResolvedValue(null);
    else approval.isCurrent.mockReturnValue(false);
    await expect(downloadAndInstall(undefined, vi.fn())).rejects.toThrow("browser-exit-" + reason);
    expect(ctx.invoke.mock.calls.map(([command]) => command)).toEqual([
      "updater_check", "updater_download_for_exit", "updater_install_on_exit",
    ]);
    expect(ctx.directInstall).not.toHaveBeenCalled();
    expect(approval.finalize).not.toHaveBeenCalled();
    expect(approval.release).toHaveBeenCalledTimes(reason === "cancelled" ? 0 : 1);
    expect(ctx.close.mock.calls).toEqual([[77], [31]]);
  });

  it("closes the download and never asks for approval when cancellation races the final event", async () => {
    const cancel = new AbortController();
    await expect(downloadAndInstall(undefined, progress => {
      if (progress.percent === 100) cancel.abort();
    }, { signal: cancel.signal })).rejects.toMatchObject({ name: "AbortError" });
    expect(ctx.invoke.mock.calls.map(([command]) => command)).toEqual(["updater_check", "updater_download_for_exit"]);
    expect(ctx.close.mock.calls).toEqual([[77], [31]]);
    expect(ctx.review).not.toHaveBeenCalled();
  });
});
