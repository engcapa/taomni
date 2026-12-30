import { beforeEach, expect, it, vi } from "vitest";
import { queuedFollowUp, sameOutput, validOutput, type OfflineAnswer } from "./acpOutput";
import { canExtend, pickTurnFile, turnAction } from "./acpTurnFile";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const review = "b".repeat(64);
const first = { turn: 2, release: "1".repeat(64), bytes: 51 };
const second = { turn: 4, release: "2".repeat(64), bytes: 207 };
const third = { turn: 6, release: "3".repeat(64), bytes: 51 };
const original = { kind: "snapshot" as const, files: 3, release: "c".repeat(64) };
const documents = [first, second];
const text = "Compare the public versions";
const digest = "1d3645585396e03ea50e94e85bb0691c5b1ba18d4ccdd4b0d1d72bcd533f8c87";

function answer(): OfflineAnswer {
  return { ...target, review, expiresAtMs: Date.now() + 260_000, messages: ["Public result"], status: "textReady",
    conversation: { turn: 5, canFollow: true, original, documents } };
}

function selected() {
  return { ...target, review, relative: "example.txt", text: "Public example <b>plain text</b>\nSecond line 文字",
    status: "turnFileReady", digest, added: third, expiresAtMs: Date.now() + 60_000 };
}

beforeEach(() => {
  invoke.mockReset();
});

it("requires the new capability in addition to every existing individual permission", () => {
  const caps = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries"];
  expect(canExtend(caps)).toBe(true);
  for (const cap of caps) expect(canExtend(caps.filter((x) => x !== cap))).toBe(false);
});

it("permits gaps in turn numbers but never a gap in the confirmed history", () => {
  const valid = answer();
  expect(validOutput(valid, target)).toBe(true);
  expect(sameOutput(valid, valid)).toBe(true);
  const bad = [null, undefined, [], [first], [second, first], [first, first],
    [first, third], [first, { ...second, release: first.release }], [first, { ...second, release: original.release }],
    [first, { ...second, bytes: 0 }], [first, { ...second, body: "ignored" }], [first, { ...second, turn: first.turn }]];
  for (const documents of bad) {
    const value = { ...valid, conversation: { ...valid.conversation, documents } };
    expect(validOutput(value, target)).toBe(false);
    expect(sameOutput(value, valid)).toBe(false);
  }
  const ambiguous = { ...valid, conversation: { ...valid.conversation, added: first } };
  expect(validOutput(ambiguous, target)).toBe(false);
  const changed = { ...valid, conversation: { ...valid.conversation, documents: [first, { ...second, bytes: 18 }] } };
  expect(validOutput(changed, target)).toBe(true);
  expect(sameOutput(changed, valid)).toBe(false);
});

it("keeps the original approval, every earlier release and the latest approval separate", async () => {
  const v = answer();
  await expect(pickTurnFile(v)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  expect(() => turnAction(v, text)).toThrow();
  const ready = selected();
  expect(turnAction(v, text, undefined, true)).toEqual({ type: "followTurnFile", review, text, confirmed: true,
    useOriginal: true, original, approval: { kind: "reuseAll", known: documents, confirmed: true } });
  expect(turnAction(v, text, ready, true)).toEqual({ type: "followTurnFile", review, text, confirmed: true,
    useOriginal: true, original, approval: { kind: "extend", known: documents, added: third, digest, confirmed: true } });
  for (const added of [first, second, { ...third, turn: 7 }, { ...third, release: second.release }]) {
    expect(() => turnAction(v, text, { ...ready, added }, true)).toThrow();
    invoke.mockResolvedValueOnce({ ...ready, added });
    await expect(pickTurnFile(v, true)).rejects.toThrow();
  }
  expect(invoke.mock.calls.every(([, args]) => args.request.action.type === "pickFollowingFile")).toBe(true);
});

it("checks queued disclosures in order, including the last release and the unchanged snapshot", () => {
  const issued = answer();
  const now = Date.now();
  const selection = selected();
  const ack = { ...target, review, status: "followQueued", turn: 6, expiresAtMs: now + 40_000,
    documents: [...documents, third], original };
  expect(queuedFollowUp(ack, issued, now, selection)).toBe(true);
  expect(queuedFollowUp(ack, issued, now)).toBe(false);
  expect(queuedFollowUp({ ...ack, documents }, issued, now)).toBe(true);
  for (const changes of [
    { documents }, { added: third }, { documents: [first, third] }, { documents: [second, first, third] },
    { documents: [first, second, { ...third, bytes: 1 }] }, { original: undefined },
    { documents: [{ ...first, bytes: 41 }, second, third] }, { expiresAtMs: selection.expiresAtMs + 1 },
  ]) expect(queuedFollowUp({ ...ack, ...changes }, issued, now, selection)).toBe(false);
});
