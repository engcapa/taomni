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

function setup() {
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
  render(<BrowserView active api={api} />);
  const go = async (address: string) => {
    const count = channels.length;
    const addressBar = await screen.findByTestId("bv2-address");
    fireEvent.change(addressBar, { target: { value: address } });
    fireEvent.keyDown(addressBar, { key: "Enter" });
    // openPage returns before the new tab mounts its stream listener.
    await waitFor(() => {
      expect(channels).toHaveLength(count + 1);
      expect(channels[count].listening()).toBe(true);
    });
    return channels[count];
  };
  return { channels, go, api };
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
  function notify(kind: number, flags: number, value = "") {
    const text = new TextEncoder().encode(value);
    const packet = new Uint8Array(28 + text.length);
    packet.set([84, 66, 1, kind]);
    const view = new DataView(packet.buffer);
    view.setUint32(4, ++seq, true);
    view.setUint32(12, flags, true);
    packet.set(text, 28);
    act(() => emit(packet));
  }
  return { stream, writes, notify, listening: () => typeof emit === "function" };
}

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
