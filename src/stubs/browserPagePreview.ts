// The browser-only preview exercises the normal packet parser. Nothing
// here can start a desktop engine, request an OS permission or fetch a URL.
import type { BrowserPageRequest, BrowserPageStream } from "../lib/browserPage";
import { browserControlPreview, openPreview } from "./browserControlPreview";
import { changed, delay, moduleKey, previewSession, scenario } from "./browserCompatPreview";

type Diagnostic = Pick<BrowserPageRequest, "identityId" | "hostInstance" | "revision" | "routeRevision">;
type Command = {
  kind: string; action: string; document: number; request: number; sequence: number;
  width: number; height: number; visible: boolean; source?: number; viewport: number;
  address: string; frame: number; x?: number; y?: number; button?: number;
};

function enabled(signal: AbortSignal, lifetime: AbortSignal, current: () => boolean) {
  const config = scenario();
  const module = JSON.parse(localStorage.getItem(moduleKey) ?? "null");
  if (signal.aborted || lifetime.aborted || !current() || !config ||
      module?.lifecycle !== "enabled" || !Array.isArray(module.values)) {
    throw new DOMException("Preview closed", "AbortError");
  }
  return { config, values: module.values as string[] };
}

export async function diagnostic(request: Diagnostic, signal: AbortSignal,
  lifetime: AbortSignal, current: () => boolean) {
  const { config } = enabled(signal, lifetime, current);
  await delay(config.diagnostic === "pending" ? 1500 : config.saveMs);
  const { values } = enabled(signal, lifetime, current);
  const state = browserControlPreview("browser/state", {}, values) as {
    hostInstance: string; revision: number;
    networkStatus: { identities: Record<string, { routeRevision: number }> };
  };
  if (state.hostInstance !== request.hostInstance || state.revision !== request.revision ||
      state.networkStatus.identities[request.identityId]?.routeRevision !== request.routeRevision ||
      config.diagnostic === "unsupported" || config.diagnostic === "failed") throw Error("browser-stale");
  if (config.diagnostic === "cancel" || config.diagnostic === "pending") return false;
  const session = previewSession(state);
  if (config.diagnostic !== "ended") session.diagnostics.set(crypto.randomUUID(), "unsandboxed");
  changed();
  return true;
}

