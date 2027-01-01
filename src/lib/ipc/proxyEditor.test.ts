import { beforeEach, describe, expect, it, vi } from "vitest";
import { saveAppProxyConfig, type AppProxyConfig } from "./proxy";
import {
  decodeProxy, discardProxyPassword, proxyChoices, proxyEdit, saveOwnedProxySession,
  stageProxyPassword, testOwnedProxy,
} from "./proxyEditor";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const config: AppProxyConfig = {
  area: "application", projectionVersion: 1, editId: "grant",
  enabled: true, mode: "manual", kind: "http", host: "localhost", port: 8080,
  username: "old-user", password_ref: "saved-ref", session_id: "saved-row",
  hasUsername: true, hasPassword: true, hasSession: true,
  activeEndpoint: { kind: "http", host: "localhost", port: 8080, needsPassword: true },
};

beforeEach(() => { invoke.mockReset(); });

describe("Core application proxy wire format", () => {
  it.each(["web", "local-html", "browser", null, undefined])("does not reuse an editor from %s", async area => {
    const foreign = { ...config, area } as unknown as AppProxyConfig;
    const safe = decodeProxy(foreign);
    expect(safe).toMatchObject({ host: "", username: "", password_ref: "", session_id: "" });
    expect(safe.activeEndpoint).toBeUndefined();
    expect(safe.editId).toBeUndefined();
    expect(() => proxyEdit(foreign)).toThrow("proxy-editor-stale");
    for (const operation of [
      () => proxyChoices(foreign), () => saveAppProxyConfig(foreign), () => stageProxyPassword(foreign, "new"),
      () => discardProxyPassword(foreign, "unused"), () => testOwnedProxy(foreign), () => saveOwnedProxySession(foreign),
    ]) await expect(operation()).rejects.toThrow("proxy-editor-stale");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("keeps a locked projection readable while withholding all edit authority", async () => {
    const locked = decodeProxy({ ...config, editId: undefined });
    expect(locked).toMatchObject({ host: "localhost", hasPassword: true, password_ref: "" });
    expect(locked.activeEndpoint).toEqual(config.activeEndpoint);
    await expect(proxyChoices(locked)).rejects.toThrow("proxy-editor-stale");
    await expect(saveAppProxyConfig({ ...locked, editId: " " })).rejects.toThrow("proxy-editor-stale");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("transmits only explicit changes and never sends a retired leave approval", async () => {
    invoke.mockResolvedValue({ ...config, editId: "next" });
    const response = await saveAppProxyConfig({ ...config, usernameChange: "", sessionChange: "opaque" });
    expect(invoke).toHaveBeenCalledExactlyOnceWith("save_app_proxy_config", { config: {
      editId: "grant", enabled: true, mode: "manual", kind: "http", host: "localhost", port: 8080,
      usernameChange: "", sessionChange: "opaque",
    } });
    expect(response).toMatchObject({
      area: "application", editId: "next", username: "", password_ref: "", session_id: "",
    });
    expect(JSON.stringify(response)).not.toMatch(/saved-row|saved-ref|old-user/);
  });
});
