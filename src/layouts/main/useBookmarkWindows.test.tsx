import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useBookmarkWindows } from "./useBookmarkWindows";
import type { Tab } from "../../types";
const state = vi.hoisted(() => ({ tabs: [] as Tab[], runtime: {} as Record<string, { backendSessionId?: string }>, sessions: [] as { id: string; options_json: string }[] }));
vi.mock("../../stores/appStore", () => ({ useAppStore: (selector: (state: unknown) => unknown) => selector({ tabs: state.tabs, terminalRuntimeByTab: state.runtime }) }));
vi.mock("../../stores/sessionStore", () => ({ useSessionStore: { getState: () => ({ sessions: state.sessions }) } }));
afterEach(cleanup);
beforeEach(() => { state.tabs = []; state.runtime = {}; state.sessions = []; });
it("waits for backend ownership, detaches once, and keeps a reattached tab in the main window", () => {
  const tab = { id: "one", sessionId: "saved", type: "terminal", title: "One", closable: true } satisfies Tab;
  state.tabs = [tab];
  state.sessions = [{ id: "saved", options_json: '{"openNewWindow":true}' }];
  const actions = { openDetachedTerminal: vi.fn(), openDetachedSftp: vi.fn(), openDetachedRdp: vi.fn(), openDetachedVnc: vi.fn(), openDetachedDatabase: vi.fn() };
  const hook = renderHook(() => useBookmarkWindows(actions));
  expect(actions.openDetachedTerminal).not.toHaveBeenCalled();
  state.runtime = { one: { backendSessionId: "backend-one" } };
  hook.rerender();
  expect(actions.openDetachedTerminal).toHaveBeenCalledWith("one", tab, "One");
  state.tabs = []; hook.rerender();
  state.tabs = [tab]; hook.rerender();
  expect(actions.openDetachedTerminal).toHaveBeenCalledTimes(1);
  state.tabs = [{ ...tab, id: "two" }]; state.runtime = { two: { backendSessionId: "backend-two" } };
  hook.rerender(); expect(actions.openDetachedTerminal).toHaveBeenCalledTimes(2);
});

it("binds simultaneous opposite launches of the same session to their own tabs across jump authentication", async () => {
  const { queuedCreation, createdTabFields, afterJump } = await import("./sessionCreateIntent");
  const saved = { id: "s", options_json: '{"openNewWindow":true}' } as import("../../lib/ipc").SessionConfig;
  const a = queuedCreation(saved, { requestId: "one", placement: "detached" });
  const b = queuedCreation(saved, { requestId: "two", placement: "main" });
  const base = { sessionId: saved.id, type: "terminal" as const, title: "Test", closable: true };
  const here = { ...base, id: "here", ...createdTabFields(b, "here") };
  const away = { ...base, id: "away", ...createdTabFields(afterJump(a, { ...a }), "away") };
  expect(JSON.stringify(away)).not.toContain("detached");
  expect(createdTabFields(a, "late")).toEqual({});
  state.sessions = [saved];
  state.tabs = [here, away];
  const actions = { openDetachedTerminal: vi.fn(), openDetachedSftp: vi.fn(), openDetachedRdp: vi.fn(),
    openDetachedVnc: vi.fn(), openDetachedDatabase: vi.fn() };
  const hook = renderHook(() => useBookmarkWindows(actions));
  state.runtime = { here: { backendSessionId: "backend-here" } };
  hook.rerender();
  expect(actions.openDetachedTerminal).not.toHaveBeenCalled();
  state.sessions = [{ id: "s", options_json: "{}" }];
  state.runtime = { ...state.runtime, away: { backendSessionId: "backend-away" } };
  hook.rerender();
  expect(actions.openDetachedTerminal).toHaveBeenCalledExactlyOnceWith("away", away, "Test");
  state.tabs = [here];
  hook.rerender();
  state.tabs = [here, { ...base, id: "away" }];
  hook.rerender();
  expect(actions.openDetachedTerminal).toHaveBeenCalledOnce();
});

it("launches directly before any main panel mounts and suppresses a second detach on return", async () => {
  const { queuedCreation, createdTabFields } = await import("./sessionCreateIntent");
  const saved = { id: "saved", options_json: '{"openNewWindow":true}' } as import("../../lib/ipc").SessionConfig;
  state.sessions = [saved];
  const request = queuedCreation(saved, { requestId: "menu", placement: "direct" });
  const tab = { id: "direct", type: "terminal", sessionId: "saved", title: "My shell", closable: true } satisfies Tab;
  const direct = { ...tab, ...createdTabFields(request, tab.id) };
  const actions = { openDetachedTerminal: vi.fn(), openDetachedRdp: vi.fn(), openDetachedSftp: vi.fn(),
    openDetachedVnc: vi.fn(), openDetachedDatabase: vi.fn() };
  const hook = renderHook(() => useBookmarkWindows(actions));
  expect(hook.result.current(tab)).toBe(false);
  expect(hook.result.current(direct)).toBe(true);
  expect(actions.openDetachedTerminal).toHaveBeenCalledExactlyOnceWith(tab.id, direct, tab.title);
  state.tabs = [tab];
  state.runtime = { direct: { backendSessionId: "live" } };
  hook.rerender();
  expect(actions.openDetachedTerminal).toHaveBeenCalledOnce();
});

it("retries failed detach only once for the original live backend", async () => {
  const { queuedCreation, createdTabFields } = await import("./sessionCreateIntent");
  const saved = { id: "s" } as import("../../lib/ipc").SessionConfig;
  const request = queuedCreation(saved, { requestId: "req", placement: "detached" });
  const tab = { id: "one", sessionId: saved.id, type: "terminal" as const, title: "One",
    closable: true, ...createdTabFields(request, "one") };
  state.tabs = [tab];
  state.runtime = { one: { backendSessionId: "pty" } };
  const actions = { openDetachedTerminal: vi.fn(), openDetachedRdp: vi.fn(), openDetachedSftp: vi.fn(),
    openDetachedVnc: vi.fn(), openDetachedDatabase: vi.fn() };
  let retry: { id: string; backendSessionId: string } | undefined;
  const hook = renderHook(() => useBookmarkWindows(actions, retry));
  expect(actions.openDetachedTerminal).toHaveBeenCalledOnce();
  retry = { id: "one", backendSessionId: "pty" };
  hook.rerender();
  hook.rerender();
  expect(actions.openDetachedTerminal).toHaveBeenCalledTimes(2);
  retry = { ...retry };
  state.runtime = { one: { backendSessionId: "replacement" } };
  hook.rerender();
  expect(actions.openDetachedTerminal).toHaveBeenCalledTimes(2);
});
