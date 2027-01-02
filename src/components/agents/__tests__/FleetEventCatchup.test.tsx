import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationSubscriptionSnapshot as Snapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { requestId: string; command: string; params: Record<string, unknown> };
type Receive = (ev: { payload: unknown }) => void;
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
const listen = vi.hoisted(() => vi.fn<(name: string, receive: Receive) => Promise<() => void>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

const start = "9007199254740992";
const next = "9007199254740993";
const last = "9007199254740994";
const generation = "fleet-catchup";
let seed: Snapshot;
function snap(id: string, watermarkSeq = start, limit = 3): Snapshot {
  return {
    ...seed, subscriptionId: id, generation, watermarkSeq, capabilities: ["run.plan"], windowLabel: "main",
    tasks: [], runs: [], approvals: [], questions: [],
    settings: { ...seed.settings, activeSlots: 1, maxConcurrentSlots: limit },
  };
}

function hold() {
  let done!: () => void;
  const waiting = new Promise<void>((resolve) => { done = resolve; });
  return { waiting, release: async () => act(async () => { done(); await waiting; }) };
}

function serve(subscribe: (index: number) => Snapshot | Promise<Snapshot>,
  read: (index: number, request: Request) => unknown = () => ({ events: [] })) {
  const reads: Record<string, unknown>[] = [];
  let count = 0;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return subscribe(++count);
    const req = args?.request as Request | undefined;
    if (cmd === "orchestration_request" && req?.command === "events.since") {
      reads.push(req.params);
      const result = await read(reads.length, req) as { events: { seq: string }[] };
      return { ok: true, requestId: req.requestId, seq: result.events.at(-1)?.seq ?? req.params.afterSeq, result };
    }
    return invokeOrchestration(cmd, args);
  });
  return { reads, subscriptions: () => count };
}

function receiver() {
  return listen.mock.calls.filter(([name]) => name === "orchestration:event").at(-1)![1];
}
function emit(seq: string, eventType = "projection.invalidated") {
  receiver()({ payload: { generation, seq, eventType } });
}
async function mount() {
  await act(async () => { render(<AgentsPlatformView />); });
}
const refresh = () => fireEvent.click(screen.getByTestId("fleet-refresh-btn"));
const expected = { generation, afterSeq: start };

beforeEach(async () => {
  // A background window cannot rely on the four-second foreground poll.
  vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  seed = await invokeOrchestration<Snapshot>("orchestration_subscribe");
  listen.mockReset().mockResolvedValue(() => {});
  invoke.mockReset();
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  vi.restoreAllMocks();
});

it("catches a commit after initial snapshot capture without waiting for a poll", async () => {
  const loading = hold();
  const { reads, subscriptions } = serve(async (i) => {
    if (i === 1) { await loading.waiting; return snap("opening"); }
    return snap("fresh", next, 2);
  }, () => ({ events: [{ seq: next }] }));
  await mount();
  expect(fleet.getState().loading).toBe(true);
  act(() => emit(next));
  expect(reads).toEqual([]);
  await loading.release();
  expect(reads).toEqual([expected]);
  expect(subscriptions()).toBe(2);
  expect(fleet.getState().watermarkSeq).toBe(next);
  expect(screen.getByTestId("fleet-runtime-health")).toHaveTextContent("/ 2");
});

it("shows the 80% warning immediately and merges only notices beyond the renewed snapshot", async () => {
  const loading = hold();
  const { reads, subscriptions } = serve(async (i) => {
    if (i === 2) await loading.waiting;
    return snap("sub-" + i, i === 1 ? start : next);
  });
  await mount();
  refresh();
  act(() => { emit(last, "budget.warning_80"); emit(next); emit(last); emit(start); });
  expect(screen.getByTestId("fleet-budget-live-warning")).toHaveTextContent("80%");
  expect(reads).toEqual([]);
  await loading.release();
  expect(reads).toEqual([{ generation, afterSeq: next }]);
  expect(subscriptions()).toBe(2);
  // Neither a notice nor an empty event page can advance the durable cursor.
  expect(fleet.getState().watermarkSeq).toBe(next);
});

it("drains a later commit once after the first events.since returns empty", async () => {
  const first = hold();
  const { reads, subscriptions } = serve((i) => i === 1 ? snap("original") : snap("fresh", last, 2),
    async (i) => {
      if (i === 1) { await first.waiting; return { events: [] }; }
      return { events: [{ seq: next }, { seq: last }] };
    });
  await mount();
  // The online check started before either commit. Its empty reply is late.
  act(() => {
    window.dispatchEvent(new Event("online"));
    emit(next); emit(last); emit(next); emit(last);
  });
  expect(reads).toEqual([expected]);
  await first.release();
  expect(reads).toEqual([expected, expected]);
  expect(subscriptions()).toBe(2);
  expect(fleet.getState().watermarkSeq).toBe(last);
  expect(screen.getByTestId("fleet-runtime-health")).toHaveTextContent("/ 2");
});

