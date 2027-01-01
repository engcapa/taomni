import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Audience } from "./publicWorkbook";
import {
  approveArchive, archiveDigest, archiveHistory, archiveSubset, checkArchive, chooseArchive, dismissArchive,
  reviewArchive, revokeArchive, type ArchiveDisclosure, type ChosenArchive,
} from "./publicArchive";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner: Audience = {
  generation: "g", subscriptionId: "sub", runId: "run", taskId: "task", dispatchId: "dispatch", agentId: "Codex",
  context: "14435386-6a24-42f3-80f3-64fa9f95d442",
};
const base = { generation: owner.generation, subscriptionId: owner.subscriptionId, taskId: owner.taskId,
  dispatchId: owner.dispatchId, context: owner.context, purpose: "publicArchive" };
const now = 1800000000000;
const review = "6a3dd3e5-beb8-4d96-bd4d-b228bc9ee452";
const proposal = "00d7efee-befa-4ec4-aa25-024a04f06a3e";
const operationId = "d3d96c60-bd0a-45dc-aa25-ceb94fabe4ab";
const consent = { content: true, recipient: true };
const proof = "4f3cb5aaee070aa745a479c9692f83c93c49b76fb526541a28a3976b18ba6512";
const file = {
  name: "plan.zip", bytes: 369, digest: "28eca5ff06db6e3ff3995290cd18054622fe729117764868d195ddc0439def45",
  entries: [{ path: "README.md", bytes: 35 }, { path: "catalog.csv", bytes: 10 }, { path: "docs/status.json", bytes: 2 }],
};
const selected: ChosenArchive = { context: owner.context, file, review, expiresAtMs: now + 120000 };
const view: ArchiveDisclosure = {
  ...selected, expiresAtMs: now + 60000, agentId: owner.agentId, runId: owner.runId, proposal,
  memberNumbers: [1, 3], entries: [file.entries[0], file.entries[2]],
};
const started = { ...base, status: "started", operationId, expiresAtMs: now + 59000, review, proposal };
const row = { operationId, dispatchId: "dispatch", startedAtMs: now, updatedAtMs: now + 1, expiresAtMs: now + 60000, state: "ready" };
const approve = () => approveArchive(owner, selected, view, consent, () => true);
const selection = { ...base, ...selected, status: "chosen" };
const reviewed = { ...base, ...view, status: "archiveReview" };

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  vi.spyOn(Date, "now").mockReturnValue(now);
  invoke.mockReset();
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("binds the original inventory, ordered proof and Worker to a fixed SHA-256 vector", async () => {
  expect(await archiveDigest(owner, view)).toBe(proof);
  for (const change of [{ subscriptionId: "other" }, { generation: "old" }, { taskId: "other" }, { dispatchId: "other" }]) {
    expect(await archiveDigest({ ...owner, ...change }, view)).not.toBe(proof);
  }
  const altered = structuredClone(view);
  altered.file.entries[1].bytes++;
  for (const change of [
    { expiresAtMs: view.expiresAtMs - 1 }, { runId: "other" }, { agentId: "other" }, { context: proposal },
    { review: operationId }, { proposal: operationId }, { file: altered.file }, { file: { ...file, name: "new.zip" } },
    { entries: view.entries.slice().reverse() }, { memberNumbers: [2, 3] },
  ]) expect(await archiveDigest(owner, { ...view, ...change })).not.toBe(proof);
});

it("uses only the private picker and ordered numbers and never passes an input path", async () => {
  invoke.mockResolvedValueOnce({ ...base, status: "cancelled" }).mockResolvedValueOnce(selection)
    .mockResolvedValueOnce(reviewed).mockResolvedValueOnce(started);
  expect(await chooseArchive(owner)).toBeNull();
  expect(await chooseArchive(owner)).toEqual(selected);
  expect(await reviewArchive(owner, selected, [1, 3])).toEqual(reviewed);
  expect(await approve()).toBe(operationId);
  const commands = invoke.mock.calls.map(([name, args]) => {
    expect(name).toBe("orchestration_workbook_session");
    expect(args.request).toEqual({ ...base, command: expect.any(Object) });
    return args.request.command;
  });
  expect(commands).toEqual([
    { type: "choose" }, { type: "choose" }, { type: "reviewArchiveMembers", review, memberNumbers: [1, 3] },
    { type: "startArchiveMembers", review, proposal, projectionDigest: proof, confirmed: true,
      acknowledgePublicNames: true, acknowledgeRecipient: true },
  ]);
});

