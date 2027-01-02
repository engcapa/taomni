import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { Api, State } from "./control";
import type { PageStream } from "./channel";
import { reorder, togglePin } from "./TabStrip";
import BrowserView from "./BrowserView";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function setup(extra: Partial<Api> = {}) {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    clearRect: vi.fn(),
  } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 800, 500));
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  const profile = {
    defaultId: "home", startup: "ask" as const, rules: [],
    identities: ["home", "work"].map((id) => ({
      id, name: id, enabled: true, bookmarks: [],
      preferences: { search: "https://www.bing.com/search?q={query}", showCompleted: true, network: { mode: "direct" as const } },
    })),
  };
  const state: State = {
    revision: 1, hostInstance: "instance", engine: "ready", version: "sample",
    settings: { profile, custom: {} },
  };
  const channels: ReturnType<typeof channel>[] = [];
  const api: Api = {
    ...extra,
    invoke: vi.fn(async (method, params) => {
      if (method === "browser/state") return state;
      if (method !== "browser/resolve") throw Error("unexpected edit");
      const { ephemeral, identityId, input } = params as Record<string, string>;
      return { address: input, origin: new URL(input).origin, effective: "direct",
        identityId: ephemeral ? "private" : identityId };
    }) as Api["invoke"],
    openPage: vi.fn(async (request) => {
      const next = channel(request.identityId, channels.length);
      channels.push(next);
      return next.stream;
    }),
  };
  const view = render(<BrowserView active api={api} />);
  const go = async (address: string) => {
    const count = channels.length;
    const addressBar = await screen.findByTestId("bv2-address");
    fireEvent.change(addressBar, { target: { value: address } });
    fireEvent.keyDown(addressBar, { key: "Enter" });
    await waitFor(() => {
      expect(channels).toHaveLength(count + 1);
      expect(channels[count].attached()).toBe(true);
    });
    return channels[count];
  };
  return { channels, go, api, view };
}

function channel(identityId: string, surface: number) {
  let emit!: Parameters<PageStream["listen"]>[0];
  const writes: { action?: string; text?: string }[] = [];
  const stream: PageStream = {
    owner: { generation: "1", surfaceId: String(surface), windowInstance: "window",
      hostInstance: "instance", identityId, routeRevision: 1 },
    listen(listener) { emit = listener; return vi.fn(); },
    write(bytes) { writes.push(JSON.parse(new TextDecoder().decode(bytes))); },
    dispose: vi.fn(),
  };
  let seq = 0;
  function notify(kind: number, flags: number, value = "", document = 0, request = 0) {
    const text = new TextEncoder().encode(value);
    const packet = new Uint8Array(28 + text.length);
    packet.set([84, 66, 1, kind]);
    const view = new DataView(packet.buffer);
    view.setUint32(4, ++seq, true);
    if ([10, 13, 14].includes(kind)) view.setUint32(8, writes.filter((message) => "kind" in message && message.kind === "visibility").length, true);
    view.setUint32(12, flags, true);
    view.setUint32(16, document, true);
    view.setUint32(20, request, true);
    packet.set(text, 28);
    act(() => emit(packet));
  }
  return { stream, writes, notify, attached: () => typeof emit === "function" };
}

it("returns from internal settings on a rail request without replacing a live page or submitting a draft", async () => {
  let showPages: (() => void) | undefined;
  const { api, go, view } = setup({ onBrowserWorkbenchRequested: (callback) => {
    showPages = callback;
    return () => { showPages = undefined; };
  } });
  const page = await go("https://first.example.test/");
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  fireEvent.change(screen.getByTestId("bv2-address"), { target: { value: "keep this draft" } });
  const settings = () => {
    fireEvent.click(screen.getByTestId("bv2-more"));
    fireEvent.click(screen.getByTestId("bv2-open-settings"));
    fireEvent.click(screen.getByTestId("bv2-browser-about"));
  };
  settings();
  expect(screen.queryByTestId("bv2-workbench")).toBeNull();
  view.rerender(<BrowserView active={false} api={api} />);
  view.rerender(<BrowserView active api={api} />);
  expect(screen.getByTestId("bv2-browser-about")).toHaveAttribute("aria-selected", "true");
  view.rerender(<BrowserView active={false} api={api} />);
  expect(showPages).toBeDefined();
  act(() => showPages!());
  view.rerender(<BrowserView active api={api} />);
  expect(await screen.findByTestId("bv2-address")).toHaveValue("keep this draft");
  expect(screen.getAllByTestId("bv2-document-tab")).toHaveLength(2);
  settings();
  act(() => showPages!());
  expect(await screen.findByTestId("bv2-address")).toHaveValue("keep this draft");
  expect(api.openPage).toHaveBeenCalledOnce();
  expect(page.stream.dispose).not.toHaveBeenCalled();
  view.unmount();
  expect(showPages).toBeUndefined();
});

