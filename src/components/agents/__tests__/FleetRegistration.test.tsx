import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  dismissRegistration, inspectRegistration, recordRegistration, verifyRegistration, type Inspection, type Verification,
} from "../../../lib/orchestration/registration";
import { dismissRetained, inspectRetained } from "../../../lib/orchestration/retainedCheckout";
import { inspectCheckout, listCheckouts } from "../../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const binding = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const url = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_artifact_retirement";
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request.command.operation);
const actions = () => commands().filter((v) => v.type === "registration").map((v) => v.action);
const id = (key: string) => screen.getByTestId("fleet-registration-" + key);
const query = (key: string) => screen.queryByTestId("fleet-registration-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (index: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[index].value,
} });

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&registration=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-registration-open");
  await click("open");
  expect(id("cancel")).toHaveFocus();
}

async function prepare(index = 8) {
  select(index);
  await click("inspect");
  expect(id("cancel")).toHaveFocus();
  expect(id("confirm")).not.toBeChecked();
  expect(id("verify")).toBeDisabled();
  expect(query("record")).toBeNull();
}

async function verify(index = 8) {
  await prepare(index);
  await click("confirm");
  await click("verify");
  expect(id("cancel")).toHaveFocus();
}

it("saves only a local missing-name observation and compares the original record without overwriting it", async () => {
  await open();
  expect(id("inspect")).toBeDisabled();
  expect(screen.getByTestId("fleet-retained-open")).toBeDisabled();
  expect(screen.getByTestId("fleet-checkout-open")).toBeDisabled();
  await prepare();
  expect(id("evidence")).toHaveTextContent("T-148 · wt-d-08 · d-08");
  expect(id("evidence")).toHaveTextContent("/disposable/trees/run-billing-1/d-08");
  expect(id("evidence")).toHaveTextContent("taomni/attempt/d-08");
  expect(id("evidence")).toHaveTextContent("c".repeat(40));
  expect(id("evidence")).toHaveTextContent("File baseline saved");
  expect(id("evidence")).toHaveTextContent("Git has a worktree lock");
  expect(id("modal")).toHaveTextContent("No checkout files are read");
  expect(actions()).toEqual([{ type: "inspect", worktreeId: "wt-d-08" }]);
  await click("confirm");
  await click("verify");
  expect(id("outcome")).toHaveTextContent("files may still exist elsewhere");
  expect(id("outcome")).toHaveTextContent("No competing entry");
  expect(id("confirm")).not.toBeChecked();
  expect(id("record")).toBeDisabled();
  expect(id("cancel")).toHaveFocus();
  await click("confirm");
  await click("record");
  expect(id("receipt")).toHaveTextContent("T-148 · wt-d-08");
  expect(id("receipt")).toHaveTextContent("Cleanup stays pending and quarantine remains");
  expect(query("modal")).toBeNull();
  await waitFor(() => expect(id("open")).toHaveFocus());
  expect(screen.getByTestId("fleet-checkout-open")).toBeEnabled();
  const [, checked, saved] = actions();
  expect(checked).toEqual({ type: "verify", worktreeId: "wt-d-08", review: expect.any(String), confirmed: true });
  expect(saved).toEqual({ type: "record", worktreeId: "wt-d-08", review: expect.any(String), confirmed: true });
  expect(checked.review).not.toBe(saved.review);
  expect(JSON.stringify(commands())).not.toMatch(/disposable|refs\/|taomni\/|\.git|\.txt/);
  expect((await listCheckouts(binding)).items[7].state).toBe("protected");
  await click("open");
  await verify();
  expect(id("evidence")).toHaveTextContent("Observation recorded");
  expect(id("outcome")).toHaveTextContent("saved observation still matches");
  expect(query("record")).toBeNull();
  expect(query("confirm")).toBeNull();
  await click("back");
  expect(query("evidence")).toBeNull();
  expect(actions().filter((op) => op.type === "record")).toHaveLength(1);
});

it("reports missing or untrusted evidence and preserves the previous observation on the last page", async () => {
  await open();
  for (const [index, reason] of [
    [1, "no quarantine record"], [2, "Review checkout cleanup"], [3, "missing or unreadable"],
    [4, "absence record already exists"], [5, "original checkout is present"],
  ] as const) {
    select(index);
    await click("inspect");
    expect(id("block")).toHaveTextContent(reason);
    expect(id("modal")).not.toHaveTextContent("disposable");
    expect(query("verify")).toBeNull();
    expect(query("record")).toBeNull();
  }
  await click("next");
  expect(commands().at(-1)).toEqual({ type: "list", after: "wt-d-10" });
  expect(query("block")).toBeNull();
  select(1);
  await click("inspect");
  expect(id("block")).toHaveTextContent("original registration is also missing");
  expect(id("block")).toHaveTextContent("current validity is unknown");
  expect(query("next")).toBeNull();
  await click("cancel");
  expect(query("modal")).toBeNull();
  expect(actions().every((op) => op.type === "inspect")).toBe(true);
});

