import { afterEach, expect, it, vi } from "vitest";
import { browserDiagnostics, browserPages } from "./browserPage";
import { invoke } from "@tauri-apps/api/core";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

class Pipe {
  static last: Pipe;
  bufferedAmount = 0;
  onmessage?: (event: { data: unknown }) => void;
  onclose?: () => void;
  send = vi.fn();
  close = vi.fn();
  constructor(readonly url: string) { Pipe.last = this; }
  emit(data: unknown) { this.onmessage?.({ data }); }
}

const ticket = {
  token: crypto.randomUUID(), serverProof: crypto.randomUUID(), port: 42315,
  owner: { hostInstance: crypto.randomUUID(), surfaceId: crypto.randomUUID(), generation: crypto.randomUUID(),
    windowInstance: crypto.randomUUID(), identityId: "private", routeRevision: 12 },
};
const request = { address: "https://example.org/", tabId: "work/1", ephemeral: true, revision: 12,
  hostInstance: ticket.owner.hostInstance, identityId: "private" };

afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); vi.resetAllMocks(); });

async function start() {
  vi.stubGlobal("WebSocket", Pipe);
  vi.mocked(invoke).mockResolvedValue(ticket);
  const life = new AbortController();
  const opening = new AbortController();
  const previous = Pipe.last;
  const result = browserPages(life.signal, () => true)(request, opening.signal);
  await vi.waitFor(() => expect(Pipe.last).not.toBe(previous));
  expect(invoke).toHaveBeenCalledWith("core_browser_page", { request });
  return { result, life, opening, socket: Pipe.last };
}

it("authenticates before writing, buffers the first frame and follows module lifetime", async () => {
  const { socket, result, opening, life } = await start();
  expect(socket.url).toBe("ws://127.0.0.1:42315/page");
  expect(socket.send).not.toHaveBeenCalled();
  socket.emit(ticket.serverProof);
  expect(socket.send).toHaveBeenCalledWith(ticket.token);
  socket.emit("ready");
  socket.emit(new ArrayBuffer(32));
  const stream = await result;
  opening.abort();
  const receive = vi.fn();
  const loss = vi.fn();
  stream.listen(receive, loss);
  expect(receive).toHaveBeenCalledWith(new Uint8Array(32));
  stream.write(Uint8Array.of(1));
  expect(socket.send).toHaveBeenLastCalledWith(Uint8Array.of(1));
  life.abort();
  expect(loss).toHaveBeenCalledTimes(1);
  expect(socket.close).toHaveBeenCalledTimes(1);
  expect(() => stream.write(Uint8Array.of(1))).toThrow();
});

it("sends no token to a substituted peer", async () => {
  const { socket, result } = await start();
  socket.emit("ready");
  await expect(result).rejects.toThrow();
  expect(socket.send).not.toHaveBeenCalled();
  expect(socket.close).toHaveBeenCalledOnce();
});

it("limits Linux preedit to a focused live input and releases it with the authenticated stream", async () => {
  vi.stubGlobal("navigator", { platform: "Linux x86_64", userAgent: "WebKitGTK" });
  const { socket, result, life } = await start();
  socket.emit(ticket.serverProof);
  socket.emit("ready");
  const stream = await result;
  expect(stream.preedit).toBeTypeOf("function");
  const frame = document.createElement("div");
  frame.className = "tb-frame";
  const field = document.createElement("textarea");
  const unrelated = document.createElement("textarea");
  field.dataset.testid = "bv2-page-input";
  frame.append(field, unrelated);
  document.body.append(frame);
  try {
    vi.mocked(invoke).mockClear();
    stream.preedit!(field);
    unrelated.focus();
    stream.preedit!(unrelated);
    field.readOnly = true;
    field.focus();
    stream.preedit!(field);
    expect(invoke).not.toHaveBeenCalled();
    field.readOnly = false;
    field.value = "never send this through IPC";
    stream.preedit!(field);
    stream.preedit!(field);
    const sync = ["core_browser_page", { request: { intent: "syncPreedit", windowInstance: ticket.owner.windowInstance } }];
    expect(vi.mocked(invoke).mock.calls).toEqual([sync]);
    expect(field.dataset.bv2Preedit).toBe("active");
    stream.preedit!(null);
    expect(field.dataset.bv2Preedit).toBeUndefined();
    stream.preedit!(field);
    life.abort();
    expect(field.dataset.bv2Preedit).toBeUndefined();
    stream.preedit!(field);
    expect(vi.mocked(invoke).mock.calls).toEqual([sync, sync, sync, sync]);
    expect(field.dataset.bv2Preedit).toBeUndefined();
  } finally {
    life.abort();
    frame.remove();
  }
});

it("gives an authenticated cold engine its own bounded launch deadline", async () => {
  vi.useFakeTimers();
  const { socket, result } = await start();
  const attempt = result.catch(error => error);
  await vi.advanceTimersByTimeAsync(9000);
  socket.emit(ticket.serverProof);
  await vi.advanceTimersByTimeAsync(12000);
  expect(socket.close).not.toHaveBeenCalled();
  socket.emit("ready");
  const stream = await attempt;
  expect(stream.owner).toEqual(ticket.owner);
  await vi.advanceTimersByTimeAsync(30000);
  expect(socket.close).not.toHaveBeenCalled();
  stream.dispose();
  expect(socket.close).toHaveBeenCalledOnce();
});

