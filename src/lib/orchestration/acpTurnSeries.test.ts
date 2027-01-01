import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { queuedFollowUp, sameOutput, validOutput, type OfflineAnswer } from "./acpOutput";
import { canExtend, canSelectWorkspace, pickTurnFile, pickTurnWorkspace, turnAction } from "./acpTurnFile";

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
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  const ready = selected();
  expect(() => turnAction(v, text, ready, true)).toThrow();
  invoke.mockResolvedValueOnce(ready);
  const approved = (await pickTurnFile(v, true))!;
  expect(turnAction(v, text, undefined, true)).toEqual({ type: "followTurnFile", review, text, confirmed: true,
    useOriginal: true, original, approval: { kind: "reuseAll", known: documents, confirmed: true } });
  expect(turnAction(v, text, approved, true)).toEqual({ type: "followTurnFile", review, text, confirmed: true,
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

afterEach(() => { vi.unstubAllGlobals(); });

const grouped = { ...third, files: 2, bytes: 102 };
function pair() {
  const { text } = selected();
  return { ...target, review, status: "turnWorkspaceReady", added: grouped, expiresAtMs: Date.now() + 60_000,
    entries: [
      { ordinal: 1, bytes: 51, relative: "folder/one.txt", digest, text },
      { ordinal: 2, bytes: 51, relative: "docs/two.md", digest, text },
    ] };
}

it("requires every capability as well as original workspace evidence", async () => {
  const caps = ["acp.textOutput", "acp.textFollowup", "acp.document", "acp.contextFollowup",
    "acp.turnDocument", "acp.turnDocumentSeries", "acp.workspaceSnapshot", "acp.turnWorkspace"];
  expect(canSelectWorkspace(caps)).toBe(true);
  for (const cap of caps) expect(canSelectWorkspace(caps.filter((x) => x !== cap))).toBe(false);
  for (const original of [undefined, { kind: "document" as const, files: 1, release: "f".repeat(64) }]) {
    const base = answer();
    const next = { ...base, conversation: { ...base.conversation!, original } };
    await expect(pickTurnWorkspace(next)).rejects.toThrow();
    const forged = { ...next, conversation: { ...next.conversation, documents: [first, { ...second, files: 2 }] } };
    expect(validOutput(forged, target)).toBe(false);
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("compares a workspace turn to the exact earlier release, file count and original program", () => {
  const base = answer();
  const withCount = { ...second, files: 3 };
  const issued = { ...base, conversation: { ...base.conversation!, documents: [first, withCount] } };
  expect(validOutput(issued, target)).toBe(true);
  expect(turnAction(issued, text, undefined, true, true)).toMatchObject({
    type: "followTurnWorkspace", approval: { kind: "reuseAll", known: [first, withCount] },
  });
  expect(() => turnAction(issued, text, undefined, true)).toThrow();
  expect(sameOutput(issued, base)).toBe(false);
  for (const change of [
    { files: null }, { files: 1 }, { files: 9 }, { files: "2" }, { files: 2.5 }, { files: undefined },
    { bytes: 2 }, { bytes: 12289 }, { files: 8, bytes: 16385 }, { text: "leak" },
  ]) expect(validOutput({ ...issued,
    conversation: { ...issued.conversation, documents: [first, { ...withCount, ...change }] },
  }, target)).toBe(false);
});

it("accepts only individually verified previews and binds the exact answer and final receipt", async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  const source = answer();
  const supplied = pair();
  invoke.mockResolvedValueOnce(supplied);
  const selection = (await pickTurnWorkspace(source))!;
  const call = (owner = source) => turnAction(owner, text, selection, true, true);
  expect(call()).toEqual({ type: "followTurnWorkspace", review, text, original, confirmed: true, useOriginal: true,
    approval: { kind: "workspace", known: documents, added: grouped, confirmed: true,
      entries: [1, 2].map((ordinal) => ({ ordinal, digest, bytes: 51, confirmed: true })) } });
  expect(() => call(answer())).toThrow();
  expect(() => turnAction(source, text, { ...selection }, true, true)).toThrow();
  expect(() => turnAction(source, text, selection, true)).toThrow();
  expect(() => turnAction(source, text, { ...selected(), added: grouped }, true, true)).toThrow();
  const now = Date.now();
  const ack = { ...target, review, original, status: "followQueued", turn: 6, expiresAtMs: now + 20_000,
    documents: [...documents, grouped] };
  expect(queuedFollowUp(ack, source, now, selection)).toBe(true);
  for (const last of [third, { ...grouped, files: 3 }, { ...grouped, bytes: 101 }, { ...grouped, entries: [] }]) {
    expect(queuedFollowUp({ ...ack, documents: [...documents, last] }, source, now, selection)).toBe(false);
  }
  supplied.entries[0].text = "tampered";
  expect(selection.entries[0].text).toBe(selected().text);
});

it("withdraws a matching group if any entry, byte count, path or SHA-256 is invalid", async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  const issued = answer();
  const preview = pair();
  const [one, two] = preview.entries;
  const changes = [
    { ordinal: 1 }, { text: "secret=private" }, { relative: "../secret.txt" },
    { relative: "FOLDER/one.txt" }, { relative: "docs/two.rs" }, { bytes: 50 }, { digest: "c".repeat(64) },
    { text: "edited" }, { extra: true },
  ];
  const bad = [
    { entries: [one] }, { entries: [two, one] }, { added: { ...grouped, bytes: 101 } },
    ...changes.map((change) => ({ entries: [one, { ...two, ...change }] })),
  ];
  for (const change of bad) {
    invoke.mockResolvedValueOnce({ ...preview, ...change }).mockResolvedValueOnce({ dismissed: true });
    await expect(pickTurnWorkspace(issued)).rejects.toThrow();
    expect(invoke.mock.calls.at(-1)?.[1].request.action).toEqual({
      type: "dismissTurnFile", review, release: grouped.release,
    });
  }
  expect(invoke).toHaveBeenCalledTimes(2 * bad.length);
});

it.each(["single file", "group"])("pins the %s to an unchanged prior history during and after selection", async (kind) => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  const make = () => structuredClone(answer());
  const choose = (issued: OfflineAnswer) => kind === "group" ? pickTurnWorkspace(issued) : pickTurnFile(issued, true);
  const preview = () => structuredClone(kind === "group" ? pair() : selected());
  const issued = make();
  invoke.mockResolvedValueOnce(preview());
  const pending = choose(issued);
  issued.conversation!.documents![1].release = "9".repeat(64);
  issued.dispatchId = "replacement";
  await expect(pending).rejects.toThrow();
  expect(invoke.mock.calls.at(-1)?.[1].request).toEqual({ ...target,
    action: { type: "dismissTurnFile", review, release: third.release },
  });

  const current = make();
  const supplied = preview();
  invoke.mockResolvedValueOnce(supplied);
  const choice = (await choose(current))!;
  const action = (owner = current) => turnAction(owner, text, choice, true, true);
  supplied.added.bytes--;
  expect(choice.added.bytes).toBe(kind === "group" ? 102 : 51);
  expect(action()).toMatchObject({ approval: { known: documents } });
  expect(() => action(structuredClone(current))).toThrow();
  current.conversation!.documents![1].bytes++;
  expect(() => action()).toThrow();
});

it("does not treat the review ticket as an original, earlier or newly queued release", () => {
  const current = answer();
  const changed = { ...second, release: review };
  const revised = { ...current.conversation!, documents: [first, changed] };
  expect(validOutput({ ...current, conversation: revised }, target)).toBe(false);
  expect(validOutput({ ...current, conversation: { turn: 3, canFollow: true, original,
    added: { ...first, release: review } } }, target)).toBe(false);
  expect(validOutput({ ...current, conversation: { ...current.conversation!, original: { ...original, release: review } } }, target)).toBe(false);
  const now = Date.now();
  const selection = { ...selected(), added: { ...third, release: review } };
  const ack = { ...target, status: "followQueued", turn: 6, review, original, expiresAtMs: now + 5000,
    documents: [...documents, selection.added] };
  expect(queuedFollowUp(ack, current, now, selection)).toBe(false);
});
