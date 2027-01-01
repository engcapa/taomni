import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  compareRetained, inspectRetained, keepRetained, dismissRetained, type Inspection, type Measurement,
} from "../../../lib/orchestration/retainedCheckout";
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
const actions = () => commands().filter((v) => v.type === "retained").map((v) => v.action);
const id = (key: string) => screen.getByTestId("fleet-retained-" + key);
const query = (key: string) => screen.queryByTestId("fleet-retained-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (index: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[index].value,
} });

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1");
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
  await screen.findByTestId("fleet-retained-open");
  await click("open");
  expect(id("cancel")).toHaveFocus();
}

async function prepare(index = 5) {
  select(index);
  await click("inspect");
  expect(id("cancel")).toHaveFocus();
  expect(id("compare")).toBeDisabled();
  expect(id("confirm")).not.toBeChecked();
}

async function measure(index = 5) {
  await prepare(index);
  await click("confirm");
  await click("compare");
}

it("requires two separate local decisions and rechecks the saved baseline without repeating the write", async () => {
  await open();
  expect(id("inspect")).toBeDisabled();
  await prepare();
  expect(id("evidence")).toHaveTextContent("/disposable/trees/run-billing-1/d-05");
  expect(id("evidence")).toHaveTextContent("Git has a worktree lock");
  expect(id("evidence")).toHaveTextContent("No successful removal");
  expect(id("modal")).toHaveTextContent("hidden and ignored files");
  expect(actions()).toEqual([{ type: "inspect", worktreeId: "wt-d-05" }]);
  await click("confirm");
  await click("compare");
  expect(id("cancel")).toHaveFocus();
  expect(id("outcome")).toHaveTextContent("2 · 1536 bytes");
  expect(id("outcome")).toHaveTextContent("Matches the original clean fingerprint");
  expect(id("keep")).toBeDisabled();
  expect(id("confirm")).not.toBeChecked();
  expect(actions().at(-1).type).toBe("compare");
  await click("confirm");
  await click("keep");
  expect(id("receipt")).toHaveTextContent("T-145 · wt-d-05");
  expect(id("receipt")).toHaveTextContent("Cleanup stays pending and quarantine remains");
  expect(query("modal")).toBeNull();
  await waitFor(() => expect(id("open")).toHaveFocus());
  const [, read, kept] = actions();
  expect(read).toEqual({ type: "compare", worktreeId: "wt-d-05", review: expect.any(String), confirmed: true });
  expect(kept).toEqual({ type: "keep", worktreeId: "wt-d-05", review: expect.any(String), confirmed: true });
  expect(read.review).not.toBe(kept.review);
  expect(JSON.stringify(commands())).not.toMatch(/disposable|\.txt|refs\/heads/);
  await click("open");
  await measure();
  expect(id("evidence")).toHaveTextContent("Baseline recorded");
  expect(id("outcome")).toHaveTextContent("saved file attributes still match");
  expect(query("keep")).toBeNull();
  expect(query("confirm")).toBeNull();
  await click("back");
  expect(query("evidence")).toBeNull();
  expect(actions().filter((v) => v.type === "keep")).toHaveLength(1);
});

it("offers an actionable reason and no original path when the source cannot be trusted", async () => {
  await open();
  for (const [index, reason] of [
    [1, "no quarantine record"], [2, "Review checkout cleanup"], [3, "missing or unreadable"],
    [4, "absence record already exists"], [8, "without removing lock files"],
  ] as const) {
    select(index);
    await click("inspect");
    expect(id("block")).toHaveTextContent(reason);
    expect(id("modal")).not.toHaveTextContent("disposable");
    expect(query("compare")).toBeNull();
    expect(query("keep")).toBeNull();
  }
  expect(actions().every((entry) => entry.type === "inspect")).toBe(true);
  await click("next");
  expect(commands().at(-1)).toEqual({ type: "list", after: "wt-d-10" });
  expect(query("block")).toBeNull();
  select(1);
  await click("inspect");
  expect(id("block")).toHaveTextContent("verify the absence separately");
  await click("cancel");
  expect(query("modal")).toBeNull();
});

it("never keeps an incomplete scan or a different fingerprint, also in Chinese", async () => {
  await open();
  await measure(7);
  expect(id("block")).toHaveTextContent("special file prevents a complete read");
  expect(query("evidence")).toBeNull();
  expect(query("outcome")).toBeNull();
  expect(query("keep")).toBeNull();
  act(() => setLocale("zh-CN"));
  await measure(6);
  expect(id("outcome")).toHaveTextContent("干净状态指纹不符");
  expect(query("keep")).toBeNull();
  expect(query("confirm")).toBeNull();
  await click("back");
  await measure();
  expect(id("keep")).toHaveTextContent("登记本机保全基准");
  await click("cancel");
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((entry) => entry.type === "keep")).toBe(false);
  expect(query("receipt")).toBeNull();
});

