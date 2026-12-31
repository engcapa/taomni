import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "../tauri-core";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import { proxyEdit } from "../../lib/ipc/proxyEditor";
import { PREVIEW_APP_PROXY_KEY } from "./applicationProxyStorage";
import { resetProxyEditors } from "./applicationProxyEditor";
import { LEGACY_LINK_KEY as STUB_STATE_KEY } from "../webLinkStub";
import { SESSION_STORAGE_KEY } from "./session";

function reset() {
  localStorage.clear();
  resetProxyEditors();
  history.replaceState(null, "", "/");
}
beforeEach(reset);
afterEach(() => { vi.restoreAllMocks(); reset(); });

const read = () => invoke<AppProxyConfig>("get_app_proxy_config");
const draft = (current: AppProxyConfig) => proxyEdit({ ...current, enabled: true, host: "127.0.0.1", port: 8132 });
const preflight = (current: AppProxyConfig) => invoke("browser_app_proxy_preflight", {
  config: draft(current), expected: proxyEdit(current),
});
const save = (current: AppProxyConfig) =>
  invoke<AppProxyConfig>("save_app_proxy_config", { config: draft(current) });

describe("application proxy preview with no online actor", () => {
  it("inspects, edits and reloads the global endpoint without creating Browser state", async () => {
    const current = await read();
    expect(current.enabled).toBe(false);
    expect(current.editId).toBeTruthy();
    await invoke("proxy_editor_options", { area: "application", editId: current.editId });
    expect(localStorage.getItem(STUB_STATE_KEY)).toBeNull();
    await expect(preflight(current)).rejects.toThrow("Command browser_app_proxy_preflight not found");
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
    await expect(save(current)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    const fresh = await read();
    expect(fresh.editId).not.toBe(current.editId);
    expect(fresh.enabled).toBe(false);
    await invoke("vault_lock");
    await invoke("vault_unlock", { masterPassword: "fixture-password" });
    await expect(save(fresh)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
  });

  it.each(["web", "local-html", null])("rejects a retired editor area %s with a valid application grant", async area => {
    const current = await read();
    await expect(invoke("proxy_editor_options", { area, editId: current.editId }))
      .rejects.toMatchObject({ detailId: "proxy-editor-input" });
    expect(await read()).toEqual(current);
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
  });

  it("isolates the application editor from malformed retired state", async () => {
    const current = await read();
    localStorage.setItem(STUB_STATE_KEY, "{broken");
    await expect(preflight(current)).rejects.toThrow("Command browser_app_proxy_preflight not found");
    await expect(save(current)).resolves.toMatchObject({ enabled: true });
    expect(localStorage.getItem(STUB_STATE_KEY)).toBe("{broken");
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

  it("does not create a live consumer between read and commit", async () => {
    const current = await read();
    await expect(invoke("browser_open", { mountId: "unexpected-mount", protocol: 1 }))
      .rejects.toThrow("Command browser_open not found");
    await expect(save(current)).resolves.toMatchObject({ port: 8132 });
    expect(localStorage.getItem(STUB_STATE_KEY)).toBeNull();
  });

  it.each(["?sftp=one", "#plugin=two", "#screenshot-pin", "#html-preview=three"])(
    "rejects reading or applying main-window edits from %s", async route => {
      const current = await read();
      history.replaceState(null, "", route);
      await expect(read()).rejects.toMatchObject({ detailId: "proxy-editor-owner" });
      await expect(save(current)).rejects.toMatchObject({ detailId: "proxy-editor-owner" });
      expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
    },
  );

  it("invalidates a receipt after its lifetime or an observed competing write", async () => {
    const current = await read();
    const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 900_001);
    await expect(save(current)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    clock.mockRestore();
    const fresh = await read();
    const saved = await save(fresh);
    expect(await read()).toEqual(saved);
    localStorage.removeItem(PREVIEW_APP_PROXY_KEY);
    await expect(save(saved)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    await expect(save(fresh)).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
  });

  it("exposes only grant-bound session choices and never accepts staged secrets", async () => {
    const row = {
      session_type: "Proxy", id: "private-row", name: "My Proxy", host: "localhost", port: 8001,
      options_json: JSON.stringify({ proxyKind: "socks5", passwordRef: "private-ref" }),
    };
    localStorage.setItem(SESSION_STORAGE_KEY, JSON.stringify([row, { ...row, id: "ignored", session_type: "Browser" }]));
    const current = await read();
    const options = await invoke<{ id: string }[]>("proxy_editor_options", {
      area: "application", editId: current.editId,
    });
    expect(options).toEqual([{ id: expect.any(String), name: row.name, host: row.host, port: row.port }]);
    expect(options[0].id).not.toBe(row.id);
    const edit = { ...draft(current), mode: "session", sessionChange: options[0].id };
    await expect(invoke("save_app_proxy_config", { config: { ...edit, passwordChange: "secret" } }))
      .rejects.toMatchObject({ detailId: "native-vault-required" });
    await expect(invoke("save_app_proxy_config", { config: { ...edit, sessionChange: row.id } }))
      .rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).toBeNull();
    const saved = await invoke<AppProxyConfig>("save_app_proxy_config", { config: edit });
    expect(saved).toMatchObject({ hasSession: true, activeEndpoint: {
      host: row.host, port: row.port, kind: "socks5", needsPassword: true,
    } });
    expect(JSON.stringify(saved)).not.toMatch(/private-row|private-ref/);
    expect(localStorage.getItem(PREVIEW_APP_PROXY_KEY)).not.toMatch(/private-ref|secret/);
    await expect(invoke("save_app_proxy_config", { config: { ...edit, editId: saved.editId } }))
      .rejects.toMatchObject({ detailId: "proxy-editor-stale" });
    const refreshed = await invoke<{ id: string }[]>("proxy_editor_options", {
      area: "application", editId: saved.editId,
    });
    localStorage.removeItem(SESSION_STORAGE_KEY);
    await expect(invoke("save_app_proxy_config", {
      config: { ...edit, editId: saved.editId, sessionChange: refreshed[0].id },
    })).rejects.toMatchObject({ detailId: "proxy-editor-stale" });
  });
});