it("blocks competing names and distinguishes old metadata from a new observation in both languages", async () => {
  await open();
  await verify(10);
  expect(id("block")).toHaveTextContent("path or branch is already claimed");
  expect(query("evidence")).toBeNull();
  expect(query("outcome")).toBeNull();
  expect(query("record")).toBeNull();
  act(() => setLocale("zh-CN"));
  await verify(9);
  expect(id("evidence")).toHaveTextContent("未发现 Git 工作树锁");
  expect(id("outcome")).toHaveTextContent("原记录未被覆盖");
  expect(query("record")).toBeNull();
  expect(query("confirm")).toBeNull();
  await click("back");
  await verify();
  expect(id("outcome")).toHaveTextContent("文件可能仍在其他位置");
  expect(id("record")).toHaveTextContent("保存本机核对记录");
  await click("confirm");
  await click("back");
  expect(actions().at(-1).type).toBe("dismiss");
  await verify();
  expect(id("evidence")).toHaveTextContent("未查到移除成功凭证");
  await click("cancel");
  expect(actions().filter((op) => op.type === "dismiss")).toHaveLength(2);
  expect(actions().some((op) => op.type === "record")).toBe(false);
});

it("withdraws the exact ticket on Vault, subscription, capability, refresh and run changes", async () => {
  await open();
  await prepare();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  await click("open");
  await verify();
  act(() => vault.setState({ transitionPending: true }));
  expect(query("open")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  act(() => vault.setState({ transitionPending: false, securityEpoch: 3 }));
  expect(query("open")).toBeNull();
  await waitFor(() => expect(fleet.getState().loading).toBe(false));
  expect(id("open")).toBeEnabled();
  await click("open");
  await prepare();
  act(() => fleet.setState({ loading: true }));
  expect(query("open")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  act(() => fleet.setState({ loading: false }));
  await click("open");
  await verify();
  act(() => fleet.setState({ capabilities: ["worktree.recovery", "worktree.retained"] }));
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("fleet-checkout-open")).toBeEnabled();
  expect(screen.getByTestId("fleet-retained-open")).toBeEnabled();
  expect(actions().at(-1).type).toBe("dismiss");
  act(() => fleet.setState({ capabilities: ["worktree.recovery", "worktree.registration"] }));
  expect(screen.queryByTestId("fleet-retained-open")).toBeNull();
  await click("open");
  await verify();
  act(() => fleet.setState({ runs: [] }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((op) => op.type === "record")).toBe(false);
});

it("cancels an outstanding verification and rejects its late result after another selection", async () => {
  await open();
  await prepare();
  await click("confirm");
  let finish!: () => void;
  const delay = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await delay;
    return invokeOrchestration(cmd, args);
  });
  await click("verify");
  expect(id("verify")).toBeDisabled();
  expect(id("cancel")).toBeEnabled();
  await click("cancel");
  const [, check, cancelled] = actions();
  expect(cancelled).toEqual({ type: "dismiss", review: check.review });
  await click("open");
  await prepare(9);
  await act(async () => finish());
  expect(id("evidence")).toHaveTextContent("d-09");
  expect(query("outcome")).toBeNull();
  expect(query("receipt")).toBeNull();
  expect(query("error")).toBeNull();
  expect(id("verify")).toBeDisabled();
});

it("treats cancellation after the local write as uncertain and requires an authoritative comparison", async () => {
  await open();
  await verify();
  await click("confirm");
  let finish!: () => void;
  const delay = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const receipt = await invokeOrchestration(cmd, args);
    await delay;
    return receipt;
  });
  await click("record");
  expect(id("cancel")).toBeEnabled();
  await click("cancel");
  expect(query("modal")).toBeNull();
  expect(id("error")).toHaveTextContent("Could not confirm");
  await click("open");
  await verify();
  await act(async () => finish());
  expect(id("outcome")).toHaveTextContent("saved observation still matches");
  expect(query("record")).toBeNull();
  expect(query("receipt")).toBeNull();
  expect(actions().filter((op) => op.type === "record")).toHaveLength(1);
});

it("invalidates both decisions at the first deadline and requires a fresh location check", async () => {
  await open();
  vi.useFakeTimers();
  await prepare();
  act(() => { vi.advanceTimersByTime(30000); });
  await click("confirm");
  await click("verify");
  await click("confirm");
  expect(id("record")).toBeEnabled();
  act(() => { vi.advanceTimersByTime(30001); });
  expect(id("expired")).toHaveTextContent("review expired");
  expect(id("record")).toBeDisabled();
  expect(id("confirm")).toBeDisabled();
  await click("back");
  expect(actions().at(-1).type).toBe("dismiss");
  await prepare();
  expect(query("expired")).toBeNull();
});

