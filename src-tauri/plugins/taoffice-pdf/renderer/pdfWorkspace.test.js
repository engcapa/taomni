import { afterEach, expect, it, vi } from "vitest";
import { pdfWorkspace } from "./pdfWorkspace.js";

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

it("keeps the canvas hidden until the latest same-named PDF activation has replied", async () => {
  const requests = [];
  const port = { postMessage: (message) => requests.push(message), close: vi.fn() };
  vi.stubGlobal("MessageChannel", class {
    port1 = port;
    port2 = {};
  });
  vi.stubGlobal("fetch", vi.fn(async () => ({
    ok: true,
    arrayBuffer: async () => new ArrayBuffer(1),
  })));
  const source = () => ({
    name: "report.pdf",
    read: vi.fn(async () => ({ size: 1, arrayBuffer: async () => new ArrayBuffer(1) })),
  });
  const surface = document.body.appendChild(document.createElement("div"));
  const workspace = pdfWorkspace(surface);
  const firstSource = source();
  const onFirstStatus = vi.fn();
  const first = workspace.attach(firstSource, onFirstStatus);
  const wrapper = surface.firstElementChild;
  const frame = wrapper.querySelector("iframe");
  const nextRequest = async (type, doc) => {
    await vi.waitFor(() => expect(requests.length).toBeGreaterThan(0));
    const request = requests.shift();
    expect(request).toMatchObject(doc === undefined ? { type } : { type, doc });
    return request;
  };
  const reply = (request, doc) => port.onmessage({ data: { type: "reply", request: request.request, doc } });
  const hidden = () => expect(wrapper.style.opacity).toBe("0");
  const phase = (value) => expect(wrapper.dataset.phase).toBe(value);

  first.select(true);
  await vi.waitFor(() => expect(firstSource.read).toHaveBeenCalledOnce());
  window.dispatchEvent(new MessageEvent("message", {
    source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
  }));
  void port.onmessage({ data: { type: "connected" } });
  await reply(await nextRequest("start"));
  const firstOpen = await nextRequest("open");
  await reply(firstOpen, 11);
  await reply(await nextRequest("activate", 11));
  phase("ready");

  const second = workspace.attach(source(), vi.fn());
  second.select(true);
  const secondOpen = await nextRequest("open");
  expect(secondOpen.key).not.toBe(firstOpen.key);
  first.select(true);
  hidden();
  expect(requests).toHaveLength(0);
  await reply(secondOpen, 12);
  const firstActivation = await nextRequest("activate", 11);

  second.select(true);
  const secondActivation = await nextRequest("activate", 12);
  first.select(true);
  const finalActivation = await nextRequest("activate", 11);
  await reply(firstActivation);
  hidden();
  await reply(secondActivation);
  hidden();
  await reply(finalActivation);
  expect(wrapper.style.opacity).toBe("1");
  phase("ready");
  expect(onFirstStatus).toHaveBeenLastCalledWith({ phase: "ready", message: "" });
  expect(surface.querySelectorAll("iframe")).toHaveLength(1);

  const onLockedStatus = vi.fn();
  const locked = workspace.attach({ ...source(), name: "locked.pdf" }, onLockedStatus);
  locked.select(true);
  const lockedOpen = await nextRequest("open");
  await reply(lockedOpen, null);
  expect(onLockedStatus).toHaveBeenLastCalledWith({ phase: "locked", message: "" });
  hidden();

  first.select(true);
  await reply(await nextRequest("activate", 11));
  phase("ready");
  await expect(locked.unlock("wrong tab")).resolves.toBe(false);
  expect(requests).toHaveLength(0);

  locked.select(true);
  const wrong = locked.unlock("wrong password");
  const attempt = await nextRequest("unlock");
  expect(attempt).toMatchObject({ key: lockedOpen.key, password: "wrong password" });
  await reply(attempt, null);
  await expect(wrong).resolves.toBe(false);
  expect(onLockedStatus).toHaveBeenCalledWith({ passwordRejected: true });
  hidden();

  const opened = locked.unlock("correct password");
  await reply(await nextRequest("unlock"), 13);
  await reply(await nextRequest("activate", 13));
  await expect(opened).resolves.toBe(true);
  phase("ready");
  locked.close();
  await reply(await nextRequest("close", 13));
  second.close();
  await reply(await nextRequest("close", 12));
  first.close();
  expect(surface.querySelector("iframe")).toBeNull();
  expect(port.close).toHaveBeenCalledOnce();
});

