import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Zmodem from "zmodem.js";

const ZmodemProto = Zmodem as unknown as {
  Header: {
    build: (name: string, ...args: unknown[]) => {
      to_hex: () => number[];
      to_binary16: (encoder: unknown) => number[];
    };
  };
  ZDLE: new () => { set_escape_ctrl_chars: (v: boolean) => void };
  Subpacket: {
    build: (bytes: number[], marker: string) => { encode16: (encoder: unknown) => number[] };
  };
};
import {
  ZmodemSession,
  type ConflictAction,
  type SendConflictAction,
  type ZmodemCallbacks,
  type ZmodemReadStream,
} from "./zmodem";

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeCallbacks(overrides: Partial<ZmodemCallbacks> = {}): ZmodemCallbacks {
  return {
    onTerminalData: vi.fn(),
    onStateChange: vi.fn(),
    onProgress: vi.fn(),
    onSelectSaveDir: vi.fn(async () => "/downloads"),
    onSelectSendFiles: vi.fn(async () => [{ name: "a.bin", path: "/uploads/a.bin" }]),
    onCheckFileExists: vi.fn(async () => false),
    onFileConflict: vi.fn(async () => ({ type: "overwrite" as const, applyToAll: false })),
    onSendConflict: vi.fn(async () => ({ type: "skip" as const, applyToAll: false })),
    onCancelPendingPrompts: vi.fn(),
    onOpenReadStream: vi.fn(async () => ({ handleId: "r-1", size: 4, mtime: 100 })),
    onReadStream: vi.fn(async () => new Uint8Array()),
    onCloseReadStream: vi.fn(async () => undefined),
    onOpenWriteStream: vi.fn(async () => "w-1"),
    onAppendWriteStream: vi.fn(async () => undefined),
    onCloseWriteStream: vi.fn(async () => undefined),
    onAbortWriteStream: vi.fn(async () => undefined),
    onComplete: vi.fn(),
    onError: vi.fn(),
    ...overrides,
  };
}

async function flushMicrotasks(): Promise<void> {
  for (let i = 0; i < 10; i++) {
    await Promise.resolve();
  }
}

function zrinitHandshakeBytes(): Uint8Array {
  // Standard ZMODEM receive-ready (ZRINIT) header sent by remote `rz`.
  return new Uint8Array(
    ZmodemProto.Header.build("ZRINIT", ["CANFDX", "CANOVIO", "CANFC32", "ESCCTL"]).to_hex(),
  );
}

function zrqinitHandshakeBytes(): Uint8Array {
  // Standard ZMODEM send-ready (ZRQINIT) header sent by remote `sz`.
  return new Uint8Array(ZmodemProto.Header.build("ZRQINIT").to_hex());
}