it("keeps pinned and ordinary tab orders separate and preserves drafts when closing a background tab", async () => {
  const tabs = [1, 2, 3].map((id) => ({ id, draft: String(id) }));
  const pinned = togglePin(tabs, 3);
  expect(pinned.map((item) => item.draft)).toEqual(["3", "1", "2"]);
  expect(reorder(pinned, 1, 3, false)).toBe(pinned);
  expect(reorder(pinned, 1, 2, true).map((item) => item.draft)).toEqual(["3", "2", "1"]);
  const { api } = setup();
  const field = await screen.findByTestId("bv2-address") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "first" } });
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  fireEvent.change(field, { target: { value: "second" } });
  fireEvent.keyDown(field, { key: "Tab", ctrlKey: true, isComposing: true });
  expect(field.value).toBe("second");
  fireEvent.keyDown(field, { key: "Tab", ctrlKey: true });
  expect(field.value).toBe("first");
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  fireEvent.change(field, { target: { value: "third" } });
  fireEvent.click(screen.getAllByLabelText("Close tab")[0]);
  expect(field.value).toBe("third");
  fireEvent.click(screen.getByTestId("bv2-close-tab"));
  expect(field.value).toBe("second");
  expect(api.invoke).toHaveBeenCalledTimes(1);
});

it("routes navigation and find to the existing surface without replacing the address draft", async () => {
  const { go, channels } = setup();
  const page = await go("https://example.test/page");
  page.notify(2, 3, "https://example.test");
  fireEvent.click(screen.getByTestId("bv2-reload"));
  expect(page.writes.at(-1)?.action).toBe("stop");
  page.notify(2, 6, "https://example.test");
  page.notify(5, 0);
  for (const kind of ["back", "forward", "reload"]) {
    fireEvent.click(screen.getByTestId("bv2-" + kind));
    expect(page.writes.at(-1)?.action).toBe(kind);
  }
  const field = screen.getByTestId("bv2-address") as HTMLInputElement;
  fireEvent.change(field, { target: { value: "new draft" } });
  page.notify(2, 2, "https://other.test");
  expect(field.value).toBe("new draft");
  expect(screen.getByText("https://other.test")).toBeTruthy();
  const input = screen.getByLabelText("Page input");
  fireEvent.keyDown(input, { key: "f", ctrlKey: true });
  const search = screen.getByLabelText("Find in page");
  expect(document.activeElement).toBe(search);
  fireEvent.change(search, { target: { value: "你好" } });
  fireEvent.keyDown(search, { key: "Enter", isComposing: true });
  expect(page.writes.at(-1)?.action).not.toBe("find");
  fireEvent.keyDown(search, { key: "Enter" });
  expect(page.writes.at(-1)).toMatchObject({ action: "find", text: "你好" });
  fireEvent.keyDown(search, { key: "Enter", shiftKey: true });
  expect(page.writes.at(-1)).toMatchObject({ action: "findPrevious", text: "你好" });
  fireEvent.keyDown(search, { key: "Escape" });
  fireEvent.keyDown(search, { key: "Escape" });
  expect(document.activeElement).toBe(input);
  expect(channels).toHaveLength(1);
});

