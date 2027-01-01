import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { quotaReview, validCapture, type QuotaReview, type Checkpoint } from "../../../lib/orchestration/checkpoint";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { requestId: string; command: string; params: Record<string, unknown> };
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
    if (request?.command === "budget.set") return { ok: true, requestId: request.requestId, result: request.params };
    if (request?.command === "budget.status") return { ok: true, requestId: request.requestId, result: {
      scopeKey: request.params.scopeKey, limitNano: "1000000001", settledNano: "100", reservedNano: "200",
      unknownNano: "300000000", resetAtMs: 1700000000000, blockReason: "orch.error.budgetResetRequired",
    } };
    if (request?.command === "checkpoint.capture") return { ok: true, requestId: request.requestId, result: {
      threadId: request.params.threadId, turnId: request.params.turnId,
      refName: "refs/taomni/checkpoints/" + request.params.threadId + "/" + request.params.turnId,
      treeOid: "a".repeat(40), skippedFiles: [], prunedRefs: [], includedFiles: 1, completeness: "complete",
    } };
    if (request?.command === "checkpoint.restore") return { ok: true, requestId: request.requestId, result: { restoredPath: "/new-tree" } };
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
  const restore = await screen.findByTestId("fleet-restore");
  restore.focus();
  fireEvent.click(restore);
  expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Capture again for a fresh check");
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  expect(requests("checkpoint.restore")).toEqual([{ repoRoot: "billing-api", treeOid: "c".repeat(40), mode: "new_worktree" }]);
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  expect(screen.getByTestId("fleet-capture")).toHaveFocus();
  fireEvent.click(screen.getByTestId("fleet-capture"));
  expect(await screen.findByTestId("fleet-restore")).toBeEnabled();
  expect(screen.queryByTestId("fleet-tools-error")).toBeNull();
});

