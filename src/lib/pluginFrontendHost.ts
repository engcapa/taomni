import * as React from "react";
import { openBrowserDrafts } from "./browserDrafts";
import { browserWorkbenchRequests } from "./browserWorkbenchActivation";
import { receiveBrowserLinks } from "./webLinks/browserHandoff";
import { browserDownloads } from "./browserDownloads";
import { browserDiagnostics, browserPages } from "./browserPage";
import * as jsxRuntime from "react/jsx-runtime";
import { createPortal, flushSync } from "react-dom";
import { create, createStore, useStore } from "zustand";
import { Check, Loader2, Package, RefreshCw, X } from "lucide-react";
import { getLocale, t, useDocumentLanguages, useDocumentLocale, useLocale, useT } from "./i18n";
import {
  cancelPluginRequest,
  invokePlugin,
  readPluginTransferBinary,
  releasePluginTransfer,
  writePluginTransferBinary,
} from "./ipc/plugin";
import { formatShortcutDisplay } from "./notepad/commands/keymap";
import { PLUGIN_CORE_API_VERSION } from "./pluginRegistry";
import { isTauriRuntime } from "./runtime";
import { AnchoredMenu } from "../components/ui/AnchoredMenu";
import { BrowserProxyEditor } from "../components/settings/BrowserProxyEditor";
import { ReferenceRateNetworkSettings } from "../components/plugins/ReferenceRateNetworkSettings";

import { WorkspaceFileSlot } from "../components/documentworkspace/WorkspaceFileSlot";

export interface PluginBinaryTransfer {
  write: (bytes: Uint8Array, maxBytes: number, signal?: AbortSignal) => Promise<{ token: string; size: number }>;
  read: (token: string, maxBytes: number, signal?: AbortSignal) => Promise<Uint8Array>;
  release: (token: string) => void;
}

export interface PluginFrontendApi {
  native?: boolean;
  calculatorRateUpdates?: boolean;
  /** Signed modules can request an ordinary GET link, never inspect browser data. */
  openBrowserLink?: (url: string) => Promise<void>;
  receiveBrowserLinks?: typeof receiveBrowserLinks;
  onBrowserWorkbenchRequested?: ReturnType<typeof browserWorkbenchRequests>;
  openDrafts?: ReturnType<typeof openBrowserDrafts>;
  openPage?: ReturnType<typeof browserPages>;
  downloads?: ReturnType<typeof browserDownloads>;
  IndependentProxyEditor?: typeof BrowserProxyEditor;
  requestDiagnostics?: ReturnType<typeof browserDiagnostics>;
  watchBrowserState?: (callback: () => void) => () => void;
  onBrowserRevocation?: (callback: () => void) => () => void;
  invoke: <T = unknown>(command: string, payload?: unknown, options?: { signal?: AbortSignal }) => Promise<T>;
  deferCleanup?: (command: string, payload?: unknown) => () => void;
  transfer?: PluginBinaryTransfer;
  dispose: () => void;
}

export interface PluginFrontendProps {
  tabId: string;
  kind: string;
  active: boolean;
  api: PluginFrontendApi;
}

type NativeRpcError = { code: number; message: string; data?: unknown };

function isNativeRpcError(error: unknown): error is NativeRpcError {
  return !(error instanceof Error) && !(error instanceof DOMException) && !!error && typeof error === "object"
    && "code" in error && typeof error.code === "number"
    && "message" in error && typeof error.message === "string";
}

/** Tauri rejects structured RPC errors as plain objects; preserve their code and visible message. */
export class PluginRequestError extends Error {
  readonly code: number;
  readonly data: unknown;

  constructor(error: NativeRpcError) {
    super(error.message, { cause: error });
    this.name = "PluginRequestError";
    this.code = error.code;
    this.data = error.data;
  }
}

const TRANSFER_CHUNK_BYTES = 4 * 1024 * 1024;

