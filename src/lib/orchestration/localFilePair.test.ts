import { beforeEach, expect, it, vi } from "vitest";
import {
  checkFilePair, chooseFilePair, clearFilePair, readFilePair, reviewFilePair,
  type Comparison, type FilePair, type PairReview,
} from "./localFilePair";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner = { generation: "g", subscriptionId: "sub", context: crypto.randomUUID() };

function fixture() {
  const bound = {
    context: owner.context, kind: "filePair" as const, review: crypto.randomUUID(), expiresAtMs: Date.now() + 90000,
  };
  const decision = crypto.randomUUID();
  const file: FilePair = { ...bound, names: ["alpha.csv", "beta.csv"] };
  const choice: PairReview = { ...file, decision };
  const comparison: Comparison = {
    files: [
      { name: "alpha.csv", sizeBytes: "11", modifiedAtMs: 1704067200000 },
      { name: "beta.csv", sizeBytes: "20", modifiedAtMs: 1704153600000 },
    ],
    differenceBytes: "9", larger: "second", later: "second",
  };
  return {
    file, choice, decision, comparison, signal: new AbortController().signal,
    ready: { ...bound, decision, ready: true }, result: { ...bound, decision, comparison },
    status: { ...bound, decision, visible: true }, pending: { ...bound, decision: null, visible: false },
  };
}

const requests = () => invoke.mock.calls.map(([, args]) => args.request);
const calls = () => requests().map((v) => v.command.type);
beforeEach(() => { invoke.mockReset(); });

it("sends only typed owner fields and opaque references before checking the exact visible decision", async () => {
  const { file, choice, decision, comparison, signal, ready, result, status, pending } = fixture();
  invoke.mockResolvedValueOnce(file).mockResolvedValueOnce(pending).mockResolvedValueOnce(choice)
    .mockResolvedValueOnce(ready).mockResolvedValueOnce(result).mockResolvedValueOnce(status);
  expect(await chooseFilePair(owner)).toEqual(file);
  await checkFilePair(owner, file);
  expect(await reviewFilePair(owner, file)).toEqual(choice);
  expect(await readFilePair(owner, file, choice, signal)).toEqual(comparison);
  const { review } = file;
  const commands = [
    { type: "choosePair" }, { type: "checkPair", review, decision: null, visible: false },
    { type: "reviewPair", review }, { type: "comparePair", review, decision, confirmed: true, privateOnly: true },
    { type: "revealPair", review, decision }, { type: "checkPair", review, decision, visible: true },
  ];
  expect(requests()).toEqual(commands.map((command) => ({ ...owner, kind: "filePair", command })));
  expect(invoke.mock.calls.every(([name]) => name === "orchestration_local_workbook")).toBe(true);
});

it("requires stable names in a single safe ASCII component and rejects source disclosure before consent", async () => {
  const { file } = fixture();
  for (const patch of [
    { kind: "csv" }, { context: crypto.randomUUID() }, { review: owner.context }, { name: "X" },
    { expiresAtMs: Date.now() }, { expiresAtMs: Date.now() + 150000 }, { comparison: {} }, { folder: "/var" },
    { names: [] }, { names: ["a.csv"] }, { names: ["a.csv", "b.csv", "c.csv"] },
    { names: ["b.csv", "a.csv"] }, { names: ["A.csv", "a.CSV"] }, { names: ["a.csv", "a.csv"] },
  ]) {
    invoke.mockResolvedValueOnce({ ...file, ...patch });
    await expect(chooseFilePair(owner)).rejects.toThrow();
  }
  for (const name of ["a/other.txt", "a\\b.txt", "a.txt:hint", "a..txt", "a.pdf.exe", "a.txt\n", "01852465.csv",
    "COM4.txt", "api-key.csv", "passwords.csv", "id_rsa.txt", "AUTHorized_keys.txt", "a\u202eb.txt", "a.csv "]) {
    invoke.mockResolvedValueOnce({ ...file, names: [name, "z.txt"] });
    await expect(chooseFilePair(owner)).rejects.toThrow();
  }
});

it("keeps a cancellation distinct from missing, expired and changed chooser receipts", async () => {
  const reply = { kind: "filePair", context: owner.context, cancelled: true };
  invoke.mockResolvedValueOnce(reply);
  expect(await chooseFilePair(owner)).toBeNull();
  for (const value of [null, { ...reply, path: "x" }, { ...reply, cancelled: false }, { ...reply, kind: "csv" }]) {
    invoke.mockResolvedValueOnce(value);
    await expect(chooseFilePair(owner)).rejects.toThrow();
  }
  const count = calls().length;
  for (const patch of [{ generation: "" }, { context: "bad" }, { subscriptionId: "" }, { subscriptionId: "x".repeat(129) }]) {
    await expect(chooseFilePair({ ...owner, ...patch })).rejects.toThrow();
  }
  expect(calls()).toHaveLength(count);
});

it("rejects review receipt drift before approval and opaque decisions from other requests", async () => {
  const { file, choice, signal } = fixture();
  for (const patch of [
    { decision: file.review }, { decision: file.context }, { context: crypto.randomUUID() }, { review: crypto.randomUUID() },
    { expiresAtMs: file.expiresAtMs - 1 }, { comparison: {} }, { names: ["beta.csv", "alpha.csv"] },
  ]) {
    invoke.mockResolvedValueOnce({ ...choice, ...patch });
    await expect(reviewFilePair(owner, file)).rejects.toThrow();
  }
  await expect(readFilePair(owner, file, fixture().choice, signal)).rejects.toThrow();
  await expect(readFilePair(owner, { ...file, review: crypto.randomUUID() }, choice, signal)).rejects.toThrow();
  expect(calls().every((c) => c === "reviewPair")).toBe(true);
});