it("expires the original challenge and a stalled authenticated launch independently", async () => {
  vi.useFakeTimers();
  const first = await start();
  const missing = first.result.catch(error => error);
  await vi.advanceTimersByTimeAsync(10001);
  expect((await missing).name).toBe("BrowserPairingError");
  expect(first.socket.send).not.toHaveBeenCalled();
  const second = await start();
  const stalled = second.result.catch(error => error);
  second.socket.emit(ticket.serverProof);
  await vi.advanceTimersByTimeAsync(30001);
  expect((await stalled).name).toBe("BrowserStartupError");
  expect(second.socket.close).toHaveBeenCalledOnce();
  second.socket.emit("ready");
  expect(second.socket.send).toHaveBeenCalledTimes(1);
});

it("cancels during admission and ignores late tickets", async () => {
  vi.stubGlobal("WebSocket", vi.fn());
  let admit!: (value: typeof ticket) => void;
  vi.mocked(invoke).mockReturnValueOnce(new Promise(resolve => { admit = resolve; }));
  const pending = new AbortController();
  const result = browserPages(new AbortController().signal, () => true)(request, pending.signal);
  pending.abort();
  await expect(result).rejects.toMatchObject({ name: "AbortError" });
  admit(ticket);
  await Promise.resolve();
  expect(WebSocket).not.toHaveBeenCalled();
});

it("closes pending connections on cancellation", async () => {
  const { socket, result, opening } = await start();
  opening.abort();
  await expect(result).rejects.toMatchObject({ name: "AbortError" });
  socket.emit(ticket.serverProof);
  expect(socket.send).not.toHaveBeenCalled();
});

it("rejects a cross-identity or mismatched route response before opening a socket", async () => {
  vi.stubGlobal("WebSocket", vi.fn());
  for (const item of [{ identityId: "other" }, { routeRevision: 13 }, { surfaceId: "" }]) {
    vi.mocked(invoke).mockResolvedValue({ ...ticket, owner: { ...ticket.owner, ...item } });
    const signal = new AbortController().signal;
    await expect(browserPages(signal, () => true)(request, signal)).rejects.toThrow();
  }
  expect(WebSocket).not.toHaveBeenCalled();
});

it("revokes only the pending native prompt when a page loses its activation", async () => {
  vi.stubGlobal("WebSocket", vi.fn());
  vi.mocked(invoke).mockReturnValueOnce(new Promise(() => {})).mockResolvedValue(undefined);
  const pending = new AbortController();
  const page = { ...request, routeRevision: 1, reviewId: crypto.randomUUID() };
  const result = browserPages(new AbortController().signal, () => true, () => "zh-CN")(page, pending.signal);
  const { requestId } = (vi.mocked(invoke).mock.calls[0][1] as { request: { requestId: string } }).request;
  expect(requestId).toMatch(/^[a-f0-9-]{36}$/);
  expect(invoke).toHaveBeenCalledWith("core_browser_page", { request: { ...page, requestId, language: "zh" } });
  pending.abort();
  await expect(result).rejects.toMatchObject({ name: "AbortError" });
  expect(invoke).toHaveBeenLastCalledWith("core_browser_page", { request: { requestId, intent: "cancel" } });
  expect(WebSocket).not.toHaveBeenCalled();
});

it("never passes a suggested destination or an approval to the diagnostic dialog", async () => {
  vi.stubGlobal("WebSocket", vi.fn());
  const lifetime = new AbortController();
  const review = browserDiagnostics(lifetime.signal, () => true, () => "en");
  const attempt = { ...request, routeRevision: 3, approved: true };
  for (const status of ["cancelled", "diagnostic"]) {
    vi.mocked(invoke).mockResolvedValue({ status });
    expect(await review(attempt, lifetime.signal)).toBe(status === "diagnostic");
    expect(invoke).toHaveBeenLastCalledWith("core_browser_page", { request: {
      intent: "diagnostic", hostInstance: request.hostInstance, identityId: request.identityId,
      language: "en", revision: 12, routeRevision: 3, requestId: expect.any(String),
    } });
    const result = browserPages(lifetime.signal, () => true)(attempt, lifetime.signal);
    await expect(result).rejects.toMatchObject({ name: "AbortError" });
  }
  expect(WebSocket).not.toHaveBeenCalled();
});

it("binds a Windows foreground request to the admitted surface and the focused live WebView", async () => {
  vi.stubGlobal("navigator", { platform: "Win32" });
  const { socket, result, life } = await start();
  socket.emit(ticket.serverProof);
  socket.emit("ready");
  const stream = await result;
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  try {
    vi.mocked(invoke).mockClear();
    stream.focusDevTools!(1, 2);
    expect(invoke).not.toHaveBeenCalled();
    focus.mockReturnValue(true);
    stream.focusDevTools!(1, 2);
    expect(invoke).toHaveBeenCalledExactlyOnceWith("core_browser_page", { request: {
      intent: "focusDevTools", surfaceId: ticket.owner.surfaceId, document: 1, request: 2,
    } });
    life.abort();
    stream.focusDevTools!(1, 3);
    expect(invoke).toHaveBeenCalledOnce();
  } finally {
    focus.mockRestore();
  }
});
