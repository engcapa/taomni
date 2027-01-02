import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities, noteRead, noteSearch } from "../../../lib/orchestration/localPlan";
import { decideNote, noteHistory, previewNotes, validNoteQuery } from "../../../lib/orchestration/noteSession";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const id = (name: string) => screen.getByTestId("fleet-" + name);
const click = (name: string) => fireEvent.click(id(name));
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const calls = (type: string) => invoke.mock.calls.filter(([name, args]) =>
  name === "orchestration_note_session" && args?.request?.command?.type === type);
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const url = window.location.href;
const locale = getLocale();

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=note-session");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  vi.useRealTimers();
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(read = false) {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-" + (read ? "T-142" : "T-141")));
  await waitFor(() => expect(id("notes-query")).toBeEnabled());
}

async function preview(text = "Atlas") {
  change("notes-query", text);
  click("notes-preview");
  await screen.findByTestId("fleet-notes-content");
}

it("requires a main-window plan with a single local action and verifies the returned capability", () => {
  const settings = { publicNotes: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const context = { windowLabel: "main", ptyPresets: [], acpV2Peer: null,
    capabilities: localCapabilities(["run.plan"], "main", settings) };
  const plan: RunPlan = { objective: "Review public text", projectId: "example", baseRef: "main", leadAgent: "Codex", noteAction: noteRead };
  expect(localCapabilities(context.capabilities, "satellite", settings)).toEqual(["run.plan"]);
  expect(localCapabilities(context.capabilities, "main", { ...settings, publicNotes: false })).toEqual(["run.plan"]);
  expect(planScope(plan, context)).toEqual(["worktree:read", noteRead]);
  for (const extra of [
    { allowWrite: true }, { leadAgent: "other" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { workspaceAction: "workspace.build" as const }, { remoteCheck: "terminal.run" as const },
    { requestPostgres: true }, { redisProjection: "keys" as const }, { requestMysql: true },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "x" } },
  ]) expect(planScope({ ...plan, ...extra }, context)).toBeNull();
  expect(planScope(plan, { ...context, windowLabel: "satellite" })).toBeNull();
  expect(planScope(plan, { ...context, capabilities: ["run.plan"] })).toBeNull();
});