it("rebuilds a failed shared runtime without closing either attachment and keeps the canvas after a language failure", async () => {
  const requests = [];
  const ports = [];
  vi.stubGlobal("MessageChannel", class {
    port1 = { postMessage: (message) => requests.push(message), close: vi.fn() };
    port2 = {};
    constructor() { ports.push(this.port1); }
  });
  vi.stubGlobal("fetch", vi.fn()
    .mockResolvedValueOnce({ ok: false })
    .mockResolvedValue({ ok: true, arrayBuffer: async () => new ArrayBuffer(1) }));
  const surface = document.body.appendChild(document.createElement("div"));
  const workspace = pdfWorkspace(surface);
  const source = {
    name: "report.pdf",
    read: async () => ({ size: 1, arrayBuffer: async () => new ArrayBuffer(1) }),
  };
  const notices = [vi.fn(), vi.fn()];
  const first = workspace.attach(source, notices[0]);
  const second = workspace.attach(source, notices[1]);
  const connect = () => {
    window.dispatchEvent(new MessageEvent("message", {
      source: surface.querySelector("iframe").contentWindow, origin: "null", data: "taoffice-craft-ready",
    }));
    return ports.at(-1).onmessage({ data: { type: "connected" } });
  };
  const reply = async (type, value = {}) => {
    await vi.waitFor(() => expect(requests[0]?.type).toBe(type));
    const request = requests.shift().request;
    await ports.at(-1).onmessage({ data: { type: "reply", request, ...value } });
  };
  try {
    second.select(true);
    const failedFrame = surface.querySelector("iframe");
    await connect();
    await vi.waitFor(() => {
      for (const notify of notices) expect(notify).toHaveBeenLastCalledWith({
        phase: "failed", message: "Could not read the signed PDF runtime.",
      });
    });
    expect(failedFrame.isConnected).toBe(false);
    expect(ports[0].close).toHaveBeenCalledOnce();
    second.retryOpen();
    second.retryOpen();
    void connect();
    await reply("start");
    await reply("open", { doc: 12 });
    await reply("activate");
    expect(surface.querySelectorAll("iframe")).toHaveLength(1);
    second.language("zh-CN");
    await reply("language", { message: "Dictionary unavailable" });
    expect(notices[1]).toHaveBeenLastCalledWith({ runtimeError: "Dictionary unavailable" });
    expect(surface.firstElementChild.dataset.phase).toBe("ready");
    expect(surface.firstElementChild.inert).toBe(false);

    first.select(true);
    first.retryOpen();
    await reply("open", { doc: 13 });
    await reply("activate");
    expect(surface.querySelectorAll("iframe")).toHaveLength(1);
    expect(ports).toHaveLength(2);
  } finally {
    first.close();
    second.close();
  }
});

it("acknowledges only the saved PDF revision and removes the guard after a later full undo", async () => {
  const requests = [];
  const port = { postMessage: (message) => requests.push(message), close: vi.fn() };
  vi.stubGlobal("MessageChannel", class { port1 = port; port2 = {}; });
  vi.stubGlobal("fetch", vi.fn(async () => ({ ok: true, arrayBuffer: async () => new ArrayBuffer(1) })));
  const release = vi.fn();
  const source = {
    name: "report.pdf",
    read: async () => ({ size: 1, arrayBuffer: async () => new ArrayBuffer(1) }),
    trackDraft: vi.fn(() => release),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("edited.pdf"),
  };
  const surface = document.body.appendChild(document.createElement("div"));
  const entry = pdfWorkspace(surface).attach(source, vi.fn());
  entry.select(true);
  const frame = surface.querySelector("iframe");
  const receive = (data) => port.onmessage({ data });
  const next = async (type) => {
    await vi.waitFor(() => expect(requests.length).toBeGreaterThan(0));
    const request = requests.shift();
    expect(request.type).toBe(type);
    return request;
  };
  const reply = (request, doc) => receive({ type: "reply", request: request.request, doc });
  try {
    window.dispatchEvent(new MessageEvent("message", {
      source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
    }));
    void receive({ type: "connected" });
    await reply(await next("start"));
    const open = await next("open");
    await reply(open, 11);
    await reply(await next("activate"));
    const state = (dirty, revision) => receive({ type: "states", docs: [{ key: open.key, dirty, revision }] });
    await state(true, 1);
    await receive({ type: "savedBytes", key: open.key, revision: 1, bytes: Uint8Array.of(1).buffer });
    await vi.waitFor(() => expect(surface.firstElementChild.dataset.phase).toBe("dirty"));
    expect(release).not.toHaveBeenCalled();
    expect(requests).toHaveLength(0);

    const saved = entry.retrySave();
    const ack = await next("saveAck");
    expect(ack).toMatchObject({ doc: 11, revision: 1 });
    expect(release).not.toHaveBeenCalled();
    await state(false, 2);
    await reply(ack, true);
    await expect(saved).resolves.toBe(true);
    expect(release).toHaveBeenCalledOnce();

    await state(true, 3);
    expect(source.trackDraft).toHaveBeenCalledTimes(2);
    let cancel;
    source.saveCopy.mockImplementationOnce(() => new Promise((resolve) => { cancel = () => resolve(null); }));
    await receive({ type: "savedBytes", key: open.key, revision: 3, bytes: Uint8Array.of(2).buffer });
    await vi.waitFor(() => expect(cancel).toBeTypeOf("function"));
    await state(false, 4);
    expect(release).toHaveBeenCalledOnce();
    cancel();
    await vi.waitFor(() => expect(surface.firstElementChild.dataset.phase).toBe("ready"));
    expect(release).toHaveBeenCalledTimes(2);
    expect(requests).toHaveLength(0);
  } finally {
    entry.close();
  }
});
