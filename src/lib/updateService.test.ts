import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(
    async (_command: string, _args?: Record<string, unknown>): Promise<unknown> => undefined,
  ),
  review: vi.fn(),
  relaunch: vi.fn(async () => undefined),
  check: vi.fn(),
  download: vi.fn(async () => undefined),
  install: vi.fn(async () => undefined),
  close: vi.fn(async () => undefined),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: [string, Record<string, unknown>?]) =>
    args[0] === "updater_check" ? mocks.check(args[1]) : mocks.invoke(...args),
}));

vi.mock("@tauri-apps/plugin-process", () => ({
  relaunch: mocks.relaunch,
}));

vi.mock("@tauri-apps/plugin-updater", () => ({
  Update: function (metadata: unknown) { return metadata; },
}));

vi.mock("./openFile/documentExit", () => ({
  prepareDocumentExitApproval: () => mocks.review(),
}));

vi.mock("./runtime", () => ({
  getAppPlatform: () => "linux",
  isTauriRuntime: () => true,
}));

import {
  checkForUpdate,
  downloadAndInstall,
  installDownloadedUpdate,
  isSocksCapUpgradeAuthorizationRequired,
  relaunchApp,
} from "./updateService";

const update = {
  version: "0.4.4",
  currentVersion: "0.4.3",
  body: "test update",
  close: mocks.close,
  download: mocks.download,
  install: mocks.install,
};

