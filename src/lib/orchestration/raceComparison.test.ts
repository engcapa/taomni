import { expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { compareArtifact, eligibleBranch, reviewRaceBranch } from "./raceComparison";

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
