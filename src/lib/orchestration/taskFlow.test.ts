import { expect, it } from "vitest";
import { subscribeTaskFlow } from "../../stubs/commands/orchestrationTaskFlow";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "./ipc";
import { blockingGates, flowNext, taskFlows, withoutTaskFlow } from "./taskFlow";

function sample() {
  const state = createSeedState();
  const snapshot: OrchestrationSubscriptionSnapshot = {
    ...state, subscriptionId: "", watermarkSeq: String(state.seq),
    settings: { maxConcurrentSlots: 3, activeSlots: 2 },
  };
  subscribeTaskFlow(snapshot);
  const row = (id: number) => snapshot.tasks.find((task) => task.id === "T-" + id)!;
  return { snapshot, row };
}

it("requires an explicit owner and well-formed subscription, without borrowing an unrelated capability", () => {
  const { snapshot, row } = sample();
  expect(taskFlows({ ...snapshot, capabilities: [] })?.size).toBe(7);
  for (const changes of [
    { windowLabel: undefined }, { windowLabel: "detached" }, { subscriptionId: "sub-browser" }, { generation: "" },
    { tasks: [...snapshot.tasks, row(141)] }, { tasks: snapshot.tasks.map(withoutTaskFlow) },
  ]) expect(taskFlows({ ...snapshot, ...changes, capabilities: ["feed.links", "run.tools"] })).toBeNull();
  expect(withoutTaskFlow(row(141))).not.toHaveProperty("flow");
  expect(withoutTaskFlow(row(143))).toBe(row(143));
  delete row(143).dependsOn;
  expect(taskFlows(snapshot)).toBeNull();
});

it("omits only tasks without a unique matching Run", () => {
  const { snapshot } = sample();
  const [billing, checkout] = snapshot.runs;
  for (const runs of [[checkout], [billing, checkout, billing]]) {
    const index = taskFlows({ ...snapshot, runs });
    expect(index?.has("T-141")).toBe(false);
    expect(index?.has("T-147")).toBe(true);
  }
});

it("publishes only complete unsigned counts and never treats approval as a scheduled execution", () => {
  const { snapshot, row } = sample();
  const flow = row(147).flow!;
  const original = flow.gates;
  for (const value of [null, "1", 1.1, -1, 0x100000000, undefined, Infinity, NaN]) {
    Object.assign(flow.gates, { approved: value });
    expect(taskFlows(snapshot)?.has("T-147")).toBe(false);
    expect(taskFlows(snapshot)?.has("T-146")).toBe(true);
  }
  Object.assign(original, { approved: 0xffffffff, open: 0xffffffff, denied: 0xffffffff, expired: 0xffffffff });
  const accepted = taskFlows(snapshot)!.get("T-147")!;
  expect(blockingGates(accepted)).toBe(3 * 0xffffffff);
  Object.assign(original, { approved: 0, secret: "do not display" });
  expect(accepted.gates.approved).toBe(0xffffffff);
  expect(taskFlows(snapshot)?.has("T-147")).toBe(false);
  flow.gates = accepted.gates;
  Object.assign(flow, { secret: "do not display" });
  expect(taskFlows(snapshot)?.has("T-147")).toBe(false);
});

it("checks direct edges once, excludes completed sources and distinguishes failed subsets from waiting totals", () => {
  const { snapshot, row } = sample();
  row(148).dependsOn!.push("T-146");
  for (const state of ["failed", "cancelled", "circuit_broken"] as const) {
    row(146).state = state;
    expect(taskFlows(snapshot)?.get("T-146")?.blockedDownstream).toBe(1);
    expect(taskFlows(snapshot)?.get("T-148")).toMatchObject({ waitingOn: 2, failedDependencies: 1 });
  }
  row(146).state = "completed";
  expect(taskFlows(snapshot)?.has("T-146")).toBe(false);
  expect(taskFlows(snapshot)?.has("T-148")).toBe(false);
  row(146).flow!.blockedDownstream = 0;
  Object.assign(row(148).flow!, { waitingOn: 1, failedDependencies: 0 });
  expect(taskFlows(snapshot)?.size).toBe(7);
  row(148).flow!.failedDependencies = 1;
  expect(taskFlows(snapshot)?.has("T-148")).toBe(false);
  row(148).dependsOn = ["T-141"];
  expect(taskFlows(snapshot)?.has("T-141")).toBe(false);
  expect(taskFlows(snapshot)?.has("T-148")).toBe(false);
  expect(taskFlows(snapshot)?.has("T-149")).toBe(true);
});

it("does not count indirect edges or release pending actions on a partial graph", () => {
  const { snapshot, row } = sample();
  row(147).dependsOn = ["T-148", "T-148"];
  row(147).state = "pending";
  row(147).flow!.waitingOn = 1;
  row(148).flow!.blockedDownstream = 1;
  expect(taskFlows(snapshot)?.get("T-145")?.blockedDownstream).toBe(1);
  expect(taskFlows(snapshot)?.get("T-148")?.blockedDownstream).toBe(1);
  row(147).dependsOn!.push("missing");
  expect(taskFlows(snapshot)?.has("T-147")).toBe(false);
  row(148).dependsOn!.push("T-148");
  expect(taskFlows(snapshot)?.has("T-148")).toBe(false);
  row(145).dependsOn = [""];
  expect(taskFlows(snapshot)).toBeNull();
});

it("distinguishes active work from the next claim and defers to current questions and unconfirmed outcomes", () => {
  const { snapshot, row } = sample();
  const run = snapshot.runs[1];
  const ready = row(147);
  const flow = ready.flow!;
  const next = (changes: Partial<OrchestrationTask>) => flowNext({ ...ready, ...changes }, run, flow);
  expect(next({})).toBe("orchestration.flowGateNext");
  expect(next({ state: "running" })).toBe("orchestration.flowProgress");
  expect(next({ state: "waiting_input", uiKind: "ask" })).toBe("orchestration.flowQuestion");
  expect(next({ state: "running", uiKind: "approve" })).toBe("orchestration.flowApproval");
  expect(next({ state: "running", acpInterruption: "unconfirmed" })).toBe("orchestration.flowOutcome");
  expect(next({ state: "failed", failureReason: "EFFECT_UNKNOWN" })).toBe("orchestration.flowOutcome");
  expect(next({ state: "cancelled" })).toBe("orchestration.flowHistory");
  flow.gates = { open: 0, denied: 0, expired: 0, approved: 1 };
  expect(next({})).toBe("orchestration.flowSchedule");
  expect(next({ planOnly: true })).toBe("orchestration.flowPlan");
  for (const state of ["frozen", "archived", "settled"] as const) {
    run.state = state;
    expect(next({})).toBe("orchestration.flowHistory");
  }
});
