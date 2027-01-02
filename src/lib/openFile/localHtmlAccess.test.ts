import { beforeEach, describe, expect, it, vi } from "vitest";
import { listenLocalHtmlAccess, readLocalHtmlAccess, saveLocalHtmlAccess, trackLocalHtmlAccess } from "./localHtmlAccess";
import type { LocalHtmlOwner } from "./localHtmlOwner";
import { deferred } from "../tests/pluginFrontendHarness";

const ipc = vi.hoisted(() => ({ send: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc.send }));
vi.mock("@tauri-apps/api/event", () => ({ listen: ipc.listen }));

const all = { network: true, resources: true, scripts: true };
const offline = { ...all, network: false, scripts: false };
const first = { revision: "win:profile:1:access:0", access: all };
const next = { revision: "win:profile:1:access:1", access: offline };
const reply = { ...first, accepted: true };

beforeEach(() => { vi.resetAllMocks(); });

describe("Live local HTML access receipts", () => {
  it("round trips the exact native receipt through the existing settings command", async () => {
    ipc.send.mockResolvedValueOnce(reply).mockResolvedValueOnce({ ...next, accepted: true });
    expect(await readLocalHtmlAccess()).toEqual(first);
    expect(ipc.send).toHaveBeenCalledExactlyOnceWith("core_document_policy", { request: { op: "readAccess" } });
    expect(await saveLocalHtmlAccess(first, offline, false)).toEqual({ ...next, accepted: true });
    expect(ipc.send).toHaveBeenLastCalledWith("core_document_policy", {
      request: { op: "saveAccess", expected: first.revision, access: offline, confirmed: false },
    });
  });

  it("retains full SQLite precision and does not assume a new revision on a no-op", async () => {
    const saved = { ...first, revision: "win:profile:1:access:9007199254740993" };
    const updated = { ...next, revision: "win:profile:1:access:9007199254740994", accepted: true };
    ipc.send.mockResolvedValueOnce(updated).mockResolvedValueOnce(updated);
    await expect(saveLocalHtmlAccess(saved, offline, false)).resolves.toEqual(updated);
    await expect(saveLocalHtmlAccess(updated, offline, false)).resolves.toEqual(updated);
  });

  it.each([
    {}, { ...reply, accepted: false }, { ...reply, accepted: "true" },
    { ...reply, access: { ...all, root: "/tmp" } }, { ...reply, access: { ...all, scripts: 1 } },
    { ...reply, access: { resources: true, scripts: true } }, { ...reply, revision: "access:03" },
    { ...reply, revision: "access:9223372036854775808" }, { ...reply, revision: "pending:1" },
  ])("denies malformed or unauthenticated settings responses %#", async value => {
    ipc.send.mockResolvedValueOnce(value);
    await expect(readLocalHtmlAccess()).rejects.toThrow("DOCUMENT_POLICY_STORAGE");
  });

  it("never sends grants without a confirmation or extra fields that could expand authority", async () => {
    await expect(saveLocalHtmlAccess(next, all, false)).rejects.toThrow("DOCUMENT_POLICY_DENIED");
    const extra = { ...all, root: "/tmp" };
    await expect(saveLocalHtmlAccess(first, extra, true)).rejects.toThrow("DOCUMENT_POLICY_DENIED");
    expect(ipc.send).not.toHaveBeenCalled();
  });

  it.each([
    { ...next, access: all },
    { ...next, revision: first.revision },
    { ...next, revision: "win:profile:1:access:2" },
    { ...next, revision: "win:profile:2:access:1" },
    { ...next, revision: "other:profile:1:access:1" },
  ])("refuses an accepted write for a different payload, version, window or epoch %#", async value => {
    ipc.send.mockResolvedValueOnce({ ...value, accepted: true });
    await expect(saveLocalHtmlAccess(first, offline, false)).rejects.toThrow("DOCUMENT_POLICY_STORAGE");
  });

  it("uses event payloads only as hints to refresh each window's own authority", async () => {
    const stop = vi.fn();
    ipc.listen.mockResolvedValueOnce(stop);
    const refresh = vi.fn();
    expect(await listenLocalHtmlAccess(refresh)).toBe(stop);
    const [name, listener] = ipc.listen.mock.calls[0];
    expect(name).toBe("core://local-html-access");
    listener({ payload: false });
    listener({ payload: true });
    listener({ payload: all });
    expect(refresh.mock.calls).toEqual([[false], [true], [true]]);
    expect(ipc.send).not.toHaveBeenCalled();
  });

  it("disposes a late subscription without touching a retired lease", async () => {
    const stop = vi.fn();
    const late = deferred<() => void>();
    ipc.listen.mockReturnValueOnce(late.promise);
    const refreshAccess = vi.fn();
    const dispose = trackLocalHtmlAccess({ refreshAccess } as unknown as LocalHtmlOwner);
    dispose();
    late.resolve(stop);
    await late.promise;
    window.dispatchEvent(new Event("focus"));
    ipc.listen.mock.calls[0][1]({ payload: true });
    expect(refreshAccess).not.toHaveBeenCalled();
    expect(stop).toHaveBeenCalledOnce();
  });
});
