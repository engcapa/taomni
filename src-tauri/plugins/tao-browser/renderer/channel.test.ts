import { expect, it, vi } from "vitest";
import { pagePort, type PageStream } from "./channel";

function setup() {
  let receive!: (bytes: Uint8Array) => void;
  const sent: Record<string, unknown>[] = [];
  const stream: PageStream = {
    owner: { hostInstance: "h", windowInstance: "w", surfaceId: "s", generation: "1", identityId: "i", routeRevision: 2 },
    dispose: vi.fn(),
    listen(cb) { receive = cb; return vi.fn(); },
    write(bytes) { sent.push(JSON.parse(new TextDecoder().decode(bytes))); },
  };
  const port = pagePort(stream);
  const notify = vi.fn();
  port.subscribe(notify);
  return { port, sent, stream, notify, receive };
}
function packet(kind: number, seq: number, viewport: number, frame = 0) {
  const buf = new Uint8Array(28 + (frame ? 4 : 0));
  buf.set([84, 66, 1, kind]);
  const view = new DataView(buf.buffer);
  view.setUint32(4, seq, true);
  view.setUint32(8, viewport, true);
  if (frame) {
    view.setUint32(12, 1, true);
    view.setUint32(16, 1, true);
    view.setUint32(20, frame, true);
    buf.set([1, 2, 3, 255], 28);
  }
  return buf;
}

it("keeps a failed navigation closable and rejects malformed error categories", () => {
  const { port, receive, notify, stream } = setup();
  port.visible(true, 1, 1);
  [1, 2, 3, 0, 4].forEach((category, i) => {
    const event = packet(5, i + 1, 1);
    new DataView(event.buffer).setUint32(12, category, true);
    receive(event);
    if (i < 4) expect(stream.dispose).not.toHaveBeenCalled();
  });
  expect(notify.mock.calls.map(([e]) => e.kind === "navigation" ? e.outcome : e.kind))
    .toEqual(["certificate", "proxy", "network", null, "crashed"]);
  expect(stream.dispose).toHaveBeenCalledOnce();
});

it("marks an unexpected renderer exit as a crash even during close and leaves other pages live", async () => {
  const first = setup();
  const second = setup();
  first.port.visible(true, 1, 1);
  second.port.visible(true, 1, 1);
  const closing = first.port.close(false);
  first.receive(packet(12, 1, 1));
  expect(await closing).toBe(false);
  expect(first.stream.dispose).toHaveBeenCalledOnce();
  expect(first.notify.mock.calls[0][0]).toMatchObject({ kind: "crashed", sequence: 1 });
  second.receive(packet(1, 1, 1, 18));
  second.port.acknowledge(18);
  expect(second.sent.at(-1)).toMatchObject({ kind: "ack", frame: 18, sequence: 2 });
  expect(second.stream.dispose).not.toHaveBeenCalled();
});

it("acks obsolete layouts without displaying them and waits for native close or veto", async () => {
  const { port, sent, notify, receive, stream } = setup();
  port.visible(true, 1, 1);
  port.visible(true, 1, 1);
  receive(packet(1, 1, 1, 10));
  expect(notify).not.toHaveBeenCalled();
  expect(sent.at(-1)).toEqual({ kind: "ack", frame: 10, sequence: 3, viewport: 2 });
  receive(packet(1, 2, 2, 11));
  expect(notify.mock.calls[0][0]).toMatchObject({ kind: "paint", frame: 11, sequence: 1, owner: port.owner });
  port.acknowledge(11);
  const first = port.close(false);
  receive(packet(4, 3, 2));
  expect(await first).toBe(false);
  expect(stream.dispose).not.toHaveBeenCalled();
  const second = port.close(false);
  receive(packet(3, 4, 2));
  expect(await second).toBe(true);
  expect(stream.dispose).toHaveBeenCalledOnce();
});

it("rejects gaps, truncated pixels, future layouts and duplicate in-flight frames", () => {
  for (const bad of [packet(1, 3, 1, 2), packet(1, 1, 1, 3).slice(0, 30), packet(1, 1, 2, 1)]) {
    const { port, receive, notify, stream } = setup();
    port.visible(true, 1, 1);
    receive(bad);
    expect(stream.dispose).toHaveBeenCalledOnce();
    expect(notify.mock.calls[0][0].kind).toBe("crashed");
  }
  const { port, receive, stream } = setup();
  port.visible(true, 1, 1);
  receive(packet(1, 1, 1, 1));
  receive(packet(1, 2, 1, 2));
  expect(stream.dispose).toHaveBeenCalledOnce();
});