describe("updateService.relaunchApp", () => {
  beforeEach(() => {
    mocks.review.mockReset();
    mocks.invoke.mockReset();
    mocks.invoke.mockResolvedValue(undefined);
    mocks.relaunch.mockReset();
    mocks.relaunch.mockResolvedValue(undefined);
    mocks.check.mockReset();
    mocks.check.mockResolvedValue(update);
    mocks.download.mockReset();
    mocks.download.mockResolvedValue(undefined);
    mocks.install.mockReset();
    mocks.install.mockResolvedValue(undefined);
    mocks.close.mockReset();
    mocks.close.mockResolvedValue(undefined);
  });

  it("detaches a cancelled download handle from a fresh check and never installs its late bytes", async () => {
    let deliver: (event: import("@tauri-apps/plugin-updater").DownloadEvent) => void = () => {};
    let finish = () => {};
    const old = {
      ...update,
      close: vi.fn(async () => undefined),
      install: vi.fn(async () => undefined),
      download: vi.fn((callback: (event: import("@tauri-apps/plugin-updater").DownloadEvent) => void) => {
        deliver = callback;
        return new Promise<void>((resolve) => { finish = resolve; });
      }),
    };
    const fresh = { ...update, close: vi.fn(async () => undefined), download: vi.fn(async () => undefined), install: vi.fn(async () => undefined) };
    mocks.check.mockResolvedValueOnce(old).mockResolvedValueOnce(fresh);
    await checkForUpdate("darwin-aarch64");
    const controller = new AbortController();
    const progress = vi.fn();
    const pending = downloadAndInstall("darwin-aarch64", progress, { signal: controller.signal });
    const rejection = expect(pending).rejects.toMatchObject({ name: "AbortError" });
    deliver({ event: "Started", data: { contentLength: 100 } });
    deliver({ event: "Progress", data: { chunkLength: 10 } });
    controller.abort();
    await checkForUpdate("darwin-aarch64");
    expect(old.close).not.toHaveBeenCalled();
    deliver({ event: "Progress", data: { chunkLength: 90 } });
    deliver({ event: "Finished" });
    expect(progress).toHaveBeenCalledTimes(2);
    await downloadAndInstall("darwin-aarch64", vi.fn());
    finish();
    await rejection;
    expect(old.install).not.toHaveBeenCalled();
    expect(old.close).toHaveBeenCalledTimes(1);
    expect(fresh.install).toHaveBeenCalledTimes(1);
  });

  it("reuses the selected native updater resource without requesting a proxy URL in JS", async () => {
    await checkForUpdate("darwin-x86_64");
    await downloadAndInstall("darwin-x86_64", vi.fn());
    expect(mocks.check).toHaveBeenCalledWith({ target: "darwin-x86_64" });
    expect(mocks.check).toHaveBeenCalledTimes(1);
    expect(mocks.download).toHaveBeenCalledTimes(1);
    expect(mocks.invoke.mock.calls.some(([command]) => command === "get_app_proxy_url")).toBe(false);
  });

  it("propagates a native proxy error without retrying via a direct route", async () => {
    mocks.check.mockRejectedValueOnce(new Error("Proxy unavailable"));
    await expect(checkForUpdate("windows-x86_64")).rejects.toThrow("Proxy unavailable");
    expect(mocks.check).toHaveBeenCalledTimes(1);
    expect(mocks.download).not.toHaveBeenCalled();
  });

  it("does not start an already-cancelled download or stop SocksCap", async () => {
    const controller = new AbortController();
    controller.abort();
    await expect(downloadAndInstall(undefined, vi.fn(), { signal: controller.signal })).rejects.toMatchObject({ name: "AbortError" });
    expect(mocks.download).not.toHaveBeenCalled();
    expect(mocks.invoke).not.toHaveBeenCalled();
  });

  it("leaves capture and the dirty editor alone when the restart review is cancelled", async () => {
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "restart_app") throw "browser-exit-approval-required";
    });
    mocks.review.mockResolvedValue(null);
    await expect(relaunchApp()).rejects.toThrow("browser-exit-cancelled");
    expect(mocks.review).toHaveBeenCalledOnce();
    expect(mocks.invoke.mock.calls).toEqual([["restart_app"]]);
    expect(mocks.install).not.toHaveBeenCalled();
    expect(mocks.relaunch).not.toHaveBeenCalled();
  });

  it("retries only the approved restart and releases the exact receipt when cleanup fails", async () => {
    const approval = {
      operationId: () => "reviewed", isCurrent: () => true,
      finalize: vi.fn(), release: vi.fn(),
    };
    mocks.review.mockResolvedValue(approval);
    mocks.invoke.mockImplementation(async (command, args) => {
      if (command !== "restart_app") return;
      if (!args) throw "browser-exit-approval-required";
      throw "Linux capture teardown failed";
    });
    await expect(relaunchApp()).rejects.toBe("Linux capture teardown failed");
    expect(mocks.invoke.mock.calls).toEqual([["restart_app"], ["restart_app", { operationId: "reviewed" }]]);
    expect(approval.finalize).not.toHaveBeenCalled();
    expect(approval.release).toHaveBeenCalledOnce();
    expect(mocks.relaunch).not.toHaveBeenCalled();
  });

  it("hands the approved relaunch to Core exactly once without another renderer teardown", async () => {
    const approval = {
      operationId: () => "confirmed", isCurrent: () => true,
      finalize: vi.fn(), release: vi.fn(),
    };
    mocks.review.mockResolvedValue(approval);
    mocks.invoke.mockRejectedValueOnce("browser-exit-approval-required").mockResolvedValueOnce(undefined);
    await relaunchApp();
    expect(mocks.invoke.mock.calls).toEqual([["restart_app"], ["restart_app", { operationId: "confirmed" }]]);
    expect(approval.finalize).toHaveBeenCalledOnce();
    expect(approval.release).toHaveBeenCalledOnce();
    expect(mocks.relaunch).not.toHaveBeenCalled();
  });

  it("propagates native SocksCap teardown failure without repeating a restart", async () => {
    mocks.invoke.mockRejectedValueOnce("Linux capture teardown failed");
    await expect(relaunchApp()).rejects.toBe("Linux capture teardown failed");
    expect(mocks.invoke.mock.calls).toEqual([["restart_app"]]);
    expect(mocks.review).not.toHaveBeenCalled();
    expect(mocks.relaunch).not.toHaveBeenCalled();
  });

  it("keeps the app open when shared restart preparation is refused", async () => {
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "restart_app") throw new Error("Recording has not finished");
      return undefined;
    });
    await expect(relaunchApp()).rejects.toThrow("Recording has not finished");
    expect(mocks.invoke.mock.calls).toEqual([["restart_app"]]);
    expect(mocks.relaunch).not.toHaveBeenCalled();
  });

  it("does not install an update when pre-install network cleanup fails", async () => {
    mocks.invoke.mockImplementation(async (command: string) => {
      if (command === "sockscap_prepare_for_update") {
        throw new Error("Linux capture teardown failed");
      }
      return null;
    });
    await checkForUpdate();

    await expect(downloadAndInstall(undefined, vi.fn())).rejects.toThrow(
      "Linux capture teardown failed",
    );

    expect(mocks.download).toHaveBeenCalledTimes(1);
    expect(mocks.install).not.toHaveBeenCalled();
  });

  it("resumes a downloaded Linux update after automatic recovery gets sudo authorization", async () => {
    await checkForUpdate();
    mocks.invoke.mockRejectedValueOnce(
      "SOCKSCAP_UPDATE_SUDO_REQUIRED: automatic SocksCap recovery failed",
    );

    const initialInstall = downloadAndInstall(undefined, vi.fn());
    await expect(initialInstall).rejects.toSatisfy(isSocksCapUpgradeAuthorizationRequired);
    expect(mocks.download).toHaveBeenCalledTimes(1);
    expect(mocks.install).not.toHaveBeenCalled();

    await installDownloadedUpdate(undefined, "root-secret");

    expect(mocks.invoke).toHaveBeenLastCalledWith("sockscap_prepare_for_update", {
      sudoPassword: "root-secret",
    });
    expect(mocks.download).toHaveBeenCalledTimes(1);
    expect(mocks.install).toHaveBeenCalledTimes(1);
  });
});
