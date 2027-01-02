import { expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { compareArtifact, eligibleBranch, inspectRaceFiles, reviewRaceBranch } from "./raceComparison";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const target = {
  subscriptionId: "sub-" + "c".repeat(32), raceId: "r", taskId: "winner",
  dispatchId: "d", revision: "19", eventSeq: "9007199254740993",
};
const changes = { added: 2, deleted: 1, modified: 3, modeOnly: 1, typeChanged: 1, special: 1 };
const receipt = { generation: "g", runId: "run", status: "compared", ...target, changes };

function check(reply: unknown) {
  vi.mocked(invoke).mockResolvedValueOnce(reply);
  return compareArtifact("g", "run", target);
}

it("sends only the original binding and returns the six public counts", async () => {
  expect(await check(receipt)).toEqual(changes);
  expect(invoke).toHaveBeenCalledWith("orchestration_artifact_retirement",
    { request: { generation: "g", runId: "run", command: { type: "compareWinner", target } } });
  const full = { ...changes, added: 4090, special: 4096 };
  expect(await check({ ...receipt, changes: full })).toEqual(full);
});

it.each(["generation", "runId", "status", ...Object.keys(target), "path"])("rejects an unexpected %s", async (key) => {
  await expect(check({ ...receipt, [key]: "other" })).rejects.toThrow("unverified");
});

it.each([
  { path: "private" }, { deleted: -1 }, { modified: 0.5 }, { modeOnly: "1" }, { added: 4091 },
  { typeChanged: 2 }, { special: 9 }, { added: BigInt(1) }, { added: Number.NaN }, { special: null },
])("rejects an inconsistent or excessive count %#", async (invalid) => {
  await expect(check({ ...receipt, changes: { ...changes, ...invalid } })).rejects.toThrow(/invalid counts|unverified/);
});

const review = { atBase: false, branchPaths: 2, overlappingWinnerPaths: 4 };
const branchReceipt = { ...receipt, againstRunBase: "main", branchReview: review };
function inspect(reply: unknown) {
  vi.mocked(invoke).mockResolvedValueOnce(reply);
  return reviewRaceBranch("g", "run", target, "main", changes);
}

it("distinguishes an unchanged local branch from a later commit returning to the same tree", async () => {
  expect(await inspect(branchReceipt)).toEqual(review);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", {
    request: { generation: "g", runId: "run", command: { type: "compareWinner", target, againstRunBase: "main" } },
  });
  for (const atBase of [true, false]) {
    const empty = { atBase, branchPaths: 0, overlappingWinnerPaths: 0 };
    expect(await inspect({ ...branchReceipt, branchReview: empty })).toEqual(empty);
  }
  await expect(check(branchReceipt)).rejects.toThrow("unverified");
});

it("never asks for a remote, a revision expression or a managed attempt", async () => {
  for (const base of ["main", "refs/heads/main", "fix/issue-1", "release/v2.0"]) expect(eligibleBranch(base)).toBe(true);
  vi.mocked(invoke).mockClear();
  for (const base of ["", "HEAD", "refs/tags/1", "foo.lock", "foo//bar", "taomni/other", "refs/heads/race/a",
    "main~1", ".local", "feature/..", "a".repeat(40), "1".repeat(64), "main\n", "refs/remotes/origin/main"]) {
    await expect(reviewRaceBranch("g", "run", target, base, changes)).rejects.toThrow("invalid branch");
  }
  expect(invoke).not.toHaveBeenCalled();
});

it.each([
  { atBase: true }, { atBase: 0 }, { branchPaths: 0 }, { branchPaths: 4097 }, { branchPaths: 1.5 },
  { overlappingWinnerPaths: 9 }, { overlappingWinnerPaths: -1 }, { path: "private" },
])("withholds invalid branch summary %#", async (invalid) => {
  await expect(inspect({ ...branchReceipt, branchReview: { ...review, ...invalid } })).rejects.toThrow();
});

it("requires the original branch, winner counts and binding on recheck", async () => {
  for (const reply of [receipt, { ...branchReceipt, againstRunBase: "other" }, { ...branchReceipt, dispatchId: "other" },
    { ...branchReceipt, changes: { ...changes, added: 1 } }, { ...branchReceipt, path: "private" }]) {
    await expect(inspect(reply)).rejects.toThrow("unverified");
  }
});

const textCounts = { added: 1, modified: 1, deleted: 1, special: 0, modeOnly: 0, typeChanged: 0 };
const files = [
  { path: "src/test.rs", before: "原始\n", after: "新的\n" },
  { path: "src/removed.cpp", before: "", after: null },
  { path: "docs/new.md", before: null, after: "" },
];
const textReceipt = { ...branchReceipt, status: "inspected", changes: textCounts, files,
  branchReview: { atBase: true, branchPaths: 0, overlappingWinnerPaths: 0 } };
function readFiles(reply: unknown) {
  vi.mocked(invoke).mockResolvedValueOnce(reply);
  return inspectRaceFiles("g", "run", target, "main", textCounts);
}

it("requests a full text review by original immutable ids only and distinguishes missing from empty", async () => {
  expect(await readFiles(textReceipt)).toEqual(files);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_artifact_retirement", {
    request: { generation: "g", runId: "run", command: { type: "inspectWinnerFiles", target, againstRunBase: "main" } },
  });
  await expect(inspect(textReceipt)).rejects.toThrow("unverified");
  await expect(readFiles({ ...textReceipt, branchReview: review })).rejects.toThrow("invalid branch counts");
  for (const patch of [{ status: "compared" }, { eventSeq: "1" }, { subscriptionId: "old" }, { generation: "old" },
    { branchReview: { ...review, overlappingWinnerPaths: 2 } }, { againstRunBase: "release" }, { changes }, { arbitrary: 1 }, { files: files.slice(0, 2) }]) {
    await expect(readFiles({ ...textReceipt, ...patch })).rejects.toThrow("unverified");
  }
});

it.each([
  { path: "src/../test.ts" }, { path: "src/removed.CPP" }, { path: "SRC/removed.cpp" },
  { path: "file:///src/local.rs" }, { path: "con.js" }, { path: "x/.env/hidden.md" }, { path: "folder.key/t.rs" },
  { before: "" , after: "" }, { before: null }, { before: "a\rb" }, { before: "\u2066" }, { before: "\0" },
  { before: "\ud800" }, { before: "文".repeat(10923) }, { version: "other" }, { after: undefined },
])("withholds the entire file group on malformed row %#", async (patch) => {
  await expect(readFiles({ ...textReceipt, files: [{ ...files[0], ...patch }, ...files.slice(1)] })).rejects.toThrow("unverified");
});

it("checks both sides against the combined byte budget", async () => {
  const counts = { ...textCounts, added: 0, deleted: 0, modified: 3 };
  const text = "x".repeat(32768);
  const batch = files.map(({ path }, i) => ({ path, before: text, after: i ? "" : "𝒜".repeat(8192) }));
  for (const after of ["", "a"]) {
    batch[2].after = after;
    vi.mocked(invoke).mockResolvedValueOnce({ ...textReceipt, changes: counts, files: batch });
    const result = inspectRaceFiles("g", "run", target, "main", counts);
    if (after) await expect(result).rejects.toThrow("unverified");
    else expect(await result).toEqual(batch);
  }
});