it("uses a single fresh snapshot after lag while loading, even when the new watermark covers ordinary notices", async () => {
  const loading = hold();
  const { reads, subscriptions } = serve(async (i) => {
    if (i === 2) await loading.waiting;
    return snap("sub-" + i, i === 1 ? start : last, i === 3 ? 2 : 3);
  });
  await mount();
  refresh();
  act(() => {
    emit(next);
    for (let i = 0; i < 3; i++) receiver()({ payload: { generation, resync: true } });
    emit(last);
  });
  expect(subscriptions()).toBe(2);
  await loading.release();
  expect(subscriptions()).toBe(3);
  expect(reads).toEqual([]);
  expect(screen.getByTestId("fleet-runtime-health")).toHaveTextContent("/ 2");
});

it("does not let an old read block a remount or release the new read's ticket when the old reply arrives", async () => {
  const old = hold();
  const current = hold();
  const { reads, subscriptions } = serve((i) => snap("sub-" + i), async (i) => {
    if (i === 1) { await old.waiting; return { events: [{ seq: last }] }; }
    if (i === 2) await current.waiting;
    return { events: [] };
  });
  await mount();
  const previous = receiver();
  act(() => { emit(next); emit(last); });
  cleanup();
  await mount();
  act(() => {
    previous({ payload: { generation, resync: true } });
    emit(next);
  });
  const beforeOldReply = reads.length;
  await old.release();
  act(() => { emit(last); emit(last); });
  const beforeCurrentReply = reads.length;
  await current.release();
  expect(beforeOldReply).toBe(2);
  expect(beforeCurrentReply).toBe(2);
  expect(reads).toEqual([expected, expected, expected]);
  expect(subscriptions()).toBe(2);
  expect(fleet.getState()).toMatchObject({ subscriptionId: "sub-2", watermarkSeq: start });
});

it.each(["covered", "generation", "permission", "offline"])("drops queued hints when %s makes the read obsolete", async (reason) => {
  const loading = hold();
  const { reads, subscriptions } = serve(async (i) => {
    if (i === 1) return snap("old");
    await loading.waiting;
    if (reason === "offline") throw new Error("offline");
    return {
      ...snap("new", reason === "covered" ? last : start),
      generation: reason === "generation" ? "different" : generation,
      capabilities: reason === "permission" ? [] : ["run.plan"],
    };
  });
  await mount();
  refresh();
  act(() => emit(next));
  await loading.release();
  expect(reads).toEqual([]);
  expect(subscriptions()).toBe(2);
  expect(fleet.getState().connected).toBe(reason !== "offline");
});

it("a superseded snapshot cannot drain notices waiting for the current refresh", async () => {
  const prior = hold();
  const current = hold();
  const { reads, subscriptions } = serve(async (i) => {
    if (i === 2) await prior.waiting;
    if (i === 3) await current.waiting;
    return snap("sub-" + i, i === 2 ? last : start);
  });
  await mount();
  refresh();
  refresh();
  act(() => emit(last));
  await prior.release();
  expect(fleet.getState()).toMatchObject({ subscriptionId: "sub-1", loading: true });
  expect(reads).toEqual([]);
  await current.release();
  expect(reads).toEqual([expected]);
  expect(subscriptions()).toBe(3);
  expect(fleet.getState()).toMatchObject({ subscriptionId: "sub-3", loading: false });
});

it("keeps the next notification when a delta itself triggers the stalled refresh", async () => {
  const renewing = hold();
  const { reads, subscriptions } = serve(async (i) => {
    if (i === 2) await renewing.waiting;
    return snap("sub-" + i, i === 1 ? start : i === 2 ? next : last);
  }, (i) => ({ events: [{ seq: i === 1 ? next : last }] }));
  await mount();
  await act(async () => emit(next));
  expect(fleet.getState().loading).toBe(true);
  act(() => emit(last));
  await renewing.release();
  expect(reads).toEqual([expected, { generation, afterSeq: next }]);
  expect(subscriptions()).toBe(3);
  expect(fleet.getState().watermarkSeq).toBe(last);
});

it("does not reuse the disposed main identity for a budget notice during remount", async () => {
  const newWindow = hold();
  const { reads, subscriptions } = serve(async (i) => {
    if (i === 1) return snap("old");
    await newWindow.waiting;
    return { ...snap("new"), windowLabel: "detached-1" };
  });
  await mount();
  cleanup();
  await mount();
  expect(fleet.getState()).toMatchObject({ loading: true, subscriptionId: null });
  act(() => emit(next, "budget.warning_80"));
  const shownBeforeSubscription = !!screen.queryByTestId("fleet-budget-live-warning");
  await newWindow.release();
  expect(shownBeforeSubscription).toBe(false);
  expect(screen.queryByTestId("fleet-budget-live-warning")).toBeNull();
  expect(subscriptions()).toBe(2);
  expect(reads).toEqual([expected]);
});