it("redacts an invalid inspection, unknown hold and uncertain receipt and never retries a write", async () => {
  await open();
  select(8);
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), extra: "/private/never",
  }));
  await click("inspect");
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(screen.queryByText(/private\/never/)).toBeNull();
  await click("open");
  select(8);
  invoke.mockResolvedValueOnce({ ...binding, status: "protected", reason: "other", worktreeId: "wt-d-08", previousAtMs: null });
  await click("inspect");
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("block")).toBeNull();
  await click("open");
  await verify();
  await click("confirm");
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), cleanupPending: false,
  }));
  await click("record");
  expect(id("error")).toHaveTextContent("Could not confirm");
  expect(query("receipt")).toBeNull();
  await click("open");
  await verify();
  expect(id("outcome")).toHaveTextContent("saved observation still matches");
  expect(actions().filter((op) => op.type === "record")).toHaveLength(1);
});

it("rejects mismatched paths, receipts, baselines, missing locks, target drift and overclaims", async () => {
  const list = await listCheckouts(binding);
  const selected = list.items[7];
  const view = await inspectRegistration(binding, selected) as Inspection;
  for (const patch of [
    { generation: "different" }, { runId: "other" }, { review: "abc" }, { gitLocked: 1 }, { quarantined: false },
    { dispatchId: "different" }, { worktreeId: "wt-other" }, { taskId: "other" }, { previousAtMs: view.startedAtMs },
    { repoRoot: "/disposable" }, { checkout: "/x/../y/run-billing-1/d-08" }, { repoRoot: "/bad\u202epath" },
    { checkout: "/other/run-billing-1/d-07" }, { branch: "taomni/a.lock" }, { head: "0".repeat(40) },
    { retainedAtMs: 1 }, { startedAtMs: view.expiresAtMs }, { expiresAtMs: Date.now() + 90000 }, { extra: "raw" },
  ]) {
    invoke.mockResolvedValueOnce({ ...view, ...patch });
    await expect(inspectRegistration(binding, selected)).rejects.toThrow();
  }
  const checked = await verifyRegistration(binding, view) as Verification;
  for (const patch of [
    { review: view.review }, { inspection: checked.review }, { previousAtMs: 1 }, { retainedAtMs: null },
    { gitLocked: false }, { checkoutMissingHere: false }, { adminPresent: false }, { quarantined: false },
    { status: "registrationSame", review: null }, { status: "registrationChanged", review: null },
    { review: null }, { expiresAtMs: checked.expiresAtMs + 1 }, { path: "extra" }, { generation: "different" },
  ]) {
    invoke.mockResolvedValueOnce({ ...checked, ...patch });
    await expect(verifyRegistration(binding, view)).rejects.toThrow();
  }
  const receipt = await recordRegistration(binding, view, checked);
  for (const patch of [
    { filesChanged: true }, { cleanupPending: false }, { quarantined: false }, { adminPresent: false },
    { checkoutMissingHere: false }, { review: view.review }, { gitLocked: false }, { recordedAtMs: view.expiresAtMs },
    { retainedAtMs: null }, { taskId: "other" }, { worktreeId: "wt-d-06" }, { dispatchId: "other" },
    { status: "removed" }, { recordedAtMs: view.startedAtMs }, { checkout: "/hidden" },
  ]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...patch });
    await expect(recordRegistration(binding, view, checked)).rejects.toThrow();
  }
  const attempts = invoke.mock.calls.length;
  await expect(recordRegistration(binding, view, { ...checked, status: "registrationChanged", review: null })).rejects.toThrow();
  await expect(verifyRegistration(binding, { ...view, expiresAtMs: Date.now() })).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(attempts);
});

it("isolates registration approvals from retained files and the original successful cleanup receipt", async () => {
  const page = await listCheckouts(binding);
  const { items } = page;
  const item = await inspectCheckout(binding, items[1], page);
  await expect(dismissRegistration(binding, item!.review)).rejects.toThrow();
  const older = await inspectRetained(binding, items[4]);
  if (older.status !== "inspection") throw new Error();
  await expect(dismissRegistration(binding, older.review)).rejects.toThrow();
  const view = await inspectRegistration(binding, items[7]) as Inspection;
  await expect(dismissRetained(binding, view.review)).rejects.toThrow();
  const reviewed = await verifyRegistration(binding, view) as Verification;
  await inspectRetained(binding, items[4]);
  await expect(recordRegistration(binding, view, reviewed)).rejects.toThrow();
  const revisit = await inspectRegistration(binding, items[7]) as Inspection;
  expect(revisit.previousAtMs).toBeNull();
  await inspectCheckout(binding, items[1], page);
  await expect(verifyRegistration(binding, revisit)).rejects.toThrow();
});

it("requires the registration capability even if both older workflows are enabled", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-retained-open");
  expect(screen.getByTestId("fleet-checkout-open")).toBeEnabled();
  expect(query("open")).toBeNull();
  await expect(inspectRegistration(binding, (await listCheckouts(binding)).items[7])).rejects.toThrow();
});
