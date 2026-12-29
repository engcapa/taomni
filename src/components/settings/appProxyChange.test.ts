import { describe, expect, it, vi } from "vitest";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import { prepareAppProxyChange, type AppProxyImpact } from "./appProxyChange";

const current: AppProxyConfig = {
  enabled: false, mode: "manual", kind: "http", host: "localhost", port: 3128,
  username: "", password_ref: "", session_id: "",
};
const next = { ...current, enabled: true };
const impact: AppProxyImpact = {
  token: "original", state: "needs-confirm", items: [], platformLeaveSupported: true,
  rebuildViews: ["anonymous-view-0"],
};
function fixture() {
  return {
    preflight: vi.fn(async (): Promise<AppProxyImpact | null> => impact),
    review: vi.fn(async () => true),
  };
}

describe("independent application proxy approval", () => {
  it("does not ask for review when no affected consumers exist", async () => {
    const adapter = fixture();
    adapter.preflight.mockResolvedValueOnce(null);
    expect(await prepareAppProxyChange(adapter, next, current, () => true)).toEqual({
      kind: "approved", token: undefined,
    });
    expect(adapter.review).not.toHaveBeenCalled();
  });
  it("requires the same confirmed receipt at the recheck", async () => {
    const adapter = fixture();
    expect(await prepareAppProxyChange(adapter, next, current, () => true)).toEqual({
      kind: "approved", token: "original",
    });
    expect(adapter.preflight.mock.calls).toEqual([[next, current], [next, current]]);
    expect(adapter.review).toHaveBeenCalledOnce();
  });
  it("does not approve an explicit cancellation", async () => {
    const adapter = fixture();
    adapter.review.mockResolvedValueOnce(false);
    expect(await prepareAppProxyChange(adapter, next, current, () => true)).toEqual({ kind: "cancelled" });
    expect(adapter.preflight).toHaveBeenCalledOnce();
  });
  it("distinguishes a superseded initial candidate from a superseded approval", async () => {
    const adapter = fixture();
    expect(await prepareAppProxyChange(adapter, next, current, () => false)).toEqual({
      kind: "superseded-before-review",
    });
    expect(adapter.review).not.toHaveBeenCalled();
    const fresh = fixture();
    const isCurrent = vi.fn().mockReturnValueOnce(true).mockReturnValueOnce(false);
    expect(await prepareAppProxyChange(fresh, next, current, isCurrent)).toEqual({
      kind: "superseded-after-review",
    });
    expect(fresh.preflight).toHaveBeenCalledOnce();
  });
  it.each([
    { ...impact, token: "new-receipt" },
    { ...impact, rebuildViews: ["anonymous-view-1"] },
    { ...impact, items: [{ tabId: "background", source: "" }] },
    { ...impact, state: "unknown" },
    { ...impact, platformLeaveSupported: false },
  ])("rejects changed review material instead of carrying an old token", async changed => {
    const adapter = fixture();
    adapter.preflight.mockResolvedValueOnce(impact).mockResolvedValueOnce(changed);
    await expect(prepareAppProxyChange(adapter, next, current, () => true)).rejects.toThrow("proxy-preflight-stale");
  });
  it("rejects mismatched view boundaries even when concatenating their labels would look identical", async () => {
    const adapter = fixture();
    adapter.preflight.mockResolvedValueOnce({ ...impact, rebuildViews: ["a,b", "c"] })
      .mockResolvedValueOnce({ ...impact, rebuildViews: ["a", "b,c"] });
    await expect(prepareAppProxyChange(adapter, next, current, () => true)).rejects.toThrow("proxy-preflight-stale");
  });
  it("declines missing receipts and still asks about an explicit confirmation with no disclosed pages", async () => {
    const adapter = fixture();
    adapter.preflight.mockResolvedValueOnce({ ...impact, token: "", rebuildViews: [] });
    await expect(prepareAppProxyChange(adapter, next, current, () => true)).rejects.toThrow("proxy-preflight-stale");
    expect(adapter.review).not.toHaveBeenCalled();
    adapter.preflight.mockResolvedValue({ ...impact, rebuildViews: [] });
    await expect(prepareAppProxyChange(adapter, next, current, () => true)).resolves.toEqual({
      kind: "approved", token: "original",
    });
    expect(adapter.review).toHaveBeenCalledOnce();
  });
  it.each([
    { ...impact, state: "unexpected" },
    { ...impact, token: " " },
    { ...impact, items: [{ tabId: "", source: "" }] },
    { ...impact, rebuildViews: [""] },
  ])("rejects an incompletely identified review before exposing it to the user", async malformed => {
    const adapter = fixture();
    adapter.preflight.mockResolvedValue(malformed);
    await expect(prepareAppProxyChange(adapter, next, current, () => true)).rejects.toThrow("proxy-preflight-stale");
    expect(adapter.review).not.toHaveBeenCalled();
  });
  it("propagates a refused preflight without requiring user approval", async () => {
    const adapter = fixture();
    adapter.preflight.mockRejectedValueOnce(new Error("preflight offline"));
    await expect(prepareAppProxyChange(adapter, next, current, () => true)).rejects.toThrow("preflight offline");
    expect(adapter.review).not.toHaveBeenCalled();
  });
});