it("shows only successful non-private origins for this identity and retains no URL paths", async () => {
  const { go } = setup();
  const page = await go("https://news.test/article?personal=1");
  page.notify(2, 0, "https://news.test/");
  page.notify(5, 0);
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  const failed = await go("https://failed.test/");
  failed.notify(2, 0, "https://failed.test");
  failed.notify(5, 1);
  fireEvent.click(screen.getByTestId("bv2-private"));
  const secret = await go("https://private.test/");
  secret.notify(2, 0, "https://private.test");
  secret.notify(5, 0);
  expect(screen.queryByTestId("bv2-recent")).toBeNull();
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  const recent = screen.getByTestId("bv2-recent");
  expect(recent.textContent).toContain("news.test");
  expect(recent.textContent).not.toMatch(/personal|article|failed.test|private.test/);
  const picker = screen.getByTestId("bv2-identity");
  fireEvent.keyDown(picker, { key: "End" });
  fireEvent.keyDown(picker, { key: "Enter" });
  expect(screen.getByTestId("bv2-recent").textContent).not.toContain("news.test");
});

it("routes one shortcut to the bound document and never moves late tool results to a new tab", async () => {
  const { go } = setup();
  const page = await go("https://news.test/article");
  const field = screen.getByTestId("bv2-address");
  const input = screen.getByLabelText("Page input");
  const chord = { key: "I", code: "KeyI", ctrlKey: true, shiftKey: true, keyCode: 73 };
  fireEvent.click(screen.getByTestId("bv2-more"));
  expect(screen.queryByTestId("bv2-devtools")).toBeNull();
  fireEvent.click(screen.getByText("Close"));
  page.notify(6, 1, "", 1, 1);
  fireEvent.keyDown(field, chord);
  fireEvent.keyDown(input, { ...chord, isComposing: true });
  fireEvent.compositionStart(input);
  fireEvent.keyDown(input, chord);
  fireEvent.compositionEnd(input, { data: "你好" });
  expect(page.writes.some((entry) => entry.action)).toBe(false);
  expect(fireEvent.keyDown(input, chord)).toBe(false);
  expect(fireEvent.keyDown(input, { ...chord, repeat: true })).toBe(false);
  expect(fireEvent.keyUp(input, { ...chord, ctrlKey: false })).toBe(false);
  expect(page.writes.filter((entry) => entry.action)).toEqual([
    expect.objectContaining({ kind: "pageTool", action: "showDevTools", request: 1, document: 1 }),
  ]);
  page.notify(7, 1, "", 1, 1);
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  page.notify(7, 2, "", 1, 1);
  fireEvent.click(screen.getByTestId("bv2-more"));
  expect(screen.queryByTestId("bv2-close-devtools")).toBeNull();
  fireEvent.click(screen.getByText("Close"));
  fireEvent.keyDown(field, { key: "Tab", ctrlKey: true });
  fireEvent.keyDown(input, { key: "F12", code: "F12" });
  expect(page.writes.at(-1)).toMatchObject({ action: "toggleDevTools", document: 1, request: 2 });
  page.notify(7, 4, "", 1, 2);
  fireEvent.keyDown(input, { key: "F10", code: "F10", shiftKey: true });
  expect(screen.getByTestId("bv2-devtools")).toBeTruthy();
  expect(screen.queryByTestId("bv2-inspect-element")).toBeNull();
  fireEvent.click(screen.getByTestId("bv2-devtools"));
  page.notify(7, 5, "", 1, 3);
  expect(screen.getByTestId("bv2-tool-error").textContent).toMatch(/from More/);
  expect(page.stream.dispose).not.toHaveBeenCalled();
});

