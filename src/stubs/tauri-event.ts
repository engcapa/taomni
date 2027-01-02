import { detectDetachedRoute } from "../lib/detachedSession";

export type UnlistenFn = () => void;

export interface Event<T> {
  event: string;
  payload: T;
  id: number;
  windowLabel: string;
}

export type EventCallback<T> = (event: Event<T>) => void;

const listeners: Map<string, Set<EventCallback<unknown>>> = new Map();
const POLICY_CHANNEL_NAME = "taomni-core-policy-stub-events";

function isPolicyEvent(event: string): boolean {
  return event === "core://local-html-access" || event === "core://web-link-policy" || event === "core://document-policy";
}

function deliver(event: string, payload: unknown, windowLabel: string): void {
  const handlers = listeners.get(event);
  if (!handlers) return;
  const e = { event, payload, id: 0, windowLabel } as Event<unknown>;
  // A callback may synchronously re-render and subscribe another listener.
  // Match an event dispatch snapshot; new subscriptions receive the next event.
  for (const cb of [...handlers]) {
    cb(e);
  }
}

function stubWindowLabel(): string {
  if (typeof location === "undefined") return "main";
  if (location.hash.startsWith("#screenshot-pin")) return "screenshot-pin-1";
  const route = detectDetachedRoute();
  return route ? `${route.kind}-${route.id}` : "main";
}

let policyChannel: BroadcastChannel | null = null;

function ensurePolicyChannel(): BroadcastChannel | null {
  if (typeof BroadcastChannel === "undefined") return null;
  if (!policyChannel) {
    policyChannel = new BroadcastChannel(POLICY_CHANNEL_NAME);
    policyChannel.onmessage = (message: MessageEvent) => {
      const data = message.data as { target?: string; event?: string; payload?: unknown } | null;
      if (!data || typeof data.event !== "string" || !isPolicyEvent(data.event)) return;
      const local = stubWindowLabel();
      if (data.target === "*" || data.target === local) {
        deliver(data.event, data.payload, data.target === "*" ? "broadcast" : local);
      }
    };
  }
  return policyChannel;
}

export async function listen<T>(
  event: string,
  callback: EventCallback<T>,
): Promise<UnlistenFn> {
  // A detached recipient can listen before its first outgoing event.
  if (isPolicyEvent(event)) {
    ensurePolicyChannel();
  }
  if (!listeners.has(event)) {
    listeners.set(event, new Set());
  }
  listeners.get(event)!.add(callback as EventCallback<unknown>);
  return () => {
    listeners.get(event)?.delete(callback as EventCallback<unknown>);
  };
}

export async function once<T>(
  event: string,
  callback: EventCallback<T>,
): Promise<UnlistenFn> {
  let unlisten: UnlistenFn;
  const wrapper: EventCallback<T> = (e) => {
    callback(e);
    unlisten();
  };
  unlisten = await listen(event, wrapper);
  return unlisten;
}

export async function emit(event: string, payload?: unknown): Promise<void> {
  deliver(event, payload, "main");
}

/** Only Core preference events share a cross-window channel. */
export async function emitTo(target: string, event: string, payload?: unknown): Promise<void> {
  if (event === "screenshot://pin-tool" && location.hash === "#screenshot-pin-tools" && !document.querySelector('[data-testid="screenshot-pin-window"]')) {
    const { stubPinToolAction } = await import("./tauri-core");
    return stubPinToolAction(payload as { action: string; value?: unknown });
  }
  if (isPolicyEvent(event)) {
    const local = stubWindowLabel();
    if (target === "*" || target === local) deliver(event, payload, target === "*" ? "broadcast" : local);
    const channel = ensurePolicyChannel();
    channel?.postMessage({ target, event, payload });
    return;
  }
  return emit(event, payload);
}
