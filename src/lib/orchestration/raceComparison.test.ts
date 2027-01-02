import { expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { compareArtifact } from "./raceComparison";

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
