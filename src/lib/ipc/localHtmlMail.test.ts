import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { localHtmlMailIpc as mail } from "./localHtmlMail";

const listen = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ listen }) }));

const lease = { label: "main", instance: "window" };
const permission = { scope: "persistent", active: true, pending: false, revision: "r1.1" } as const;

describe("Core Mail permission management", () => {
  beforeEach(() => { vi.resetAllMocks(); });

  it("retains the inspected revision and window across a later inspection", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(lease).mockResolvedValueOnce(permission)
      .mockResolvedValueOnce({ ...lease, instance: "new" })
      .mockResolvedValueOnce({ ...permission, revision: "r2.1" });
    const first = await mail.read();
    await mail.read();
    const forged = { ...first, profile: "other", allow: "once" };
    await mail.revoke(forged);
    expect(vi.mocked(invoke).mock.calls.map(call => call[1])).toEqual([
      { request: { op: "attach" } },
      { request: { op: "mailPermission", instance: "window" } },
      { request: { op: "attach" } },
      { request: { op: "mailPermission", instance: "new" } },
      { request: { op: "revokeMail", instance: "window", revision: "r1.1" } },
    ]);
  });

  it("rejects malformed or foreign permission views before a destructive action", async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ ...lease, label: "plugin-mail" });
    await expect(mail.read()).rejects.toThrow();
    expect(invoke).toHaveBeenCalledTimes(1);
    for (const invalid of [{ scope: "once" }, { revision: "" }, { active: 1 }, { pending: null }]) {
      vi.mocked(invoke).mockResolvedValueOnce(lease).mockResolvedValueOnce({ ...permission, ...invalid });
      await expect(mail.read()).rejects.toThrow();
    }
    vi.mocked(invoke).mockClear();
    await expect(mail.revoke({ lease, permission: { ...permission, revision: "" } })).rejects.toThrow();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("does not interpret renderer event data as a new permission", async () => {
    const refresh = vi.fn();
    const stop = vi.fn();
    listen.mockResolvedValueOnce(stop);
    expect(await mail.listen(refresh)).toBe(stop);
    expect(listen).toHaveBeenCalledWith("viewer-local-html-mail", expect.any(Function));
    listen.mock.calls[0][1]({ payload: permission });
    expect(refresh).toHaveBeenCalledExactlyOnceWith();
    expect(invoke).not.toHaveBeenCalled();
  });
});
