import { invoke } from "@tauri-apps/api/core";
import type { DraftBatch, DraftChild, OpenDrafts } from "../../src-tauri/crates/taomni-plugin-api/frontend/browserDrafts";
import { useAppStore } from "../stores/appStore";
import { clearDetachedHandoff, consumeDetachedHandoff, detachedWindowUrl, writeDetachedHandoff } from "./detachedSession";
import { openDetachedWindow } from "./detachWindowing";
import { readPluginTab } from "./pluginTabs";
import { isTauriRuntime } from "./runtime";

const PREFIX = "plugin-drafts-";
const UUID = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/;
const TIMEOUT = 45000;
const failed = () => new Error("Draft window unavailable");
export function isDraftWindow(id: string) {
  return id.startsWith(PREFIX) && UUID.test(id.slice(PREFIX.length));
}

function plain(value: unknown, fields: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value) &&
    Object.keys(value).length === fields.length && fields.every((field) => Object.hasOwn(value, field));
}

const key = (value: unknown) => typeof value === "string" && UUID.test(value);

export function validDrafts(value: unknown): value is DraftBatch {
  if (!plain(value, ["host", "identity", "selected", "tabs"]) ||
    ![value.host, value.identity, value.selected].every(key) || !Array.isArray(value.tabs) ||
    !value.tabs.length || value.tabs.length > 32) return false;
  let unpinned = false;
  const ids = new Set<unknown>();
  for (const tab of value.tabs as unknown[]) {
    if (!plain(tab, ["id", "draft", "pinned"]) || !key(tab.id) || ids.has(tab.id) ||
      typeof tab.draft !== "string" || tab.draft.length > 8192 || /[\u0000\r\n]/.test(tab.draft) ||
      typeof tab.pinned !== "boolean" || (unpinned && tab.pinned)) return false;
    ids.add(tab.id);
    unpinned ||= !tab.pinned;
  }
  return ids.has(value.selected);
}

// Only the non-sensitive plugin locator reaches the generic window APIs.
// Browser preview uses its exact same-origin opener. In Tauri the channel
// name is derived from two live native window resources, never the URL.
interface Pipe {
  send(message: unknown): void;
  close(): void;
}

async function connect(id: string, peer: Window | null, receive: (message: unknown) => void,
  signal: AbortSignal): Promise<Pipe> {
  if (isTauriRuntime()) {
    const until = Date.now() + TIMEOUT;
    while (!signal.aborted && Date.now() < until) {
      const channel = await invoke<string>("core_browser_page", {
        request: { intent: "draftChannel", handoff: id.slice(PREFIX.length) },
      }).catch(() => "");
      if (signal.aborted || Date.now() >= until) break;
      if (/^[a-f0-9]{64}$/.test(channel)) {
        const wire = new BroadcastChannel("taomni.browser.drafts." + channel);
        wire.onmessage = (e) => receive(e.data);
        return { send: (message) => wire.postMessage(message), close: () => wire.close() };
      }
      await new Promise((done) => setTimeout(done, 250));
    }
    throw failed();
  }
  if (!peer || peer === window || signal.aborted) throw failed();
  const listener = (e: MessageEvent) => {
    if (e.source === peer && e.origin === location.origin && e.data?.draftWindow === id) {
      receive(e.data.message);
    }
  };
  window.addEventListener("message", listener);
  return {
    send: (message) => peer.postMessage({ draftWindow: id, message }, location.origin),
    close: () => window.removeEventListener("message", listener),
  };
}

