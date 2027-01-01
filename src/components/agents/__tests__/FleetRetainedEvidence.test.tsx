import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetWorktreeRecovery } from "../FleetWorktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const url = location.href;
const locale = getLocale();
const fixture = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1";
const generation = "browser-stub-gen-1";
const runId = "run-billing-1";
const start = 1_800_000_000_000;
const expiresAtMs = start + 60_000;
const actions = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_artifact_retirement")
  .map(([, args]) => args.request.command.operation).filter(op => op.action);
const get = (part: string) => screen.getByTestId("fleet-retained-" + part);
const query = (part: string) => screen.queryByTestId("fleet-retained-" + part);
const click = (part: string) => act(async () => { fireEvent.click(get(part)); });

beforeEach(async () => {
  setLocale("en");
  window.history.replaceState({}, "", fixture);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  await fleet.getState().refresh();
  fleet.setState({ selectedTaskId: "T-143" });
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(start + 5000);
  render(<FleetWorktreeRecovery generation={generation} runId={runId} epoch={0} />);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

function amend(patch: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (command, args) => {
    const value = await invokeOrchestration(command, args);
    return { ...(value as object), ...patch };
  });
}

async function inspect(tree: boolean, patch?: Record<string, unknown>, archivedAtMs = start) {
  amend({ archivedAtMs });
  await click("open");
  if ((get("tree") as HTMLInputElement).checked !== tree) await click("tree");
  fireEvent.change(get("choice"), { target: { value: "wt-d-05" } });
  if (patch) amend(patch);
  await click("inspect");
}

async function measure() {
  await click("confirm");
  await click("compare");
  expect(get("keep")).toBeDisabled();
  expect(get("confirm")).not.toBeChecked();
}

function holdNext(afterClaim = false) {
  let finish!: () => void;
  const wait = new Promise<void>(resolve => { finish = resolve; });
  invoke.mockImplementationOnce(async (command, args) => {
    if (!afterClaim) await wait;
    const value = await invokeOrchestration(command, args);
    if (afterClaim) await wait;
    return value;
  });
  return async () => act(async () => { finish(); });
}

for (const tree of [false, true]) {
  const route = tree ? "retainedTree" : "retained";

  it.each(["archived", "intent", "baseline", "location"])(
    route + " rejects %s evidence inconsistent with the original probe before displaying private paths", async kind => {
      const patch = { expiresAtMs, ...(kind === "intent" && { startedAtMs: start + 1 }),
        ...(kind === "baseline" && { previousAtMs: start + 1 }),
        ...(kind === "location" && { repoRoot: "/" + "目".repeat(1366) }) };
      await inspect(tree, patch, kind === "archived" ? start + 1 : start);
      expect(query("evidence")).toBeNull();
      expect(query("confirm")).toBeNull();
      expect(query("compare")).toBeNull();
      expect(get("error")).toHaveTextContent("could not be verified");
      expect(get("open")).toHaveFocus();
      expect(actions().every(op => op.type === route && ["inspect", "dismiss"].includes(op.action.type))).toBe(true);
      if (kind === "archived") expect(actions().map(op => op.action.type)).toEqual(["inspect", "dismiss"]);
      await inspect(tree);
      expect(get("evidence")).toHaveTextContent("wt-d-05");
      expect(get("compare")).toBeDisabled();
    },
  );

  it(route + " accepts evidence at the instant of the probe, including the previous baseline", async () => {
    await inspect(tree, { expiresAtMs, startedAtMs: start, previousAtMs: start, repoRoot: "/" + "目".repeat(1365),
      ...(tree && { checkpointAtMs: start }) });
    expect(get("evidence")).toHaveTextContent("Baseline recorded");
    expect(get("confirm")).not.toBeChecked();
    await click("cancel");
    expect(actions().map(op => op.action.type)).toEqual(["inspect", "dismiss"]);
  });

  it.each(["cancel", "back"])(route + " releases a pending %s once even on a brief Vault transition", async action => {
    await inspect(tree);
    if (action === "cancel") await measure();
    const finish = holdNext();
    await click(action);
    const dismiss = actions().at(-1);
    expect(dismiss).toMatchObject({ type: route, action: { type: "dismiss", review: expect.any(String) } });
    act(() => {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    });
    expect(query("modal")).toBeNull();
    expect(actions().filter(op => op.action.type === "dismiss")).toEqual([dismiss]);
    await inspect(!tree);
    const current = get("evidence");
    await finish();
    expect(get("evidence")).toBe(current);
    expect(get("confirm")).not.toBeChecked();
    expect(query("error")).toBeNull();
    expect(actions().filter(op => op.action.type === "dismiss")).toEqual([dismiss]);
    await click("cancel");
    expect(actions().at(-1).action.review).not.toBe(dismiss.action.review);
  });

  it(route + " preserves uncertainty after cancellation races a completed save and checks the original baseline again", async () => {
    await inspect(tree);
    await measure();
    await click("confirm");
    const finish = holdNext(true);
    await click("keep");
    expect(get("cancel")).toBeEnabled();
    await click("cancel");
    expect(query("modal")).toBeNull();
    expect(get("error")).toHaveTextContent("Could not confirm");
    await inspect(tree);
    expect(get("evidence")).toHaveTextContent("Baseline recorded");
    await click("confirm");
    await click("compare");
    await finish();
    expect(get("outcome")).toHaveTextContent("still match");
    expect(query("keep")).toBeNull();
    expect(query("receipt")).toBeNull();
    expect(actions().filter(op => op.action.type === "keep")).toHaveLength(1);
  });
}

it("keeps a zero checkpoint unverified and accepts the earliest positive checkpoint on a fresh inspection", async () => {
  await inspect(true, { checkpointAtMs: 0, startedAtMs: 1 }, 0);
  expect(query("evidence")).toBeNull();
  expect(query("compare")).toBeNull();
  expect(get("error")).toHaveTextContent("could not be verified");
  expect(actions().map(op => op.action.type)).toEqual(["inspect"]);
  await inspect(true, { checkpointAtMs: 1, startedAtMs: 1 }, 0);
  expect(get("tree-date")).toHaveTextContent("Changes were present");
  await click("confirm");
  amend({ checkpointAtMs: 1 });
  await click("compare");
  await click("confirm");
  amend({ checkpointAtMs: 1 });
  await click("keep");
  expect(get("receipt")).toHaveTextContent("File tree observation saved");
  expect(get("receipt")).toHaveTextContent("Git status remains unverified");
  expect(actions().map(op => op.action.type)).toEqual(["inspect", "inspect", "compare", "keep"]);
});