it("revokes compare and keep when the owner changes subscription, locks or leaves the original run", async () => {
  await open();
  await prepare();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  await click("open");
  await measure();
  act(() => vault.setState({ transitionPending: true }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  act(() => vault.setState({ transitionPending: false, securityEpoch: 3 }));
  // Unlock replaces the private subscription. A click here must never
  // borrow the previous session's still-visible list.
  expect(fleet.getState().loading).toBe(true);
  expect(query("open")).toBeNull();
  await waitFor(() => expect(fleet.getState().loading).toBe(false));
  expect(fleet.getState().subscriptionId).not.toBe("replacement");
  expect(id("open")).toBeEnabled();
  await click("open");
  await prepare();
  act(() => fleet.setState({ capabilities: ["worktree.recovery"] }));
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("fleet-checkout-open")).toBeEnabled();
  expect(actions().at(-1).type).toBe("dismiss");
  act(() => fleet.setState({ capabilities: ["worktree.recovery", "worktree.retained"] }));
  await click("open");
  await measure();
  act(() => fleet.setState({ runs: [] }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().filter((entry) => entry.type === "keep")).toHaveLength(0);
});

it("cancels a blocked comparison by its original ticket and discards its late response", async () => {
  await open();
  await prepare();
  await click("confirm");
  let finish!: () => void;
  const delay = new Promise<void>((done) => { finish = done; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await delay;
    return invokeOrchestration(cmd, args);
  });
  await click("compare");
  expect(id("compare")).toBeDisabled();
  expect(id("cancel")).toBeEnabled();
  await click("cancel");
  const [, read, cancelled] = actions();
  expect(cancelled).toEqual({ type: "dismiss", review: read.review });
  expect(query("modal")).toBeNull();
  await click("open");
  await prepare(6);
  await act(async () => finish());
  expect(id("evidence")).toHaveTextContent("d-06");
  expect(query("outcome")).toBeNull();
  expect(query("receipt")).toBeNull();
  expect(query("error")).toBeNull();
  expect(id("compare")).toBeDisabled();
});

it("invalidates a past deadline and requires a fresh inspection", async () => {
  await open();
  vi.useFakeTimers();
  await measure();
  await click("confirm");
  expect(id("keep")).toBeEnabled();
  act(() => { vi.advanceTimersByTime(60001); });
  expect(id("expired")).toHaveTextContent("review expired");
  expect(id("confirm")).toBeDisabled();
  expect(id("keep")).toBeDisabled();
  await click("back");
  expect(actions().at(-1).type).toBe("dismiss");
  await prepare();
  expect(query("expired")).toBeNull();
});

it("does not retry after an invalid receipt and reads back the original decision", async () => {
  await open();
  await measure();
  await click("confirm");
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), cleanupPending: false,
  }));
  await click("keep");
  expect(query("receipt")).toBeNull();
  expect(id("error")).toHaveTextContent("Could not confirm");
  await click("open");
  await measure();
  expect(id("evidence")).toHaveTextContent("Baseline recorded");
  expect(query("keep")).toBeNull();
  expect(actions().filter((entry) => entry.type === "keep")).toHaveLength(1);
});

it("handles a malformed inspection or unknown reason without rendering untrusted fields", async () => {
  await open();
  select(5);
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), extra: "/private/never",
  }));
  await click("inspect");
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(screen.queryByText(/private\/never/)).toBeNull();
  await click("open");
  select(5);
  invoke.mockResolvedValueOnce({ ...binding, status: "protected", reason: "dangerous", worktreeId: "wt-d-05" });
  await click("inspect");
  expect(id("error")).toHaveTextContent("could not be verified");
  expect(query("block")).toBeNull();
});

