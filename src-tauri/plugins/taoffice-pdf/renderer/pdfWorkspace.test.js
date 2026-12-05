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
  const wrapper = surface.firstElementChild;
  const frame = wrapper.querySelector("iframe");
  const firstSource = source();
  const onFirstStatus = vi.fn();
  const first = workspace.attach(firstSource, onFirstStatus);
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

  second.close();
  await reply(await nextRequest("close", 12));
  first.close();
  expect(surface.querySelector("iframe")).toBeNull();
  expect(port.close).toHaveBeenCalledOnce();
});