it("opens one bound source tab, explicitly switches views and preserves the unsubmitted parent draft", async () => {
  const { go, api } = setup();
  const page = await go("https://docs.test/post?one-time");
  page.notify(2, 0, "https://docs.test");
  page.notify(5, 0);
  page.notify(6, 3, "", 1, 1);
  fireEvent.change(screen.getByTestId("bv2-address"), { target: { value: "never submitted" } });
  fireEvent.keyDown(screen.getByLabelText("Page input"), { key: "u", ctrlKey: true });
  const source = screen.getByTestId("bv2-source-tab");
  expect(source.textContent).toContain("docs.test");
  expect(source.textContent).not.toMatch(/one-time|never submitted/);
  expect(page.writes).toContainEqual(expect.objectContaining({ action: "viewSource", request: 1, document: 1 }));
  expect(screen.queryByTestId("bv2-address")).toBeNull();
  page.notify(7, 9, "", 1, 1);
  page.notify(7, 12, "", 1, 1);
  expect(source.textContent).toContain("not retained");
  expect(page.writes.some((x) => x.action === "snapshot")).toBe(false);
  fireEvent.click(screen.getByTestId("bv2-snapshot"));
  expect(page.writes.at(-1)).toMatchObject({ kind: "sourceControl", action: "snapshot", request: 2, document: 1 });
  page.notify(7, 11, "", 1, 2);
  expect(source.textContent).toContain("Scripts may have changed it");
  fireEvent.click(screen.getByTestId("bv2-source-copy"));
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(page.writes.some((x) => x.action === "copy")).toBe(false);
  fireEvent.click(screen.getByTestId("bv2-source-copy"));
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(page.writes.filter((x) => x.action === "copy")).toHaveLength(1);
  fireEvent.click(screen.getByTestId("bv2-source-wrap"));
  expect(page.writes.at(-1)).toMatchObject({ action: "wrap", request: 3 });
  page.notify(7, 11, "", 1, 3);
  const input = screen.getByLabelText("Read-only page source");
  fireEvent.keyDown(input, { ctrlKey: true, key: "f" });
  const search = screen.getByLabelText("Find in page");
  fireEvent.change(search, { target: { value: "你好" } });
  fireEvent.keyDown(search, { key: "Enter", shiftKey: true });
  expect(page.writes.at(-1)).toMatchObject({ action: "findPrevious", text: "你好" });
  fireEvent.keyDown(input, { key: "Tab", ctrlKey: true });
  expect((screen.getByTestId("bv2-address") as HTMLInputElement).value).toBe("never submitted");
  fireEvent.click(screen.getByTestId("bv2-more"));
  fireEvent.click(screen.getByTestId("bv2-view-source"));
  expect(screen.getByTestId("bv2-source-tab").textContent).toContain("Scripts may have changed it");
  expect(page.writes.filter((x) => x.action === "viewSource")).toHaveLength(1);
  fireEvent.keyDown(screen.getByLabelText("Read-only page source"), { key: "w", ctrlKey: true });
  expect(page.writes).toContainEqual(expect.objectContaining({ kind: "sourceControl", action: "close" }));
  expect(page.stream.dispose).not.toHaveBeenCalled();
  expect((screen.getByTestId("bv2-address") as HTMLInputElement).value).toBe("never submitted");
  expect(api.openPage).toHaveBeenCalledOnce();
});