it("rejects different runs, aliases, overclaims, stale reviews, count mismatches and reused cleanup decisions", async () => {
  const list = await listCheckouts(binding);
  const selected = list.items[4];
  const view = await inspectRetained(binding, selected) as Inspection;
  for (const patch of [
    { generation: "different" }, { runId: "other" }, { review: "abc" }, { gitLocked: 1 }, { quarantined: false },
    { dispatchId: "different" }, { worktreeId: "wt-other" }, { taskId: "other" }, { limitEntries: 129 },
    { repoRoot: "/disposable" }, { checkout: "/x/../y/run-billing-1/d-05" }, { repoRoot: "/bad\u202epath" },
    { branch: "taomni/a.lock" }, { head: "0".repeat(40) }, { previousAtMs: Date.now() + 99999 }, { extra: "raw" },
  ]) {
    invoke.mockResolvedValueOnce({ ...view, ...patch });
    await expect(inspectRetained(binding, selected)).rejects.toThrow();
  }
  const measured = await compareRetained(binding, view) as Measurement;
  for (const patch of [
    { review: view.review }, { inspection: measured.review }, { previousAtMs: 1 },
    { gitLocked: false }, { files: 129 }, { bytes: 16777217 }, { bytes: -1 }, { files: 0 },
    { status: "same", review: null }, { status: "lockChanged", review: null }, { status: "different" }, { expiresAtMs: view.expiresAtMs + 1 },
    { path: "extra" }, { generation: "different" }, { status: "attributesChanged", review: null },
  ]) {
    invoke.mockResolvedValueOnce({ ...measured, ...patch });
    await expect(compareRetained(binding, view)).rejects.toThrow();
  }
  const receipt = await keepRetained(binding, view, measured);
  for (const patch of [
    { filesChanged: true }, { cleanupPending: false }, { quarantined: false }, { files: 1 },
    { bytes: 100 }, { review: view.review }, { gitLocked: false }, { recordedAtMs: view.expiresAtMs },
    { taskId: "other" }, { worktreeId: "wt-d-06" }, { dispatchId: "other" }, { status: "removed" },
  ]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...patch });
    await expect(keepRetained(binding, view, measured)).rejects.toThrow();
  }
  const attempts = invoke.mock.calls.length;
  await expect(keepRetained(binding, view, { ...measured, status: "different", review: null })).rejects.toThrow();
  await expect(compareRetained(binding, { ...view, expiresAtMs: Date.now() })).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(attempts);
  const prior = await inspectCheckout(binding, list.items[1], list);
  await expect(dismissRetained(binding, prior!.review)).rejects.toThrow();
  const recheck = await inspectRetained(binding, selected) as Inspection;
  await inspectCheckout(binding, list.items[1], list);
  await expect(compareRetained(binding, recheck)).rejects.toThrow();
});

it("discards a pending local inspection while refreshing even when the same subscription is reused", async () => {
  await open();
  await measure();
  const original = fleet.getState().subscriptionId;
  const latest = actions().at(-1);
  expect(id("keep")).toBeDisabled();
  act(() => fleet.setState({ loading: true }));
  expect(query("modal")).toBeNull();
  expect(query("open")).toBeNull();
  const dismissal = actions().at(-1);
  expect(dismissal.type).toBe("dismiss");
  expect(dismissal.review).not.toBe(latest.review);
  act(() => fleet.setState({ loading: false, subscriptionId: original }));
  expect(id("open")).toBeEnabled();
  await click("open");
  expect(id("inspect")).toBeDisabled();
  expect(query("outcome")).toBeNull();
  expect(query("keep")).toBeNull();
  expect(actions().some((v) => v.type === "keep")).toBe(false);
});

const checkpointActions = () => commands().filter((v) => v.type === "retainedTree").map((v) => v.action);
function allowCheckpoint() {
  window.history.replaceState({}, "", window.location.href + "&retainedTree=1&unregistered=1");
}

it("offers the separate checkpoint only for the new capability and resets an existing selection", async () => {
  await open();
  expect(query("tree")).toBeNull();
  await click("cancel");
  cleanup();
  allowCheckpoint();
  await open();
  expect(id("tree")).not.toBeChecked();
  select(5);
  expect(id("inspect")).toBeEnabled();
  await click("tree");
  expect(id("inspect")).toBeDisabled();
  expect(id("choice")).toHaveValue("");
  expect(id("tree-scope")).toHaveTextContent("original checkout already had changes");
  select(7);
  await click("inspect");
  expect(id("block")).toHaveTextContent("could not be verified");
  expect(query("evidence")).toBeNull();
  await click("tree");
  expect(query("block")).toBeNull();
  expect(id("inspect")).toBeDisabled();
  expect(actions()).toHaveLength(0);
});

