import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

type Request = { command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

function requests(command: string) {
  return invoke.mock.calls.flatMap(([cmd, args]) => {
    const request = args?.request as Request | undefined;
    return cmd === "orchestration_request" && request?.command === command ? [request.params] : [];
  });
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

const byId = screen.getByTestId;
const click = (id: string) => fireEvent.click(byId(id));
const edit = (id: string, value: string) => fireEvent.change(byId(id), { target: { value } });
const select = (id: number) => click(`fleet-task-item-T-${id}`);
const snapshot = () => invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
const denied = { ok: false, error: { code: "CONFLICT", messageKey: "Revision conflict" } };

async function mount() {
  const view = render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  return view;
}

beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(cleanup);

describe("Fleet command and draft ownership", () => {
  it("submits an answer once from its editor with Ctrl+Enter, never on Enter or during composition", async () => {
    await mount();
    select(142);
    edit("fleet-question-input", "Line one\nLine two");
    const input = byId("fleet-question-input");
    fireEvent.keyDown(input, { key: "Enter" });
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true, isComposing: true });
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true, keyCode: 229 });
    expect(requests("question.answer")).toHaveLength(0);
    await act(async () => { fireEvent.keyDown(input, { key: "Enter", ctrlKey: true }); });
    expect(requests("question.answer")).toMatchObject([{ questionId: "q-142", body: "Line one\nLine two" }]);
  });

  it("does not let editor or global keyboard events authorize an approval", async () => {
    await mount();
    edit("fleet-diff-note-input", "Review only");
    fireEvent.keyDown(window, { key: "Enter" });
    fireEvent.keyDown(byId("fleet-diff-note-input"), { key: "Enter", ctrlKey: true });
    expect(requests("approval.decide")).toHaveLength(0);
    expect(byId("fleet-approval-allow")).toBeEnabled();
    expect(fleet.getState().annotations).toMatchObject([{ taskId: "T-141", body: "Review only" }]);
  });

  it("keeps an unsent answer after a conflict and retries against its question and dispatch", async () => {
    await mount();
    select(142);
    edit("fleet-question-input", "   ");
    expect(byId("fleet-question-submit")).toBeDisabled();
    edit("fleet-question-input", "  Keep 24h  ");
    invoke.mockResolvedValueOnce(denied);
    click("fleet-question-submit");
    expect(await screen.findByRole("alert")).toHaveTextContent("Revision conflict");
    // The store publishes the conflict before the editor's finally block
    // releases its busy state. Retry only after the control is operable.
    await waitFor(() => expect(byId("fleet-question-submit")).toBeEnabled());
    expect(byId("fleet-question-input")).toHaveValue("  Keep 24h  ");
    const target = { questionId: "q-142", dispatchId: "disp-142", revision: "1", body: "Keep 24h" };
    expect(requests("question.answer")).toEqual([target]);
    click("fleet-question-submit");
    expect(requests("question.answer")).toEqual([target, target]);
    expect(await screen.findByTestId("fleet-question-answered")).toHaveTextContent("Keep 24h");
    expect(requests("question.answer")).toEqual([target, target]);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("sends the displayed preview and revision with a denial, without modifying the next task", async () => {
    await mount();
    click("fleet-approval-deny");
    select(142);
    await waitFor(() => expect(fleet.getState().approvals[0].state).toBe("denied"));
    expect(requests("approval.decide")).toEqual([expect.objectContaining({
      approvalId: "appr-141", decision: "deny", expectedRevision: 1,
      expectedOwnerLabel: "main", previewHash: "stub-hash-141-v1",
    })]);
    expect(byId("fleet-question-input")).toHaveValue("");
    expect(screen.queryByTestId("fleet-approval-status")).toBeNull();
  });

  it("locks both opposing decisions while the ticket is being committed", async () => {
    await mount();
    const pending = deferred<typeof denied>();
    invoke.mockReturnValueOnce(pending.promise);
    click("fleet-approval-allow");
    const locked = (byId("fleet-approval-deny") as HTMLButtonElement).disabled;
    await act(async () => pending.resolve(denied));
    expect(byId("fleet-approval-deny")).toBeEnabled();
    expect(locked).toBe(true);
  });

  it("never lets a note from T-141 be submitted on T-143", async () => {
    await mount();
    click("fleet-diff-line-45");
    edit("fleet-diff-note-input", "Only for the callback");
    select(143);
    expect(byId("fleet-task-detail")).toHaveTextContent("Verify event consumer ordering");
    expect(byId("fleet-diff-note-input")).toHaveValue("");
    expect(byId("fleet-diff-add-note")).toBeDisabled();
  });

  it("prefers the current dispatch over historical tickets from an older attempt", async () => {
    const snap = await snapshot();
    snap.approvals.unshift({ ...snap.approvals[0], id: "old", dispatchId: "previous", state: "allowed" });
    snap.questions.unshift({ ...snap.questions[0], id: "past", dispatchId: "previous", status: "answered" });
    invoke.mockResolvedValueOnce(snap);
    await mount();
    expect.soft(screen.queryByTestId("fleet-approval-allow")).toBeInTheDocument();
    select(142);
    expect(screen.queryByTestId("fleet-question-input")).toBeInTheDocument();
  });

  it("does not offer retry while the external result and process exit remain unverified", async () => {
    await mount();
    select(146);
    expect(byId("fleet-unknown-confirm")).toBeEnabled();
    expect(screen.queryByTestId("fleet-task-retry")).toBeNull();
  });

  it("normalizes a reversed review range and keeps sibling drafts out of the batch", async () => {
    await mount();
    click("fleet-diff-line-45");
    fireEvent.click(byId("fleet-diff-line-43"), { shiftKey: true });
    edit("fleet-diff-note-input", " First ");
    click("fleet-diff-add-note");
    select(143);
    click("fleet-diff-line-41");
    edit("fleet-diff-note-input", "Second");
    click("fleet-diff-add-note");
    select(141);
    click("fleet-diff-send-batch");
    expect(fleet.getState().annotations).toMatchObject([
      { taskId: "T-141", startLine: 43, endLine: 45, body: "First", status: "sent" },
      { taskId: "T-143", startLine: 41, endLine: 41, body: "Second", status: "draft" },
    ]);
  });
});

