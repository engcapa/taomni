import { expect, it } from "vitest";
import { createEventCatchup, type EventHint } from "./eventCatchup";

const source = {
  connected: true, loading: false, windowLabel: "main", generation: "old", subscriptionId: "A",
  watermarkSeq: "9007199254740992", capabilities: ["run.plan"],
};
const loading = { ...source, loading: true };
const renewed = { ...source, subscriptionId: "B" };
const one = { generation: "old", seq: "9007199254740993" };
const two = { generation: "old", seq: "9007199254740994" };
const other = { generation: "new", seq: "1" };

function begin(hint?: EventHint) {
  const queue = createEventCatchup();
  const read = queue.begin(source, hint);
  if (!read || read === "refresh") throw new Error("Expected initial delta read");
  return { queue, read };
}

it("combines concurrent signals at full precision and ignores polls and duplicates", () => {
  const { queue, read } = begin(one);
  expect(queue.begin(source)).toBeUndefined();
  expect(queue.begin(source, one)).toBeUndefined();
  expect(queue.finish(source, read)).toBeUndefined();
  const again = begin();
  for (const notice of [one, two, one, two]) expect(again.queue.begin(source, notice)).toBeUndefined();
  expect(again.queue.finish(source, again.read)).toMatchObject(two);
  expect(again.queue.finish(source, again.read)).toBeUndefined();
});

it("drops a delayed signal once the read or new subscription has covered it", () => {
  const { queue, read } = begin(one);
  queue.begin(source, two);
  const covered = { ...source, watermarkSeq: two.seq };
  const pending = queue.finish(covered, read);
  expect(pending).toMatchObject(two);
  expect(queue.begin(covered, pending)).toBeUndefined();
  queue.begin(loading, two);
  const after = { ...renewed, watermarkSeq: two.seq };
  expect(queue.begin(after, queue.finish(after))).toBeUndefined();
});

it("keeps resync ahead of all ordinary signals and discards a former generation on replacement", () => {
  const queue = createEventCatchup();
  const lag = { generation: source.generation, resync: true };
  for (const notice of [one, lag, two, lag, one]) queue.begin(loading, notice);
  expect(queue.begin(renewed, queue.finish(renewed))).toBe("refresh");
  queue.begin(loading, lag);
  expect(queue.finish({ ...renewed, generation: "new" })).toBeUndefined();
  expect(queue.begin(source, other)).toBe("refresh");
});

it("checks signals for the new generation against its own cursor despite interleaving during refresh", () => {
  const queue = createEventCatchup();
  const current = { ...renewed, generation: other.generation, watermarkSeq: "0" };
  for (const notice of [one, other, two, one]) queue.begin(loading, notice);
  const pending = queue.finish(current);
  expect(pending).toMatchObject(other);
  expect(queue.begin(current, pending)).toMatchObject({ generation: "new", through: "1" });
});

it.each([{ generation: "new" }, { subscriptionId: "other" }, { windowLabel: "detached" }, { connected: false }])(
  "never drains an outstanding read onto a different owner %o", (changed) => {
    const { queue, read } = begin();
    queue.begin(source, one);
    expect(queue.finish({ ...source, ...changed }, read)).toBeUndefined();
  });

it("an invalidated read cannot release a newer ticket even with the same visible subscription values", () => {
  const { queue, read } = begin();
  queue.begin(source, one);
  queue.reset();
  const active = queue.begin(source, one);
  if (!active || active === "refresh") throw new Error("Expected replacement read");
  expect(queue.finish(source, read)).toBeUndefined();
  expect(queue.begin(source, two)).toBeUndefined();
  expect(queue.finish(source, active)).toMatchObject(two);
});

it("honors refreshed capabilities and keeps malformed or legacy notices bounded", () => {
  const queue = createEventCatchup();
  queue.begin(loading, one);
  const revoked = { ...renewed, capabilities: [] };
  expect(queue.begin(revoked, queue.finish(revoked))).toBeUndefined();
  const { queue: polling, read } = begin();
  for (const seq of ["broken", "9".repeat(2000), "1e19"]) polling.begin(source, { seq });
  const pending = polling.finish(source, read);
  expect(pending).toEqual({ generation: source.generation, resync: false, seq: undefined });
  const retry = polling.begin(source, pending);
  if (!retry || retry === "refresh") throw new Error("Expected a bounded fallback read");
  expect(polling.finish(source, retry)).toBeUndefined();
});

it("discards a refresh notice after window replacement and binds the active request to its owner", () => {
  const { queue, read } = begin(one);
  expect(queue.current(read, source)).toBe(true);
  expect(queue.current(read, renewed)).toBe(false);
  queue.reset();
  expect(queue.current(read, source)).toBe(false);
  queue.begin(loading, two);
  expect(queue.finish({ ...renewed, windowLabel: "detached" })).toBeUndefined();
});