it("rejects aliased, sensitive, hidden, escaped and ambiguous names anywhere in the inventory", async () => {
  for (const path of ["a", ".env", "folder/", "a/../b.txt", "a\\b.md", "a//b.txt", "a/b/c/d/e.txt", "folder/unsafe.TXT",
    "README.md", "CON.txt", "NUL.csv", "text.docx", "secret.txt", "passcode.txt", "id_rsa.md", "pass_word-key.txt",
    "config.pem", "A%2fB.md", "zip.tar.gz", "a12345678.txt", "foo@example.md", "sk-abcdef1234.md",
    "a\u202eb.md", "a\nb.txt", "long-directory/long-note.md", "COM4/test.txt"]) {
    invoke.mockResolvedValueOnce({ ...selection, file: { ...file, entries: [{ path, bytes: 1 }] } });
    if (path === "README.md") expect(await chooseArchive(owner)).toBeTruthy();
    else await expect(chooseArchive(owner)).rejects.toThrow();
  }
  for (const paths of [["a.md", "a.md"], ["A.txt", "a.txt"], ["Docs/a.md", "docs/b.md"], ["b.md", "a.md"]]) {
    invoke.mockResolvedValueOnce({ ...selection, file: { ...file, entries: paths.map((path) => ({ path, bytes: 1 })) } });
    await expect(chooseArchive(owner)).rejects.toThrow();
  }
});

