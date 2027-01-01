import { invoke } from "@tauri-apps/api/core";
import type { IndependentProxyTarget } from "../../src-tauri/crates/taomni-plugin-api/frontend/browserProxy";
import type { DraftProxyOperations } from "../components/settings/AppProxyPanel";
import type { AppProxyConfig } from "./ipc/proxy";

function stale(): never {
  throw new Error("browser-proxy-stale");
}

function editable(config: AppProxyConfig) {
  const { enabled, mode, kind, host, port, editId, usernameChange, passwordChange, sessionChange } = config;
  if (config.area !== "browser" || config.projectionVersion !== 1 || !editId || !enabled) stale();
  return { enabled, mode, kind, host, port, editId, usernameChange, passwordChange, sessionChange };
}

interface Review {
  network: { mode: "manual"; kind: "http" | "socks5"; host: string; port: number };
  stamp: string;
}

export function independentProxy(target: IndependentProxyTarget) {
  const owner = { ...target, draftId: crypto.randomUUID() };
  const lifetime = new AbortController();
  let initial: AppProxyConfig | undefined;
  async function call<T>(op: string, args: Record<string, unknown> = {}) {
    if (lifetime.signal.aborted) stale();
    const result = await invoke<T>("core_browser_page", {
      request: { intent: "independentProxy", target: owner, operation: { op, ...args } },
    });
    if (lifetime.signal.aborted) stale();
    return result;
  }
  function check(config: AppProxyConfig) {
    if (!initial?.editId || config.editId !== initial.editId || config.area !== "browser") stale();
    return { editId: initial.editId };
  }
  const operations: DraftProxyOperations = {
    async proxyChoices(config) { return call("options", check(config)); },
    async stageProxyPassword(config, password) {
      check(config);
      return call<string>("stage", { edit: editable(config), password });
    },
    async discardProxyPassword(config, change) { return call("discard", { ...check(config), change }); },
    async testOwnedProxy(config) {
      check(config);
      return call("test", { edit: editable(config) });
    },
  };
  return {
    async open(): Promise<AppProxyConfig> {
      const value = await call<AppProxyConfig>("open");
      if (value.area !== "browser" || value.projectionVersion !== 1 ||
          !value.enabled || !value.editId || !/^[a-f0-9]{32}$/.test(value.editId)) stale();
      const { host, port, kind, mode, editId, hasPassword, hasSession, hasUsername } = value;
      initial = { area: "browser", enabled: true, projectionVersion: 1, host, port, kind,
        mode, editId, hasPassword, hasSession, hasUsername, username: "", password_ref: "", session_id: "" };
      return initial;
    },
    operations,
    signal: lifetime.signal,
    async commit(config: AppProxyConfig, review: (endpoint: string, signal: AbortSignal) => Promise<boolean>) {
      check(config);
      const edit = editable(config);
      const { stamp, network } = await call<Review>("prepare", { edit });
      if (!/^[a-f0-9]{64}$/.test(stamp) || network?.mode !== "manual" ||
          !["http", "socks5"].includes(network.kind) || !network.host || !network.port) stale();
      const endpoint = network.kind.toUpperCase() + " · " + network.host + " · " + network.port;
      if (!await review(endpoint, lifetime.signal)) return false;
      const result = await call<{ saved: boolean }>("save", { edit, stamp });
      if (!result.saved) stale();
      return true;
    },
    close() {
      if (lifetime.signal.aborted) return;
      lifetime.abort();
      void invoke("core_browser_page", {
        request: { intent: "independentProxy", target: owner, operation: { op: "close" } },
      }).catch(() => {});
    },
  };
}