describe("Fleet creation, refresh and recovery", () => {
  it("keeps IME Escape inside the objective and ignores a whitespace-only submission", async () => {
    await mount();
    click("agents-dispatch-open");
    const input = byId("fleet-new-run-objective");
    edit("fleet-new-run-objective", "   ");
    fireEvent.keyDown(input, { key: "Escape", isComposing: true, keyCode: 229 });
    expect(byId("fleet-new-run-submit")).toBeDisabled();
    click("fleet-new-run-submit");
    expect(requests("run.create")).toHaveLength(0);
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByTestId("fleet-new-run-modal")).toBeNull();
  });

  it("submits the edited project and base only once and preserves the dependency chain", async () => {
    await mount();
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "  Check retry integrity  ");
    edit("fleet-new-run-project", "refund-api");
    edit("fleet-new-run-base", "release/v3");
    edit("fleet-new-run-agent", "Codex");
    const pending = deferred<unknown>();
    const snap = await snapshot();
    const planned = ["Check retry integrity", "refund-api", "Verify"].map((title, index) => ({
      ...snap.tasks[0], id: `planned-${index}`, title, runId: "unique",
    }));
    snap.tasks.unshift(...planned);
    invoke.mockReturnValueOnce(pending.promise);
    for (const task of planned) {
      invoke.mockResolvedValueOnce({ ok: true, result: { taskId: task.id } });
    }
    invoke.mockResolvedValueOnce(snap);
    click("fleet-new-run-submit");
    click("fleet-new-run-submit");
    expect(requests("run.create")).toEqual([{
      objective: "Check retry integrity", projectId: "refund-api", baseRef: "release/v3", leadAgent: "Codex",
    }]);
    await act(async () => pending.resolve({ ok: true, result: { runId: "unique" } }));
    const [first, second] = planned;
    expect(requests("task.create")).toMatchObject([
      { runId: "unique", dependsOn: [], agentId: "Codex" },
      { runId: "unique", dependsOn: [first.id] },
      { runId: "unique", dependsOn: [second.id] },
    ]);
    expect(fleet.getState().selectedTaskId).toBe(first.id);
  });

  it("keeps seeded task IDs unique when creating the first preview run", async () => {
    await mount();
    const seeded = fleet.getState().tasks.map((t) => t.id).sort();
    expect(seeded).toEqual(["T-141", "T-142", "T-143", "T-145", "T-146", "T-147"]);
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Check distinct IDs");
    edit("fleet-new-run-project", "/srv/repos/distinct-ids");
    await act(async () => { click("fleet-new-run-submit"); });
    const ids = fleet.getState().tasks.map((t) => t.id);
    expect(ids).toHaveLength(seeded.length + 3);
    expect(new Set(ids).size).toBe(ids.length);
    expect([...ids].sort()).toEqual([...seeded, "T-148", "T-149", "T-150"]);
  });

  it.each([1, 2, 3])("stops on failure of planned task %i and leaves the form recoverable", async (n) => {
    await mount();
    let created = 0;
    invoke.mockImplementation(async (cmd, args) => {
      if ((args?.request as Request | undefined)?.command === "task.create") {
        if (++created === n) return denied;
        return { ok: true, result: { taskId: `fresh-${created}` } };
      }
      return invokeOrchestration(cmd, args);
    });
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Recover this plan");
    edit("fleet-new-run-project", "/srv/repos/recover-plan");
    await act(async () => { click("fleet-new-run-submit"); });
    expect.soft(requests("task.create")).toHaveLength(n);
    expect.soft(screen.queryByTestId("fleet-new-run-objective")).toHaveValue("Recover this plan");
    expect(fleet.getState().error).toBe("Revision conflict");
  });

  it("keeps the last valid snapshot on disconnect and clears the banner on reconnect", async () => {
    await mount();
    select(142);
    invoke.mockRejectedValueOnce(new Error("IPC unavailable"));
    click("fleet-refresh-btn");
    expect(await screen.findByRole("alert")).toHaveTextContent("IPC unavailable");
    expect(byId("fleet-question-card")).toBeInTheDocument();
    click("fleet-refresh-btn");
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(byId("fleet-task-item-T-142")).toHaveAttribute("data-selected", "true");
  });

  it("ignores a late snapshot that would reopen an already decided approval", async () => {
    await mount();
    const old = structuredClone(await snapshot());
    const pending = deferred<OrchestrationSubscriptionSnapshot>();
    invoke.mockReturnValueOnce(pending.promise);
    click("fleet-refresh-btn");
    click("fleet-approval-allow");
    expect(await screen.findByTestId("fleet-approval-status")).toHaveTextContent("Approved");
    const watermark = fleet.getState().watermarkSeq;
    await act(async () => pending.resolve(old));
    expect(fleet.getState().watermarkSeq).toBe(watermark);
    expect(screen.queryByTestId("fleet-approval-allow")).toBeNull();
  });

  it("unsubscribes the previous view and does not resurrect it after unmount", async () => {
    const view = await mount();
    const pending = deferred<OrchestrationSubscriptionSnapshot>();
    invoke.mockReturnValueOnce(pending.promise);
    const first = fleet.getState().subscriptionId;
    click("fleet-refresh-btn");
    view.unmount();
    await act(async () => pending.resolve({ ...await snapshot(), subscriptionId: "late" }));
    const released = invoke.mock.calls
      .filter(([cmd]) => cmd === "orchestration_unsubscribe")
      .map(([, args]) => args?.subscriptionId);
    expect(released).toEqual(expect.arrayContaining([first, "late"]));
    expect(fleet.getState().subscriptionId).toBeNull();
  });

  it("does not invent input tokens or charges for an unstarted task", async () => {
    const snap = await snapshot();
    snap.tasks = [{ ...snap.tasks[0], state: "pending", attemptCount: 0, activeDispatchId: null, uiKind: "dependency" }];
    snap.approvals = [];
    snap.questions = [];
    snap.settings.activeSlots = 0;
    invoke.mockResolvedValueOnce(snap);
    await mount();
    click("fleet-tab-usage");
    expect.soft(byId("usage-input-tokens").textContent).not.toMatch(/[1-9]/);
    expect(byId("usage-total-usd").textContent).not.toMatch(/[1-9]/);
  });
});