it("retires a pending source read on a same-origin document change and honors late cancellation", async () => {
  const { go } = setup();
  const page = await go("https://docs.test/form");
  page.notify(2, 0, "https://docs.test");
  page.notify(6, 3, "", 1, 1);
  fireEvent.keyDown(screen.getByLabelText("Page input"), { key: "u", ctrlKey: true });
  page.notify(7, 9, "", 1, 1);
  page.notify(6, 3, "", 1, 0);
  page.notify(7, 6, "", 1, 1);
  page.notify(7, 19, "", 1, 0);
  page.notify(6, 3, "", 1, 2);
  expect(screen.getByTestId("bv2-source-tab").textContent).toContain("document changed");
  expect((screen.getByTestId("bv2-snapshot") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByTestId("bv2-source-close"));
  fireEvent.keyDown(screen.getByLabelText("Page input"), { key: "u", ctrlKey: true });
  fireEvent.click(screen.getByTestId("bv2-source-close"));
  page.notify(7, 6, "", 2, 2);
  page.notify(7, 19, "", 2, 0);
  expect(screen.queryByTestId("bv2-source-tab")).toBeNull();
  expect(page.stream.dispose).not.toHaveBeenCalled();
});

it("discards the entire reader, owner and pending draft on lock and never replays navigation on reopen", async () => {
  let revoke!: () => void;
  const { go, api, channels } = setup({ onBrowserRevocation: (fn) => { revoke = fn; return vi.fn(); } });
  const page = await go("https://test.example/private");
  page.notify(6, 3, "", 1, 1);
  fireEvent.click(screen.getByTestId("bv2-more"));
  fireEvent.click(await screen.findByTestId("bv2-view-source"));
  expect(await screen.findByTestId("bv2-source-tab")).toBeTruthy();
  act(revoke);
  expect(screen.getByTestId("bv2-locked")).toBeTruthy();
  expect(screen.queryByTestId("bv2-source-tab")).toBeNull();
  expect(screen.queryByTestId("bv2-control")).toBeNull();
  await waitFor(() => expect(page.stream.dispose).toHaveBeenCalled());
  fireEvent.click(screen.getByTestId("bv2-reopen"));
  expect((await screen.findByTestId("bv2-address") as HTMLInputElement).value).toBe("");
  expect(screen.queryByTestId("bv2-surface")).toBeNull();
  expect(channels).toHaveLength(1);
  expect(api.openPage).toHaveBeenCalledTimes(1);
});

it("drops a lost parent's source and pending copy without relaying a late receipt to the adjacent page", async () => {
  const { go } = setup();
  const first = await go("https://same.example/");
  first.notify(6, 3, "", 1, 1);
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  const second = await go("https://same.example/");
  second.notify(6, 3, "", 1, 1);
  fireEvent.click(screen.getByTestId("bv2-more"));
  fireEvent.click(await screen.findByTestId("bv2-view-source"));
  second.notify(7, 10, "", 1, 1);
  fireEvent.click(screen.getByTestId("bv2-source-copy"));
  expect(screen.getByTestId("confirm-dialog-cancel")).toBeTruthy();
  second.notify(3, 0);
  expect(screen.queryByTestId("confirm-dialog-cancel")).toBeNull();
  expect(screen.queryByTestId("bv2-source-tab")).toBeNull();
  expect(screen.getByTestId("bv2-reconnect")).toBeTruthy();
  second.notify(7, 11, "", 1, 1);
  fireEvent.click(screen.getByTestId("bv2-close-tab"));
  expect(screen.getByTestId("bv2-surface").dataset.devtools).toBe("closed");
  expect(first.stream.dispose).not.toHaveBeenCalled();
  expect(first.writes.some((w) => w.action === "copy")).toBe(false);
});

it("moves pinned drafts only after adoption and merges the edited batch without a resolution", async () => {
  let request!: Parameters<NonNullable<Api["openDrafts"]>>;
  let finish!: () => void;
  const { api } = setup({ openDrafts: (...args) => {
    request = args;
    return new Promise<void>((done) => { finish = done; });
  } });
  const address = await screen.findByTestId("bv2-address");
  const click = (id: string) => fireEvent.click(screen.getByTestId("bv2-" + id));
  const edit = (value: string) => fireEvent.change(address, { target: { value } });
  edit("https://one.example.invalid/draft");
  click("new-tab");
  edit("https://two.example.invalid/old");
  click("more"); click("pin");
  const ids = () => screen.getAllByTestId("bv2-document-tab").map((el) => el.dataset.tabId);
  const original = ids();
  click("more"); click("move-group");
  const [batch, adopt, restore] = request;
  expect(batch.tabs.map((d) => d.id)).toEqual(original);
  expect(batch.tabs.map((d) => d.pinned)).toEqual([true, false]);
  expect(batch.selected).toBe(original[0]);
  expect(ids()).toEqual(original);
  act(() => expect(adopt()).toBe(true));
  expect(ids()).toHaveLength(1);
  expect(address).toHaveValue("");
  edit("keep the new draft");
  act(() => expect(restore({ ...batch, identity: "work" })).toBe(false));
  await act(async () => {
    expect(restore({ ...batch, tabs: [{ ...batch.tabs[0], draft: "edited in child" }, batch.tabs[1]] })).toBe(true);
    finish();
  });
  expect(ids().slice(0, 2)).toEqual(original);
  expect(ids()).toHaveLength(3);
  expect(address).toHaveFocus();
  expect(address).toHaveValue("edited in child");
  fireEvent.click(screen.getAllByTestId("bv2-document-tab")[2].querySelector("button")!);
  expect(address).toHaveValue("keep the new draft");
  expect(screen.getByTestId("bv2-workbench")).toHaveAttribute("data-resolutions", "0");
  expect(api.invoke).toHaveBeenCalledTimes(1);
  expect(api.openPage).not.toHaveBeenCalled();
});

it("rejects stale acceptance, private tabs, live pages and an IME composition", async () => {
  let request!: Parameters<NonNullable<Api["openDrafts"]>>;
  const { go } = setup({ openDrafts: (...args) => {
    request = args;
    return new Promise<void>((_, fail) => args[3].addEventListener("abort", () => fail(Error("cancelled"))));
  } });
  const address = await screen.findByTestId("bv2-address");
  const click = (id: string) => fireEvent.click(screen.getByTestId("bv2-" + id));
  const unavailable = () => {
    click("more");
    expect(screen.getByTestId("bv2-move-group")).toBeDisabled();
    expect(screen.getByTestId("bv2-move-draft")).toBeDisabled();
    click("more");
  };
  fireEvent.compositionStart(address);
  unavailable();
  fireEvent.compositionEnd(address);
  click("more"); click("move-draft");
  fireEvent.change(address, { target: { value: "edited while opening" } });
  expect(request[1]()).toBe(false);
  click("cancel-move");
  expect(request[3].aborted).toBe(true);
  expect(request[1]()).toBe(false);
  expect(address).toHaveValue("edited while opening");
  click("private");
  unavailable();
  click("close-tab");
  await go("https://live.example.org/");
  unavailable();
});

it("opens a claimed Markdown link in the routed identity exactly once without requiring Enter", async () => {
  let deliver!: Parameters<NonNullable<Api["receiveBrowserLinks"]>>[0];
  const { channels, api } = setup({ receiveBrowserLinks: (receive) => {
    deliver = receive;
    return () => {};
  } });
  await screen.findByTestId("bv2-address");
  const address = "https://example.org/document?q=1#linked";
  act(() => deliver({ address, identityId: "work", revision: 1 }));
  await waitFor(() => expect(channels).toHaveLength(1));
  expect(api.openPage).toHaveBeenCalledWith(expect.objectContaining({ address, identityId: "work", ephemeral: false }),
    expect.any(AbortSignal));
  act(() => deliver({ address, identityId: "home", revision: 0 }));
  expect(channels).toHaveLength(1);
});

it("opens a foreground or background link only from the active verified document", async () => {
  const { channels, go, api } = setup();
  const first = await go("https://example.org/");
  await waitFor(() => expect(first.writes).toContainEqual(expect.objectContaining({ kind: "visibility", visible: true })));
  first.notify(6, 3, "", 0x10201, 1);
  first.notify(10, 1, "https://example.org/background", 1);
  await waitFor(() => expect(channels).toHaveLength(2));
  expect(screen.getByTestId("bv2-address")).toHaveValue("https://example.org/");
  first.notify(10, 0, "https://example.org/foreground", 1);
  await waitFor(() => expect(channels).toHaveLength(3));
  expect(screen.getByTestId("bv2-address")).toHaveValue("https://example.org/foreground");
  expect(api.openPage).toHaveBeenLastCalledWith(expect.objectContaining({
    address: "https://example.org/foreground", identityId: "home", ephemeral: false,
  }), expect.any(AbortSignal));
  first.notify(10, 0, "https://example.org/hidden", 1);
  expect(api.openPage).toHaveBeenCalledTimes(3);
});

it("tracks redirected and same-document URLs without keeping paths in recent origins", async () => {
  const { go } = setup();
  const page = await go("https://one.test/before");
  const field = screen.getByTestId("bv2-address");
  page.notify(2, 1, "https://two.test/");
  page.notify(6, 3, "", 0x10201, 1);
  page.notify(14, 0, "https://two.test/redirect?a=3#x", 1);
  page.notify(2, 2, "https://two.test/");
  page.notify(5, 0);
  expect(field).toHaveValue("https://two.test/redirect?a=3#x");
  fireEvent.change(field, { target: { value: "unfinished" } });
  page.notify(14, 0, "https://two.test/push?x=3#position", 1);
  expect(field).toHaveValue("unfinished");
  expect(screen.getByTestId("bv2-star")).toBeEnabled();
  fireEvent.keyDown(field, { key: "Escape" });
  expect(field).toHaveValue("https://two.test/push?x=3#position");
  fireEvent.click(screen.getByTestId("bv2-new-tab"));
  const history = screen.getByTestId("bv2-recent").textContent;
  expect(history).toContain("two.test");
  expect(history).not.toMatch(/redirect|push|position/);
});

it("keeps a new identity selection focused while the old tab finishes closing", async () => {
  const { go } = setup();
  const page = await go("https://one.test/page");
  page.notify(6, 3, "", 0x10201, 1);
  const close = screen.getByTestId("bv2-close-tab");
  close.focus();
  fireEvent.click(close);
  const picker = screen.getByTestId("bv2-identity");
  picker.focus();
  fireEvent.keyDown(picker, { key: "End" });
  expect(picker).toHaveAttribute("aria-expanded", "true");
  page.notify(3, 0);
  await waitFor(() => expect(screen.queryByTestId("bv2-surface")).toBeNull());
  expect(picker).toHaveFocus();
  expect(picker).toHaveAttribute("aria-expanded", "true");
  fireEvent.keyDown(picker, { key: "Enter" });
  await waitFor(() => expect(screen.getByTestId("bv2-identity")).toHaveTextContent("work"));
});

it("keeps an owned page open across beforeunload cancellation and accepts a later close", async () => {
  const { go } = setup();
  const page = await go("https://one.test/page");
  page.notify(6, 3, "", 0x10201, 1);
  const prompt = JSON.stringify({ origin: "https://one.test", message: "", initial: "" });
  fireEvent.click(screen.getByTestId("bv2-close-tab"));
  page.notify(13, 4, prompt, 1, 1);
  const cancel = screen.getByTestId("bv2-web-dialog-cancel");
  await waitFor(() => expect(cancel).toHaveFocus());
  fireEvent.click(cancel);
  expect(page.writes.at(-1)).toMatchObject({ kind: "dialogDecision", request: 1, accept: false });
  page.notify(13, 0, "", 1, 1);
  page.notify(4, 0);
  await act(async () => {});
  expect(screen.getByTestId("bv2-surface")).toBeTruthy();
  fireEvent.click(screen.getByTestId("bv2-close-tab"));
  page.notify(13, 4, prompt, 1, 2);
  fireEvent.click(screen.getByTestId("bv2-web-dialog-confirm"));
  expect(page.writes.at(-1)).toMatchObject({ kind: "dialogDecision", request: 2, accept: true });
  page.notify(13, 0, "", 1, 2);
  page.notify(3, 0);
  await waitFor(() => expect(screen.queryByTestId("bv2-surface")).toBeNull());
  expect(page.stream.dispose).toHaveBeenCalledOnce();
});

it("keeps web login separate from page input, and never submits IME or canceled credentials", async () => {
  const { go } = setup();
  const page = await go("http://one.test/login");
  page.notify(6, 3, "", 0x10101, 0);
  page.notify(13, 6, JSON.stringify({ origin: "http://one.test", message: "Members", initial: "" }), 0, 1);
  expect(screen.getByTestId("bv2-web-dialog-origin")).toHaveTextContent("http://one.test");
  expect(screen.getByTestId("bv2-web-dialog-insecure")).toBeTruthy();
  const username = screen.getByTestId("bv2-web-dialog-username");
  const password = screen.getByTestId("bv2-web-dialog-password");
  expect(password).toHaveAttribute("type", "password");
  fireEvent.change(username, { target: { value: "reader" } });
  fireEvent.change(password, { target: { value: "discard-me" } });
  const before = page.writes.length;
  fireEvent.keyDown(password, { key: "Enter", isComposing: true });
  expect(page.writes).toHaveLength(before);
  fireEvent.click(screen.getByTestId("bv2-web-dialog-cancel"));
  expect(page.writes.at(-1)).toMatchObject({ kind: "dialogDecision", accept: false, username: "", password: "" });
  expect(JSON.stringify(page.writes)).not.toContain("discard-me");
  expect(password).toHaveValue("");
  page.notify(13, 0, "", 0, 1);
  expect(screen.queryByTestId("bv2-web-dialog")).toBeNull();
});
