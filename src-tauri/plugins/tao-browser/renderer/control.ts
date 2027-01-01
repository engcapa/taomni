import { useEffect, useRef, useState } from "react";

import type { DownloadService } from "./Downloads";
import type { PageStream } from "./channel";

export type Translate = (en: string, zh: string) => string;
export type Proxy = { mode: "manual"; kind: "http" | "socks5"; host: string; port: number };
export type Startup = "ask" | "newTab" | "autoRestore" | "chooseIdentity";
export type Selector = { kind: "exactHost"; authority: string } | { kind: "subdomain"; suffix: string } |
  { kind: "module"; moduleId: string };
export type Identity = {
  id: string;
  name: string;
  enabled: boolean;
  preferences: {
    search: string;
    showCompleted: boolean;
    network: Proxy | { mode: "direct" | "application" | "reconfigure" };
  };
  bookmarks: { title: string; url: string }[];
};
export type State = {
  hostInstance: string;
  revision: number;
  version: string;
  settings: {
    profile: {
      defaultId: string;
      startup: Startup;
      identities: Identity[];
      rules: { id: string; selector: Selector; identityId: string }[];
    };
    custom: Record<string, Proxy>;
  };
  engine: "blocked" | "ready";
  reason?: "G-CEF-01";
};
export type Edit =
  | { action: "create" | "rename"; name: string }
  | { action: "enable" | "showCompleted"; enabled: boolean }
  | { action: "remove" | "setDefault" | "clearBookmarks" | "resetNetwork" }
  | { action: "startup"; mode: Startup }
  | { action: "search"; template: string }
  | { action: "network"; mode: "none" | "app" | "custom" }
  | { action: "saveProxy"; kind: Proxy["kind"]; host: string; port: number }
  | { action: "addRule"; selector: Selector }
  | { action: "deleteRule"; ruleId: string }
  | { action: "bookmark"; title: string; url: string }
  | { action: "unbookmark"; url: string };
export type Preview = { identityId: string; address: string; origin: string; effective: "blocked" | "direct" | "proxy" };
export type Destination = { address: string; identityId: string; revision: number };
export type Api = {
  downloads?: DownloadService;
  openPage?: (request: {
    tabId: string; identityId: string; ephemeral: boolean; address: string; hostInstance: string; revision: number;
  }, signal: AbortSignal) => Promise<PageStream>;
  receiveBrowserLinks?: (callback: (target: Destination) => void) => () => void;
  invoke<T>(method: string, params?: unknown, options?: { signal?: AbortSignal }): Promise<T>;
};
export type Panel = {
  downloads?: DownloadService;
  t: Translate;
  identity: Identity;
  state: State;
  save: (edit: Edit) => Promise<boolean>;
  choose: (id: string) => void;
  busy: boolean;
};

export function useTranslator(): Translate {
  const host = (globalThis as typeof globalThis & {
    __taomniHost?: { i18n: { useLocale: () => { locale: string } } };
  }).__taomniHost;
  const locale = host?.i18n.useLocale().locale ?? "en";
  return (en, zh) => locale.startsWith("zh") ? zh : en;
}

export function useControl(api: Api, active: boolean) {
  const [state, setState] = useState<State>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [selected, choose] = useState("");
  const pending = useRef<AbortController | null>(null);
  const [attempt, retry] = useState(0);

  async function request(method: string, params?: unknown) {
    if (pending.current || !active) return false;
    const controller = new AbortController();
    pending.current = controller;
    setError("");
    setBusy(true);
    try {
      const next = await api.invoke<State>(method, params, { signal: controller.signal });
      if (controller.signal.aborted) return false;
      if ((next.engine !== "blocked" && !(next.engine === "ready" && api.openPage)) ||
        !next.settings.profile.identities.length) throw Error("invalid");
      setState(next);
      return true;
    } catch (cause) {
      if (!controller.signal.aborted) setError(cause instanceof Error ? cause.message : "unavailable");
      return false;
    } finally {
      if (pending.current === controller) {
        pending.current = null;
        setBusy(false);
      }
    }
  }

  useEffect(() => {
    if (active) void request("browser/state");
    return () => {
      pending.current?.abort();
      pending.current = null;
    };
  }, [api, active, attempt]);

  const profile = state?.settings.profile;
  const identity = profile?.identities.find((i) => i.id === selected) ??
    profile?.identities.find((i) => i.id === profile.defaultId);
  const save = (edit: Edit) => {
    if (!state || !identity) return Promise.resolve(false);
    return request("browser/edit", {
      identityId: identity.id, hostInstance: state.hostInstance, revision: state.revision, edit,
    });
  };
  return { state, identity, error, busy, save, choose, reload: () => retry((n) => n + 1) };
}