it("does not transfer the title-search approval to a note read or a new Vault epoch", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  change("new-run-objective", "Review the title matches");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", noteSearch);
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(noteSearch);
  click("new-run-submit");
  await screen.findByTestId("fleet-approve-job");
  expect(id("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [["worktree:read", noteRead], [noteSearch], ["worktree:read"], ["worktree:read", noteSearch, noteRead]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  click("approve-job");
  expect(id("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(id("plan-approve")).toBeDisabled();
  click("approve-job");
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", noteSearch]));
  expect(calls("start")).toHaveLength(0);
});

it("shows only literal titles and discards an unchecked review with keyboard focus restored", async () => {
  await open();
  change("notes-query", " Atlas");
  expect(id("notes-preview")).toBeDisabled();
  await preview();
  expect(id("notes-content")).toHaveTextContent("Atlas preview");
  expect(id("notes-content")).toHaveTextContent("Atlas release");
  expect(id("notes-content")).not.toHaveTextContent("Public release checklist");
  expect(id("notes-dismiss")).toHaveFocus();
  expect(id("notes-share")).toBeDisabled();
  click("notes-public");
  expect(id("notes-share")).toBeEnabled();
  click("notes-dismiss");
  await screen.findByText(/Preview discarded/);
  expect(id("notes-query")).toHaveFocus();
  expect(id("notes-query")).toHaveValue("Atlas");
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
  await preview();
  expect(id("notes-public")).not.toBeChecked();
  act(() => setLocale("zh-CN"));
  expect(id("notes-share")).toHaveTextContent("允许领取一次");
});

it("requires review of the full body, verifies availability and withdraws a ready operation before collection", async () => {
  await open(true);
  await preview("Atlas release");
  expect(id("notes-content")).toHaveTextContent("Public release checklist Review the example.");
  click("notes-public");
  click("notes-share");
  await screen.findByText(/Ready for one retrieval/);
  expect(calls("start")).toHaveLength(1);
  const sent = calls("start")[0][1].request;
  expect(sent.command).toEqual({ type: "start", confirmed: true, review: expect.any(String), acknowledgePublicNotes: true });
  expect(sent).toMatchObject({ taskId: "T-142", dispatchId: "disp-142" });
  expect(JSON.stringify(sent)).not.toContain("Atlas");
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  expect(id("notes-history")).not.toHaveTextContent("Atlas release");
  click("notes-revoke");
  await screen.findByText(/Access withdrawn before collection/);
  expect(calls("cancel")).toHaveLength(1);
  expect(id("notes-history")).toHaveTextContent("Access ended before release");
  expect(id("notes-query")).toHaveValue("");
  expect(id("notes-refresh")).toHaveFocus();
});

it.each(["dispatch", "locked", "grant"])("drops the open preview on a changed %s", async (reason) => {
  await open();
  await preview();
  click("notes-public");
  act(() => {
    if (reason === "locked") vault.setState({ state: "locked", securityEpoch: 9 });
    else if (reason === "grant") fleet.setState({ capabilities: ["run.plan"] });
    else fleet.setState({ tasks: fleet.getState().tasks.map((task) => task.id === binding.taskId
      ? { ...task, activeDispatchId: "new-dispatch" } : task) });
  });
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});

it("ignores a late query on another task", async () => {
  await open();
  let complete!: (reply: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  change("notes-query", "Atlas");
  click("notes-preview");
  expect(id("notes-preview")).toBeDisabled();
  const [name, args] = calls("selectNotes")[0];
  const value = await invokeOrchestration(name, args);
  click("task-item-T-142");
  await waitFor(() => expect(id("notes-query")).toBeEnabled());
  await act(async () => { complete(value); });
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  expect(id("notes-query")).toHaveValue("");
  expect(calls("start")).toHaveLength(0);
});

it("requires a fresh history after a missing or substituted acknowledgement", async () => {
  await open();
  await preview();
  click("notes-public");
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...(await invokeOrchestration<Record<string, unknown>>(cmd, args)), dispatchId: "other",
  }));
  click("notes-share");
  await screen.findByText(/Could not verify the notes/);
  expect(id("notes-query")).toBeDisabled();
  expect(id("notes-history")).not.toHaveTextContent("Ready");
  click("notes-refresh");
  await screen.findByText(/Ready for one retrieval/);
  expect(calls("start")).toHaveLength(1);
  expect(id("notes-refresh")).toHaveFocus();
});

it("rejects unsafe queries and a mismatched or oversized projection before any acknowledgement", async () => {
  expect(validNoteQuery("📝".repeat(64))).toBe(true);
  for (const value of ["", " Atlas", "a\nb", "x\u202e", "a\u0000b", "中".repeat(86), "📝".repeat(65), "<b>", "https://notes.invalid"]) {
    expect(validNoteQuery(value)).toBe(false);
  }
  const endpoint = "orchestration_note_session";
  const offer = await previewNotes(binding, noteSearch, "Atlas");
  const valid = { ...binding, ...offer, status: "review" };
  for (const patch of [
    { generation: "other" }, { taskId: "other" }, { review: "bad" }, { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 120000 },
    { target: { action: noteRead, title: "Atlas", body: "unexpected" } },
    { target: { action: noteSearch, titles: ["other"] } }, { target: { action: noteSearch, titles: [] } },
    { target: { action: noteSearch, titles: ["Atlas", "Atlas"] } }, { target: { action: noteSearch, titles: ["Atlas"], body: "bad" } },
    { target: { action: noteSearch, titles: Array.from({ length: 9 }, (_, i) => "Atlas " + i) } },
  ]) {
    invoke.mockResolvedValueOnce({ ...valid, ...patch });
    await expect(previewNotes(binding, noteSearch, "Atlas")).rejects.toThrow();
  }
  for (const patch of [{ title: "other" }, { body: "" }, { body: "x".repeat(16385) }, { body: "<script>" }, { id: "bad" }]) {
    invoke.mockResolvedValueOnce({ ...valid, target: { action: noteRead, title: "Atlas", body: "ok", ...patch } });
    await expect(previewNotes(binding, noteRead, "Atlas")).rejects.toThrow();
  }
  expect(invoke.mock.calls.every(([name]) => name === endpoint)).toBe(true);
  expect(() => decideNote(binding, { ...offer, expiresAtMs: 1 }, true)).toThrow();
  expect(calls("start")).toHaveLength(0);
});

it("expires the displayed body and resets consent without submitting a decision", async () => {
  await open(true);
  vi.useFakeTimers();
  change("notes-query", "Atlas release");
  await act(async () => { click("notes-preview"); });
  click("notes-public");
  expect(id("notes-share")).toBeEnabled();
  await act(async () => { await vi.advanceTimersByTimeAsync(60005); });
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  expect(id("notes-notice")).toHaveTextContent("Preview expired");
  expect(id("notes-query")).toHaveFocus();
  await act(async () => { click("notes-preview"); });
  expect(id("notes-share")).toBeDisabled();
  expect(calls("start")).toHaveLength(0);
});

it("rejects foreign, duplicated and content-bearing operation history rows", async () => {
  const now = Date.now();
  const row = { operationId: "901f72da-471b-4f89-a4b2-e53c3a59022b", dispatchId: "disp-141", state: "ready",
    startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 90000 };
  for (const items of [[row, row], [{ ...row, title: "Atlas" }], [{ ...row, state: "route" }], [{ ...row, state: "permissions" }]]) {
    invoke.mockResolvedValueOnce({ ...binding, items, status: "history" });
    await expect(noteHistory(binding)).rejects.toThrow();
  }
});

const losses = ["subscription", "vault", "slot", "dispatch", "duplicateDispatch", "capability", "selection", "error",
  "loading", "settingsOpen", "newRunOpen", "page", "visibility"] as const;
type OwnerLoss = typeof losses[number];
function interruptOwner(reason: OwnerLoss, taskId: string) {
  const state = fleet.getState();
  const task = state.tasks.find((row) => row.id === taskId)!;
  const other = taskId === "T-141" ? "T-142" : "T-141";
  if (reason === "subscription") {
    fleet.setState({ subscriptionId: "temporary" });
    fleet.setState({ subscriptionId: state.subscriptionId });
  } else if (reason === "vault") {
    const previous = vault.getState().transitionPending;
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: previous });
  } else if (reason === "slot" || reason === "dispatch" || reason === "duplicateDispatch") {
    fleet.setState({ tasks: state.tasks.map((row) => reason === "duplicateDispatch" && row.id === other
      ? { ...row, activeDispatchId: task.activeDispatchId } : row.id === taskId && reason !== "duplicateDispatch"
        ? { ...row, ...(reason === "slot" ? { slotHeld: false } : { activeDispatchId: "temporary" }) } : row) });
    fleet.setState({ tasks: state.tasks });
  } else if (reason === "capability") {
    fleet.setState({ capabilities: state.capabilities.filter((value) => value !== (taskId === "T-141" ? noteSearch : noteRead)) });
    fleet.setState({ capabilities: state.capabilities });
  } else if (reason === "selection") {
    fleet.setState({ selectedTaskId: other });
    fleet.setState({ selectedTaskId: state.selectedTaskId });
  } else if (reason === "error") {
    fleet.setState({ error: "Unavailable" });
    fleet.setState({ error: state.error });
  } else if (reason === "page") {
    fleet.setState({ page: "usage" });
    fleet.setState({ page: state.page });
  } else if (reason === "visibility") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else {
    fleet.setState({ [reason]: true });
    fleet.setState({ [reason]: state[reason] });
  }
}

