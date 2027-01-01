import { invoke } from "@tauri-apps/api/core";

export type BrowserPageRequest = {
  tabId: string;
  reviewId?: string;
  routeRevision?: number;
  identityId: string;
  ephemeral: boolean;
  address: string;
  hostInstance: string;
  revision: number;
};
type Owner = {
  hostInstance: string;
  identityId: string;
  generation: string;
  windowInstance: string;
  surfaceId: string;
  routeRevision: number;
};
type Ticket = { port: number; serverProof: string; token: string; owner: Owner };
type Subscription = { receive: (data: Uint8Array) => void; disconnected: () => void };
export type BrowserPageStream = {
  owner: Owner;
  listen: (receive: Subscription["receive"], disconnected: () => void) => () => void;
  write: (data: Uint8Array) => void;
  dispose: () => void;
};

const maxFrame = 4096 * 4096 * 4 + 28;
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const invalid = (name = "BrowserAdmissionError") =>
  Object.assign(new Error("Browser page channel unavailable"), { name });
const aborted = () => new DOMException("Browser page closed", "AbortError");

function requestTicket(request: BrowserPageRequest, lifetime: AbortSignal, pending: AbortSignal) {
  return new Promise<Ticket>((resolve, reject) => {
    const timer = window.setTimeout(() => finish(invalid()), 10000);
    function cancel() { finish(aborted()); }
    function finish(error?: Error, ticket?: Ticket) {
      window.clearTimeout(timer);
      lifetime.removeEventListener("abort", cancel);
      pending.removeEventListener("abort", cancel);
      if (error || !ticket) reject(error ?? invalid());
      else resolve(ticket);
    }
    lifetime.addEventListener("abort", cancel, { once: true });
    pending.addEventListener("abort", cancel, { once: true });
    void invoke<Ticket>("core_browser_page", { request })
      .then(ticket => finish(undefined, ticket), () => finish(invalid()));
  });
}

// Only native Core admits a page. The signed renderer never supplies a peer
// address, a window instance, a generation or a connection secret.
export function browserPages(lifetime: AbortSignal, current: () => boolean) {
  return async (request: BrowserPageRequest, signal: AbortSignal): Promise<BrowserPageStream> => {
    const page = { ...request };
    // The workbench cancels its pending navigation in finally. A completed
    // stream belongs to the page until disposal or activation loss.
    let attached = false;
    const live = () => current() && !lifetime.aborted && (attached || !signal.aborted);
    if (!live()) throw aborted();
    const ticket = await requestTicket(page, lifetime, signal);
    if (!live()) throw aborted();
    if (!ticket || !Number.isInteger(ticket.port) || ticket.port < 1024 || ticket.port > 65535
      || !uuid.test(ticket.token) || !uuid.test(ticket.serverProof) || ticket.token === ticket.serverProof
      || ticket.owner?.hostInstance !== page.hostInstance || ticket.owner.identityId !== page.identityId
      || ticket.owner.routeRevision !== (page.routeRevision ?? page.revision) || !uuid.test(ticket.owner.surfaceId)
      || !uuid.test(ticket.owner.windowInstance) || !uuid.test(ticket.owner.generation)) throw invalid();

    return new Promise<BrowserPageStream>((resolve, reject) => {
      let socket: WebSocket;
      try {
        socket = new WebSocket("ws://127.0.0.1:" + ticket.port + "/page");
      } catch {
        reject(invalid("BrowserPairingError"));
        return;
      }
      socket.binaryType = "arraybuffer";
      const queue: Uint8Array[] = [];
      let queued = 0;
      let listener: Subscription | undefined;
      let phase: "challenge" | "paired" | "ready" | "closed" = "challenge";
      let timer = window.setTimeout(() => end(true), 10000);
      function cancel() { end(true, aborted()); }
      function end(failed: boolean, error?: Error) {
        if (phase === "closed") return;
        const failure = phase === "paired" ? "BrowserStartupError" : "BrowserPairingError";
        const pending = phase !== "ready";
        phase = "closed";
        window.clearTimeout(timer);
        lifetime.removeEventListener("abort", cancel);
        signal.removeEventListener("abort", cancel);
        queue.length = 0;
        socket.onmessage = socket.onclose = socket.onerror = null;
        socket.close();
        const captured = listener;
        listener = undefined;
        if (pending) reject(error ?? invalid(failure));
        else if (failed) captured?.disconnected();
      }
      const stream: BrowserPageStream = {
        owner: Object.freeze({ ...ticket.owner }),
        listen(receive, disconnected) {
          if (listener) throw invalid();
          if (!live() || phase !== "ready") {
            end(true);
            disconnected();
            return () => {};
          }
          const active = { receive, disconnected };
          listener = active;
          queued = 0;
          for (const packet of queue.splice(0)) {
            if (listener !== active) break;
            receive(packet);
          }
          return () => { if (listener === active) listener = undefined; };
        },
        write(bytes) {
          if (!live() || phase !== "ready" || !bytes.byteLength || bytes.byteLength > 65536
            || socket.bufferedAmount + bytes.byteLength > 1024 * 1024) {
            end(true);
            throw invalid();
          }
          socket.send(new Uint8Array(bytes));
        },
        dispose() { end(false); },
      };
      socket.onerror = socket.onclose = () => end(true);
      lifetime.addEventListener("abort", cancel, { once: true });
      signal.addEventListener("abort", cancel, { once: true });
      socket.onmessage = ({ data }) => {
        if (!live()) return cancel();
        if (phase === "challenge" && data === ticket.serverProof) {
          try {
            socket.send(ticket.token);
          } catch {
            end(true);
            return;
          }
          phase = "paired";
          // The verified host now holds the one-shot reply. Installation
          // checks, native launch and sandbox admission run before "ready".
          // Give them a separate, non-renewable deadline. Never retry a token.
          window.clearTimeout(timer);
          timer = window.setTimeout(() => end(true), 30000);
        } else if (phase === "paired" && data === "ready") {
          phase = "ready";
          attached = true;
          signal.removeEventListener("abort", cancel);
          window.clearTimeout(timer);
          resolve(stream);
        } else if (phase === "ready" && data instanceof ArrayBuffer
            && data.byteLength >= 28 && data.byteLength <= maxFrame) {
          const bytes = new Uint8Array(data);
          if (listener) listener.receive(bytes);
          else if (queue.length < 16 && queued + bytes.byteLength <= maxFrame + 65536) {
            queued += bytes.byteLength;
            queue.push(bytes);
          } else end(true);
        } else end(true);
      };
    });
  };
}