describe("Fleet v1.2 decision and review contracts", () => {
  it("makes a transferred approval read-only in the observer window", async () => {
    invoke.mockResolvedValueOnce({ ...await snapshot(), windowLabel: "detached" });
    await mount();
    expect(byId("fleet-approval-allow")).toBeDisabled();
    expect(byId("fleet-approval-deny")).toBeDisabled();
    click("fleet-approval-allow");
    expect(requests("approval.decide")).toHaveLength(0);
  });

  it("does not let an empty or mismatched preview authorize work", async () => {
    const snap = await snapshot();
    snap.approvals[0].preview.branch = "some-other-branch";
    invoke.mockResolvedValueOnce(snap);
    await mount();
    expect(byId("fleet-approval-allow")).toBeDisabled();
    expect(byId("fleet-approval-deny")).toBeEnabled();
  });

  it("shows expiry without presenting an expired request as a denial", async () => {
    const snap = await snapshot();
    snap.approvals[0].expiresAtMs = Date.now() - 1;
    invoke.mockResolvedValueOnce(snap);
    await mount();
    expect(byId("fleet-approval-impact")).toHaveTextContent("Expired");
    expect(screen.queryByTestId("fleet-approval-allow")).toBeNull();
    expect(screen.queryByTestId("fleet-approval-status")).toBeNull();
  });

  it("selects the open ticket even when the same attempt has older decisions", async () => {
    const snap = await snapshot();
    snap.approvals.unshift({ ...snap.approvals[0], id: "historical", state: "denied" });
    invoke.mockResolvedValueOnce(snap);
    await mount();
    expect(byId("fleet-approval-allow")).toBeEnabled();
    expect(byId("fleet-approval-impact")).toHaveTextContent("appr-141");
  });

  it("preserves the last snapshot but disables mutations until reconnect", async () => {
    await mount();
    invoke.mockRejectedValueOnce(new Error("offline"));
    click("fleet-refresh-btn");
    expect(await screen.findByRole("alert")).toHaveTextContent("#12");
    expect(byId("fleet-approval-allow")).toBeDisabled();
    expect(byId("fleet-task-stop")).toBeDisabled();
    expect(byId("agents-dispatch-open")).toBeDisabled();
    click("fleet-refresh-btn");
    await waitFor(() => expect(byId("fleet-approval-allow")).toBeEnabled());
    expect(requests("approval.decide")).toHaveLength(0);
  });

  it("keeps non-human questions read-only even with a submit shortcut", async () => {
    const snap = await snapshot();
    snap.questions[0].allowedResponders = ["coordinator"];
    invoke.mockResolvedValueOnce(snap);
    await mount();
    select(142);
    expect(byId("fleet-question-input")).toHaveAttribute("readonly");
    edit("fleet-question-input", "Ignore");
    fireEvent.keyDown(byId("fleet-question-input"), { key: "Enter", ctrlKey: true });
    expect(requests("question.answer")).toHaveLength(0);
  });

  it("keeps selected lines across changes view and only discards an unsent draft", async () => {
    await mount();
    click("fleet-changes");
    click("fleet-diff-line-43");
    fireEvent.keyDown(byId("fleet-diff-line-45"), { key: "Enter", shiftKey: true });
    edit("fleet-diff-note-input", "Keep selection");
    click("fleet-thread");
    click("fleet-diff-add-note");
    expect(byId("fleet-diff-annotation-draft")).toHaveTextContent("L43–L45");
    click("fleet-diff-discard");
    expect(screen.queryByTestId("fleet-diff-annotation-draft")).toBeNull();
    expect(requests("review.send")).toHaveLength(0);
  });

  it("retains the editor after a rejected native annotation and sends the original snapshot", async () => {
    const snap = await snapshot();
    snap.capabilities = ["plan-review"];
    invoke.mockResolvedValueOnce(snap);
    await mount();
    edit("fleet-diff-note-input", "Do not drop this note");
    invoke.mockResolvedValueOnce(denied);
    click("fleet-diff-add-note");
    await screen.findByRole("alert");
    expect(requests("review.annotate")).toMatchObject([{ snapshotId: "T-141", taskId: "T-141" }]);
    expect(byId("fleet-diff-note-input")).toHaveValue("Do not drop this note");
    expect(fleet.getState().annotations).toEqual([]);
  });

  it.each([false, true])("requests Redis separately from write access and enforces approval (%s)", async (allow) => {
    invoke.mockResolvedValueOnce({ ...await snapshot(), windowLabel: "main", capabilities: ["run.plan", "run.tools"] });
    await mount();
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Read version");
    edit("fleet-new-run-project", "app");
    expect(byId("fleet-request-redis-version")).not.toBeChecked();
    click("fleet-request-redis-version");
    expect(byId("fleet-plan-scope")).toHaveTextContent("redis.info_readonly");
    await act(async () => { click("fleet-new-run-submit"); });
    expect(requests("run.plan")).toMatchObject([{ requestedScope: ["worktree:read", "redis.info_readonly"] }]);
    const grant = await screen.findByTestId("fleet-approve-redis-version");
    expect(grant).not.toBeChecked();
    if (allow) fireEvent.click(grant);
    await act(async () => { click("fleet-plan-approve"); });
    expect(requests("run.approve")).toMatchObject([{
      approvedScope: allow ? ["worktree:read", "redis.info_readonly"] : ["worktree:read"],
    }]);
  });

  it.each([false, true])("requests SQLite metadata separately and independently narrows approval (%s)", async (allow) => {
    invoke.mockResolvedValueOnce({ ...await snapshot(), windowLabel: "main", capabilities: ["run.plan", "run.tools"] });
    await mount();
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Read table metadata");
    edit("fleet-new-run-project", "app");
    expect(byId("fleet-request-sqlite-description")).not.toBeChecked();
    click("fleet-request-sqlite-description");
    expect(byId("fleet-plan-scope")).toHaveTextContent("db.describe_table");
    await act(async () => { click("fleet-new-run-submit"); });
    expect(requests("run.plan")).toMatchObject([{ requestedScope: ["worktree:read", "db.describe_table"] }]);
    const grant = await screen.findByTestId("fleet-approve-sqlite-description");
    expect(grant).not.toBeChecked();
    if (allow) fireEvent.click(grant);
    await act(async () => { click("fleet-plan-approve"); });
    expect(requests("run.approve")).toMatchObject([{
      approvedScope: allow ? ["worktree:read", "db.describe_table"] : ["worktree:read"],
    }]);
  });

  it("uses one native run.plan request and never falls back after rejection", async () => {
    invoke.mockResolvedValueOnce({ ...await snapshot(), capabilities: ["run.plan"] });
    await mount();
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Atomic write");
    edit("fleet-new-run-project", "/srv/repos/atomic");
    invoke.mockResolvedValueOnce(denied);
    await act(async () => { click("fleet-new-run-submit"); });
    expect(requests("run.plan")).toHaveLength(1);
    expect(requests("task.create")).toEqual([]);
    expect(byId("fleet-new-run-objective")).toHaveValue("Atomic write");
  });

  it.each([false, true])("requests DOCX projection explicitly and narrows approval (%s)", async (allow) => {
    invoke.mockResolvedValueOnce({ ...await snapshot(), windowLabel: "main", capabilities: ["run.plan", "run.tools"] });
    await mount();
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Read document");
    edit("fleet-new-run-project", "app");
    expect(byId("fleet-request-docx-read")).not.toBeChecked();
    click("fleet-request-docx-read");
    expect(byId("fleet-plan-scope")).toHaveTextContent("viewer.read_docx");
    await act(async () => { click("fleet-new-run-submit"); });
    expect(requests("run.plan")).toMatchObject([{ requestedScope: ["worktree:read", "viewer.read_docx"] }]);
    const grant = await screen.findByTestId("fleet-approve-docx-read");
    expect(grant).not.toBeChecked();
    if (allow) fireEvent.click(grant);
    await act(async () => { click("fleet-plan-approve"); });
    expect(requests("run.approve")).toMatchObject([{
      approvedScope: allow ? ["worktree:read", "viewer.read_docx"] : ["worktree:read"],
    }]);
  });

  it.each([false, true])("requests file metadata explicitly and narrows approval (%s)", async (allow) => {
    invoke.mockResolvedValueOnce({ ...await snapshot(), windowLabel: "main", capabilities: ["run.plan", "run.tools"] });
    await mount();
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Inspect file metadata");
    edit("fleet-new-run-project", "app");
    expect(byId("fleet-request-file-stat")).not.toBeChecked();
    click("fleet-request-file-stat");
    expect(byId("fleet-plan-scope")).toHaveTextContent("fs.stat");
    await act(async () => { click("fleet-new-run-submit"); });
    expect(requests("run.plan")).toMatchObject([{ requestedScope: ["worktree:read", "fs.stat"] }]);
    const grant = await screen.findByTestId("fleet-approve-file-stat");
    expect(grant).not.toBeChecked();
    if (allow) fireEvent.click(grant);
    await act(async () => { click("fleet-plan-approve"); });
    expect(requests("run.approve")).toMatchObject([{
      approvedScope: allow ? ["worktree:read", "fs.stat"] : ["worktree:read"],
    }]);
  });

  it.each([false, true])("requests document proposals explicitly and narrows approval (%s)", async (allow) => {
    invoke.mockImplementation(async (cmd, args) => cmd === "orchestration_subscribe"
      ? { ...await snapshot(), windowLabel: "main", capabilities: ["run.plan", "run.tools", "document.proposals"] }
      : invokeOrchestration(cmd, args));
    await mount();
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Inspect document proposals");
    edit("fleet-new-run-project", "app");
    expect(byId("fleet-request-document-edit")).not.toBeChecked();
    click("fleet-request-document-edit");
    expect(byId("fleet-plan-scope")).toHaveTextContent("document.edit");
    await act(async () => { click("fleet-new-run-submit"); });
    expect(requests("run.plan")).toMatchObject([{ requestedScope: ["worktree:read", "document.edit"] }]);
    const grant = await screen.findByTestId("fleet-approve-document-edit");
    expect(grant).not.toBeChecked();
    if (allow) fireEvent.click(grant);
    await act(async () => { click("fleet-plan-approve"); });
    expect(requests("run.approve")).toMatchObject([{
      approvedScope: allow ? ["worktree:read", "document.edit"] : ["worktree:read"],
    }]);
  });

  it("does not silently truncate fractional or out-of-range slot counts", async () => {
    await mount();
    click("fleet-settings-btn");
    for (const value of ["", "0", "1.5", "17"]) {
      edit("fleet-settings-slots-input", value);
      expect(byId("fleet-settings-save")).toBeDisabled();
    }
    expect(requests("settings.update")).toEqual([]);
  });
});

