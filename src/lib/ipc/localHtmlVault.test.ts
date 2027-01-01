import { beforeEach, describe, expect, it, vi } from "vitest";
import { localHtmlVaultIpc } from "./localHtmlVault";

const native = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ listen: native.listen }) }));

beforeEach(() => { vi.resetAllMocks(); });

describe("offline Vault window IPC", () => {
  const status = { locked: true, covered: true, epoch: 17, pending: true, reviewRequired: false };

  it("uses the current WebView and only echoes the observed epoch", async () => {
    native.invoke.mockResolvedValueOnce(status);
    await expect(localHtmlVaultIpc.status()).resolves.toEqual(status);
    await localHtmlVaultIpc.confirmCover(status.epoch);
    expect(native.invoke.mock.calls).toEqual([
      ["viewer_local_html", { request: { op: "vaultStatus" } }],
      ["viewer_local_html", { request: { op: "confirmCover", epoch: 17 } }],
    ]);
  });

  it("rejects partial or ambiguous observations", async () => {
    for (const result of [
      null, {}, { ...status, pending: 0 }, { ...status, covered: undefined }, { ...status, locked: "false" },
      { ...status, epoch: -1 }, { ...status, epoch: 1.5 }, { ...status, epoch: Number.MAX_SAFE_INTEGER + 1 },
      { ...status, reviewRequired: "no" },
    ]) {
      native.invoke.mockResolvedValueOnce(result);
      await expect(localHtmlVaultIpc.status()).rejects.toThrow("Invalid preview lock status");
    }
  });

  it("passes no event data through as an unlock, lease or ownership claim", async () => {
    const stop = vi.fn();
    native.listen.mockResolvedValueOnce(stop);
    const refresh = vi.fn();
    const unsubscribe = await localHtmlVaultIpc.listen(refresh);
    const [[name, send]] = native.listen.mock.calls;
    expect(name).toBe("viewer-local-html-vault");
    send({ payload: { locked: false, instance: "new", path: "other.html" } });
    expect(refresh).toHaveBeenCalledExactlyOnceWith();
    expect(native.invoke).not.toHaveBeenCalled();
    unsubscribe();
    expect(stop).toHaveBeenCalledOnce();
  });
});
