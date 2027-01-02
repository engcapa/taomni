import { useEffect, useRef, useState } from "react";

import type { DownloadService } from "./Downloads";
import type { Device } from "./media";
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
export type Effective = "direct" | "proxy" | "blocked";
export type RouteLabel = Effective | "application";
export type SandboxPrompt = "always" | "askEachLaunch";
export type Capability = { state: "available" | "unsupported" | "denied" | "unknown"; reason?: string };
export type RouteStatus = {
  independent?: { configured: true; network: Proxy | null; authenticated?: boolean; session?: boolean } | null;
  resume?: { failed: true } | { id: string; address: string; failed?: false } | null;
  denials?: { id: string; origin: string; top: string; device: Device }[] | null;
  routeRevision: number; effectiveRoute: Effective | "notRunning" | "unknown"; resolvedRoute?: Effective; reviewRequired: boolean; tabs: number;
  downloads: number; reason?: string; diagnosticBlocked?: string; actualSandbox: "notRunning" | "unknown" | "enabled";
};
export type NetworkStatus = {
  diagnostics?: {
    windows: { id: string; status: "verifying" | "unsandboxed" | "failed" }[];
    pendingCleanup: number;
  };
  retirements?: { closed: number; shutdown: number };
  sandboxPreference: SandboxPrompt; policyRevision: number; diagnosticAvailable: boolean;
  applicationRevision: string; applicationRoute?: Effective; repairRequired: boolean;
  transportPolicy: "chromeDefault" | "restrictedFixture" | "unavailable";
  identities: Record<string, RouteStatus>;
  capabilities: Record<"nativeDirect" | "proxy" | "webRtc" | "webTransport" | "devices" |
    "sandboxDiagnostic" | "display" | "observation", Capability> & Partial<Record<Device, Capability>>;
};
export type RouteReview = { endpoint?: string; previous: RouteLabel; next: Effective; tabs: number; downloads: number };
export type Review = Pick<NetworkStatus, "policyRevision" | "applicationRevision"> &
  Pick<RouteStatus, "routeRevision" | "tabs" | "downloads">;
export type State = {
  networkStatus?: NetworkStatus;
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
  reason?: "G-CEF-01" | "browser-profile-retiring" | "browser-profile-quarantined";
};
export type Edit =
  | { action: "forgetDenial" | "discardRecovery"; id: string }
  | { action: "stopDiagnostic"; id: string }
  | { action: "retryCleanup" }
  | { action: "setSandboxPrompt"; value: SandboxPrompt; policyRevision: number }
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
export type Preview = {
  identityId: string; address: string; origin: string; effective: Effective;
  review?: RouteReview & { id: string; policyRevision: number }; routeRevision?: number;
};
export type Destination = { address: string; identityId: string; revision: number };
export type Api = {
  IndependentProxyEditor?: import("../../../crates/taomni-plugin-api/frontend/browserProxy").IndependentProxyEditor;
  openDrafts?: import("../../../crates/taomni-plugin-api/frontend/browserDrafts").OpenDrafts;
  downloads?: DownloadService;
  watchBrowserState?: (callback: () => void) => () => void;
  onBrowserRevocation?: (callback: () => void) => () => void;
  requestDiagnostics?: (request: {
    identityId: string; hostInstance: string; revision: number; routeRevision: number;
  }, signal: AbortSignal) => Promise<boolean>;
  openPage?: (request: {
    reviewId?: string; routeRevision?: number;
    tabId: string; identityId: string; ephemeral: boolean; address: string; hostInstance: string; revision: number;
  }, signal: AbortSignal) => Promise<PageStream>;
  receiveBrowserLinks?: (callback: (target: Destination) => void) => () => void;
  invoke<T>(method: string, params?: unknown, options?: { signal?: AbortSignal }): Promise<T>;
};
export type Panel = {
  IndependentProxyEditor?: Api["IndependentProxyEditor"];
  requestDiagnostics?: Api["requestDiagnostics"];
  downloads?: DownloadService;
  t: Translate;
  identity: Identity;
  state: State;
  save: (edit: Edit, review?: Review) => Promise<boolean>;
  reload?: () => void;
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
  const [sample, measure] = useState(0);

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

  useEffect(() => {
    if (!active) return;
    let latest = 0;
    const controller = new AbortController();
    const refresh = () => {
      const n = ++latest;
      void api.invoke<State>("browser/state", undefined, { signal: controller.signal }).then((next) => {
        if (controller.signal.aborted || n !== latest) return;
        setState((old) => {
          if (!old || next.hostInstance !== old.hostInstance || next.revision !== old.revision ||
              !next.networkStatus || next.networkStatus.policyRevision < (old.networkStatus?.policyRevision ?? 0)) return old;
          return { ...old, networkStatus: next.networkStatus };
        });
      }).catch(() => {
        if (!controller.signal.aborted && n === latest) setError("browser-stale");
      });
    };
    const unwatch = api.watchBrowserState?.(refresh);
    if (sample) refresh();
    return () => { controller.abort(); unwatch?.(); };
  }, [api, active, sample]);

  const profile = state?.settings.profile;
  const identity = profile?.identities.find((i) => i.id === selected) ??
    profile?.identities.find((i) => i.id === profile.defaultId);
  const save = (edit: Edit, review?: Review) => {
    if (!state || !identity) return Promise.resolve(false);
    return request("browser/edit", {
      identityId: identity.id, hostInstance: state.hostInstance, revision: state.revision, edit, ...(review && { review }),
    });
  };
  return { state, identity, error, busy, save, choose, refresh: () => measure((n) => n + 1), reload: () => retry((n) => n + 1) };
}