it("never reveals an unconfirmed or mismatched approval and never retries a lost reply", async () => {
  const { file, choice, signal, ready } = fixture();
  for (const patch of [
    { ready: false }, { files: [] }, { review: crypto.randomUUID() }, { decision: crypto.randomUUID() },
    { expiresAtMs: ready.expiresAtMs + 1 }, { kind: "wordTable" },
  ]) {
    invoke.mockResolvedValueOnce({ ...ready, ...patch });
    await expect(readFilePair(owner, file, choice, signal)).rejects.toThrow();
  }
  expect(calls().every((v) => v === "comparePair")).toBe(true);
  invoke.mockResolvedValueOnce(ready).mockRejectedValueOnce(new Error());
  await expect(readFilePair(owner, file, choice, signal)).rejects.toThrow();
  expect(calls().filter((v) => v === "revealPair")).toHaveLength(1);
});

it("rejects the whole response if either name, size, timestamp or fact count is wrong", async () => {
  const { file, choice, signal, ready, result, comparison } = fixture();
  const [a, b] = comparison.files;
  const patches = [
    { files: [] }, { files: [a] }, { files: [a, b, a] }, { files: [b, a] }, { files: [a, a] },
    { files: [a, { ...b, path: "x" }] }, { files: [{ ...a, name: "unapproved.txt" }, b] },
    { files: [{ ...a, modifiedAtMs: 12.5 }, b] }, { files: [a, { ...b, modifiedAtMs: 253402300800000 }] },
    { files: [{ ...a, modifiedAtMs: -1 }, b] }, { files: [{ ...a, modifiedAtMs: -0 }, b] },
    { differenceBytes: "8" }, { differenceBytes: 9 }, { larger: "equal" }, { later: "first" }, { digest: "x" },
    ...[11, "011", "1.1", "1e1", "-1", "9223372036854775808"].map((sizeBytes) => ({ files: [{ ...a, sizeBytes }, b] })),
  ];
  for (const patch of patches) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...result, comparison: { ...comparison, ...patch } });
    await expect(readFilePair(owner, file, choice, signal)).rejects.toThrow();
    expect(calls().at(-1)).toBe("revealPair");
  }
});

it("validates byte counts beyond JavaScript precision independently of modification order", async () => {
  const { file, choice, signal, ready, result, comparison, status } = fixture();
  comparison.files[0].sizeBytes = "9223372036854775807";
  comparison.files[1].sizeBytes = "9007199254740993";
  comparison.differenceBytes = (9223372036854775807n - 9007199254740993n).toString();
  comparison.larger = "first";
  invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce(result).mockResolvedValueOnce(status);
  expect(await readFilePair(owner, file, choice, signal)).toEqual(comparison);
});

it("recognizes a pair of empty epoch files without accepting an extra equality claim", async () => {
  const { file, choice, signal, ready, result, comparison, status } = fixture();
  comparison.files.forEach((f) => { f.sizeBytes = "0"; f.modifiedAtMs = 0; });
  Object.assign(comparison, { larger: "equal", later: "equal", differenceBytes: "0" });
  invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce(result).mockResolvedValueOnce(status);
  expect(await readFilePair(owner, file, choice, signal)).toEqual(comparison);
  invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce({ ...result, sameContents: true });
  await expect(readFilePair(owner, file, choice, signal)).rejects.toThrow();
});

it("discards metadata when the final authority or visible state cannot be re-established", async () => {
  const { file, choice, signal, ready, result, status } = fixture();
  for (const patch of [{ visible: false }, { decision: crypto.randomUUID() }, { kind: "csv" }, { path: "x" }]) {
    invoke.mockResolvedValueOnce(ready).mockResolvedValueOnce(result).mockResolvedValueOnce({ ...status, ...patch });
    await expect(readFilePair(owner, file, choice, signal)).rejects.toThrow();
    expect(calls().at(-1)).toBe("checkPair");
  }
  await expect(checkFilePair(owner, file, undefined, true)).rejects.toThrow();
});

it("cancels before approval, after approval, after claim and while rechecking", async () => {
  const { file, choice, ready, result, status } = fixture();
  for (const stop of [-1, 0, 1, 2]) {
    invoke.mockReset();
    const controller = new AbortController();
    if (stop === -1) controller.abort();
    [ready, result, status].forEach((reply, index) => {
      invoke.mockImplementationOnce(async () => {
        if (index === stop) controller.abort();
        return reply;
      });
    });
    await expect(readFilePair(owner, file, choice, controller.signal)).rejects.toThrow();
    expect(calls()).toHaveLength(stop + 1);
  }
});

it("clears only the original context and validates the broker receipt", async () => {
  const { file } = fixture();
  const reply = { context: owner.context, kind: "filePair", cleared: true };
  invoke.mockResolvedValueOnce(reply).mockResolvedValueOnce(reply);
  await clearFilePair(owner);
  await clearFilePair(owner, file.review);
  expect(requests().map((r) => r.command)).toEqual([{ type: "clear" }, { type: "clear", review: file.review }]);
  await expect(clearFilePair(owner, "other")).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...reply, context: crypto.randomUUID() });
  await expect(clearFilePair(owner, file.review)).rejects.toThrow();
});