export function openBrowserDrafts(tabId: string, current: () => boolean, lifetime: AbortSignal): OpenDrafts {
  return async (batch, adopted, restore, signal) => {
    const active = () => current() && !lifetime.aborted && !signal.aborted;
    const source = readPluginTab(useAppStore.getState().tabs.find((tab) => tab.id === tabId));
    if (!active() || !validDrafts(batch) || source?.plugin?.slug !== "tao-browser" ||
      source.plugin.kind !== "tao-browser" || isDraftWindow(tabId)) throw failed();
    if (!isTauriRuntime() && typeof __TAOMNI_BROWSER_FIXTURES__ !== "undefined" && __TAOMNI_BROWSER_FIXTURES__ &&
        localStorage.getItem("taomni.preview.tao-browser.compat.v1")) {
      const preview = (await import("../stubs/browserCompatPreview")).scenario()?.draftWindow;
      if (!active() || preview === "failed") throw failed();
      if (preview === "pending") {
        return new Promise<void>((_, reject) => {
          const cancel = () => {
            signal.removeEventListener("abort", cancel);
            lifetime.removeEventListener("abort", cancel);
            reject(failed());
          };
          signal.addEventListener("abort", cancel);
          lifetime.addEventListener("abort", cancel);
        });
      }
    }
    const id = PREFIX + crypto.randomUUID();
    const locator = { ...source, id };
    const launch = new AbortController();
    let pipe: Pipe | undefined;
    let committed = false;
    let finished = false;
    const started = performance.now();
    let last = started;
    let child: Window | null = null;
    let timer: number | undefined;
    let end!: (error?: Error) => void;
    const cancelled = () => { launch.abort(); end(failed()); };
    try {
      writeDetachedHandoff("plugin", id, locator);
      if (readPluginTab(consumeDetachedHandoff("plugin", id))?.id !== id) throw failed();
      if (isTauriRuntime()) {
        await openDetachedWindow({ kind: "plugin", sessionId: id, title: source.title, linkTab: source.plugin });
      } else {
        child = window.open(detachedWindowUrl("plugin", id), id, "width=1100,height=720,resizable=yes");
        if (!child) throw failed();
      }
      if (!active()) throw failed();
      const outcome = new Promise<Error | undefined>((resolve) => { end = resolve; });
      signal.addEventListener("abort", cancelled, { once: true });
      lifetime.addEventListener("abort", cancelled, { once: true });
      pipe = await connect(id, child, (message) => {
        if (!active() || !pipe || finished || launch.signal.aborted) return;
        last = performance.now();
        if (message === "ready" && !committed) pipe.send({ offer: batch });
        if (message === "mounted") {
          if (!committed && !adopted()) return cancelled();
          committed = true;
          pipe.send("accepted");
          clearDetachedHandoff("plugin", id);
        }
        if (message === "left") return cancelled();
        if (committed && plain(message, ["back"])) {
          const back = message.back;
          if (validDrafts(back) && back.host === batch.host && back.identity === batch.identity && restore(back)) {
            finished = true;
            pipe.send("saved");
            useAppStore.getState().setActiveTab(tabId);
            end();
          } else pipe.send("rejected");
        }
      }, launch.signal);
      if (!active()) throw failed();
      timer = window.setInterval(() => {
        if (!active() || child?.closed || performance.now() - (committed ? last : started) > TIMEOUT) return cancelled();
        pipe?.send("check");
      }, 1500);
      const error = await outcome;
      if (error) throw error;
    } finally {
      launch.abort();
      signal.removeEventListener("abort", cancelled);
      lifetime.removeEventListener("abort", cancelled);
      window.clearInterval(timer);
      clearDetachedHandoff("plugin", id);
      if (!finished) {
        pipe?.send("expired");
        if (committed && active()) restore(batch);
      }
      pipe?.close();
    }
  };
}

export interface DraftPeer {
  returnToOwner(): Promise<boolean>;
  dispose(): void;
}

export function joinBrowserDrafts(id: string, show: (view: DraftChild) => void, unavailable: () => void): DraftPeer {
  const lifetime = new AbortController();
  let pipe: Pipe | undefined;
  let capture: (() => DraftBatch | undefined) | undefined;
  let offered = false;
  let accepted = false;
  let saved = false;
  let timer: number | undefined;
  let timeout: number | undefined;
  const started = performance.now();
  let last = started;
  let result: ((success: boolean) => void) | undefined;
  const finish = (success: boolean) => {
    window.clearTimeout(timeout);
    result?.(success);
    result = undefined;
  };
  const stop = () => {
    if (lifetime.signal.aborted) return;
    lifetime.abort();
    if (!saved) pipe?.send("left");
    pipe?.close();
    window.clearInterval(timer);
    window.removeEventListener("pagehide", stop);
    finish(false);
  };
  const expire = () => {
    if (!saved && !lifetime.signal.aborted) unavailable();
    stop();
  };
  const ping = () => {
    if (performance.now() - (accepted ? last : started) > TIMEOUT) return expire();
    if (!offered) pipe?.send("ready");
    else if (capture && !accepted) pipe?.send("mounted");
  };
  const receive = (message: unknown) => {
    if (lifetime.signal.aborted || saved) return;
    last = performance.now();
    if (message === "expired") return expire();
    if (message === "check") pipe?.send("present");
    if (!offered && plain(message, ["offer"]) && validDrafts(message.offer)) {
      offered = true;
      show({
        initial: message.offer,
        subscribe: (callback) => {
          capture = callback;
          ping();
          return () => { if (capture === callback) capture = undefined; };
        },
      });
    }
    if (message === "accepted" && capture) accepted = true;
    if (message === "rejected") finish(false);
    if (message === "saved" && result) {
      saved = true;
      finish(true);
      stop();
    }
  };
  void connect(id, window.opener as Window | null, receive, lifetime.signal).then((connection) => {
    if (lifetime.signal.aborted) return connection.close();
    pipe = connection;
    timer = window.setInterval(ping, 500);
    window.addEventListener("pagehide", stop);
    ping();
  }).catch(expire);
  return {
    async returnToOwner() {
      if (saved) return true;
      if (!accepted || result || lifetime.signal.aborted) return false;
      const back = capture?.();
      if (!validDrafts(back)) return false;
      return new Promise<boolean>((resolve) => {
        result = resolve;
        timeout = window.setTimeout(() => finish(false), 8000);
        pipe?.send({ back });
      });
    },
    dispose: stop,
  };
}
