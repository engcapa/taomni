import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { compareIndex, dismissIndex, inspectIndex, type IndexInspection, type IndexReport } from "../../../lib/orchestration/retainedIndex";
import { compareRetained, dismissRetained } from "../../../lib/orchestration/retainedCheckout";
import { listCheckouts } from "../../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const binding = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const url = location.href;
const locale = getLocale();
const fixture = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1";
const endpoint = "orchestration_artifact_retirement";
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request.command.operation);
const actions = () => commands().filter((op) => op.type === "retainedIndex").map((op) => op.action);
const id = (key: string) => screen.getByTestId("fleet-staging-" + key);
const query = (key: string) => screen.queryByTestId("fleet-staging-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (n: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[n].value,
} });

beforeEach(() => {
  window.history.replaceState({}, "", fixture + "&retainedIndex=1");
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
  await screen.findByTestId("fleet-staging-open");
  await click("open");
  expect(id("cancel")).toHaveFocus();
  expect(id("inspect")).toBeDisabled();
}

async function prepare(index = 5) {
  select(index);
  await click("inspect");
  expect(id("cancel")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(id("compare")).toBeDisabled();
  expect(query("report")).toBeNull();
}

async function compare(index = 5) {
  await prepare(index);
  await click("consent");
  await click("compare");
}

it("shows a separate read-only comparison and distinguishes current disk, current stage and historical evidence", async () => {
  await open();
  expect(screen.getByTestId("fleet-checkout-open")).toBeDisabled();
  expect(screen.getByTestId("fleet-retained-open")).toBeDisabled();
  await prepare();
  expect(id("source")).toHaveTextContent("/disposable/trees/run-billing-1/d-05");
  expect(id("source")).toHaveTextContent("Git has a worktree lock");
  expect(id("hold")).toHaveTextContent("both staged and later changes");
  expect(id("baseline")).toHaveTextContent("digests only");
  expect(id("modal")).toHaveTextContent("128 KiB");
  expect(id("modal")).toHaveTextContent("hidden and ignored files");
  expect(actions()).toEqual([{ type: "inspect", worktreeId: "wt-d-05" }]);
  await click("consent");
  await click("compare");
  expect(id("cancel")).toHaveFocus();
  expect(id("original")).toHaveTextContent("match the record from publication");
  expect(id("published")).toHaveTextContent("differs from the published");
  expect(id("disk")).toHaveTextContent("match the published tree");
  expect(id("counts")).toHaveTextContent("Only on disk · 2");
  expect(id("counts")).toHaveTextContent("Only in the index · 1");
  expect(id("counts")).toHaveTextContent("Different executable flag only · 1");
  expect(id("report")).toHaveTextContent("Cleanup remains blocked");
  expect(query("compare")).toBeNull();
  expect(query("consent")).toBeNull();
  expect(screen.queryByTestId("fleet-retained-keep")).toBeNull();
  expect(actions().at(-1)).toEqual({ type: "compare", worktreeId: "wt-d-05", review: expect.any(String), confirmed: true });
  expect(JSON.stringify(commands())).not.toMatch(/disposable|\.txt|refs\/heads|guide|indexScope/);
  await click("cancel");
  await waitFor(() => expect(id("open")).toHaveFocus());
  expect(actions().map((a) => a.type)).toEqual(["inspect", "compare"]);
});

it("keeps older staging unknown and explains changed staging separately in both languages", async () => {
  await open();
  await compare(6);
  expect(query("hold")).toBeNull();
  expect(id("original")).toHaveTextContent("original staging state is unknown");
  expect(id("published")).toHaveTextContent("matches the published");
  expect(id("counts")).toHaveTextContent("Same bytes and executable flag · 4");
  await click("back");
  act(() => setLocale("zh-CN"));
  await compare(7);
  expect(id("hold")).toHaveTextContent("原变更记录有歧义");
  expect(id("original")).toHaveTextContent("与原暂存记录不同");
  expect(id("published")).toHaveTextContent("与原发布文件树一致");
  expect(id("disk")).toHaveTextContent("磁盘原始文件树未能匹配");
  expect(id("report")).toHaveTextContent("1 个空目录");
  expect(actions().every((a) => a.type === "inspect" || a.type === "compare")).toBe(true);
});

it("only reads after consent and explains missing history, unsupported index data and pagination", async () => {
  await open();
  select(3);
  await click("inspect");
  expect(id("block")).toHaveTextContent("missing or unreadable");
  expect(query("source")).toBeNull();
  await compare(8);
  expect(id("block")).toHaveTextContent("index format");
  expect(query("source")).toBeNull();
  expect(query("report")).toBeNull();
  await click("next");
  expect(id("inspect")).toBeDisabled();
  select(1);
  await click("inspect");
  expect(id("block")).toHaveTextContent("verify the absence separately");
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(1);
});

it("revokes the exact original index ticket on back, cancellation or lost permission", async () => {
  await open();
  await prepare();
  await click("consent");
  await click("back");
  expect(actions().at(-1).type).toBe("dismiss");
  await prepare();
  await click("cancel");
  const cancelled = actions().at(-1);
  expect(cancelled.type).toBe("dismiss");
  expect(cancelled.review).not.toBe(actions()[1].review);
  await click("open");
  await prepare();
  act(() => fleet.setState({ capabilities: ["worktree.recovery", "worktree.retained", "worktree.retainedTree"] }));
  expect(query("open")).toBeNull();
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(commands().some((op) => op.type === "retainedTree")).toBe(false);
  expect(actions().some((action) => action.type === "compare")).toBe(false);
});

it("clears consent and revokes the owner ticket across a Vault transition", async () => {
  await open();
  await prepare();
  await click("consent");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((a) => a.type === "compare")).toBe(false);
});

it("cancels a pending read and discards its late response without issuing a second request", async () => {
  await open();
  await prepare();
  await click("consent");
  let unblock!: () => void;
  const waiting = new Promise<void>((resolve) => { unblock = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await waiting;
    return invokeOrchestration(cmd, args);
  });
  await click("compare");
  expect(id("compare")).toBeDisabled();
  expect(id("cancel")).toBeEnabled();
  await click("cancel");
  expect(actions().at(-1)).toEqual({ type: "dismiss", review: actions()[1].review });
  await act(async () => unblock());
  expect(query("modal")).toBeNull();
  expect(query("report")).toBeNull();
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(1);
});

it("expires the displayed original ticket without submitting a stale comparison", async () => {
  await open();
  vi.useFakeTimers();
  await prepare();
  await click("consent");
  act(() => { vi.advanceTimersByTime(61000); });
  expect(id("expired")).toBeVisible();
  expect(id("compare")).toBeDisabled();
  expect(id("consent")).not.toBeChecked();
  await click("cancel");
  expect(actions().at(-1).type).toBe("dismiss");
});

it("does not upgrade the previous retained-tree capability or any detached inventory", async () => {
  window.history.replaceState({}, "", fixture);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-retained-open");
  expect(query("open")).toBeNull();
  act(() => fleet.setState({ windowLabel: "detached", capabilities: ["worktree.retainedIndex"] }));
  expect(query("open")).toBeNull();
});

async function inspected() {
  const row = (await listCheckouts(binding)).items[4];
  const result = await inspectIndex(binding, row);
  if (result.status !== "inspection") throw new Error();
  return { row, result };
}

it("refuses borrowed review types, another original owner, expanded limits or an unsigned disclosure", async () => {
  const { row, result } = await inspected();
  await expect(dismissRetained(binding, result.review, true)).rejects.toThrow();
  await expect(compareRetained(binding, result, true)).rejects.toThrow();
  for (const patch of [{ worktreeId: "wt-d-02" }, { runId: "other" }, { taskId: "T-144" }, { generation: "next" },
    { gitStatusChecked: true }, { checkpointAtMs: result.startedAtMs + 1 }, { checkout: "/other" }, { stage: "raw" },
    { indexScope: null }, { indexScope: { ...result.indexScope, hold: "unknown" } },
    { indexScope: { ...result.indexScope, recorded: null } }, { indexScope: { ...result.indexScope, limitBytes: 131073 } }]) {
    invoke.mockResolvedValueOnce({ ...result, ...patch });
    await expect(inspectIndex(binding, row)).rejects.toThrow();
  }
  await dismissIndex(binding, result.review);
  await expect(compareIndex(binding, result)).rejects.toThrow();
});

it("validates every staged count, publication, timing, original evidence and operation binding", async () => {
  const { result } = await inspected();
  const response = await compareIndex(binding, result);
  if (response.status !== "indexReport") throw new Error();
  const { staging } = response;
  const patch = async (replacement: unknown) => {
    invoke.mockResolvedValueOnce(replacement);
    await expect(compareIndex(binding, result)).rejects.toThrow();
  };
  for (const change of [{ worktreeId: "wt-d-06" }, { generation: "other" }, { inspection: "other" }, { review: result.review },
    { expiresAtMs: result.expiresAtMs + 1 }, { comparedAtMs: 1 }, { files: 5 }, { bytes: 16777217 }, { status: "kept" },
    { previousAtMs: 7 }, { checkpointAtMs: 7 }, { gitLocked: false }, { gitStatusChecked: true }, { quarantined: false },
    { indexScope: { ...result.indexScope, hold: null } }, { paths: ["secret"] }]) {
    await patch({ ...response, ...change });
  }
  for (const change of [{ entries: 4 }, { entries: 200 }, { original: "unavailable" }, { original: "rewritten" },
    { stagingMatchesPublished: true }, { diskMatchesPublished: null }, { body: "extra" }]) {
    await patch({ ...response, staging: { ...staging, ...change } });
  }
  for (const change of [{ unchanged: -1 }, { modeOnly: 1.5 }, { indexOnly: 2 }, { diskOnly: null }, { alias: 1 }]) {
    await patch({ ...response, staging: { ...staging, counts: { ...staging.counts, ...change } } });
  }
  expect(actions().every((action) => !["keep", "apply"].includes(action.type))).toBe(true);
});

it("prevents a reply with supplied paths from becoming an accepted report or a keep operation", async () => {
  await open();
  await prepare();
  await click("consent");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const original = await invokeOrchestration(cmd, args) as IndexReport;
    return { ...original, paths: ["private.txt"] };
  });
  await click("compare");
  expect(query("report")).toBeNull();
  expect(id("error")).toHaveTextContent("original approval or evidence changed");
  expect(actions().filter((action) => action.type === "keep")).toHaveLength(0);
});

it("refuses a tampered source before sending any comparison command", async () => {
  const { result } = await inspected();
  const forged: IndexInspection = { ...result, indexScope: { ...result.indexScope, limitBytes: 131072 } };
  await expect(compareIndex(binding, { ...forged, checkout: forged.repoRoot })).rejects.toThrow();
  await expect(compareIndex(binding, { ...forged, expiresAtMs: 1 })).rejects.toThrow();
  expect(actions().filter((a) => a.type === "compare")).toHaveLength(0);
});