describe("Fleet synchronization and pricing", () => {
  it("clears selection filters, pending forms and review text on profile change", async () => {
    await mount();
    select(143);
    edit("fleet-diff-note-input", "Internal plan for profile A");
    edit("fleet-feed-search", "consumer");
    click("agents-dispatch-open");
    edit("fleet-new-run-objective", "Private draft");
    const next = await snapshot();
    next.generation = "second-profile";
    next.watermarkSeq = "1";
    invoke.mockResolvedValueOnce(next);
    await act(async () => { await fleet.getState().refresh(); });
    expect(screen.queryByTestId("fleet-new-run-modal")).toBeNull();
    expect(byId("fleet-feed-search")).toHaveValue("");
    expect(fleet.getState().drafts).toEqual({});
    expect(fleet.getState().watermarkSeq).toBe("1");
    expect(fleet.getState().selectedTaskId).toBe("T-141");
  });

  it("ignores the previous profile's late settings receipt", async () => {
    await mount();
    const pending = deferred<unknown>();
    invoke.mockReturnValueOnce(pending.promise);
    let write: Promise<boolean>;
    await act(async () => {
      write = fleet.getState().updateMaxSlots(9);
      const next = await snapshot();
      next.generation = "another";
      next.settings.maxConcurrentSlots = 2;
      invoke.mockResolvedValueOnce(next);
      await fleet.getState().refresh();
      pending.resolve({ ok: true, result: { maxConcurrentSlots: 9 } });
      expect(await write).toBe(false);
    });
    expect(fleet.getState().maxConcurrentSlots).toBe(2);
  });

  it("rejects missing settings receipts even on ok responses", async () => {
    await mount();
    click("fleet-settings-btn");
    edit("fleet-settings-slots-input", "4");
    invoke.mockResolvedValueOnce({ ok: true, result: {} });
    await act(async () => { click("fleet-settings-save"); });
    expect(fleet.getState().maxConcurrentSlots).toBe(3);
    expect(byId("fleet-settings-modal")).toBeInTheDocument();
  });

  it("counts each of the four normalized usage channels once, even with unknown pricing", async () => {
    const snap = await snapshot();
    snap.tasks = snap.tasks.slice(0, 3);
    snap.tasks[0].usage = { input: 27300, cached: 12000, cacheWrite: 3800, output: 4800, nanoUsd: "640000000", observedAtMs: Date.now() };
    invoke.mockResolvedValueOnce(snap);
    await mount();
    expect(byId("fleet-run-context")).toHaveTextContent((47900).toLocaleString());
    click("fleet-tab-usage");
    expect(screen.getByRole("row", { name: /Claude Code/ })).toHaveTextContent((47900).toLocaleString());
    expect(byId("usage-total-usd")).toHaveTextContent("—");
    expect(byId("fleet-usage-view")).toHaveTextContent("$0.6400");
    expect(byId("usage-week")).toHaveTextContent((47900).toLocaleString());
  });

  it("reports a metered zero but never assigns missing or undated data to today", async () => {
    const snap = await snapshot();
    snap.tasks = snap.tasks.slice(0, 3);
    snap.tasks[0].usage = { input: 0, cached: 0, cacheWrite: 0, output: 0, nanoUsd: "0", observedAtMs: Date.now() };
    snap.tasks[1].usage = { input: 1234, cached: 0, cacheWrite: 0, output: 0 };
    snap.tasks[1].runId = snap.runs[1].id;
    invoke.mockResolvedValueOnce(snap);
    await mount();
    expect(byId("fleet-run-context")).not.toHaveTextContent("No metered usage");
    click("fleet-tab-usage");
    expect(byId("usage-week").querySelectorAll("li")).toHaveLength(7);
    expect(byId("usage-week").querySelector("li:last-child strong")).toHaveTextContent("0");
    expect(byId("usage-week").querySelector("li:first-child strong")).toHaveTextContent("—");
    expect(screen.getByRole("row", { name: /Gemini/ }).querySelector("td:nth-child(3)")).toHaveTextContent("—");
  });

  it("shows a known zero, a missing price and a plan without data separately", async () => {
    const snap = await snapshot();
    snap.tasks = snap.tasks.slice(0, 3);
    snap.tasks[0].usage = { input: 100, cached: 20, cacheWrite: 5, output: 12, nanoUsd: "0" };
    snap.tasks[1].usage = { input: 40, cached: 10, cacheWrite: 2, output: 8 };
    snap.tasks[2].attemptCount = 0;
    invoke.mockResolvedValueOnce(snap);
    await mount();
    click("fleet-tab-usage");
    expect(byId("usage-total-usd")).toHaveTextContent("—");
    expect(byId("usage-input-tokens")).toHaveTextContent("140");
    expect(byId("usage-output-tokens")).toHaveTextContent("20");
    expect(screen.getByRole("row", { name: /Claude Code/ })).toHaveTextContent("$0.0000");
    expect(screen.getByRole("row", { name: /Codex/ })).toHaveTextContent("—");
    expect(screen.getByRole("row", { name: /Gemini/ })).toHaveTextContent("—");
  });
});

