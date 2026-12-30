import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LocalHtmlOwner, ViewerSnapshot } from "./localHtmlOwner";
import { trackHtmlReturns } from "./localHtmlReturn";

type Selection = { activeSideTab: string; activeTabId: string };
type Observe = (app: Selection, previous: Selection) => void;

const harness = vi.hoisted(() => ({
  subscribe: vi.fn<(listener: Observe) => () => void>(),
  stopTracking: vi.fn(),
  cancel: vi.fn(),
  label: "main",
  listen: vi.fn(),
  load: vi.fn(),
  locked: false,
  requiresUnlock: false,
  transitionPending: false,
  exitHeld: false,
  reviewing: false,
  tab: "explorer",
  switchTo: vi.fn(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ label: harness.label, listen: harness.listen }),
}));
vi.mock("../../stores/appStore", () => ({
  useAppStore: {
    getState: () => ({ activeSideTab: harness.tab, setActiveSideTab: harness.switchTo }),
    subscribe: harness.subscribe,
  },
}));
vi.mock("../../stores/vaultStore", () => ({
  useVaultStore: {
    getState: () => ({
      state: harness.locked ? "locked" : "unlocked",
      requiresUnlock: harness.requiresUnlock,
      transitionPending: harness.transitionPending,
    }),
  },
}));
vi.mock("./localHtmlClosePrompt", () => ({
  useHtmlClosePromptStore: { getState: () => ({ active: harness.reviewing }) },
}));
vi.mock("./localHtmlExit", () => ({
  useOfflineExit: { getState: () => ({ held: harness.exitHeld }) },
}));
vi.mock("./localHtmlTransferState", () => ({ loadLocalHtmlUiState: harness.load }));

const notice = "a".repeat(32);
const other = "b".repeat(32);
const docs = [
  { id: "first", generation: 8, path: "/one.html", name: "one.html", source: "local", readOnlyReason: null },
  { id: "second", generation: 9, path: "/two.html", name: "two.html", source: "workspace", readOnlyReason: null },
] as const;
const stop = vi.fn();
const accept = vi.fn<LocalHtmlOwner["acceptReturn"]>();
let state: ViewerSnapshot;
let callback: (event: { payload: unknown }) => void;
let dispose: () => void;
let frame: FrameRequestCallback | undefined;

function install() {
  dispose = trackHtmlReturns({ getSnapshot: () => state, acceptReturn: accept } as unknown as LocalHtmlOwner);
}

function emit(payload: unknown = notice) {
  callback({ payload });
}

async function settle() {
  await Promise.resolve();
  await Promise.resolve();
}

beforeEach(() => {
  vi.resetAllMocks();
  Object.assign(harness, {
    label: "main", locked: false, requiresUnlock: false, transitionPending: false,
    exitHeld: false, reviewing: false, tab: "explorer",
  });
  harness.switchTo.mockImplementation((tab: string) => { harness.tab = tab; });
  harness.listen.mockImplementation(async (_: string, listener: typeof callback) => {
    callback = listener;
    return stop;
  });
  harness.subscribe.mockReturnValue(harness.stopTracking);
  vi.stubGlobal("cancelAnimationFrame", harness.cancel);
  frame = undefined;
  vi.stubGlobal("requestAnimationFrame", (fn: FrameRequestCallback) => { frame = fn; return 1; });
  state = { activeId: "second", documents: [], pending: docs, order: ["first", "second"] };
  accept.mockImplementation(async (_notice, ready) => !ready || ready() ? docs : []);
  document.body.innerHTML = '<button id="html-tab-first"></button><button id="html-tab-second"></button><input />';
});