describe("ZmodemSession with real zmodem.js (TASK-14 / H8 / M8)", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("stops keepalive timers on disconnect while onOpenReadStream is pending and never sends old frames after reconnect", async () => {
    const readStreamGate = deferred<ZmodemReadStream>();
    const sentFrames: Array<{ conn: number; bytes: Uint8Array }> = [];
    let currentConn = 1;
    const sender = vi.fn((bytes: Uint8Array) => {
      sentFrames.push({ conn: currentConn, bytes });
    });
    const callbacks = makeCallbacks({
      onOpenReadStream: vi.fn(() => readStreamGate.promise),
    });

    const session = new ZmodemSession(sender, callbacks);
    session.queueSend([{ name: "big.bin", path: "/tmp/big.bin" }]);

    // Remote rz sends ZRINIT -> real Zmodem.Session.Send starts its 5s keepalive timer.
    session.consume(zrinitHandshakeBytes());
    await Promise.resolve();
    expect(session.isActive).toBe(true);
    expect(callbacks.onOpenReadStream).toHaveBeenCalledTimes(1);

    const framesBeforeDisconnect = sentFrames.length;

    // Transport disconnects while readStreamOpen is still paused.
    session.cancel(true);
    expect(session.isActive).toBe(false);
    expect(callbacks.onError).toHaveBeenCalledTimes(1);
    expect(callbacks.onCancelPendingPrompts).toHaveBeenCalled();
    // Disconnect must not write abort frames over the dead socket.
    expect(sentFrames.length).toBe(framesBeforeDisconnect);

    // Rebind the same controller to a brand-new SSH connection.
    currentConn = 2;
    session.rebindConnection();
    const errorCountAfterDisconnect = vi.mocked(callbacks.onError).mock.calls.length;

    // Advance 5s, 10s, 15s (three keepalive intervals).
    await vi.advanceTimersByTimeAsync(5_000);
    await vi.advanceTimersByTimeAsync(5_000);
    await vi.advanceTimersByTimeAsync(5_000);

    expect(sentFrames.filter((f) => f.conn === 2)).toHaveLength(0);
    expect(sentFrames.length).toBe(framesBeforeDisconnect);
    expect(callbacks.onError).toHaveBeenCalledTimes(errorCountAfterDisconnect);
    expect(vi.getTimerCount()).toBe(0);

    // If the old readStreamOpen finally resolves late, its handle is closed immediately and nothing is sent.
    readStreamGate.resolve({ handleId: "stale-handle", size: 16, mtime: 1 });
    await Promise.resolve();
    await Promise.resolve();
    expect(callbacks.onCloseReadStream).toHaveBeenCalledWith("stale-handle");
    expect(sentFrames.filter((f) => f.conn === 2)).toHaveLength(0);
    expect(callbacks.onError).toHaveBeenCalledTimes(errorCountAfterDisconnect);
  });

  it("cancels and isolates receive conflict prompts across disconnect and immediate new transfer", async () => {
    const oldConflict = deferred<ConflictAction>();
    const newConflict = deferred<ConflictAction>();
    const onFileConflict = vi
      .fn<ZmodemCallbacks["onFileConflict"]>()
      .mockImplementationOnce(() => oldConflict.promise)
      .mockImplementationOnce(() => newConflict.promise);

    const onOpenWriteStream = vi.fn(async (fullPath: string) => `w:${fullPath}`);
    const callbacks = makeCallbacks({
      onCheckFileExists: vi.fn(async () => true),
      onFileConflict,
      onOpenWriteStream,
    });
    const sender = vi.fn();
    const session = new ZmodemSession(sender, callbacks);

    const encoder = new ZmodemProto.ZDLE();
    encoder.set_escape_ctrl_chars(true);
    const zfileFrame = (name: string) => {
      const header = ZmodemProto.Header.build("ZFILE").to_binary16(encoder);
      const sub = ZmodemProto.Subpacket.build(
        Array.from(new TextEncoder().encode(`${name}\u00004 0 0 0`)),
        "end_ack",
      ).encode16(encoder);
      return new Uint8Array(header.concat(sub));
    };

    // Start first receive transfer and pause at conflict dialog.
    session.consume(zrqinitHandshakeBytes());
    await Promise.resolve();
    await Promise.resolve();
    session.consume(zfileFrame("old.txt"));
    await Promise.resolve();
    await Promise.resolve();
    expect(onFileConflict).toHaveBeenCalledTimes(1);

    // Disconnect and immediately start a new transfer on a reconnected session.
    session.cancel(true);
    session.rebindConnection();
    expect(callbacks.onCancelPendingPrompts).toHaveBeenCalled();

    session.consume(zrqinitHandshakeBytes());
    await Promise.resolve();
    await Promise.resolve();
    session.consume(zfileFrame("fresh.txt"));
    await Promise.resolve();
    await Promise.resolve();
    expect(onFileConflict).toHaveBeenCalledTimes(2);

    // Late resolution from the stale conflict dialog (even with applyToAll: true) must NOT touch the new transfer.
    oldConflict.resolve({ type: "overwrite", applyToAll: true });
    await Promise.resolve();
    await Promise.resolve();
    expect(onOpenWriteStream).not.toHaveBeenCalled();

    // Resolving the active dialog proceeds cleanly with the new transfer's decision.
    newConflict.resolve({ type: "skip", applyToAll: false });
    await Promise.resolve();
    await Promise.resolve();
    expect(onOpenWriteStream).not.toHaveBeenCalled();
  });

  it("cancels and isolates send conflict prompts across disconnect and immediate new send transfer", async () => {
    const oldSendConflict = deferred<SendConflictAction>();
    const onSendConflict = vi
      .fn<NonNullable<ZmodemCallbacks["onSendConflict"]>>()
      .mockImplementationOnce(() => oldSendConflict.promise)
      .mockImplementationOnce(async () => ({ type: "skip", applyToAll: false }));

    const sender = vi.fn();
    const callbacks = makeCallbacks({
      onSendConflict,
      onOpenReadStream: vi.fn(async (p) => ({ handleId: `h:${p}`, size: 2, mtime: 10 })),
      onReadStream: vi.fn(async () => new Uint8Array()),
    });
    const session = new ZmodemSession(sender, callbacks);

    // Start first send session, receive ZSKIP from remote so onSendConflict opens.
    session.queueSend([{ name: "dup.bin", path: "/uploads/dup.bin" }]);
    session.consume(zrinitHandshakeBytes());
    await flushMicrotasks();
    session.consume(new Uint8Array(ZmodemProto.Header.build("ZSKIP").to_hex()));
    await flushMicrotasks();
    expect(onSendConflict).toHaveBeenCalledTimes(1);

    // Disconnect while old send conflict dialog is open -> old handle is closed and prompt cancelled.
    session.cancel(true);
    await flushMicrotasks();
    expect(callbacks.onCloseReadStream).toHaveBeenCalledWith("h:/uploads/dup.bin");

    // Reconnect and immediately queue a new send.
    session.rebindConnection();
    const sentBeforeNew = sender.mock.calls.length;
    // Late old conflict dialog resolves with "rename" + applyToAll -> must NOT send offers on new connection.
    oldSendConflict.resolve({ type: "rename", applyToAll: true });
    await flushMicrotasks();
    expect(sender.mock.calls.length).toBe(sentBeforeNew);

    // New send proceeds cleanly and triggers its own conflict prompt (no leaked applyToAll!).
    session.queueSend([{ name: "second.bin", path: "/uploads/second.bin" }]);
    session.consume(zrinitHandshakeBytes());
    await flushMicrotasks();
    session.consume(new Uint8Array(ZmodemProto.Header.build("ZSKIP").to_hex()));
    await flushMicrotasks();
    expect(onSendConflict).toHaveBeenCalledTimes(2);
    session.cancel(true);
  });

  it("sends abort sequence only to original connection on normal cancel and leaves zero timers", async () => {
    const frames: Uint8Array[] = [];
    const callbacks = makeCallbacks({
      onOpenReadStream: vi.fn(() => deferred<ZmodemReadStream>().promise),
    });
    const session = new ZmodemSession((b) => { frames.push(b); }, callbacks);
    session.queueSend([{ name: "x.bin", path: "/tmp/x.bin" }]);
    session.consume(zrinitHandshakeBytes());
    await Promise.resolve();

    const beforeCancel = frames.length;
    session.cancel(false);
    await Promise.resolve();
    expect(frames.length).toBeGreaterThan(beforeCancel);
    // Advance timers -> keepalive must not fire after explicit cancel either.
    const afterCancel = frames.length;
    await vi.advanceTimersByTimeAsync(15_000);
    expect(frames.length).toBe(afterCancel);
    expect(vi.getTimerCount()).toBe(0);
  });
});
