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