it("forwards only current negotiated cursor codes and rejects payloads, foreign documents and handles", () => {
  for (const [shape, document, extra] of [[33, 1, 0], [1, 2, 0], [1, 1, 1]]) {
    const { port, receive, notify, stream } = setup();
    function cursor(seq: number, revision: number, code: number, doc = 1) {
      const bytes = packet(11, seq, revision);
      const header = new DataView(bytes.buffer);
      header.setUint32(12, code, true);
      header.setUint32(16, doc, true);
      return bytes;
    }
    port.visible(true, 1, 1);
    const caps = cursor(1, 1, 3, 0x201);
    caps[3] = 6;
    new DataView(caps.buffer).setUint32(20, 1, true);
    receive(caps);
    port.visible(true, 1, 1);
    receive(cursor(2, 1, 2));
    receive(cursor(3, 2, 1));
    receive(cursor(4, 2, 0));
    expect(notify.mock.calls.map(([e]) => e.shape).filter(Boolean)).toEqual(["pointer", "default"]);
    expect(stream.dispose).not.toHaveBeenCalled();
    const malformed = cursor(5, 2, shape, document);
    receive(extra ? Uint8Array.from([...malformed, 0]) : malformed);
    expect(stream.dispose).toHaveBeenCalledOnce();
  }
});

it("keeps close terminal while a paint, focus and ResizeObserver callbacks cross the receipt", async () => {
  const { port, sent, receive, stream, notify } = setup();
  port.visible(true, 1, 1);
  const closing = port.close(false);
  receive(packet(1, 1, 1, 11));
  port.acknowledge(11);
  port.send({ kind: "focus", focused: false });
  port.send({ kind: "pointer", x: 0, y: 0, button: 0, action: "down" });
  port.command("endFind");
  port.visible(false, 1, 1);
  expect(sent.map((message) => message.kind)).toEqual(["visibility", "close"]);
  receive(packet(3, 2, 1));
  expect(await closing).toBe(true);
  expect(stream.dispose).toHaveBeenCalledOnce();
  expect(sent).toHaveLength(2);
  expect(notify.mock.calls.map(([event]) => event.kind)).toEqual(["paint"]);
});

it("resumes the outstanding ACK and latest viewport on a veto without replaying input", async () => {
  const { port, sent, receive, stream } = setup();
  port.visible(true, 1, 1);
  receive(packet(1, 1, 1, 33));
  const closing = port.close(false);
  port.acknowledge(33);
  port.visible(false, 1, 1);
  port.visible(true, 2, 3);
  port.visible(true, 5, 7);
  port.send({ kind: "focus", focused: true });
  port.send({ kind: "ime", text: "stale", commit: true });
  port.command("reload");
  expect(sent).toHaveLength(2);
  receive(packet(4, 2, 1));
  expect(await closing).toBe(false);
  expect(sent.slice(2)).toEqual([
    { kind: "ack", frame: 33, viewport: 1, sequence: 3 },
    { kind: "visibility", visible: false, width: 1, height: 1, viewport: 2, sequence: 4 },
    { kind: "visibility", visible: true, width: 5, height: 7, viewport: 3, sequence: 5 },
    { kind: "focus", focused: true, viewport: 3, sequence: 6 },
  ]);
  expect(stream.dispose).not.toHaveBeenCalled();
});

