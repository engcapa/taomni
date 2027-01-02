import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { pagePort } from "../../src-tauri/plugins/tao-browser/renderer/channel";
import type { PagePort } from "../../src-tauri/plugins/tao-browser/renderer/PageSurface";
import { browserControlPreview } from "./browserControlPreview";
import { moduleKey, scenario, scenarioKey } from "./browserCompatPreview";
import { diagnostic, open } from "./browserPagePreview";

type State = {
  engine: string;
  hostInstance: string;
  revision: number;
  settings: { profile: { defaultId: string } };
  networkStatus: { diagnostics: { windows: unknown[] }; identities: Record<string, { reviewRequired: boolean }> };
};

function configure(config = {}) {
  localStorage.setItem(scenarioKey, JSON.stringify({ enabled: true, toolMs: 1, ...config }));
}

beforeEach(() => {
  vi.stubGlobal("__TAOMNI_BROWSER_FIXTURES__", true);
  configure();
  localStorage.setItem(moduleKey, JSON.stringify({ lifecycle: "enabled", values: [] }));
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    fillRect() {}, fillText() {}, getImageData() { return { data: new Uint8Array(64) }; },
  } as unknown as CanvasRenderingContext2D);
});

afterEach(() => {
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function request(path: string, ephemeral = false) {
  const state = browserControlPreview("browser/state", {}, []) as State;
  const identityId = ephemeral ? "private" : state.settings.profile.defaultId;
  const owner = { revision: state.revision, hostInstance: state.hostInstance, identityId, ephemeral };
  const input = "https://preview.test/" + path;
  const result = browserControlPreview("browser/resolve", { ...owner, input }, []) as {
    review?: { id: string }; routeRevision: number;
  };
  return { ...owner, address: input, routeRevision: result.routeRevision,
    tabId: "page", reviewId: result.review?.id };
}

it("cannot activate the preview from a native window or an ordinary build", () => {
  vi.stubGlobal("__TAOMNI_BROWSER_FIXTURES__", false);
  expect(scenario()).toBeUndefined();
  vi.stubGlobal("__TAOMNI_BROWSER_FIXTURES__", true);
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  expect(scenario()).toBeUndefined();
  expect(browserControlPreview("browser/state", {}, [])).toMatchObject({ engine: "blocked" });
});

it("sends a bound page through the real channel parser and invalidates the stream on activation loss", async () => {
  const lifetime = new AbortController();
  const signal = new AbortController().signal;
  const page = request("fail-tools");
  const port = pagePort(await open(page, signal, lifetime.signal, () => true));
  const events: Parameters<Parameters<PagePort["subscribe"]>[0]>[0][] = [];
  port.subscribe((value) => {
    events.push(value);
    if (value.kind === "paint") port.acknowledge(value.frame);
  });
  port.visible(true, 4, 4);
  await Promise.resolve();
  expect(events.at(-1)).toMatchObject({ kind: "paint", frame: 1 });
  expect(port.tool!("showDevTools", 1)).toBe(true);
  expect(port.tool!("showDevTools", 1)).toBe(false);
  await vi.waitFor(() => expect(events.at(-1)).toMatchObject({ kind: "tools", tools: { error: 5 } }));
  expect(port.tool!("inspectElement", 1, port.hit!(2, 1, 1))).toBe(true);
  await vi.waitFor(() => expect(events.at(-1)).toMatchObject({ kind: "tools", tools: { open: true } }));
  expect(port.tool!("viewSource", 1)).toBe(true);
  await vi.waitFor(() => expect(events).toContainEqual(expect.objectContaining({
    kind: "tools", tools: expect.objectContaining({ reader: { document: 1, code: 10 } }),
  })));
  expect(events.every((event) => event.owner.surfaceId === port.owner.surfaceId)).toBe(true);
  lifetime.abort();
  expect(events.at(-1)?.kind).toBe("crashed");
});

it("delivers each committed address without persisting private paths or exposing them in status", async () => {
  const signal = new AbortController().signal;
  const page = request("first?query=one#intro", true);
  const port = pagePort(await open(page, signal, signal, () => true));
  const addresses: string[] = [];
  const statuses: { origin: string; address?: string }[] = [];
  port.subscribe((event) => {
    if (event.kind === "paint") port.acknowledge(event.frame);
    if (event.kind === "address") addresses.push(event.address);
    if (event.kind === "status") statuses.push(event.status);
  });
  port.visible(true, 4, 4);
  await Promise.resolve();
  const next = "https://preview.test/second?query=two#section";
  await port.navigate(next, page.routeRevision, signal);
  port.command("back");
  port.command("forward");
  expect(addresses).toEqual([page.address, next, page.address, next]);
  expect(statuses.map(({ origin }) => origin)).toEqual(Array(8).fill("https://preview.test"));
  expect(statuses.every((status) => status.address === undefined)).toBe(true);
  expect(await port.close(false)).toBe(true);
  expect(JSON.parse(localStorage.getItem(moduleKey)!)).toEqual({ lifecycle: "enabled", values: [] });
});

it("requests one page menu per secondary click with the active document and surface coordinates", async () => {
  const signal = new AbortController().signal;
  const port = pagePort(await open(request("tools"), signal, signal, () => true));
  const menus: unknown[] = [];
  port.subscribe((event) => {
    if (event.kind === "paint") port.acknowledge(event.frame);
    if (event.kind === "context") menus.push(event.menu);
  });
  port.visible(true, 4, 4);
  await Promise.resolve();
  const right = { kind: "pointer", x: 2, y: 1, button: 2, action: "up" } as const;
  port.send({ ...right, button: 0 });
  port.send({ ...right, action: "down" });
  port.send({ ...right, x: 4 });
  expect(menus).toEqual([]);
  port.send(right);
  expect(menus).toEqual([{ token: 1, document: 1, flags: 0, x: 2, y: 1 }]);
  port.command("reload");
  port.send({ ...right, x: 1, y: 3 });
  expect(menus.at(-1)).toEqual({ token: 2, document: 2, flags: 0, x: 1, y: 3 });
  port.visible(false, 4, 4);
  port.send(right);
  expect(menus).toHaveLength(2);
  expect(await port.close(false)).toBe(true);
});

it("requires fresh private review and never serializes a diagnostic session or one-shot decision", async () => {
  const signal = new AbortController().signal;
  const first = request("no-store", true);
  const port = pagePort(await open(first, signal, signal, () => true));
  port.subscribe(() => {});
  expect(await port.close(false)).toBe(true);
  await expect(open(first, signal, signal, () => true)).rejects.toThrow("stale");
  expect(request("no-store", true).reviewId).not.toBe(first.reviewId);
  const next = request("normal");
  configure({ diagnostic: "cancel" });
  expect(await diagnostic(next, signal, signal, () => true)).toBe(false);
  configure();
  expect(await diagnostic(next, signal, signal, () => true)).toBe(true);
  const state = browserControlPreview("browser/state", {}, []) as State;
  expect(state.networkStatus.diagnostics.windows).toHaveLength(1);
  expect(JSON.parse(localStorage.getItem(moduleKey)!)).toEqual({ lifecycle: "enabled", values: [] });
});