it("separates the dirty publication from a clean fingerprint and preserves one local observation", async () => {
  allowCheckpoint();
  await open();
  await click("tree");
  await prepare();
  expect(query("tree")).toBeNull();
  expect(id("tree-date")).toHaveTextContent("does not verify Git status");
  expect(id("modal")).toHaveTextContent("128 entries, 12 levels or 16 MiB");
  await click("confirm");
  await click("compare");
  expect(id("outcome")).toHaveTextContent("raw file tree matches");
  expect(query("link-evidence")).toBeNull();
  expect(id("confirm")).not.toBeChecked();
  expect(id("keep")).toBeDisabled();
  await click("confirm");
  await click("keep");
  expect(id("receipt")).toHaveTextContent("Git status remains unverified");
  await waitFor(() => expect(id("open")).toHaveFocus());
  const [first, read, saved] = checkpointActions();
  expect(first).toEqual({ type: "inspect", worktreeId: "wt-d-05" });
  for (const op of [read, saved]) expect(op).toEqual({
    type: op === read ? "compare" : "keep", worktreeId: "wt-d-05", review: expect.any(String), confirmed: true,
  });
  expect(read.review).not.toBe(saved.review);
  expect(actions()).toHaveLength(0);
  await click("open");
  await measure();
  expect(id("outcome")).toHaveTextContent("recorded file attributes still match");
  expect(query("confirm")).toBeNull();
  expect(query("keep")).toBeNull();
  await click("back");
  await click("tree");
  select(5);
  await click("inspect");
  expect(id("block")).toHaveTextContent("could not be verified");
  expect(query("compare")).toBeNull();
  expect(checkpointActions().filter((v) => v.type === "keep")).toHaveLength(1);
});

it("keeps omitted directories distinct from an explained match and offers no decision in Chinese", async () => {
  allowCheckpoint();
  act(() => setLocale("zh-CN"));
  await open();
  await click("tree");
  await measure(6);
  expect(id("tree-empty")).toHaveTextContent("2 个 Git 无法记录的空目录");
  expect(id("outcome")).toHaveTextContent("文件树无法确认相符");
  expect(query("keep")).toBeNull();
  expect(query("confirm")).toBeNull();
  expect(query("link-evidence")).toBeNull();
  await click("cancel");
  expect(checkpointActions().map((v) => v.type)).toEqual(["inspect", "compare"]);
});


it("withdraws the tree approval on losing capability and ignores late responses across windows", async () => {
  allowCheckpoint();
  await open();
  await click("tree");
  await prepare();
  await click("confirm");
  let resume!: () => void;
  const wait = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await wait;
    return invokeOrchestration(cmd, args);
  });
  await click("compare");
  expect(id("compare")).toBeDisabled();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "worktree.retainedTree") }));
  const [, read, dismissed] = checkpointActions();
  expect(dismissed).toEqual({ type: "dismiss", review: read.review });
  expect(query("modal")).toBeNull();
  await click("open");
  await prepare();
  await act(async () => resume());
  expect(query("tree-date")).toBeNull();
  expect(query("outcome")).toBeNull();
  expect(id("compare")).toBeDisabled();
  expect(query("error")).toBeNull();
  act(() => vault.setState({ requiresUnlock: true, securityEpoch: 3 }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
});

it("rejects transferred approval identities, substituted checkpoint dates, extra Git claims and broken receipts", async () => {
  allowCheckpoint();
  const item = (await listCheckouts(binding)).items[4];
  const view = await inspectRetained(binding, item, true) as Inspection;
  for (const patch of [
    { gitStatusChecked: true }, { checkpointAtMs: view.startedAtMs + 1 }, { checkpointAtMs: "yesterday" },
    { branch: "main" }, { extra: "raw" }, { checkpointAtMs: 0 },
  ]) {
    invoke.mockResolvedValueOnce({ ...view, ...patch });
    await expect(inspectRetained(binding, item, true)).rejects.toThrow();
  }
  const calls = invoke.mock.calls.length;
  await expect(compareRetained(binding, view)).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(calls);
  const measured = await compareRetained(binding, view, true) as Measurement;
  for (const patch of [
    { gitStatusChecked: true }, { checkpointAtMs: view.startedAtMs }, { omittedDirectories: 0.5 },
    { omittedDirectories: -1 }, { omittedDirectories: 1 }, { status: "different", omittedDirectories: 127, review: null },
    { gitLocked: false }, { files: 129 }, { status: "same", review: null }, { review: view.review },
  ]) {
    invoke.mockResolvedValueOnce({ ...measured, ...patch });
    await expect(compareRetained(binding, view, true)).rejects.toThrow();
  }
  const receipt = await keepRetained(binding, view, measured, true);
  for (const patch of [
    { gitStatusChecked: true }, { checkpointAtMs: view.startedAtMs }, { filesChanged: true },
    { quarantined: false }, { cleanupPending: false }, { taskId: "other" }, { linked: true },
  ]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...patch });
    await expect(keepRetained(binding, view, measured, true)).rejects.toThrow();
  }
  const attempts = invoke.mock.calls.length;
  await expect(keepRetained(binding, view, measured)).rejects.toThrow();
  await expect(keepRetained(binding, view, { ...measured, omittedDirectories: 2 }, true)).rejects.toThrow();
  await expect(compareRetained(binding, { ...view, expiresAtMs: Date.now() }, true)).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(attempts);
});
