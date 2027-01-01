import { expect, it } from "vitest";
import { checkpointCoverage } from "./checkpointCoverage";
import type { Checkpoint } from "./checkpoint";

const threadId = "task-11111111111141118111111111111111";
const turnId = "11111111-1111-4111-8111-111111111111";
function capture(skippedFiles: string[], task = threadId): Checkpoint {
  return {
    skippedFiles, threadId: task, turnId, refName: "refs/taomni/checkpoints/" + task + "/" + turnId,
    treeOid: "a".repeat(64), includedFiles: 0, prunedRefs: [], completeness: skippedFiles.length ? "partial" : "complete",
  };
}

it("counts all eight Git skip reasons and leaves repeated, unreadable and unknown entries in the total", () => {
  const receipt = capture([
    "oversized:README.md", "lfs:assets/logo.png", "symlink:src/main.ts", "submodule:vendor",
    "unreadable:", "unreadable:<entry>", "unreadable:<entry>", "unrepresentable:012345",
    "index_error:scripts/build.sh", "index_remove_error:src/lib.rs", "unknown:src/main.ts",
    "__proto__:src/main.ts", "constructor:README.md", "bad", "",
  ]);
  const report = checkpointCoverage(receipt);
  expect(report).toMatchObject({ reference: receipt.refName, treeOid: receipt.treeOid, candidates: 0, skipped: 15 });
  expect(Object.fromEntries(report.groups.map(({ reason, count }) => [reason, count]))).toEqual({
    oversized: 1, lfs: 1, symlink: 1, submodule: 1, unreadable: 3, unrepresentable: 1,
    index_error: 1, index_remove_error: 1, other: 5,
  });
  expect(report.paths).toEqual([
    { reason: "oversized", path: "README.md" }, { reason: "lfs", path: "assets/logo.png" },
    { reason: "symlink", path: "src/main.ts" }, { reason: "index_error", path: "scripts/build.sh" },
    { reason: "index_remove_error", path: "src/lib.rs" },
  ]);
  receipt.skippedFiles.fill("unreadable:.env");
  expect(report.paths[0].path).toBe("README.md");
  expect(JSON.stringify(report)).not.toMatch(/env|012345|proto|constructor|entry|vendor/);
});

it("keeps private, ambiguous and unsupported paths out of every projection field", () => {
  const rejected = [
    "src/Alice.ts", "Alice/main.ts", "private/README.md", "user@example.com/src/main.ts", "notes/病历.md",
    "src/credentials.json", ".env", ".ssh/id_rsa", ".git/index", "src/main.ts.bak",
    "src/main.ts:secret", "secret:src/main.ts", "%2e%2e/src/main.ts", "/src/main.ts", "C:/src/main.ts",
    "src/../README.md", "src/./main.ts", "src//main.ts", "src\\main.ts", "src/main.ts ",
    "src/main.ts\n", "src/\u200bmain.ts", "src/ma\u202ein.ts", "src/mai\u0000n.ts",
    "src/\ud800main.ts", "src/ma�in.ts", "src/ｍain.ts", "src/" + "a".repeat(5000) + ".ts",
  ];
  const receipt = capture([...rejected.map((path) => "unreadable:" + path),
    "unrepresentable:src/main.ts", "future:src/main.ts"], "private-user");
  const report = checkpointCoverage(receipt);
  expect(report).toMatchObject({ paths: [], skipped: rejected.length + 2, turn: turnId });
  expect(JSON.stringify(report)).not.toContain("private-user");
  expect(report.groups).toContainEqual({ reason: "unreadable", count: rejected.length });
});

it("retains a complete report and distinct candidate count without inferring a count of saved files", () => {
  const receipt = { ...capture([]), includedFiles: 400 };
  expect(checkpointCoverage(receipt)).toMatchObject({ skipped: 0, candidates: 400, groups: [], paths: [] });
});