function changeAccess(kind: string) {
  const { subscriptionId, capabilities, tasks, runs, selectedTaskId } = fleet.getState();
  const selected = tasks.find((item) => item.id === selectedTaskId)!;
  if (kind === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (kind === "vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  } else if (kind === "subscription") {
    fleet.setState({ subscriptionId: "different-owner" });
    fleet.setState({ subscriptionId });
  } else if (kind === "capability") {
    fleet.setState({ capabilities: capabilities.filter((item) => item !== "run.tools") });
    fleet.setState({ capabilities });
  } else if (kind === "selected") {
    fleet.setState({ selectedTaskId: null });
    fleet.setState({ selectedTaskId });
  } else if (kind === "repository" || kind === "policy") {
    const patch = kind === "repository" ? { projectId: "another-project" } : { policyVersion: "changed" };
    fleet.setState({ runs: runs.map((row) => row.id === selected.runId ? { ...row, ...patch } : row) });
    fleet.setState({ runs });
  } else {
    const patch = kind === "revision" ? { revision: "12345" } : { activeDispatchId: "other-dispatch" };
    fleet.setState({ tasks: kind === "duplicate" ? [...tasks, selected]
      : tasks.map((row) => row === selected ? { ...row, ...patch } : row) });
    fleet.setState({ tasks });
  }
}

it.each(["hidden", "vault", "subscription", "capability", "selected", "repository", "policy", "revision", "duplicate", "dispatch"])(
  "requires a fresh quota decision after a transient change of %s", async (kind) => {
    await openReview();
    fireEvent.click(id("consent"));
    const action = id("replace");
    act(() => {
      changeAccess(kind);
      action.click();
    });
    expect(requests("checkpoint.capture")).toHaveLength(1);
    expect(screen.queryByTestId("fleet-checkpoint-quota")).toBeNull();
    fireEvent.click(screen.getByTestId("fleet-capture"));
    await screen.findByTestId("fleet-checkpoint-consent");
    expect(id("consent")).not.toBeChecked();
    expect(id("dismiss")).toHaveFocus();
    const [original, fresh] = requests("checkpoint.capture");
    expect(fresh.turnId).not.toBe(original.turnId);
    expect(fresh).not.toHaveProperty("quotaReview");
  },
);

it("retains a confirmed review through unrelated progress on another task", async () => {
  await openReview();
  fireEvent.click(id("consent"));
  const { selectedTaskId, tasks } = fleet.getState();
  act(() => fleet.setState({ tasks: tasks.map((task) => task.id === selectedTaskId ? { ...task }
    : { ...task, progressNote: "working" }) }));
  expect(id("replace")).toBeEnabled();
  fireEvent.click(id("dismiss"));
  expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("No Git references were changed");
});

async function openReceipt(mode = "1") {
  window.history.replaceState({}, "", "/?fleetFixture=checkpoint-quota&checkpointReceipt=" + mode);
  setLocale("en");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  fireEvent.click(await screen.findByTestId("fleet-capture"));
  return screen.findByTestId("fleet-restore");
}

it("withdraws a captured tree and its result even when the capability immediately returns", async () => {
  const action = await openReceipt();
  act(() => {
    changeAccess("capability");
    action.click();
  });
  expect(requests("checkpoint.restore")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
});

it("clears the private restore path on a subscription change without clearing a later budget result", async () => {
  const action = await openReceipt();
  invoke.mockImplementation(async (cmd, args) => {
    const req = args?.request as Request | undefined;
    if (req?.command === "checkpoint.restore") {
      return { ok: true, requestId: req.requestId, result: { restoredPath: "/private/checkout" } };
    }
    if (req?.command === "budget.set") return { ok: true, requestId: req.requestId, result: req.params };
    return invokeOrchestration(cmd, args);
  });
  fireEvent.click(action);
  expect(await screen.findByTestId("fleet-tools-result")).toHaveTextContent("/private/checkout");
  act(() => changeAccess("subscription"));
  expect(screen.queryByText(/private\/checkout/)).toBeNull();
  fireEvent.change(screen.getByTestId("fleet-limit"), { target: { value: "2.5" } });
  fireEvent.click(screen.getByTestId("fleet-budget-set"));
  const message = await screen.findByTestId("fleet-tools-result");
  act(() => changeAccess("capability"));
  expect(message).toBeInTheDocument();
});

it.each(["checkpoint.capture", "checkpoint.restore"])("does not display a late %s reply after a Vault transition", async (command) => {
  window.history.replaceState({}, "", "/?fleetFixture=checkpoint-quota&checkpointReceipt=1");
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const req = args?.request as Request | undefined;
    if (req?.command === command) {
      await gate;
      if (command === "checkpoint.restore") {
        return { ok: true, requestId: req.requestId, result: { restoredPath: "/private/checkout" } };
      }
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  const capture = await screen.findByTestId("fleet-capture");
  fireEvent.click(capture);
  const pending = command === "checkpoint.capture" ? capture : await screen.findByTestId("fleet-restore");
  if (pending !== capture) fireEvent.click(pending);
  const busy = pending.getAttribute("aria-busy");
  await act(async () => {
    changeAccess("vault");
    finish();
    await gate;
  });
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  expect(screen.queryByTestId("fleet-tools-error")).toBeNull();
  expect(screen.queryByTestId("fleet-checkpoint-coverage")).toBeNull();
  expect(requests(command)).toHaveLength(1);
  expect(busy).toBe("true");
  expect(screen.getByTestId("fleet-capture")).toBeEnabled();
});

it.each(["capture", "restore", "payload", "ambiguous"])("refuses a substituted %s receipt", async (stage) => {
  window.history.replaceState({}, "", "/?fleetFixture=checkpoint-quota&checkpointReceipt=1");
  setLocale("en");
  invoke.mockImplementation(async (cmd, args) => {
    const req = args?.request as Request | undefined;
    if (req?.command === "checkpoint.capture" && stage === "capture") {
      const reply = await invokeOrchestration<Record<string, unknown>>(cmd, args);
      return { ...reply, requestId: "previous-capture" };
    }
    if (req?.command === "checkpoint.restore") {
      return { ok: true, requestId: stage === "restore" ? "previous-restore" : req.requestId,
        ...(stage === "ambiguous" && { error: { messageKey: "orch.error.checkpointChanged" } }),
        result: { restoredPath: "/private/checkout", ...(stage === "payload" && { other: true }) } };
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  fireEvent.click(await screen.findByTestId("fleet-capture"));
  if (stage !== "capture") fireEvent.click(await screen.findByTestId("fleet-restore"));
  await waitFor(() => expect(screen.getByTestId("fleet-capture")).toBeEnabled());
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  expect(screen.getByTestId("fleet-tools-error")).toHaveTextContent("could not be verified");
  if (stage === "capture") expect(screen.queryByTestId("fleet-checkpoint-coverage")).toBeNull();
  else expect(id("coverage")).toHaveTextContent("Original capture only");
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
});

// A committed checkpoint emits a delta. A generic resubscribe would
// immediately revoke the capture whose receipt the operator needs.
it.each(["event-first", "reply-first", "conflict", "wrong-tree", "wrong-skips", "wrong-candidates", "other-turn", "gap", "mixed", "redacted", "wrong-id", "repeated"])(
  "keeps a new checkout available only for its own contiguous publication event (%s)", async (variant) => {
    const mode = variant === "wrong-skips" || variant === "wrong-candidates" ? "partial" : "1";
    window.history.replaceState({}, "", "/?fleetFixture=checkpoint-quota&checkpointReceipt=" + mode);
    let published: Checkpoint | undefined;
    let emitted = false;
    const sync = () => fleet.getState().syncEventsSince();
    invoke.mockImplementation(async (cmd, args) => {
      const req = args?.request as Request | undefined;
      if (req?.command === "checkpoint.capture") {
        const reply = await invokeOrchestration<{ result: Checkpoint }>(cmd, args);
        published = reply.result;
        if (variant === "event-first" || variant === "conflict") {
          await sync();
          expect(screen.queryByTestId("fleet-restore")).toBeNull();
          if (variant === "conflict") return { ...reply, result: { ...published, treeOid: "6".repeat(40) } };
        }
        return reply;
      }
      if (req?.command === "events.since" && published && (!emitted || variant === "repeated")) {
        emitted = true;
        const { generation, watermarkSeq } = fleet.getState();
        const first = BigInt(watermarkSeq) + (variant === "gap" ? 2n : 1n);
        const projection = { ...published };
        if (variant === "wrong-tree") projection.treeOid = "8".repeat(40);
        if (variant === "wrong-skips") projection.skippedFiles = ["symlink:src/main.ts", ...published.skippedFiles.slice(1)];
        if (variant === "wrong-candidates") projection.includedFiles++;
        if (variant === "other-turn") {
          projection.turnId = crypto.randomUUID();
          projection.refName = "refs/taomni/checkpoints/" + projection.threadId + "/" + projection.turnId;
        }
        const event = {
          seq: String(first), generation, runId: null, entityId: published.threadId, revision: "1",
          eventType: "checkpoint.captured", createdAtMs: Date.now(), projection,
        };
        const events = [variant === "redacted" ? { ...event, eventType: "projection.invalidated", projection: null } : event];
        if (variant === "mixed") events.push({ ...event, eventType: "task.updated", seq: String(first + 1n) });
        return { ok: true, requestId: variant === "wrong-id" ? "other" : req.requestId,
          seq: events[events.length - 1].seq, result: { events } };
      }
      return invokeOrchestration(cmd, args);
    });
    render(<AgentsPlatformView />);
    fireEvent.click(await screen.findByTestId("fleet-run-tools"));
    const button = await screen.findByTestId("fleet-capture");
    const before = fleet.getState();
    const subscriptions = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_subscribe").length;
    const starting = subscriptions();
    await act(async () => { fireEvent.click(button); });
    expect(published).toBeDefined();
    if (variant === "conflict") {
      expect(emitted).toBe(true);
      expect(subscriptions()).toBe(starting);
      expect(screen.queryByTestId("fleet-restore")).toBeNull();
      expect(screen.getByTestId("fleet-tools-error")).toBeInTheDocument();
      expect(requests("checkpoint.restore")).toEqual([]);
      return;
    }
    if (variant !== "event-first") {
      expect(await screen.findByTestId("fleet-restore")).toBeEnabled();
      if (mode === "partial") expect(id("coverage")).toHaveTextContent("Partial checkpoint");
      await act(sync);
    }
    expect(emitted).toBe(true);
    if (variant === "event-first" || variant === "reply-first" || variant === "repeated") {
      expect(subscriptions()).toBe(starting);
      expect(fleet.getState().watermarkSeq).toBe(String(BigInt(before.watermarkSeq) + 1n));
      expect(await screen.findByTestId("fleet-restore")).toBeEnabled();
      if (variant === "repeated") await act(sync);
    }
    if (variant !== "event-first" && variant !== "reply-first") {
      expect(subscriptions()).toBe(starting + 1);
      expect(screen.queryByTestId("fleet-restore")).toBeNull();
      expect(screen.queryByTestId("fleet-checkpoint-coverage")).toBeNull();
    }
    expect(requests("checkpoint.capture")).toHaveLength(1);
    expect(requests("checkpoint.restore")).toEqual([]);
  },
);

it.each(["replace", "dismiss"])("does not reuse a pending %s decision after the tools lose ownership", async (action) => {
  await openReview();
  if (action === "replace") fireEvent.click(id("consent"));
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    const req = args?.request as Request | undefined;
    if (req?.command === "checkpoint.capture") await gate;
    return invokeOrchestration(cmd, args);
  });
  const button = id(action);
  fireEvent.click(button);
  expect(button).toHaveAttribute("aria-busy", "true");
  expect(button).toBeDisabled();
  await act(async () => {
    changeAccess("subscription");
    finish();
    await gate;
  });
  expect(screen.queryByTestId("fleet-checkpoint-consent")).toBeNull();
  expect(screen.queryByTestId("fleet-tools-result")).toBeNull();
  expect(screen.queryByTestId("fleet-tools-error")).toBeNull();
  expect(requests("checkpoint.capture")).toHaveLength(2);
  expect(screen.getByTestId("fleet-capture")).toBeEnabled();
});

it("keeps complete checkpoint coverage explicit without offering a gap viewer", async () => {
  const action = await openReceipt();
  expect(id("coverage")).toHaveTextContent("Complete checkpoint");
  expect(id("coverage")).toHaveTextContent("File candidates · 1");
  expect(id("coverage")).toHaveTextContent("c".repeat(40));
  expect(screen.queryByTestId("fleet-checkpoint-inspect")).toBeNull();
  expect(action).toBeEnabled();
});

it("reviews partial checkpoint coverage locally by reason with bounded pages and no private labels", async () => {
  const action = await openReceipt("partial");
  const [first] = requests("checkpoint.capture");
  expect(id("coverage")).toHaveTextContent("Partial checkpoint");
  expect(id("coverage")).toHaveTextContent("HEAD");
  expect(id("coverage")).toHaveTextContent(String(first.turnId));
  expect(id("coverage")).not.toHaveTextContent("src/main.ts");
  expect(action).toBeEnabled();
  expect(id("inspect")).toHaveAttribute("aria-expanded", "false");
  fireEvent.click(id("inspect"));
  expect(id("reason")).toHaveAccessibleName("Skip reason");
  expect(id("reason")).toHaveTextContent("All reasons · 9");
  expect(id("reason")).toHaveTextContent("Over 10 MiB · 3");
  expect(id("gaps")).toHaveTextContent("Paths hidden · 3");
  expect(id("gaps")).toHaveTextContent("src/main.ts");
  expect(id("gaps").querySelectorAll("li")).toHaveLength(5);
  expect(id("coverage").outerHTML).not.toMatch(/private\/example|\.env|ffeeab/);
  id("next").focus();
  fireEvent.click(id("next"));
  expect(id("prev")).toHaveFocus();
  expect(id("next")).toBeDisabled();
  expect(id("gaps")).toHaveTextContent("scripts/build.sh");
  expect(id("gaps").querySelectorAll("li")).toHaveLength(1);
  fireEvent.click(id("prev"));
  expect(id("next")).toHaveFocus();
  fireEvent.click(id("next"));
  fireEvent.change(id("reason"), { target: { value: "oversized" } });
  expect(id("gaps")).toHaveTextContent("Paths hidden · 1");
  expect(id("gaps").querySelectorAll("li")).toHaveLength(2);
  expect(id("gaps")).not.toHaveTextContent("scripts/build.sh");
  expect(screen.queryByTestId("fleet-checkpoint-next")).toBeNull();
  fireEvent.change(id("reason"), { target: { value: "unrepresentable" } });
  expect(id("gaps").querySelectorAll("li")).toHaveLength(0);
  expect(id("gaps")).toHaveTextContent("Paths hidden · 1");
  act(() => setLocale("zh-CN"));
  expect(id("reason")).toHaveAccessibleName("跳过原因");
  expect(id("reason")).toHaveValue("unrepresentable");
  expect(id("gaps")).toHaveTextContent("已隐藏路径 · 1");
  expect(id("coverage").outerHTML).not.toMatch(/private\/example|\.env|ffeeab/);
  fireEvent.click(id("inspect"));
  expect(id("inspect")).toHaveAttribute("aria-expanded", "false");
  expect(screen.queryByTestId("fleet-checkpoint-gaps")).toBeNull();
  expect(requests("checkpoint.capture")).toEqual([first]);
  expect(requests("checkpoint.restore")).toEqual([]);
});

it("keeps read-only original checkpoint coverage after rejection until another capture", async () => {
  const action = await openReceipt("partial");
  fireEvent.click(id("inspect"));
  fireEvent.change(id("reason"), { target: { value: "oversized" } });
  action.focus();
  fireEvent.click(action);
  expect(await screen.findByTestId("fleet-tools-error")).toHaveTextContent("Capture again for a fresh check");
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  expect(screen.getByTestId("fleet-capture")).toHaveFocus();
  expect(id("coverage")).toHaveTextContent("Original capture only");
  expect(id("reason")).toHaveValue("oversized");
  fireEvent.change(id("reason"), { target: { value: "lfs" } });
  expect(id("gaps")).toHaveTextContent("assets/logo.png");
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  expect(requests("checkpoint.restore")).toEqual([{ repoRoot: "billing-api", treeOid: "c".repeat(40), mode: "new_worktree" }]);
  window.history.replaceState({}, "", "/?fleetFixture=checkpoint-quota");
  fireEvent.click(screen.getByTestId("fleet-capture"));
  expect(screen.queryByTestId("fleet-checkpoint-coverage")).toBeNull();
  await screen.findByTestId("fleet-checkpoint-quota");
  expect(screen.queryByTestId("fleet-restore")).toBeNull();
  const [first, fresh] = requests("checkpoint.capture");
  expect(fresh.turnId).not.toBe(first.turnId);
});

it.each(["vault", "capability", "subscription", "selected", "repository"])(
  "clears read-only checkpoint coverage after a transient change of %s", async (kind) => {
    const action = await openReceipt("partial");
    fireEvent.click(action);
    await screen.findByTestId("fleet-tools-error");
    fireEvent.click(id("inspect"));
    expect(id("gaps")).toHaveTextContent("src/main.ts");
    act(() => changeAccess(kind));
    expect(screen.queryByTestId("fleet-checkpoint-coverage")).toBeNull();
    expect(screen.queryByTestId("fleet-restore")).toBeNull();
    expect(document.body.textContent).not.toContain("src/main.ts");
    expect(requests("checkpoint.restore")).toHaveLength(1);
  },
);
