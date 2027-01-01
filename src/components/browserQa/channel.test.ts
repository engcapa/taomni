import { describe, expect, it, vi } from "vitest";
import { destination, pairing, SurfaceChannel } from "./channel";

function session() {
  const sent: number[][] = [];
  const draw = vi.fn();
  const update = vi.fn();
  const channel = new SurfaceChannel(data => sent.push(Array.from(new Uint8Array(data))), draw, update);
  channel.receive("ready");
  return { channel, sent, draw, update };
}

function frame(tab: number, epoch: number) {
  const data = new ArrayBuffer(12 + 800 * 500 * 4);
  const head = new DataView(data);
  head.setUint32(0, tab, true);
  head.setUint32(4, epoch, true);
  head.setUint32(8, 12, true);
  return data;
}

describe("offline CEF surface", () => {
  it("accepts only closed document aliases and a local single-use pairing format", () => {
    expect(destination(" Notes ")).toBe(1);
    expect(destination("taomni.qa/reading")).toBe(2);
    for (const value of ["", "https://taomni.qa/notes", "reading?to=notes", "file:///notes", "notes/"]) {
      expect(destination(value)).toBe(-1);
    }
    const token = "ab".repeat(32);
    expect(pairing("65535." + token)).toEqual({ port: 65535, token });
    for (const value of ["1023", "65536", "localhost", "10.0.0.1", "00080", ""]) {
      expect(pairing(value + "." + token)).toBeNull();
    }
    expect(pairing("9000." + token + "\n")).toBeNull();
  });

  it("encodes a scaled click and committed text, excludes old tabs and hidden input", () => {
    const { channel, sent } = session();
    channel.input(1, "C", 0, 799, 499);
    channel.input(1, "T", 0x4e2d);
    expect(sent[1]).toEqual([67, 1, 31, 3, 243, 1, 0, 0, 2, 0, 0, 0]);
    expect(sent[2]).toEqual([84, 1, 0, 0, 0, 0, 45, 78, 2, 0, 0, 0]);
    channel.visible(false);
    channel.input(1, "K", 13);
    channel.visible(true);
    channel.open();
    channel.input(1, "T", 120);
    channel.input(2, "G", 3);
    expect(sent.map(event => String.fromCharCode(event[0])).join("")).toBe("NCTHVN");
  });

  it("acknowledges a stale frame without drawing or replacing the selected address", () => {
    const { channel, sent, draw, update } = session();
    channel.receive("state 1 2 2 1");
    channel.open();
    channel.close(2);
    draw.mockClear();
    channel.receive("state 1 2 1 0");
    channel.receive(frame(1, 2));
    expect(draw).not.toHaveBeenCalled();
    expect(sent.at(-1)).toEqual([80, 1, 0, 0, 0, 0, 12, 0, 2, 0, 0, 0]);
    expect(update).toHaveBeenLastCalledWith({ active: 1, tabs: [{ id: 1, page: 2, flags: 1 }], canAdd: true });
    channel.receive(frame(1, 5));
    expect(draw).toHaveBeenCalledTimes(1);
  });

  it("selects the successor, keeps inactive closes stable and never revives a closed tab", () => {
    const { channel, update } = session();
    for (let i = 0; i < 10; i++) channel.open();
    expect(update.mock.calls.at(-1)?.[0].tabs).toHaveLength(8);
    channel.select(4);
    channel.close(4);
    channel.close(2);
    channel.select(2);
    expect(update.mock.calls.at(-1)?.[0].active).toBe(5);
    channel.open();
    expect(update.mock.calls.at(-1)?.[0].active).toBe(9);
  });

  it("blocks private pixels and input until the matching CEF context is confirmed", () => {
    const { channel, sent, update } = session();
    channel.open(true);
    expect(sent.at(-1)?.[0]).toBe("J".charCodeAt(0));
    channel.input(2, "T", 65);
    expect(sent).toHaveLength(2);
    expect(() => channel.receive(frame(2, 3))).toThrow();
    expect(() => channel.receive("state 2 3 1 0")).toThrow();
    expect(() => channel.receive("isolated 1")).toThrow();
    channel.receive("isolated 2");
    channel.receive("state 2 3 1 0");
    expect(update.mock.calls.at(-1)?.[0].tabs[1].storage).toBe("private");
    channel.input(2, "T", 65);
    expect(sent).toHaveLength(3);
    expect(() => channel.receive("isolated 2")).toThrow();
  });

  it("rejects a second bootstrap, malformed buffers and future owners", () => {
    const { channel } = session();
    for (const value of ["ready", "state 2 2 1 1", "state 1 2 3 0", new ArrayBuffer(12),
      frame(1, 3), frame(2, 1)]) {
      expect(() => channel.receive(value)).toThrow();
    }
  });
});