it("enforces both expanded and logical sizes and exact field counts", async () => {
  const generate = (n: number, bytes: number) => Array.from({ length: n }, (_, i) => ({ path: "f" + (i + 10) + ".txt", bytes }));
  for (const patch of [
    { entries: [] }, { entries: generate(65, 1) }, { entries: generate(5, 2097152) }, { entries: generate(1, 2097153) },
    { entries: [{ path: "docs/", bytes: 0 }, { path: "docs/a.md", bytes: 1 }] },
    { entries: [{ path: "docs/", bytes: 1 }, { path: "docs/a.md", bytes: 1 }] },
    { entries: [{ path: "a.md", bytes: 1, body: "no" }] }, { entries: generate(1, 0) }, { entries: generate(1, 1.2) },
    { entries: generate(1, Number.NaN) }, { bytes: 4194305 }, { name: "private.zip" }, { name: "plan.xls" },
    { name: "plan.ZIP" }, { archivePath: "other" }, { digest: file.digest.toUpperCase() }, { digest: "1" },
  ]) {
    invoke.mockResolvedValueOnce({ ...selection, file: { ...file, bytes: 6200, ...patch } });
    await expect(chooseArchive(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...selection, file: { ...file, entries: generate(4, 2097152), bytes: 4194304 } });
  expect((await chooseArchive(owner))?.file.entries).toHaveLength(4);
});

it("checks the original purpose, subscription, scope and exact chooser deadline", async () => {
  for (const patch of [
    { purpose: "publicWordTable" }, { context: operationId }, { review: owner.context }, { runId: "private" },
    { generation: "other" }, { subscriptionId: "new" }, { dispatchId: "later" }, { taskId: "other" },
    { expiresAtMs: now }, { expiresAtMs: now + 120001 }, { status: "cancelled" }, { status: "chosenAgain" },
  ]) {
    invoke.mockResolvedValueOnce({ ...selection, ...patch });
    await expect(chooseArchive(owner)).rejects.toThrow();
  }
});

it("rejects noncanonical, unbounded or cross-member sensitive choices before IPC", async () => {
  for (const numbers of [[], [0], [4], [1.5], [NaN], [3, 2], [1, 1]]) {
    await expect(reviewArchive(owner, selected, numbers)).rejects.toThrow();
  }
  const entries = Array.from({ length: 64 }, (_, i) => ({ path: "f" + (i + 10) + ".txt", bytes: 1 }));
  const numbers = Array.from({ length: 16 }, (_, i) => i + 49);
  expect(archiveSubset({ ...file, entries }, numbers)).toHaveLength(16);
  expect(archiveSubset({ ...file, entries }, [48, ...numbers])).toBeUndefined();
  expect(archiveSubset({ ...file, entries: [{ path: "pass.md", bytes: 1 }, { path: "word.md", bytes: 1 }] }, [1, 2])).toBeUndefined();
  expect(invoke).not.toHaveBeenCalled();
});

it("never trusts partial review replies or a changed unselected member", async () => {
  const changed = structuredClone(file);
  changed.entries[1].bytes++;
  for (const patch of [
    { file: changed }, { entries: [file.entries[0], file.entries[1]] }, { entries: [view.entries[1], view.entries[0]] },
    { entries: [view.entries[0]] }, { entries: [] }, { memberNumbers: [3, 1] }, { memberNumbers: [1, 2] },
    { proposal: review }, { proposal: owner.context }, { review: proposal }, { runId: "other" }, { agentId: "other" },
    { purpose: "differences" }, { expiresAtMs: now + 60001 }, { expiresAtMs: now }, { cells: [] },
    { status: "tableReview" }, { path: "path" },
  ]) {
    invoke.mockResolvedValueOnce({ ...reviewed, ...patch });
    await expect(reviewArchive(owner, selected, [1, 3])).rejects.toThrow();
  }
});

it("requires both explicit acknowledgements and uninterrupted authority around hashing", async () => {
  for (const response of [{ content: false, recipient: true }, { content: true, recipient: false }]) {
    await expect(approveArchive(owner, selected, view, response, () => true)).rejects.toThrow();
  }
  let calls = 0;
  await expect(approveArchive(owner, selected, view, consent, () => ++calls === 1)).rejects.toThrow();
  await expect(approveArchive(owner, selected, { ...view, runId: "other" }, consent, () => true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("withholds a start result from another proposal or after the approval deadline", async () => {
  for (const patch of [
    { status: "ready" }, { proposal: review }, { review: operationId }, { operationId: proposal }, { operationId: review },
    { operationId: owner.context }, { expiresAtMs: now }, { expiresAtMs: now + 60001 }, { entries: [] }, { subscriptionId: "new" },
  ]) {
    invoke.mockResolvedValueOnce({ ...started, ...patch });
    await expect(approve()).rejects.toThrow();
  }
});

it("binds rechecks, discard and withdrawal to the exact operation", async () => {
  const checked = { ...base, status: "current", review, expiresAtMs: view.expiresAtMs, proposal };
  invoke.mockResolvedValueOnce(checked);
  await checkArchive(owner, selected, view);
  for (const patch of [{ proposal: null }, { expiresAtMs: view.expiresAtMs - 1 }, { context: operationId }]) {
    invoke.mockResolvedValueOnce({ ...checked, ...patch });
    await expect(checkArchive(owner, selected, view)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, status: "dismissed", review });
  await dismissArchive(owner, review);
  invoke.mockResolvedValueOnce({ ...base, status: "revoked", operationId: proposal });
  await expect(revokeArchive(owner, operationId)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...base, status: "cancelling", operationId });
  expect(await revokeArchive(owner, operationId)).toBe("cancelling");
});

it("accepts only redacted history with at most one pending delivery per dispatch", async () => {
  for (const items of [
    [{ ...row, entries: [] }], [{ ...row, state: "permissions" }], [{ ...row, state: "awaitingText" }],
    [{ ...row, updatedAtMs: now - 1 }], [{ ...row, expiresAtMs: now + 60001 }], [row, row], [row, { ...row, operationId: proposal }],
  ]) {
    invoke.mockResolvedValueOnce({ ...base, status: "history", items });
    await expect(archiveHistory(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, status: "history", items: [row] });
  expect(await archiveHistory(owner)).toEqual([row]);
});