afterEach(() => {
  dispose();
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

describe("receiving offline document groups in main", () => {
  it("never listens in another window", () => {
    harness.label = "html-preview-" + other;
    install();
    expect(harness.listen).not.toHaveBeenCalled();
  });

  it("unsubscribes a late listener and ignores subsequent messages", async () => {
    install();
    expect(harness.listen).toHaveBeenCalledWith("viewer-local-html-return", expect.any(Function));
    dispose();
    await settle();
    emit();
    expect(stop).toHaveBeenCalledTimes(1);
    expect(accept).not.toHaveBeenCalled();
  });

  it("never interprets event data as documents and only submits a nonce once", async () => {
    install();
    for (const malformed of [null, docs, 7, "", notice.toUpperCase(), notice.slice(1), notice + "a", { notice }]) {
      emit(malformed);
    }
    expect(accept).not.toHaveBeenCalled();
    emit();
    emit();
    await settle();
    emit();
    await settle();
    expect(accept).toHaveBeenCalledExactlyOnceWith(notice, expect.any(Function));
    expect(harness.load.mock.calls).toEqual([["first"], ["second"]]);
    expect(harness.switchTo).toHaveBeenCalledExactlyOnceWith("html-preview");
    frame!(0);
    expect(document.activeElement?.id).toBe("html-tab-second");
  });

  it.each(["locked", "requiresUnlock", "transitionPending", "exitHeld", "reviewing"] as const)(
    "does not claim a group while %s, or surface it if that guard changes during the request", async guard => {
      install();
      harness[guard] = true;
      emit();
      if (guard === "exitHeld" || guard === "reviewing") {
        expect(accept).toHaveBeenCalledExactlyOnceWith(notice, expect.any(Function));
        expect(accept.mock.calls[0][1]!()).toBe(false);
        await settle();
        accept.mockClear();
      } else {
        expect(accept).not.toHaveBeenCalled();
      }
      harness[guard] = false;
      emit(other);
      harness[guard] = true;
      await settle();
      expect(accept).toHaveBeenCalledExactlyOnceWith(other, expect.any(Function));
      expect(harness.switchTo).not.toHaveBeenCalled();
      expect(harness.load).not.toHaveBeenCalled();
      expect(frame).toBeUndefined();
    },
  );

  it("ignores covered views, stale documents and responses after disposal", async () => {
    install();
    state = { ...state, covered: true };
    emit();
    expect(accept).not.toHaveBeenCalled();
    state = { ...state, covered: false };
    emit(other);
    state = { ...state, pending: [{ ...docs[1], generation: 11 }] };
    await settle();
    expect(harness.load).not.toHaveBeenCalled();
    emit("c".repeat(32));
    dispose();
    await settle();
    expect(accept).toHaveBeenCalledTimes(2);
    expect(harness.switchTo).not.toHaveBeenCalled();
  });

  it("recovers on the next notice after a refused or expired transfer", async () => {
    install();
    accept.mockRejectedValueOnce(new Error("STALE_OWNER"));
    emit();
    await settle();
    expect(harness.switchTo).not.toHaveBeenCalled();
    emit(other);
    await settle();
    expect(accept.mock.calls.map(([id]) => id)).toEqual([notice, other]);
    expect(harness.switchTo).toHaveBeenCalledExactlyOnceWith("html-preview");
  });

  it.each(["activeSideTab", "activeTabId", "focus"] as const)(
    "accepts the group without replacing a newer %s round trip", async kind => {
      install();
      emit();
      if (kind === "focus") {
        const input = document.querySelector("input")!;
        input.focus();
        input.blur();
      } else {
        const notify = harness.subscribe.mock.calls[0][0];
        const previous = { activeSideTab: "explorer", activeTabId: "first" };
        const next = { ...previous, [kind]: kind === "activeSideTab" ? "sessions" : "other" };
        notify(next, previous);
        notify(previous, next);
      }
      await settle();
      expect(harness.load.mock.calls).toEqual([["first"], ["second"]]);
      expect(harness.switchTo).not.toHaveBeenCalled();
      expect(frame).toBeUndefined();
    },
  );

  it("ignores status updates but cancels focus after an intervening input blurs", async () => {
    install();
    emit();
    const notify = harness.subscribe.mock.calls[0][0];
    const previous = { activeSideTab: "explorer", activeTabId: "first" };
    notify({ ...previous }, previous);
    await settle();
    expect(harness.switchTo).toHaveBeenCalledExactlyOnceWith("html-preview");
    const input = document.querySelector("input")!;
    input.focus();
    input.blur();
    frame!(0);
    expect(document.activeElement).toBe(document.body);
  });

  it("releases the selection listener and pending focus on disposal", async () => {
    install();
    emit();
    await settle();
    dispose();
    dispose();
    expect(harness.stopTracking).toHaveBeenCalledTimes(1);
    expect(harness.cancel).toHaveBeenCalledExactlyOnceWith(1);
    frame!(0);
    expect(document.activeElement).toBe(document.body);
  });

  it("keeps a newer side selection while retaining the returned tab presentation", async () => {
    install();
    emit();
    harness.tab = "sessions";
    await settle();
    expect(harness.load.mock.calls).toEqual([["first"], ["second"]]);
    expect(harness.switchTo).not.toHaveBeenCalled();
    expect(frame).toBeUndefined();
  });

  it.each(["editor", "side", "active", "locked", "disposed"] as const)(
    "does not take keyboard focus after a later %s change", async kind => {
      harness.tab = "html-preview";
      install();
      emit();
      await settle();
      expect(harness.switchTo).not.toHaveBeenCalled();
      if (kind === "editor") document.querySelector("input")!.focus();
      if (kind === "side") harness.tab = "sessions";
      if (kind === "active") state = { ...state, activeId: "first" };
      if (kind === "locked") harness.locked = true;
      if (kind === "disposed") dispose();
      frame!(0);
      expect(document.activeElement).toBe(kind === "editor" ? document.querySelector("input") : document.body);
    },
  );
});
