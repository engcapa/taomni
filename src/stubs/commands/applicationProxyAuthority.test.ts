import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "../tauri-core";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import { proxyEdit } from "../../lib/ipc/proxyEditor";
import { PREVIEW_APP_PROXY_KEY } from "./browserStubAppProxyStorage";
import { resetProxyPreview } from "./browserStubGlobalProxy";
import { resetBrowserStubForTests, STUB_STATE_KEY } from "./browserStubState";

function reset() {
  localStorage.clear();
  resetBrowserStubForTests();
  resetProxyPreview();
}
beforeEach(reset);
afterEach(() => { vi.restoreAllMocks(); reset(); });

const read = () => invoke<AppProxyConfig>("get_app_proxy_config");
const draft = (current: AppProxyConfig) => proxyEdit({ ...current, enabled: true, host: "127.0.0.1", port: 8132 });
const preflight = (current: AppProxyConfig) => invoke("browser_app_proxy_preflight", {
  config: draft(current), expected: proxyEdit(current),
});
const save = (current: AppProxyConfig, approvalToken?: string) =>
  invoke<AppProxyConfig>("save_app_proxy_config", { config: draft(current), approvalToken });

describe("application proxy preview with no online actor", () => {
  it("inspects, edits and reloads the global endpoint without creating Browser state", async () => {
    const current = await read();
    expect(current.enabled).toBe(false);
    expect(current.editId).toBeTruthy();
    await invoke("proxy_editor_options", { area: "application", editId: current.editId });
    expect(localStorage.getItem(STUB_STATE_KEY)).toBeNull();
    await expect(preflight(current)).resolves.toBeNull();
    await expect(save(current, "old")).rejects.toMatchObject({ detailId: "proxy-preflight-stale" });
    const committed = await save(current);
    expect(committed).toMatchObject({ enabled: true, port: 8132, area: "application" });
    expect(committed.editId).not.toBe(current.editId);
    await expect(save(current)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    expect(await read()).toMatchObject({ enabled: true, port: 8132, host: "127.0.0.1" });
    expect(localStorage.getItem(STUB_STATE_KEY)).toBeNull();
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).not.toContain("editId");
  });

  it("invalidates the old projection on lock even if the next consumer arrives after unlock", async () => {
    await invoke("vault_init", { masterPassword: "fixture-password" });
    const current = await read();
    await invoke("vault_lock");
    const locked = await read();
    expect(locked.editId).toBeUndefined();
    await expect(save(current)).rejects.toMatchObject({ detailId: "proxy-editor-owner" });
    await invoke("vault_unlock", { masterPassword: "fixture-password" });
    await expect(preflight(current)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    const fresh = await read();
    expect(fresh.editId).not.toBe(current.editId);
    expect(fresh.enabled).toBe(false);
    await invoke("vault_lock");
    await invoke("vault_unlock", { masterPassword: "fixture-password" });
    await expect(save(fresh)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
  });

  it("binds a live consumer's review to the original edit even after unlocking an unchanged endpoint", async () => {
    await invoke("vault_init", { masterPassword: "fixture-password" });
    await invoke("browser_open", { mountId: "proxy-review", protocol: 1 });
    const before = await read();
    const approved = await preflight(before) as { token: string };
    expect(approved.token).toBeTruthy();
    await invoke("vault_lock");
    await invoke("vault_unlock", { masterPassword: "fixture-password" });
    const fresh = await read();
    expect(fresh.editId).not.toBe(before.editId);
    await expect(save(fresh, approved.token)).rejects.toMatchObject({ detailId: "proxy-preflight-stale" });
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
    const reviewed = await preflight(fresh) as { token: string };
    expect(reviewed.token).not.toBe(approved.token);
    await expect(save(fresh, reviewed.token)).resolves.toMatchObject({ enabled: true });
  });

  it("cannot infer an empty consumer set from a corrupt legacy projection", async () => {
    const current = await read();
    localStorage.setItem(STUB_STATE_KEY, "{broken");
    await expect(preflight(current)).rejects.toMatchObject({ detailId: "proxy-contexts" });
    await expect(save(current)).rejects.toMatchObject({ detailId: "proxy-contexts" });
    expect(localStorage.getItem(STUB_STATE_KEY)).toBe("{broken");
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
  });

  it("does not overwrite unreadable settings or present them as disabled", async () => {
    const original = await read();
    localStorage.setItem(PREVIEW_APP_PROXY_KEY, "{broken");
    await expect(read()).rejects.toMatchObject({ detailId: "proxy-config-read" });
    await expect(save(original)).rejects.toMatchObject({ detailId: "proxy-config-read" });
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBe("{broken");
    localStorage.removeItem(PREVIEW_APP_PROXY_KEY);
    await expect(read()).resolves.toMatchObject({ enabled: false });
  });

  it("leaves the original receipt and file intact when the write fails", async () => {
    const current = await read();
    const original = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (key === PREVIEW_APP_PROXY_KEY) throw new Error("write failed");
      original.call(this, key, value);
    });
    await expect(save(current)).rejects.toMatchObject({ detailId: "proxy-save-failed" });
    expect(await read()).toEqual(current);
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
    expect(localStorage.getItem(STUB_STATE_KEY)).toBeNull();
  });

  it("requires another review if the Browser becomes active between preflight and commit", async () => {
    const current = await read();
    await expect(preflight(current)).resolves.toBeNull();
    await invoke("browser_open", { mountId: "unexpected-mount", protocol: 1 });
    await expect(save(current)).rejects.toMatchObject({ code: "STALE_OWNER", detailId: "proxy-preflight-stale" });
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
    const fresh = await preflight(current) as { token: string };
    expect(fresh.token).toBeTruthy();
    await expect(save(current, fresh.token)).resolves.toMatchObject({ port: 8132 });
  });
});
