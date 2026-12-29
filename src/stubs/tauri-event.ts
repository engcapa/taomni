export type UnlistenFn = () => void;

export interface Event<T> {
  event: string;
  payload: T;
  id: number;
  windowLabel: string;
}

export type EventCallback<T> = (event: Event<T>) => void;

const listeners: Map<string, Set<EventCallback<unknown>>> = new Map();
const BROWSER_CHANNEL_NAME = "taomni-browser-stub-events";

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

/** Stub window label: `browser-<id>` for preview windows, else `main`. */
function stubWindowLabel(): string {
  if (typeof location === "undefined") return "main";
  const hash = location.hash || "";
  const search = location.search || "";
  const hashMatch = /^#?browser=([^&#]+)/.exec(hash);
  if (hashMatch) {
    try {
      return `browser-${decodeURIComponent(hashMatch[1])}`;
    } catch {
      return "main";
    }
  }
  if (search) {
    const id = new URLSearchParams(search).get("browser");
    if (id) return `browser-${id}`;
  }
  if (hash.startsWith("#screenshot-pin")) return "screenshot-pin-1";
  return "main";
}

let browserChannel: BroadcastChannel | null = null;

function ensureBrowserChannel(): BroadcastChannel | null {
  if (typeof BroadcastChannel === "undefined") return null;
  if (!browserChannel) {
    browserChannel = new BroadcastChannel(BROWSER_CHANNEL_NAME);
    browserChannel.onmessage = (message: MessageEvent) => {
      const data = message.data as { target?: string; event?: string; payload?: unknown } | null;
      if (!data || typeof data.event !== "string") return;
      const local = stubWindowLabel();
      if (data.target === "*" || data.target === local) {
        deliver(data.event, data.payload, data.target === "*" ? "broadcast" : local);
      }
    };
  }
  return browserChannel;
}

export async function listen<T>(
  event: string,
  callback: EventCallback<T>,
): Promise<UnlistenFn> {
  // Browser preview windows must join the cross-window BroadcastChannel when
  // they start listening: a detached window that has not emitted anything yet
  // would otherwise miss targeted `browser://` changes from the main window
  // (e.g. a link opened into the most recent detached group).
  if (event.startsWith("browser://") || event === "core://web-link-policy" || event === "core://document-policy") {
    ensureBrowserChannel();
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

/**
 * Browser-mode targeted delivery. Events under `browser://` are directed to a
 * real or preview window label (`browser-<id>` / `main`, or `*` for
 * broadcasts) through a BroadcastChannel so detached preview windows receive
 * only their own lease/group events. Other events keep the local stub
 * semantics used by existing preview modules.
 */
export async function emitTo(target: string, event: string, payload?: unknown): Promise<void> {
  if (event === "screenshot://pin-tool" && location.hash === "#screenshot-pin-tools" && !document.querySelector('[data-testid="screenshot-pin-window"]')) {
    const { stubPinToolAction } = await import("./tauri-core");
    return stubPinToolAction(payload as { action: string; value?: unknown });
  }
  if (event.startsWith("browser://") || event === "core://web-link-policy" || event === "core://document-policy") {
    const local = stubWindowLabel();
    if (target === "*" || target === local) deliver(event, payload, target === "*" ? "broadcast" : local);
    const channel = ensureBrowserChannel();
    channel?.postMessage({ target, event, payload });
    return;
  }
  return emit(event, payload);
}
