import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { openPluginTab } from "../pluginTabs";
import { usePluginFrontendStore } from "../../stores/pluginFrontendStore";

export interface Destination { address: string; identityId: string; revision: number }
type Receiver = (destination: Destination) => void;
const slug = "tao-browser";
const pending = new Map<string, { expires: number; epoch: number }>();
let receiver: Receiver | undefined;
let draining = false;

async function drain() {
  if (draining) return;
  draining = true;
  try {
    while (receiver && pending.size) {
      const [operationId, item] = pending.entries().next().value!;
      pending.delete(operationId);
      const deliver = receiver;
      const current = () => (usePluginFrontendStore.getState().epochs[slug] ?? 0) === item.epoch &&
        item.expires > Date.now() && receiver === deliver;
      if (!current()) continue;
      try {
        const result = await invoke<Destination>("core_web_link", { request: { op: "claimBrowser", operationId } });
        if (current()) deliver(result);
      } catch {
        // A failed claim cannot open another destination or replay a used ID.
      }
    }
  } finally {
    draining = false;
  }
}

export function receiveBrowserLinks(callback: Receiver) {
  receiver = callback;
  void drain();
  return () => { if (receiver === callback) receiver = undefined; };
}

export function attachBrowserHandoff() {
  let active = true;
  const subscription = listen<string>("core://browser-handoff", ({ payload }) => {
    if (!active || typeof payload !== "string" || !/^[a-f0-9-]{36}$/.test(payload)) return;
    const now = Date.now();
    for (const [id, item] of pending) if (item.expires <= now) pending.delete(id);
    if (pending.size >= 32 || pending.has(payload)) return;
    try {
      openPluginTab({ slug, kind: slug });
    } catch {
      return;
    }
    pending.set(payload, { expires: now + 30_000, epoch: usePluginFrontendStore.getState().epochs[slug] ?? 0 });
    void drain();
  }).catch(() => undefined);
  return () => {
    active = false;
    pending.clear();
    receiver = undefined;
    void subscription.then((stop) => stop?.());
  };
}
