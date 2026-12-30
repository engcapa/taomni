import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { queuedFollowUp, sameOutput, validOutput, type OfflineAnswer } from "./acpOutput";
import { pickTurnFile, turnAction } from "./acpTurnFile";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const target = { generation: "g", runId: "r", taskId: "t", dispatchId: "d", peerRef: "d".repeat(64), revision: "4" };
const added = { bytes: 51, turn: 2, release: "f".repeat(64) };
const original = { kind: "document" as const, files: 1, release: "c".repeat(64) };
const review = "b".repeat(64);
const question = "Compare public examples";

function answer(): OfflineAnswer {
  return { ...target, review, status: "textReady", expiresAtMs: Date.now() + 250_000, messages: ["Public answer"],
    conversation: { turn: 1, canFollow: true, original } };
}

function preview() {
  return { ...target, review, status: "turnFileReady", added, expiresAtMs: Date.now() + 60_000,
    relative: "examples/summary.md", text: "Public example <b>plain text</b>\nSecond line 文字",
    digest: "1d3645585396e03ea50e94e85bb0691c5b1ba18d4ccdd4b0d1d72bcd533f8c87" };
}

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset().mockResolvedValue({ dismissed: true });
});

afterEach(() => { vi.unstubAllGlobals(); });

it("matches the exact owner, preview bytes, SHA-256, opaque release and deadline", async () => {
  for (const change of [
    { revision: "5" }, { generation: "other" }, { taskId: "new" }, { dispatchId: "other" }, { peerRef: "q" },
    { path: "/home/private" }, { review: "e".repeat(64) }, { status: "queued" }, { relative: "../example.md" },
    { relative: "other/.hidden/file.txt" }, { relative: "foo.ts" }, { relative: "C:\\file.md" },
    { digest: "e".repeat(64) }, { added: { ...added, bytes: 50 } }, { added: { ...added, release: original.release } },
    { added: { ...added, turn: 3 } }, { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 130_000 },
    { text: "A different body" }, { text: "token=private" }, { added: { ...added, relative: "name.md" } },
  ]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...change });
    await expect(pickTurnFile(answer())).rejects.toThrow();
  }
  expect(invoke.mock.calls.every(([, args]) => ["pickTurnFile", "dismissTurnFile"].includes(args.request.action.type))).toBe(true);
  const expected = preview();
  invoke.mockResolvedValueOnce(expected);
  const file = (await pickTurnFile(answer()))!;
  expect(file.text).toBe(expected.text);
  expect(turnAction(answer(), question, file)).toEqual({ type: "followTurnFile", original,
    useOriginal: true, confirmed: true, text: question, review, approval: { kind: "add", added, digest: file.digest, confirmed: true } });
});

it("rejects changed or missing file evidence and cannot claim a later queue as a delivery", () => {
  const selection = preview();
  const issued = answer();
  const now = Date.now();
  const receipt = { ...target, review, original, status: "followQueued", turn: 2, expiresAtMs: now + 20_000, added };
  expect(queuedFollowUp(receipt, issued, now, selection)).toBe(true);
  expect(queuedFollowUp(receipt, issued, now)).toBe(false);
  for (const alternate of [
    { added: undefined }, { added: { ...added, release: "0".repeat(64) } }, { original: undefined },
    { added: { ...added, bytes: 52 } }, { added: { ...added, turn: 3 } },
    { expiresAtMs: selection.expiresAtMs + 1 }, { turn: 3 }, { status: "delivered" }, { text: "new text" },
  ]) expect(queuedFollowUp({ ...receipt, ...alternate }, issued, now, selection)).toBe(false);
});

it("requires the same prior disclosure on every poll, refuses a second file and keeps old wire formats", async () => {
  const previous = { ...answer(), conversation: { original, turn: 2, canFollow: true, added } };
  expect(validOutput(previous, target)).toBe(true);
  expect(sameOutput(previous, previous)).toBe(true);
  for (const wrong of [
    undefined, { ...added, release: "a".repeat(64) }, { ...added, bytes: 4097 }, { ...added, bytes: 8 },
    { ...added, turn: 1 }, { ...added, turn: 3 }, { ...added, release: original.release },
    { ...added, body: "unwanted" },
  ]) expect(sameOutput({ ...previous, conversation: { ...previous.conversation, added: wrong } }, previous)).toBe(false);
  await expect(pickTurnFile(previous)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  expect(() => turnAction(previous, question, preview())).toThrow();
  expect(turnAction(previous, question)).toMatchObject({ type: "followTurnFile", approval: { kind: "reuse", added } });
  expect(turnAction(answer(), question)).toMatchObject({ type: "followContext", original, useOriginal: true });
  expect(turnAction({ ...answer(), conversation: { turn: 1, canFollow: true } }, question))
    .toEqual({ type: "followText", review, text: question, confirmed: true });
});