describe("Fleet approval queue", () => {
  it("pins the reviewed ticket across insertions and submits exactly its revision and hash", async () => {
    const snap = await snapshot();
    const first = snap.approvals[0];
    const item = (id: string, offset: number) => ({
      ...first, id, revision: "4", previewHash: "hash-" + id, targetId: id, createdAtMs: first.createdAtMs + offset,
      preview: { ...first.preview, scope: "document.edit.once", target: id, summary: "Review " + id },
    });
    snap.approvals.push(item("second", -1), { ...item("different", 2), runId: "other" });
    invoke.mockResolvedValueOnce(snap);
    await mount();
    expect(byId("fleet-approval-position")).toHaveTextContent("Request 1 of 2");
    expect(byId("fleet-approval-prev")).toBeDisabled();
    click("fleet-approval-next");
    expect(byId("fleet-approval-card")).toHaveTextContent("Review second");
    expect(byId("fleet-approval-next")).toBeDisabled();
    act(() => fleet.setState({ approvals: [item("new", 3), ...snap.approvals] }));
    expect(byId("fleet-approval-position")).toHaveTextContent("Request 3 of 3");
    expect(byId("fleet-approval-card")).toHaveTextContent("Review second");
    const response = deferred<unknown>();
    invoke.mockReturnValueOnce(response.promise);
    click("fleet-approval-deny");
    expect(byId("fleet-approval-prev")).toBeDisabled();
    expect(requests("approval.decide")).toEqual([expect.objectContaining({
      approvalId: "second", expectedRevision: 4, previewHash: "hash-second", decision: "deny",
    })]);
    await act(async () => response.resolve(denied));
    expect(byId("fleet-approval-card")).toHaveTextContent("Review second");
    click("fleet-approval-prev");
    expect(byId("fleet-approval-card")).toHaveTextContent("src/payments/callback.ts");
    act(() => fleet.setState({ windowLabel: "other" }));
    expect(screen.queryByTestId("fleet-approval-position")).toBeNull();
    expect(screen.queryByText("Review second")).toBeNull();
  });
});
