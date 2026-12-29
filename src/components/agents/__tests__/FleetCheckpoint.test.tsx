import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { quotaReview, validCapture, type QuotaReview, type Checkpoint } from "../../../lib/orchestration/checkpoint";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
const eventListeners = vi.hoisted(() => new Map<string, (ev: { payload: unknown }) => void>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, cb: (ev: { payload: unknown }) => void) => {
    eventListeners.set(name, cb);
    return () => {
      eventListeners.delete(name);
    };
  }),
}));

function requests(command: string) {
  return invoke.mock.calls.flatMap(([cmd, args]) => {
    const request = args?.request as Request | undefined;
    return cmd === "orchestration_request" && request?.command === command ? [request.params] : [];
  });
}

const snapshot = () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");

beforeEach(() => {
  resetOrchestrationStub();
  eventListeners.clear();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

const locale = getLocale();
const url = window.location.href;
afterEach(() => {
  cleanup();
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
});

it("keeps exact nano-USD and restores a captured tree only into a new worktree", async () => {
  const snap = await snapshot();
  snap.capabilities = ["run.tools"];
  snap.windowLabel = "main";
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    const request = args?.request as Request | undefined;
    if (request?.command === "budget.set") return { ok: true, result: request.params };
    if (request?.command === "budget.status") return { ok: true, result: {
      limitNano: "1000000001", settledNano: "100", reservedNano: "200",
      unknownNano: "300000000", resetAtMs: 1700000000000, blockReason: "orch.error.budgetResetRequired",
    } };
    if (request?.command === "checkpoint.capture") return { ok: true, result: {
      threadId: request.params.threadId, turnId: request.params.turnId,
      refName: "refs/taomni/checkpoints/" + request.params.threadId + "/" + request.params.turnId,
      treeOid: "a".repeat(40), skippedFiles: [], prunedRefs: [], includedFiles: 1, completeness: "complete",
    } };
    if (request?.command === "checkpoint.restore") return { ok: true, result: { restoredPath: "/new-tree" } };
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  const limit = await screen.findByTestId("fleet-limit");
  fireEvent.change(limit, { target: { value: "1.0000000001" } });
  expect(screen.getByTestId("fleet-budget-set")).toBeDisabled();
  fireEvent.change(limit, { target: { value: "1.000000001" } });
  fireEvent.click(screen.getByTestId("fleet-budget-set"));
  await screen.findByTestId("fleet-tools-result");
  expect(requests("budget.set")).toEqual([{ scopeKey: "run:run-billing-1", limitNano: "1000000001" }]);
  fireEvent.click(screen.getByTestId("fleet-budget-read"));
  await waitFor(() => expect(screen.getByTestId("fleet-tools-result")).toHaveTextContent(/period ended|预算周期已结束/));
  expect(screen.getByTestId("fleet-tools-result")).toHaveTextContent("0.3");
  fireEvent.click(screen.getByTestId("fleet-capture"));
  fireEvent.click(await screen.findByTestId("fleet-restore"));
  await waitFor(() => expect(screen.getByTestId("fleet-tools-result")).toHaveTextContent("/new-tree"));
  expect(requests("checkpoint.restore")).toEqual([{ repoRoot: "billing-api", treeOid: "a".repeat(40), mode: "new_worktree" }]);
});

const id = (value: string) => screen.getByTestId("fleet-checkpoint-" + value);

async function openReview() {
  window.history.replaceState({}, "", "/?fleetFixture=checkpoint-quota");
  setLocale("en");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  fireEvent.click(await screen.findByTestId("fleet-capture"));
  return screen.findByTestId("fleet-checkpoint-quota");
}

it("requires personal review of every old ref, invalidates it on cancel and uses a new turn", async () => {
  const view = await openReview();
  const [first] = requests("checkpoint.capture");
  expect(view).toHaveTextContent("50 per thread");
  expect(view).toHaveTextContent("500 per repository");
  expect(view).toHaveTextContent("refs/taomni/checkpoints/" + first.threadId + "/old-example");
  expect(view).toHaveTextContent("a".repeat(40));
  expect(view).toHaveTextContent("b".repeat(40));
  expect(id("dismiss")).toHaveFocus();
  expect(id("replace")).toBeDisabled();
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  fireEvent.click(id("consent"));
  expect(id("replace")).toBeEnabled();
  id("dismiss").focus();
  fireEvent.click(id("dismiss"));
  expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("No Git references were changed");
  expect(screen.getByTestId("fleet-capture")).toHaveFocus();
  expect(requests("checkpoint.capture")[1]).toEqual({ ...first, quotaReview: expect.any(String), confirmed: false });
  fireEvent.click(screen.getByTestId("fleet-capture"));
  await screen.findByTestId("fleet-checkpoint-consent");
  expect(id("dismiss")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(requests("checkpoint.capture")[2].turnId).not.toBe(first.turnId);
  act(() => setLocale("zh-CN"));
  expect(id("quota")).toHaveTextContent("移除后将无法通过这些引用恢复");
});

it("does not restore or resubmit a checkpoint after Git rejects a stale review", async () => {
  await openReview();
  fireEvent.click(id("consent"));
  fireEvent.click(id("replace"));
  expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Capture again for a fresh check");
  expect(screen.queryByTestId("fleet-checkpoint-quota")).toBeNull();
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  const posted = requests("checkpoint.capture");
  expect(posted).toHaveLength(2);
  expect(posted[1]).toEqual({ ...posted[0], quotaReview: expect.any(String), confirmed: true });
  expect(requests("checkpoint.restore")).toEqual([]);
});

it.each(["epoch", "lock", "task", "ownership"])("drops stale Git consent after a change of %s", async (what) => {
  await openReview();
  fireEvent.click(id("consent"));
  act(() => {
    if (what === "lock") vault.setState({ transitionPending: true });
    if (what === "epoch") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
    if (what === "ownership") fleet.setState({ windowLabel: "other" });
    if (what === "task") fleet.setState({ tasks: fleet.getState().tasks.map((item) => ({ ...item, revision: String(Number(item.revision) + 1) })) });
  });
  expect(screen.queryByTestId("fleet-checkpoint-replace")).toBeNull();
  expect(requests("checkpoint.capture")).toHaveLength(1);
});

it("validates Git object and ref identities and exact prune receipts independently", () => {
  const target = { threadId: "task-demo", turnId: "new" };
  const prefix = "refs/taomni/checkpoints/task-demo/";
  const row = { refName: prefix + "old", treeOid: "1".repeat(40), createdAtMs: Date.now() - 10000 };
  const plan: QuotaReview = { ...target, refName: prefix + "new", treeOid: "2".repeat(40),
    status: "quotaReview", review: crypto.randomUUID(), expiresAtMs: Date.now() + 30000,
    quota: 50, repoQuota: 500, candidates: [row] };
  expect(quotaReview(plan, target)).toBe(true);
  for (const patch of [{ threadId: "other" }, { treeOid: "0".repeat(40) }, { refName: prefix + "sub/new" },
    { expiresAtMs: Date.now() - 1 }, { repoQuota: 1 }, { candidates: [row, row] }, { candidates: [] },
    { candidates: [{ ...row, refName: "refs/heads/main" }] }, { candidates: [{ ...row, refName: prefix + "new" }] },
    { candidates: [{ ...row, treeOid: "HEAD" }] }, { candidates: [{ ...row, path: "unsafe" }] }]) {
    expect(quotaReview({ ...plan, ...patch }, target)).toBe(false);
  }
  const final: Checkpoint = { ...target, refName: plan.refName, treeOid: plan.treeOid, completeness: "complete",
    skippedFiles: [], prunedRefs: [row.refName], includedFiles: 12 };
  expect(validCapture(final, target, plan)).toBe(true);
  expect(validCapture(final, target)).toBe(false);
  for (const patch of [{ treeOid: "3".repeat(40) }, { turnId: "other" }, { prunedRefs: [] },
    { prunedRefs: ["refs/heads/main"] }, { skippedFiles: ["skipped"] }, { includedFiles: -1 }]) {
    expect(validCapture({ ...final, ...patch }, target, plan)).toBe(false);
  }
});

it("submits only the reviewed tree to restore and reports a changed ref without a path", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=checkpoint-quota&checkpointReceipt=1");
  setLocale("en");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  fireEvent.click(await screen.findByTestId("fleet-capture"));
  fireEvent.click(await screen.findByTestId("fleet-restore"));
  expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Capture again for a fresh check");
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  expect(requests("checkpoint.restore")).toEqual([{ repoRoot: "billing-api", treeOid: "c".repeat(40), mode: "new_worktree" }]);
});