// Both the full body and title projection share the private renderer owner.
// Use the original genuinely slot-holding search worker for the slot probe.
const transientCases: ReadonlyArray<readonly [OwnerLoss, boolean]> = [
  ...losses.map((reason) => [reason, reason !== "slot"] as const), ["subscription", false], ["vault", false], ["visibility", false],
];
it.each(transientCases)("retires Notes consent after transient %s (full body: %s), even before React renders", async (reason, read) => {
  await open(read);
  const taskId = read ? "T-142" : "T-141";
  await preview(read ? "Atlas release" : "Atlas");
  click("notes-public");
  const stale = id("notes-share");
  expect(stale).toBeEnabled();
  await act(async () => { interruptOwner(reason, taskId); stale.click(); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0][1].request).toMatchObject({ generation: binding.generation, taskId, dispatchId: `disp-${taskId.slice(2)}` });
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  expect(screen.queryByTestId("fleet-notes-public")).toBeNull();
  expect(screen.queryByTestId("fleet-notes-share")).toBeNull();
  await waitFor(() => expect(id("notes-query")).toHaveValue(""));
  expect(id("notes-preview")).toBeDisabled();
  await preview(read ? "Atlas release" : "Atlas");
  expect(id("notes-public")).not.toBeChecked();
  expect(id("notes-share")).toBeDisabled();
});