it("never grants a closing device request and sends only a still-pending denial on veto", async () => {
  for (const settled of [false, true]) {
    const { port, sent, receive, stream } = setup();
    port.visible(true, 1, 1);
    function event(kind: number, sequence: number, code: number, doc = 1) {
      const header = packet(kind, sequence, 1);
      const view = new DataView(header.buffer);
      view.setUint32(12, code, true);
      view.setUint32(16, doc, true);
      view.setUint32(20, 1, true);
      return header;
    }
    receive(event(6, 1, 7, 0x201));
    const closing = port.close(false);
    const origins = new TextEncoder().encode("https://site.test\nhttps://site.test");
    receive(Uint8Array.from([...event(8, 2, 512 + 1), ...origins]));
    if (settled) receive(event(9, 3, 0));
    expect(sent).toHaveLength(2);
    receive(packet(4, settled ? 4 : 3, 1));
    expect(await closing).toBe(false);
    expect(sent.slice(2)).toEqual(settled ? [] : [{
      kind: "mediaDecision", document: 1, request: 1, action: "deny", sequence: 3, viewport: 1,
    }]);
    expect(stream.dispose).not.toHaveBeenCalled();
  }
});

it("still rejects a second in-flight frame or duplicate ACK while close is pending", async () => {
  for (const duplicate of ["paint", "ack"]) {
    const { port, sent, receive, stream, notify } = setup();
    port.visible(true, 1, 1);
    const closing = port.close(false);
    receive(packet(1, 1, 1, 1));
    port.acknowledge(1);
    if (duplicate === "paint") receive(packet(1, 2, 1, 2));
    else port.acknowledge(1);
    expect(await closing).toBe(false);
    expect(sent).toHaveLength(2);
    expect(stream.dispose).toHaveBeenCalledOnce();
    expect(notify.mock.calls.at(-1)?.[0].kind).toBe("crashed");
  }
});

it("binds native context menus to a document and enforces one menu sequence", () => {
  for (const link of ["https://example.org/a?query#frag", "", "file:///etc/hosts", "https://a:b@example.org/"]) {
    const { port, sent, receive, notify, stream } = setup();
    port.visible(true, 400, 300);
    const caps = packet(6, 1, 1);
    const flags = new DataView(caps.buffer);
    flags.setUint32(12, 3, true);
    flags.setUint32(16, 0x10201, true);
    flags.setUint32(20, 1, true);
    receive(caps);
    const bytes = new TextEncoder().encode(link);
    const menu = new Uint8Array(32 + bytes.length);
    menu.set(packet(16, 2, 1, 1));
    new DataView(menu.buffer).setUint32(12, 0x5c, true);
    menu.set([58, 0, 140, 0], 28);
    menu.set(bytes, 32);
    receive(menu);
    if (!link || link.startsWith("https://example.org/")) {
      expect(notify.mock.calls.at(-1)?.[0]).toMatchObject({ kind: "context",
        menu: { token: 1, document: 1, flags: 0x5c, x: 58, y: 140, link: link || undefined } });
      port.send({ kind: "menuAction", token: 1, document: 1, action: "copy" });
      expect(sent.at(-1)).toEqual({ kind: "menuAction", token: 1, document: 1, action: "copy", viewport: 1, sequence: 2 });
      new DataView(menu.buffer).setUint32(4, 3, true);
      receive(menu);
    }
    expect(stream.dispose).toHaveBeenCalledOnce();
  }
});

it("requests foreground only for a matching live DevTools open receipt", () => {
  for (const variant of ["current", "hidden", "stale", "unverified", "malformed"]) {
    const { stream, port, receive } = setup();
    stream.focusDevTools = vi.fn();
    port.visible(true, 1, 1);
    const capabilities = packet(6, 1, 1);
    const fields = new DataView(capabilities.buffer);
    fields.setUint32(12, 1, true);
    fields.setUint32(16, variant === "unverified" ? 0x201 : 0x10201, true);
    fields.setUint32(20, 1, true);
    receive(capabilities);
    expect(port.tool?.("showDevTools", 1)).toBe(true);
    if (variant === "hidden") port.visible(false, 1, 1);
    if (variant === "stale") port.visible(true, 2, 2);
    const opened = packet(7, 2, 1);
    const result = new DataView(opened.buffer);
    result.setUint32(12, 2, true);
    result.setUint32(16, 1, true);
    result.setUint32(20, variant === "malformed" ? 2 : 1, true);
    receive(opened);
    expect(stream.focusDevTools).toHaveBeenCalledTimes(variant === "current" ? 1 : 0);
    if (variant === "current") expect(stream.focusDevTools).toHaveBeenCalledWith(1, 1);
    if (variant === "malformed") expect(stream.dispose).toHaveBeenCalledOnce();
  }
});