/** Each mounted tab owns cancellation; callbacks from an old activation fail closed. */
export function createPluginFrontendApi(slug: string, isCurrent: () => boolean, tabId?: string): PluginFrontendApi {
  const linkLifetime = new AbortController();
  const requests = new Map<string, () => void>();
  const cleanups = new Set<() => void>();
  const transfers = new Set<string>();
  let disposed = false;
  const cancel = (id: string) => { void cancelPluginRequest(slug, id).catch(() => undefined); };
  const releaseTransfer = (token: string) => {
    transfers.delete(token);
    void releasePluginTransfer(slug, token).catch(() => undefined);
  };
  const native = isTauriRuntime();
  const transfer: PluginBinaryTransfer | undefined = native ? {
    write: async (bytes, maxBytes, signal) => {
      if (disposed || !isCurrent() || signal?.aborted) throw new DOMException("Module request cancelled", "AbortError");
      if (!bytes.byteLength || bytes.byteLength > maxBytes) {
        throw new Error("Binary module transfer size is out of bounds.");
      }
      let token: string | undefined;
      let written = 0;
      try {
        for (let offset = 0; offset < bytes.byteLength; offset += TRANSFER_CHUNK_BYTES) {
          if (disposed || !isCurrent() || signal?.aborted) throw new DOMException("Module request cancelled", "AbortError");
          const chunk = bytes.subarray(offset, Math.min(bytes.byteLength, offset + TRANSFER_CHUNK_BYTES));
          const staged = await writePluginTransferBinary(slug, chunk, offset, { token, maxBytes });
          token = staged.token;
          written = staged.size;
          transfers.add(token);
          if (disposed || !isCurrent() || signal?.aborted) throw new DOMException("Module request cancelled", "AbortError");
        }
        return { token: token!, size: written };
      } catch (error) {
        if (token) releaseTransfer(token);
        throw error;
      }
    },
    read: async (token, maxBytes, signal) => {
      if (disposed || !isCurrent() || signal?.aborted) throw new DOMException("Module request cancelled", "AbortError");
      const bytes = await readPluginTransferBinary(slug, token, maxBytes);
      if (disposed || !isCurrent() || signal?.aborted) throw new DOMException("Module request cancelled", "AbortError");
      return bytes;
    },
    release: releaseTransfer,
  } : undefined;
  return {
    native,
    calculatorRateUpdates: slug === "calculator",
    ...(slug === "tao-browser" ? {
      receiveBrowserLinks,
      ...(tabId?.startsWith("plugin-") && !window.location.hash.startsWith("#plugin=") &&
        !new URLSearchParams(window.location.search).has("plugin")
        ? {
          openDrafts: openBrowserDrafts(tabId, () => !disposed && isCurrent(), linkLifetime.signal),
          onBrowserWorkbenchRequested: browserWorkbenchRequests(tabId, isCurrent, linkLifetime.signal),
        } : {}),
      onBrowserRevocation: (callback: () => void) => {
        let stopped = false;
        const revoke = () => { if (!stopped && !disposed && isCurrent()) callback(); };
        const listener = native ? import("@tauri-apps/api/event")
          .then(({ listen }) => listen("browser-owner-revoked", revoke)).catch(() => undefined) : undefined;
        return () => {
          stopped = true;
          void listener?.then((remove) => remove?.());
        };
      },
      watchBrowserState: (callback: () => void) => {
        let stopped = false;
        const changed = () => { if (!stopped && !disposed && isCurrent()) callback(); };
        const listener = native ? import("@tauri-apps/api/event")
          .then(({ listen }) => listen("browser-policy-changed", changed)).catch(() => undefined) : undefined;
        const storage = (event: StorageEvent) => {
          if (event.key === "taomni.preview.modules.tao-browser.v1" ||
              event.key === "taomni.preview.tao-browser.compat.v1") changed();
        };
        if (!native) {
          window.addEventListener("browser-policy-changed", changed);
          window.addEventListener("storage", storage);
        }
        return () => {
          stopped = true;
          window.removeEventListener("browser-policy-changed", changed);
          window.removeEventListener("storage", storage);
          void listener?.then((remove) => remove?.());
        };
      },
      ...(native ? {
        IndependentProxyEditor: BrowserProxyEditor,
        downloads: browserDownloads(linkLifetime.signal, isCurrent, getLocale),
        openPage: browserPages(linkLifetime.signal, isCurrent, getLocale),
        requestDiagnostics: browserDiagnostics(linkLifetime.signal, isCurrent, getLocale),
      } : typeof __TAOMNI_BROWSER_FIXTURES__ !== "undefined" && __TAOMNI_BROWSER_FIXTURES__ ? {
        downloads: previewTransfers(linkLifetime.signal, isCurrent),
        openPage: async (request, signal) => {
          const { open } = await import("../stubs/browserPagePreview");
          return open(request, signal, linkLifetime.signal, isCurrent);
        },
        requestDiagnostics: async (request, signal) => {
          const { diagnostic } = await import("../stubs/browserPagePreview");
          return diagnostic(request, signal, linkLifetime.signal, isCurrent);
        },
      } : {}),
    } : {}),
    openBrowserLink: async (url) => {
      if (disposed || !isCurrent()) throw new DOMException("Module activation changed", "AbortError");
      const { openWebLink } = await import("./webLinks/openWebLink");
      if (disposed || !isCurrent()) throw new DOMException("Module activation changed", "AbortError");
      const result = await openWebLink({
        href: url, source: "signed-module", moduleId: `taomni-plugin-${slug}`,
        isValid: () => !disposed && isCurrent(), signal: linkLifetime.signal,
      });
      if (disposed || !isCurrent()) throw new DOMException("Module activation changed", "AbortError");
      if (!result.ok) throw new Error(result.code);
    },
    transfer,
    invoke: async <T,>(command: string, payload?: unknown, options?: { signal?: AbortSignal }): Promise<T> => {
      const signal = options?.signal;
      if (disposed || !isCurrent() || signal?.aborted) throw new DOMException("Module request cancelled", "AbortError");
      const id = crypto.randomUUID();
      let abort!: () => void;
      const cancelled = new Promise<never>((_, reject) => {
        abort = () => { cancel(id); reject(new DOMException("Module request cancelled", "AbortError")); };
      });
      requests.set(id, abort);
      signal?.addEventListener("abort", abort, { once: true });
      try {
        const result = await Promise.race([invokePlugin<T>(slug, command, payload, { requestId: id }), cancelled]);
        if (disposed || !isCurrent()) throw new DOMException("Module activation changed", "AbortError");
        return result;
      } catch (error) {
        if (isNativeRpcError(error)) {
          throw new PluginRequestError(error);
        }
        throw error;
      } finally {
        requests.delete(id);
        signal?.removeEventListener("abort", abort);
      }
    },
    deferCleanup: (command, payload) => {
      const release = () => {
        if (!cleanups.delete(release) || !isCurrent()) return;
        void invokePlugin(slug, command, payload, { requestId: crypto.randomUUID() }).catch(() => {});
      };
      if (!disposed && isCurrent()) cleanups.add(release);
      return release;
    },
    dispose: () => {
      if (disposed) return;
      disposed = true;
      linkLifetime.abort();
      for (const abort of requests.values()) abort();
      requests.clear();
      for (const release of cleanups) release();
      for (const token of [...transfers]) releaseTransfer(token);
    },
  };
}