export async function open(request: BrowserPageRequest, signal: AbortSignal, lifetime: AbortSignal,
  current: () => boolean): Promise<BrowserPageStream> {
  const { values } = enabled(signal, lifetime, current);
  openPreview(request, values);
  const session = previewSession(request);
  const id = crypto.randomUUID();
  const owner = Object.freeze({
    hostInstance: request.hostInstance, identityId: request.identityId, surfaceId: id,
    generation: crypto.randomUUID(), windowInstance: crypto.randomUUID(),
    routeRevision: request.routeRevision ?? request.revision,
  });
  let listener: Parameters<BrowserPageStream["listen"]>[0] | undefined;
  let disconnect: (() => void) | undefined;
  let closed = false;
  let received = 0;
  let sent = 0;
  let viewport = 0;
  let documentId = 0;
  let frame = 0;
  let menuToken = 0;
  let painting = false;
  let visible = false;
  let showingSource = false;
  let width = 1;
  let height = 1;
  let address = new URL(request.address);
  let historyIndex = 0;
  const history = [address];
  let devTools = false;
  let attempts = 0;
  let source = 10;
  let reader = 0;
  let tracks = 0;
  const devices = new Map<number, { device: "camera" | "microphone" | "screen"; doc: number }>();

  function dispose() {
    if (closed) return;
    closed = true;
    lifetime.removeEventListener("abort", revoke);
    session.live.delete(id);
    listener = undefined;
    disconnect = undefined;
  }
  function revoke() {
    const dropped = disconnect;
    dispose();
    dropped?.();
  }
  function emit(kind: number, w = 0, h = 0, sequence = 0, payload = new Uint8Array()) {
    if (closed || !listener) return;
    const packet = new Uint8Array(28 + payload.length);
    packet.set([84, 66, 1, kind]);
    const header = new DataView(packet.buffer);
    [++sent, viewport, w, h, sequence].forEach((value, index) => header.setUint32(4 * (index + 1), value, true));
    packet.set(payload, 28);
    listener(packet);
  }
  function paint() {
    if (!visible || !listener || painting || !documentId) return;
    const surface = document.createElement("canvas");
    surface.width = width;
    surface.height = height;
    const ctx = surface.getContext("2d");
    if (!ctx) return;
    ctx.fillStyle = "#f1f4f6";
    ctx.fillRect(0, 0, width, height);
    ctx.fillStyle = "#284358";
    ctx.font = "16px monospace";
    ctx.fillText(showingSource ? "1  <title>Browser QA " + (source === 11 ? "B" : "A") + "</title>"
      : "Browser QA · " + address.host + address.pathname, 24, 40);
    const rgba = ctx.getImageData(0, 0, width, height).data;
    const bgra = new Uint8Array(rgba.length);
    for (let i = 0; i < bgra.length; i += 4) {
      bgra[i] = rgba[i + 2];
      bgra[i + 1] = rgba[i + 1];
      bgra[i + 2] = rgba[i];
      bgra[i + 3] = 255;
    }
    painting = true;
    emit(1, width, height, ++frame, bgra);
  }
  function media() {
    const device = address.pathname.slice(1);
    if (!visible || !["camera", "screen", "microphone"].includes(device) || address.protocol !== "https:") return;
    const bit = device === "camera" ? 2 : device === "screen" ? 8 : 1;
    const rule = session.denials.get(owner.identityId)?.some((r) => r.origin === address.origin && r.device === device);
    devices.set(++tracks, { device: bit === 1 ? "microphone" : bit === 2 ? "camera" : "screen", doc: documentId });
    emit(8, bit + (rule ? 256 : 0), documentId, tracks,
      new TextEncoder().encode(address.origin + "\n" + address.origin));
  }
  function load() {
    if (!listener || closed) return;
    for (const [request, track] of devices) emit(9, 4, track.doc, request);
    devices.clear();
    if (reader) emit(7, 19, reader);
    reader = 0;
    attempts = 0;
    const flags = request.ephemeral ? 15 : 7;
    emit(6, flags, 0x10201);
    emit(2, 1, 0, 0, new TextEncoder().encode(address.origin));
    emit(6, flags, 0x10201, ++documentId);
    // Match CEF OnLoadStart. The transient address belongs to this document,
    // while status and recent visits carry only the origin.
    emit(14, 0, documentId, 0, new TextEncoder().encode(address.href));
    emit(5);
    emit(2, Number(historyIndex > 0) * 2 + Number(historyIndex + 1 < history.length) * 4, 0, 0, new TextEncoder().encode(address.origin));
    paint();
    media();
  }
  async function tool(command: Command) {
    const { action, request: token, document: target } = command;
    const read = command.kind === "sourceControl" || action === "viewSource";
    if (action === "close") { reader = 0; return; }
    if (action === "selectAll" || action === "copy") return;
    if (read) reader = target;
    emit(7, read ? 9 : 1, target, token);
    await delay(scenario()?.toolMs ?? 75);
    if (closed) return;
    if (target !== documentId || (read && reader !== target)) return emit(7, 6, target, token);
    if (read) {
      if (action === "snapshot") source = 11;
      else if (action === "original" || action === "viewSource") {
        source = request.ephemeral || address.pathname === "/no-store" ? 12 :
          address.pathname === "/large" ? 13 : address.pathname === "/empty" ? 17 :
          address.pathname === "/retry" && !attempts++ ? 14 : 10;
      }
      emit(7, source, target, token);
      paint();
    } else {
      if (address.pathname === "/fail-tools" && !attempts++) return emit(7, 5, target, token);
      if (action === "inspectElement" && (!command.frame || command.frame !== frame ||
        !(command.x || command.y))) return emit(7, 8, target, token);
      devTools = action !== "closeDevTools" && (action !== "toggleDevTools" || !devTools);
      emit(7, devTools ? 2 : 4, target, token);
    }
  }
  function decide(command: Command) {
    const { request: key, document: target, action } = command;
    const track = devices.get(key);
    if (!track || track.doc !== target) return;
    if (action === "block" && !request.ephemeral) {
      const entries = session.denials.get(owner.identityId) ?? [];
      entries.push({ id: crypto.randomUUID(), origin: address.origin, top: address.origin, device: track.device });
      session.denials.set(owner.identityId, entries);
      changed();
    }
    if (action === "deny" || action === "block" || action === "revoke") {
      devices.delete(key);
      emit(9, action === "revoke" ? 3 : 0, target, key);
    } else {
      emit(9, 1, target, key);
      const capability = scenario()?.[track.device];
      if (capability) {
        devices.delete(key);
        emit(9, capability === "denied" ? 8 : track.device === "screen" ? 9 : 5, target, key);
      } else emit(9, 2, target, key);
    }
  }

  session.live.set(id, { identityId: owner.identityId, revoke });
  lifetime.addEventListener("abort", revoke, { once: true });
  return {
    owner, dispose,
    listen(receive, disconnected) {
      if (listener || closed) throw Error("preview-detached");
      listener = receive;
      disconnect = disconnected;
      queueMicrotask(() => { if (visible && !documentId) load(); });
      return () => { listener = undefined; disconnect = undefined; };
    },
    write(bytes) {
      const command: Command = JSON.parse(new TextDecoder().decode(bytes));
      if (closed || !current() || command.sequence !== ++received) throw Error("stale-preview");
      viewport = command.viewport;
      switch (command.kind) {
        case "visibility":
          visible = command.visible;
          showingSource = !!command.source;
          width = command.width;
          height = command.height;
          if (visible && !documentId) queueMicrotask(() => { if (visible && !documentId) load(); });
          else paint();
          break;
        case "pointer": {
          const { x, y } = command;
          if (!visible || showingSource || !documentId || command.action !== "up" || command.button !== 2 ||
              x === undefined || y === undefined || !Number.isInteger(x) || !Number.isInteger(y) ||
              x < 0 || y < 0 || x >= width || y >= height) break;
          // Use the same context packet as CEF. This synthetic page has
          // no editable field or link at the clicked location.
          const position = new Uint8Array(4);
          const view = new DataView(position.buffer);
          view.setUint16(0, x, true);
          view.setUint16(2, y, true);
          emit(16, 0, documentId, ++menuToken, position);
          break;
        }
        case "ack": painting = false; break;
        case "close": emit(3); break;
        case "navigate":
          address = new URL(command.address);
          history.splice(++historyIndex, history.length, address);
          load();
          break;
        case "command":
          if (command.action === "back" && historyIndex > 0) address = history[--historyIndex];
          else if (command.action === "forward" && historyIndex + 1 < history.length) address = history[++historyIndex];
          else if (command.action !== "reload") break;
          load();
          break;
        case "pageTool":
        case "sourceControl": void tool(command); break;
        case "mediaDecision": decide(command); break;
      }
    },
  };
}