it.each([false, true])("dismisses the exact late Notes preview after owner loss (full body: %s)", async (read) => {
  await open(read);
  const taskId = read ? "T-142" : "T-141";
  let finish!: (reply: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  change("notes-query", read ? "Atlas release" : "Atlas");
  click("notes-preview");
  const [name, args] = calls("selectNotes")[0];
  const value = await invokeOrchestration<{ review: string }>(name, args);
  await act(async () => { interruptOwner("subscription", taskId); finish(value); });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0][1].request).toMatchObject({ taskId, dispatchId: `disp-${taskId.slice(2)}`, command: { type: "dismiss", review: value.review } });
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  await waitFor(() => expect(id("notes-query")).toHaveValue(""));
});

it("dismisses the original held Notes preview when moving to another task", async () => {
  await open();
  await preview();
  click("notes-public");
  click("task-item-T-142");
  await waitFor(() => expect(id("notes-query")).toBeEnabled());
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(calls("dismiss")[0][1].request).toMatchObject(binding);
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
});

it("keeps the public Notes empty-Vault policy but never transfers approval across an observed Vault state change", async () => {
  await open(true);
  expect(vault.getState().state).toBe("empty");
  await preview("Atlas release");
  click("notes-public");
  const stale = id("notes-share");
  await act(async () => {
    vault.setState({ state: "unlocked" });
    vault.setState({ state: "empty" });
    stale.click();
  });
  expect(calls("start")).toHaveLength(0);
  expect(calls("dismiss")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  await waitFor(() => expect(id("notes-query")).toHaveValue(""));
  await preview("Atlas release");
  expect(id("notes-share")).toBeDisabled();
});

it("allows independently read Notes history and withdrawal for the valid original task without a new execution slot", async () => {
  await open(true);
  await preview("Atlas release");
  click("notes-public");
  click("notes-share");
  await screen.findByText(/Ready for one retrieval/);
  const previousHistory = calls("history").length;
  act(() => fleet.setState((s) => ({ tasks: s.tasks.map((row) => row.id === "T-142" ? { ...row, slotHeld: false } : row) })));
  await screen.findByText(/Ready for one retrieval/);
  expect(calls("history").length).toBeGreaterThan(previousHistory);
  expect(screen.queryByTestId("fleet-notes-query")).toBeNull();
  expect(screen.queryByTestId("fleet-notes-share")).toBeNull();
  expect(id("notes-revoke")).toBeEnabled();
  click("notes-revoke");
  await screen.findByText(/Access withdrawn before collection/);
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("cancel")[0][1].request).toMatchObject({ taskId: "T-142", dispatchId: "disp-142" });
  expect(calls("start")).toHaveLength(1);
  expect(screen.queryByTestId("fleet-notes-query")).toBeNull();
});

it("never uses a late Notes start acknowledgement after owner loss; fresh receipt readback can revoke it separately", async () => {
  await open(true);
  await preview("Atlas release");
  click("notes-public");
  let finish!: () => void;
  invoke.mockImplementationOnce(async (name, args) => {
    const reply = await invokeOrchestration(name, args);
    await new Promise<void>((resolve) => { finish = resolve; });
    return reply;
  });
  await act(async () => { click("notes-share"); });
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  const previousHistory = calls("history").length;
  await act(async () => { interruptOwner("subscription", "T-142"); });
  await screen.findByText(/Ready for one retrieval/);
  expect(calls("history").length).toBeGreaterThan(previousHistory);
  const freshHistory = calls("history").length;
  await act(async () => { finish(); });
  expect(calls("history")).toHaveLength(freshHistory);
  expect(calls("start")).toHaveLength(1);
  expect(calls("cancel")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-notes-content")).toBeNull();
  expect(id("notes-history")).not.toHaveTextContent("Atlas release");
  click("notes-revoke");
  await screen.findByText(/Access withdrawn before collection/);
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("cancel")[0][1].request).toMatchObject({ taskId: "T-142", dispatchId: "disp-142" });
});