const host = Object.freeze({
  coreApiVersion: PLUGIN_CORE_API_VERSION,
  sandboxedModuleDocuments: true,
  React,
  jsxRuntime,
  ReactDOM: Object.freeze({ createPortal, flushSync }),
  zustand: Object.freeze({ create, createStore, useStore }),
  icons: Object.freeze({ Check, Loader2, Package, RefreshCw, X }),
  ui: Object.freeze({ AnchoredMenu, ReferenceRateNetworkSettings, WorkspaceFileSlot }),
  i18n: Object.freeze({ getLocale, t, useDocumentLanguages, useDocumentLocale, useLocale, useT }),
  formatShortcutDisplay,
});

export type PluginFrontendHost = typeof host;

declare global {
  var __taomniHost: PluginFrontendHost | undefined;
}

/** Called in every plugin WebView before evaluating any signed ESM. */
export function installPluginFrontendHost(): PluginFrontendHost {
  if (globalThis.__taomniHost) {
    if (globalThis.__taomniHost.coreApiVersion !== host.coreApiVersion || globalThis.__taomniHost.React !== React) {
      throw new Error("Conflicting module frontend host");
    }
    return globalThis.__taomniHost;
  }
  if (!globalThis.__taomniHost) {
    Object.defineProperty(globalThis, "__taomniHost", { value: host, configurable: false, writable: false });
  }
  return host;
}

function previewTransfers(signal: AbortSignal, live: () => boolean): ReturnType<typeof browserDownloads> {
  const service = import("../stubs/browserDownloadPreview").then(({ downloadPreview }) => downloadPreview(signal, live));
  return {
    watch(owner, update, failed) {
      let active = true;
      let off: (() => void) | undefined;
      void service.then((value) => {
        if (active && live() && !signal.aborted) off = value.watch(owner, update, failed);
      }).catch(() => { if (active && live() && !signal.aborted) failed(); });
      return () => { active = false; off?.(); };
    },
    async control(target, operation) {
      return (await service).control(target, operation);
    },
  };
}
