import { expect, it } from "vitest";
import { catalogPins } from "./agentCatalog";
import { planScope, type RunPlan } from "./runPlan";

const local: RunPlan = {
  leadAgent: "Taomni Built-in",
  objective: "Check the pinned revision",
  projectId: "/work/项目 🦋",
  baseRef: "release/1.2-test_2",
};
const main = {
  windowLabel: "main", capabilities: ["local.inspect", "run.plan"],
  acpV2Peer: null, ptyPresets: [],
};
const read = ["worktree:read"];

it("keeps all 38 passive names unavailable and all three managed plans independent of local inspection", () => {
  expect(catalogPins.size).toBe(42);
  const legacy = { ...main, capabilities: [] };
  for (const [id, [leadAgent, transport]] of catalogPins) {
    const plan = { ...local, leadAgent, projectId: "example" };
    if (transport === "builtin") continue;
    if (transport === "pty" || transport === "acp_v2") {
      expect(planScope(plan, main)).toBeNull();
      expect(planScope({ ...plan, leadAgent: id }, legacy)).toBeNull();
    } else {
      expect(planScope(plan, legacy)).toEqual(read);
      expect(planScope({ ...plan, allowWrite: true }, main)).toEqual([...read, "worktree:write"]);
    }
  }
});

it("permits a separate read-only continuation without run.tools or run.approve", () => {
  expect(planScope(local, main)).toEqual(read);
  const continuationOf = { runId: "r", createdAtMs: 10, generation: "g" };
  expect(planScope({ ...local, continuationOf }, main)).toEqual(read);
});

it("requires the main window for the Core to pin a built-in plan", () => {
  expect(planScope(local, { ...main, windowLabel: "other" })).toBeNull();
});

it.each([["local.inspect"], ["run.plan"]])("never uses %s alone for a local plan", (capability) => {
  expect(planScope(local, { ...main, capabilities: [capability] })).toBeNull();
});

it("does not forward a normalized alias, a padded label or a bare catalog ID", () => {
  for (const leadAgent of ["builtin-llm", " Taomni Built-in ", "TAOMNI BUILT-IN", "Ｔaomni Built-in"]) {
    expect(planScope({ ...local, leadAgent }, main)).toBeNull();
  }
});

it("forbids write access even on a direct store submission", () => {
  expect(planScope({ ...local, allowWrite: true }, main)).toBeNull();
});

it("rejects optional tools and peer references even when the same window supports them", () => {
  const capabilities = [...main.capabilities, "run.tools", "model.review", "delegate.plan", "fs.list"];
  const options: Partial<RunPlan>[] = [
    { requestModel: true }, { requestDirectory: true }, { requestFileStat: true },
    { ptyPeerRef: "a".repeat(64) }, { acpPeerRef: "b".repeat(64) },
    { delegateBudget: { limitNano: "10", turnNano: "3" } }, { requestPostgres: true },
    { remoteCheck: "terminal.run" }, { noteAction: "notes.read" },
  ];
  for (const patch of options) expect(planScope({ ...local, ...patch }, { ...main, capabilities })).toBeNull();
});

it("preserves Unicode paths, embedded spaces and the exact 4096-byte boundary after trimming", () => {
  for (const projectId of ["  /dev/团队/🛠️ tools/\ufffd  ", "/cafe\u0301/来源", "/" + "文".repeat(1365)]) {
    expect(planScope({ ...local, projectId }, main)).toEqual(read);
  }
});

it("rejects a multibyte path one byte over the Core limit", () => {
  expect(planScope({ ...local, projectId: "/x" + "文".repeat(1365) }, main)).toBeNull();
});

it("rejects non-absolute, colon-delimited, NUL and ill-formed paths", () => {
  for (const projectId of ["", ".", "project", "C:/temp", "/project:2", "/a\u0000b", "/\ud800", "/\udfff"]) {
    expect(planScope({ ...local, projectId }, main)).toBeNull();
  }
});

it("allows 1024 ASCII base bytes, HEAD, a commit, and remote tracking references", () => {
  for (const baseRef of ["HEAD", "deadbeef", "  refs/remotes/review/team-1.2_v2  ", "a".repeat(1024)]) {
    expect(planScope({ ...local, baseRef }, main)).toEqual(read);
  }
});

it("catches invalid built-in refs before invoking the repository inspection", () => {
  for (const baseRef of ["", "  ", " -option ", "release 1", "HEAD~1", "ref\nnext", "主线", "a".repeat(1025)]) {
    expect(planScope({ ...local, baseRef }, main)).toBeNull();
  }
});
