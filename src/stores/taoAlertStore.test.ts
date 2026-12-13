import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DEFAULT_TAO_ALERT_HISTORY_LIMIT,
  taoAlertHistoryKey,
  useTaoAlertStore,
  type TaoAlertHistoryEntry,
} from "./taoAlertStore";
import type { TaoAlert } from "../lib/tao/taoAlerts";

function alert(overrides: Partial<TaoAlert>): TaoAlert {
  return {
    id: "chat:t1",
    source: "chat",
    kind: "ai_done",
    title: "Thread ready",
    threadId: "t1",
    fireAt: 100,
    ...overrides,
  };
}

function resetStore() {
  window.localStorage.clear();
  useTaoAlertStore.setState({
    aiDone: [],
    mailNew: [],
    history: [],
    historyLimit: DEFAULT_TAO_ALERT_HISTORY_LIMIT,
  });
}

describe("taoAlertStore history", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-07-05T00:00:00Z"));
    resetStore();
  });

  afterEach(() => {
    vi.useRealTimers();
    resetStore();
  });

  it("records pending alerts as searchable history without clearing them on ack", () => {
    useTaoAlertStore.getState().pushAiDone("thread-1", "Build finished");

    const state = useTaoAlertStore.getState();
    expect(state.aiDone).toHaveLength(1);
    expect(state.history).toMatchObject([
      {
        id: "chat:thread-1",
        source: "chat",
        kind: "ai_done",
        title: "Build finished",
      },
    ]);

    useTaoAlertStore.getState().ack("chat:thread-1");

    expect(useTaoAlertStore.getState().aiDone).toHaveLength(0);
    expect(useTaoAlertStore.getState().history).toHaveLength(1);
  });

  it("keeps the latest 30 entries when the history limit is set to 30", () => {
    const alerts = Array.from({ length: 35 }, (_, index) =>
      alert({
        id: `chat:t${index}`,
        title: `Thread ${index}`,
        threadId: `t${index}`,
        fireAt: 100 + index,
      }),
    );

    useTaoAlertStore.getState().recordHistory(alerts);
    useTaoAlertStore.getState().setHistoryLimit(30);

    const history = useTaoAlertStore.getState().history;
    expect(history).toHaveLength(30);
    expect(history[0].title).toBe("Thread 34");
    expect(history.at(-1)?.title).toBe("Thread 5");
    expect(useTaoAlertStore.getState().historyLimit).toBe(30);
  });

  it("clears only history when the manual clear action runs", () => {
    useTaoAlertStore.setState({
      aiDone: [alert({ id: "chat:live", threadId: "live", title: "Live", fireAt: 1 })],
      history: [
        {
          ...alert({ id: "chat:old", threadId: "old", title: "Old", fireAt: 2 }),
          historyId: "chat:old:2",
          firstSeenAt: 10,
          lastSeenAt: 10,
        } satisfies TaoAlertHistoryEntry,
      ],
    });

    useTaoAlertStore.getState().clearHistory();

    expect(useTaoAlertStore.getState().aiDone).toHaveLength(1);
    expect(useTaoAlertStore.getState().history).toHaveLength(0);
  });

  it("uses alert id plus fire time as the history key", () => {
    expect(taoAlertHistoryKey(alert({ id: "mail:tab", fireAt: 42 }))).toBe("mail:tab:42");
  });

  it("coalesces repeated mail_new alerts for the same account instead of growing history", () => {
    useTaoAlertStore.getState().pushMailNew("tab-1", "acct-1", "Inbox", 1);
    vi.advanceTimersByTime(60_000);
    useTaoAlertStore.getState().pushMailNew("tab-1", "acct-1", "Inbox", 2);
    vi.advanceTimersByTime(60_000);
    useTaoAlertStore.getState().pushMailNew("tab-2", "acct-1", "Inbox", 1);

    const history = useTaoAlertStore.getState().history;
    expect(history).toHaveLength(1);
    expect(history[0]).toMatchObject({
      source: "mail",
      kind: "mail_new",
      mailAccountId: "acct-1",
    });

    // Different account keeps its own coalesced entry.
    useTaoAlertStore.getState().pushMailNew("tab-3", "acct-2", "Work", 1);
    expect(useTaoAlertStore.getState().history).toHaveLength(2);
  });

  it("skips localStorage persistence and preserves lastSeenAt when recordHistory sees unchanged alerts", () => {
    const sample = alert({ id: "note:n1", source: "notes", kind: "note_reminder", title: "Standup", fireAt: 200 });
    useTaoAlertStore.getState().recordHistory([sample]);
    const initialLastSeen = useTaoAlertStore.getState().history[0]?.lastSeenAt;

    const setItemSpy = vi.spyOn(Storage.prototype, "setItem");
    vi.advanceTimersByTime(120_000);
    useTaoAlertStore.getState().recordHistory([sample]);

    expect(setItemSpy).not.toHaveBeenCalled();
    expect(useTaoAlertStore.getState().history[0]?.lastSeenAt).toBe(initialLastSeen);
    setItemSpy.mockRestore();
  });

  it("compacts legacy duplicated mail_new history entries on module load", async () => {
    const legacy = Array.from({ length: 12 }, (_, idx) => ({
      id: "mail:tab-1",
      source: "mail",
      kind: "mail_new",
      title: "Inbox",
      count: idx + 1,
      mailTabId: "tab-1",
      mailAccountId: "acct-1",
      fireAt: 1000 + idx * 60,
      historyId: `mail:tab-1:${1000 + idx * 60}`,
      firstSeenAt: 1000 + idx * 60,
      lastSeenAt: 1000 + idx * 60,
    }));
    window.localStorage.setItem("taomni.taoAlerts.history.v1", JSON.stringify(legacy));

    vi.resetModules();
    const fresh = await import("./taoAlertStore");
    const history = fresh.useTaoAlertStore.getState().history;
    expect(history).toHaveLength(1);
    expect(history[0]?.count).toBe(12);
  });

  it("produces zero extra storage writes across swapped same-account mail tabs and cross-second replays, while persisting same-second target field changes", () => {
    const tabA = alert({
      id: "mail:tab-a",
      source: "mail",
      kind: "mail_new",
      title: "Inbox",
      count: 3,
      mailTabId: "tab-a",
      mailAccountId: "acct-1",
      fireAt: 500,
    });
    const tabB = alert({
      id: "mail:tab-b",
      source: "mail",
      kind: "mail_new",
      title: "Inbox",
      count: 3,
      mailTabId: "tab-b",
      mailAccountId: "acct-1",
      fireAt: 500,
    });
    useTaoAlertStore.getState().recordHistory([tabA, tabB]);
    expect(useTaoAlertStore.getState().history).toHaveLength(1);
    expect(useTaoAlertStore.getState().history[0].mailTabId).toBe("tab-a");
    expect(useTaoAlertStore.getState().history[0].count).toBe(3);

    const setItemSpy = vi.spyOn(Storage.prototype, "setItem");
    vi.advanceTimersByTime(5_000);
    useTaoAlertStore.getState().recordHistory([tabB, tabA]);
    expect(setItemSpy).not.toHaveBeenCalled();

    useTaoAlertStore.getState().recordHistory([tabB]);
    expect(setItemSpy).toHaveBeenCalledTimes(1);
    expect(useTaoAlertStore.getState().history[0].mailTabId).toBe("tab-b");

    const note1 = alert({ id: "note:1", source: "notes", kind: "note_reminder", title: "Task", noteId: "n1", fireAt: 600 });
    useTaoAlertStore.getState().recordHistory([note1]);
    setItemSpy.mockClear();
    useTaoAlertStore.getState().recordHistory([{ ...note1, noteId: "n2" }]);
    expect(setItemSpy).toHaveBeenCalledTimes(1);
    expect(useTaoAlertStore.getState().history.find((h) => h.id === "note:1")?.noteId).toBe("n2");
    setItemSpy.mockRestore();
  });

  it("degrades gracefully when localStorage rejects writes", () => {
    const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("QuotaExceededError", "QuotaExceededError");
    });
    expect(() => useTaoAlertStore.getState().pushAiDone("t-quota", "Done")).not.toThrow();
    expect(useTaoAlertStore.getState().history).toHaveLength(1);
    spy.mockRestore();
  });
});
