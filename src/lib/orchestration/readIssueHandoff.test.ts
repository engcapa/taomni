import { describe, expect, it } from "vitest";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import { handoffFixture } from "../../stubs/commands/orchestrationHandoff";
import { handoffSelection, readHandoffPreview, type HandoffPreview } from "./taskHandoff";
import type { OrchestrationTask } from "./ipc";

function setup() {
  const state = createSeedState();
  state.fixtureApplied = "read-handoff";
  const source = state.tasks.find((row) => row.id === "T-145")!;
  Object.assign(source, {
    state: "running", slotHeld: true, dispatchState: "active",
    requestedScope: ["worktree:read", "db.postgres.describe"],
  });
  const target = state.tasks.find((row) => row.id === "T-147")!;
  const selected = handoffSelection(source, target, "diagnose", ["readIssue"])!;
  const response = handoffFixture(state, "handoff.prepare", selected, "request");
  const preview = response.result as HandoffPreview;
  const read = () => readHandoffPreview(response, "request", selected, target.agentId, Date.now(), source.activeDispatchId);
  return { source, target, selected, response, preview, read };
}

describe("receipt-backed database issue", () => {
  it("shows only one current worker and one bounded projection", () => {
    const { read, preview, selected, response, target } = setup();
    expect(read()).toEqual(preview);
    expect(preview.selectedItems).toEqual([{
      itemId: "readIssue", kind: "read_receipt", label: "internal", content: "postgresRoute", priority: 1,
    }]);
    expect(readHandoffPreview(response, "request", selected, target.agentId, Date.now())).toBeNull();
    expect(readHandoffPreview(response, "request", selected, target.agentId, Date.now(), "replacement")).toBeNull();
    preview.selectedItems[0].content = "postgresPermissions";
    preview.totalBytes = "postgresPermissions".length;
    expect(read()).toEqual(preview);
  });

  it("does not turn unrelated or stale scope into diagnostic authority", () => {
    const { source, target } = setup();
    expect(handoffSelection(source, target, "review", ["readIssue"])).toBeNull();
    const changes: Partial<OrchestrationTask>[] = [
      { requestedScope: ["db.postgres.describe"] },
      { requestedScope: ["worktree:read", "db.postgres.describe", "model.request"] },
      { requestedScope: ["worktree:read", "db.mysql.describe"] },
      { slotHeld: false }, { dispatchState: "fenced" }, { activeDispatchId: "" },
      { planOnly: true }, { parentTaskId: "parent" }, { state: "failed" },
    ];
    for (const change of changes) {
      expect(handoffSelection({ ...source, ...change }, target, "diagnose", ["readIssue"])).toBeNull();
    }
  });

  it("checks the exact evidence shape, timestamps and bounded contents", () => {
    const attacks: ((p: HandoffPreview) => void)[] = [
      (p) => { delete p.sourceRead; },
      (p) => { p.sourceRead!.operationId = "a".repeat(36); },
      (p) => { p.sourceRead!.finishedAtMs = Date.now() + 100_000; },
      (p) => { p.sourceRead!.finishedAtMs = p.sourceRead!.startedAtMs - 1; },
      (p) => { p.sourceRead!.startedAtMs -= 1; },
      (p) => { p.sourceRead!.startedAtMs += 0.5; },
      (p) => { Object.assign(p.sourceRead!, { table: "private" }); },
      (p) => { p.selectedItems[0].kind = "task_fact"; },
      (p) => { p.selectedItems[0].content = "database"; p.totalBytes = "database".length; },
    ];
    for (const attack of attacks) {
      const { read, preview } = setup();
      expect(read()).toEqual(preview);
      attack(preview);
      expect(read()).toBeNull();
    }
  });
});
