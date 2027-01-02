import { pageCursors } from "./pageCursors";
import { DeviceAccess } from "./media";
import { PageTools } from "./pageTools";
import type { Binding, PagePort } from "./PageSurface";

// Only Core's authenticated, per-owner connector may construct this stream.
// The renderer has no authority to provide an endpoint, a path or credentials.
export type PageStream = {
  owner: Binding;
  listen: (receive: (packet: Uint8Array) => void, disconnected: () => void) => () => void;
  write: (bytes: Uint8Array) => void;
  dispose: () => void;
};

type Listener = Parameters<PagePort["subscribe"]>[0];
type Body = Omit<Parameters<Listener>[0], "owner" | "sequence">;
const max = 0x7fffffff;

type Closing = {
  resolve: (closed: boolean) => void;
  timer: number;
  ack?: number;
  view?: [show: boolean, width: number, height: number, source: number];
  hidden?: boolean;
  focus?: boolean;
  denials: Map<number, object>;
};

export function pagePort(stream: PageStream): PagePort {
  const owner = Object.freeze({ ...stream.owner });
  const encoder = new TextEncoder();
  const decoder = new TextDecoder("utf-8", { fatal: true });
  let listener: Listener | undefined;
  let stopping: Closing | undefined;
  let stopListening: (() => void) | undefined;
  let ended = false;
  let received = 0;
  let sent = 0;
  let delivered = 0;
  let viewport = 0;
  let width = 0;
  let height = 0;
  let pending = 0;
  let documentId = 0;
  let visible = false;
  let source = 0;
  let lastPaint = 0;
  const devices = new DeviceAccess(sendMedia, (media) => emit({ kind: "media", media } as Body));
  const tools = new PageTools((status) => emit({ kind: "tools", tools: status } as Body));

  function emit(body: Body) {
    if (listener) listener({ owner, sequence: ++delivered, ...body } as Parameters<Listener>[0]);
  }
  function finish(closed: boolean) {
    if (!stopping) return;
    const deferred = stopping;
    stopping = undefined;
    clearTimeout(deferred.timer);
    // A close receipt retires the native handle. A veto keeps the same
    // handle and sequence, so resume only the outstanding frame and state.
    if (!closed && !ended) {
      if (deferred.ack) acknowledge(deferred.ack);
      for (const denial of deferred.denials.values()) write(denial);
      if (deferred.hidden && deferred.view?.[0]) setVisible(false, 1, 1);
      if (deferred.view) setVisible(...deferred.view);
      if (visible && deferred.focus !== undefined) write({ kind: "focus", focused: deferred.focus });
    }
    deferred.resolve(closed);
  }
  function end(crashed: boolean) {
    if (ended) return;
    ended = true;
    stopListening?.();
    finish(!crashed);
    stream.dispose();
    if (crashed) emit({ kind: "crashed" });
    listener = undefined;
  }
  function write(message: object) {
    if (ended) return;
    try {
      const bytes = encoder.encode(JSON.stringify({ ...message, sequence: ++sent, viewport }));
      if (sent > max || viewport > max || bytes.length > 65536) throw Error("surface-limit");
      stream.write(bytes);
    } catch {
      end(true);
    }
  }
  function sendMedia(message: object) {
    if (!stopping) return write(message);
    // Only DeviceAccess's automatic denials may survive a veto. A final
    // outcome can arrive first, in which case the denial is discarded.
    if (!("request" in message) || typeof message.request !== "number" ||
        !("action" in message) || message.action !== "deny") return end(true);
    stopping.denials.set(message.request, message);
  }
  function acknowledge(frame: number) {
    if (frame !== pending || !pending || stopping?.ack) { end(true); return; }
    if (stopping) {
      stopping.ack = frame;
      return;
    }
    pending = 0;
    write({ kind: "ack", frame });
  }

  function setVisible(show: boolean, w: number, h: number, doc = 0) {
    if (ended) return;
    if (stopping) {
      stopping.view = [show, w, h, doc];
      if (!show) {
        stopping.hidden = true;
        stopping.focus = false;
      }
      return;
    }
    if (!show || !visible || w !== width || h !== height) lastPaint = 0;
    visible = show;
    source = show ? doc : 0;
    width = w;
    height = h;
    viewport++;
    write({ kind: "visibility", visible: show, width, height, ...(source > 0 && { source }) });
  }

  function receive(bytes: Uint8Array) {
    if (ended) return;
    try {
      if (bytes.length < 28 || bytes[0] !== 84 || bytes[1] !== 66 || bytes[2] !== 1) throw Error("header");
      const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      if (view.getUint32(4, true) !== ++received) throw Error("sequence");
      const revision = view.getUint32(8, true);
      const w = view.getUint32(12, true);
      const h = view.getUint32(16, true);
      const frame = view.getUint32(20, true);
      if (revision > viewport || view.getUint32(24, true) !== 0 || frame > max) throw Error("range");
      if (bytes[3] === 1) {
        if (!frame || pending || !w || !h || w > 4096 || h > 4096 || bytes.length !== 28 + 4 * w * h) {
          throw Error("paint");
        }
        pending = frame;
        if (!listener || !visible || revision !== viewport) { acknowledge(frame); return; }
        if (w !== width || h !== height) throw Error("dimensions");
        lastPaint = frame;
        const event = { kind: "paint" as const, width: w, height: h, frame, bgra: bytes.subarray(28) };
        emit(event);
        return;
      }
      if (bytes[3] === 6 && bytes.length === 28) {
        tools.capabilities(w, h, frame);
        documentId = frame;
        return devices.capabilities(w, frame);
      }
      if (bytes[3] === 11) {
        if (frame || !revision || !h || h !== documentId || w >= pageCursors.length || bytes.length !== 28) {
          throw Error("cursor");
        }
        if (visible && !source && !stopping && revision === viewport) emit({ kind: "cursor", shape: pageCursors[w] } as Body);
        return;
      }
      if (bytes[3] === 10) {
        if (frame || !revision || !h || h !== documentId || w > 1 || bytes.length > 8220) throw Error("new-tab");
        const address = decoder.decode(bytes.subarray(28));
        const url = new URL(address);
        if (!["https:", "http:"].includes(url.protocol) || url.username || url.password ||
          /[\u0000-\u001f\u007f]/.test(address)) throw Error("new-tab-url");
        if (!visible || source || stopping || revision !== viewport) return;
        emit({ kind: "newTab", address, background: w === 1, document: h } as Body);
        return;
      }
      if (bytes[3] === 8 && bytes.length <= 1053) {
        return devices.request(frame, h, w, decoder.decode(bytes.subarray(28)), visible && !source && !stopping);
      }
      if (bytes[3] === 9 && bytes.length === 28) {
        devices.outcome(frame, h, w);
        stopping?.denials.delete(frame);
        return;
      }
      if (bytes[3] === 7 && bytes.length === 28) return tools.receipt(w, h, frame);
      if (frame || h) throw Error("payload");
      if (bytes[3] === 5 && w <= 3 && bytes.length === 28) {
        const outcome = ([null, "certificate", "proxy", "network"] as const)[w];
        emit({ kind: "navigation", outcome } as Body);
        return;
      }
      if (bytes[3] === 2 && w <= 7 && bytes.length <= 8220) {
        const origin = decoder.decode(bytes.subarray(28));
        if (origin) {
          const url = new URL(origin);
          if (!["https:", "http:"].includes(url.protocol) || (origin !== url.origin && origin !== url.origin + "/")) {
            throw Error("origin");
          }
        }
        const status = { kind: "status" as const, status: {
          loading: !!(w & 1), canBack: !!(w & 2), canForward: !!(w & 4), origin,
        } };
        emit(status);
        return;
      }
      if (bytes.length !== 28 || w) throw Error("receipt");
      if (bytes[3] === 3) { end(!stopping); return; }
      if (bytes[3] === 4) { finish(false); return; }
      throw Error("event");
    } catch {
      end(true);
    }
  }

  return {
    owner,
    subscribe(callback) {
      if (listener) throw Error("already-attached");
      listener = callback;
      if (ended) emit({ kind: "revoked" });
      else if (!stopListening) {
        const stop = stream.listen(receive, () => end(true));
        if (ended) stop();
        else stopListening = stop;
      }
      return () => { if (listener === callback) listener = undefined; };
    },
    visible: setVisible,
    hit(x, y, frame) {
      if (!ended && !stopping && visible && lastPaint && lastPaint === frame && !pending && (x || y) &&
          Number.isInteger(x) && Number.isInteger(y) && x >= 0 && y >= 0 && x < width && y < height) {
        return { x, y, frame, viewport };
      }
    },
    media(track, action) {
      if (!ended && !stopping) devices.choose(track, action, visible && !source);
    },
    tool(action, doc, hit) {
      if (source || !visible || stopping || ended) return false;
      const valid = hit && hit.viewport === viewport && hit.frame === lastPaint && !pending;
      const message = tools.command(action, doc, valid ? hit : undefined);
      if (!message) return false;
      write(message);
      return !ended;
    },
    source(action, doc, dark) {
      if (ended || stopping || (action !== "close" && (!visible || source !== doc))) return false;
      const message = tools.source(action, doc, dark);
      if (!message) return false;
      write(message);
      return !ended;
    },
    send(input) {
      if (stopping) {
        if (input.kind === "focus") stopping.focus = input.focused;
        return;
      }
      if (visible) write(input);
    },
    acknowledge,
    command(action, text) { if (visible && !stopping) write({ kind: "command", action, text }); },
    async navigate(address, revision, signal) {
      if (source || ended || signal.aborted || !visible || stopping) throw Error("inactive");
      write({ kind: "navigate", address, revision });
      if (ended) throw Error("disconnected");
    },
    async close(force) {
      if (ended) return true;
      if (force) {
        write({ kind: "close", force });
        end(false);
        return true;
      }
      if (stopping) return false;
      return new Promise<boolean>((resolve) => {
        // Until veto or retirement, no ordinary commands may follow close.
        // Even a paint ACK may otherwise arrive after CEF's OnBeforeClose.
        stopping = { resolve, denials: new Map(), timer: window.setTimeout(() => end(true), 10000) };
        write({ kind: "close", force });
      });
    },
  };
}
