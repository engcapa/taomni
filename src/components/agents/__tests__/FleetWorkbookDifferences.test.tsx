import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { canPlanLocal, localCapabilities, publicCells, workbookDifferences } from "../../../lib/orchestration/localPlan";
import { planScope, type RunPlan } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=workbook-differences";
const endpoint = "orchestration_workbook_session";
const id = (key: string) => screen.getByTestId("fleet-compare-book-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-compare-book-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-compare-book-" + key);
const requests = (type: string) => invoke.mock.calls
  .filter(([name, args]) => name === endpoint && args.request.command.type === type)
  .map(([, args]) => args.request);
const other = (key: string) => screen.getByTestId("fleet-" + key);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", path);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});

async function open(extra = "") {
  window.history.replaceState({}, "", path + extra);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(id("choose")).toBeEnabled());
}

async function choice(base = "1", next = "2", range = "A1:B4") {
  click("choose");
  expect(await shown("source")).toHaveTextContent("quarterly.xlsx · 7115 bytes");
  expect(id("baseline")).toHaveFocus();
  expect(id("baseline")).not.toHaveTextContent("Internal");
  expect(id("candidate")).toBeDisabled();
  expect(id("range")).toBeDisabled();
  expect(id("preview")).toBeDisabled();
  input("baseline", base);
  expect(id("candidate").querySelector('option[value="' + base + '"]')).toBeNull();
  expect(id("candidate").querySelectorAll("option")).toHaveLength(2);
  input("candidate", next);
  input("range", range);
}

async function preview() {
  await choice();
  click("preview");
  await shown("values");
  expect(id("discard")).toHaveFocus();
  expect(id("allow")).toBeDisabled();
  expect(id("recipient")).toHaveTextContent("Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
  for (const name of ["base-consent", "next-consent", "result-consent"]) expect(id(name)).not.toBeChecked();
}

function consent() {
  click("base-consent");
  expect(id("allow")).toBeDisabled();
  click("result-consent");
  expect(id("allow")).toBeDisabled();
  click("next-consent");
  expect(id("allow")).toBeEnabled();
  click("base-consent");
  expect(id("allow")).toBeDisabled();
  click("base-consent");
  expect(id("allow")).toBeEnabled();
}

it("advertises comparison as an exclusive owner grant, separate from cell and personal reader grants", () => {
  const settings = { workbookDifferences: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const raw = ["run.plan", publicCells, workbookDifferences];
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities: localCapabilities(raw, "main", settings) };
  const plan: RunPlan = { objective: "Check changes", projectId: "example", baseRef: "main",
    leadAgent: "Codex", workspaceAction: workbookDifferences };
  expect(ctx.capabilities).toEqual(["run.plan", workbookDifferences]);
  expect(planScope(plan, ctx)).toEqual(["worktree:read", workbookDifferences]);
  for (const extra of [
    { allowWrite: true }, { leadAgent: "other" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { noteAction: "notes.read" as const }, { workspaceAction: publicCells },
    { requestPostgres: true }, { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ] as const) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  const single = localCapabilities(raw, "main", { ...settings, workbookDifferences: false, publicWorkbook: true, ownerWorkbook: true });
  expect(canPlanLocal("Codex", single, workbookDifferences)).toBe(false);
  expect(planScope(plan, { ...ctx, capabilities: single })).toBeNull();
  expect(localCapabilities(raw, "other", settings)).toEqual(["run.plan"]);
  expect(planScope(plan, { ...ctx, windowLabel: "other" })).toBeNull();
  expect(canPlanLocal("builtin-llm", ctx.capabilities, workbookDifferences)).toBe(false);
});

it("keeps the single-range checkbox exclusive and requires approval of a separate comparison plan", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  change("new-run-objective", "Check public changes");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  fireEvent.click(other("request-workbook"));
  expect(screen.queryByTestId("fleet-request-job")).toBeNull();
  expect(other("plan-scope")).toHaveTextContent(publicCells);
  fireEvent.click(other("request-workbook"));
  change("request-job", workbookDifferences);
  expect(other("request-workbook")).toBeDisabled();
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(workbookDifferences);
  expect(other("plan-scope")).not.toHaveTextContent(publicCells);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [[workbookDifferences], ["worktree:read"], ["worktree:read", publicCells],
    ["worktree:read", workbookDifferences, publicCells]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", workbookDifferences]));
  expect(requests("choose")).toEqual([]);
  expect(requests("startComparison")).toEqual([]);
});

it("shows two typed grids and the exact projection, then delivers only an opaque affirmative decision", async () => {
  await open();
  expect(screen.queryByTestId("fleet-worker-book-choose")).toBeNull();
  await preview();
  const table = id("values");
  expect(table).toHaveAccessibleName("Changes from Totals to Inventory in A1:B4");
  const entries = Array.from(table.querySelectorAll("tbody tr"));
  expect(entries).toHaveLength(8);
  expect(entries[2]).toHaveTextContent("Keyboard");
  expect(entries[2]).toHaveTextContent("上海");
  expect(entries[2]).toHaveTextContent("Value changed");
  expect(entries[3]).toHaveTextContent("12");
  expect(entries[3]).toHaveTextContent("true");
  expect(entries[3]).toHaveTextContent("Type changed");
  expect(entries[5]).toHaveTextContent("Removed");
  expect(entries[7]).toHaveTextContent("Unchanged");
  expect(table).not.toHaveTextContent("Next page");
  expect(table).not.toHaveTextContent("46353");
  expect(id("deadline")).toHaveTextContent("model provider");
  consent();
  click("allow");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(id("choose")).toBeDisabled();
  expect(id("refresh")).toHaveFocus();
  const [request] = requests("startComparison");
  expect(requests("startComparison")).toHaveLength(1);
  expect(request.purpose).toBe("differences");
  expect(request.subscriptionId).toEqual(requests("choose")[0].subscriptionId);
  expect(request.context).toEqual(requests("choose")[0].context);
  expect(request.command).toEqual({
    type: "startComparison", review: requests("compare")[0].command.review, proposal: expect.any(String),
    projectionDigest: expect.stringMatching(/^[0-9a-f]{64}$/), confirmed: true, acknowledgeBaseline: true,
    acknowledgeCandidate: true, acknowledgeDifferences: true,
  });
  for (const value of ["上海", "Totals", "Inventory", "quarterly", "valueChanged", "A1:B4"]) {
    expect(JSON.stringify(request)).not.toContain(value);
    expect(id("history")).not.toHaveTextContent(value);
    expect(JSON.stringify(fleet.getState())).not.toContain(JSON.stringify(value));
  }
  expect(requests("start")).toHaveLength(0);
  expect(invoke.mock.calls.some(([name]) => name === "orchestration_local_workbook")).toBe(false);
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access ended before release"));
  expect(requests("cancel")).toHaveLength(1);
  expect(id("choose")).toHaveFocus();
  expect(id("choose")).toBeEnabled();
});

it("clears the area on each side change, accepts only canonical coordinates and respects input method composition", async () => {
  await open();
  await choice("1", "2", "A1:I1");
  fireEvent.keyDown(id("range"), { key: "Enter" });
  expect(id("range")).toHaveAccessibleDescription(/within 8 columns/);
  expect(id("range")).toHaveFocus();
  input("baseline", "2");
  expect(id("candidate")).toHaveValue("");
  expect(id("range")).toHaveValue("");
  expect(id("range")).toBeDisabled();
  input("candidate", "1");
  input("range", "A1:B4");
  fireEvent.keyDown(id("range"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("range"), { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(id("range"), { key: "Enter", repeat: true });
  expect(requests("compare")).toHaveLength(0);
  fireEvent.keyDown(id("range"), { key: "Enter" });
  expect(await shown("values")).toHaveAccessibleName("Changes from Inventory to Totals in A1:B4");
  expect(id("values")).toHaveTextContent("Added");
  click("next-consent");
  click("discard");
  expect(id("choose")).toHaveFocus();
  await choice();
  fireEvent.keyDown(id("range"), { key: "Escape" });
  expect(absent("range")).toBeNull();
  await preview();
  expect(requests("startComparison")).toHaveLength(0);
});

it.each(["A1:C2", "A3:B3", "C2"])("withholds both sides for styled, formula or all-blank input in %s", async (area) => {
  await open();
  await choice("1", "2", area);
  click("preview");
  expect(await shown("notice")).toHaveTextContent("Could not verify both areas");
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(id("choose")).toHaveFocus();
  expect(requests("startComparison")).toHaveLength(0);
});

it.each(["diffChanged", "diffCorrupt"])("rejects a replacement or reordered projection before displaying a grid (%s)", async (flag) => {
  await open("&" + flag + "=1");
  await choice();
  click("preview");
  expect(await shown("notice")).toHaveTextContent("Could not verify both areas");
  expect(absent("values")).toBeNull();
  expect(absent("recipient")).toBeNull();
  expect(requests("startComparison")).toEqual([]);
});

it("discards both an outstanding choice and a returned selection after cancelling the original review", async () => {
  await open("&diffPicker=1");
  click("choose");
  await shown("progress");
  click("discard");
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("source")).toBeNull();
  window.history.replaceState({}, "", path + "&diffDelay=1");
  await choice();
  click("preview");
  await waitFor(() => expect(requests("compare")).toHaveLength(1));
  click("discard");
  expect(id("notice")).toHaveTextContent("Selection discarded");
  expect(id("choose")).toHaveFocus();
  expect(absent("values")).toBeNull();
  expect(requests("dismiss").map((b) => b.context)).toEqual(requests("choose").map((b) => b.context));
  expect(requests("startComparison")).toHaveLength(0);
});

it("discards both sides and all acknowledgements on task, owner subscription and capability changes", async () => {
  await open();
  await preview();
  consent();
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("values")).toBeNull();
  await choice();
  click("preview");
  expect(await shown("recipient")).toHaveTextContent("Codex");
  expect(id("allow")).toBeDisabled();
  act(() => fleet.setState({ subscriptionId: "replaced" }));
  await waitFor(() => expect(absent("values")).toBeNull());
  await waitFor(() => expect(id("choose")).toBeEnabled());
  await choice();
  click("preview");
  await shown("values");
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((x) => x !== workbookDifferences) }));
  expect(absent("values")).toBeNull();
  expect(absent("choose")).toBeNull();
  expect(requests("dismiss").map((args) => args.taskId)).toEqual(["T-141", "T-142", "T-142"]);
  expect(requests("startComparison")).toHaveLength(0);
});

it("drops approval and raw worksheet values before a different Vault epoch becomes usable", async () => {
  await open();
  await preview();
  consent();
  const epoch = vault.getState().securityEpoch;
  act(() => vault.setState({ state: "locked", securityEpoch: epoch + 1 }));
  expect(absent("values")).toBeNull();
  expect(absent("choose")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: epoch + 2 }));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("allow")).toBeNull();
  expect(requests("startComparison")).toEqual([]);
});

it("requires explicit history readback on lost approval and withdrawal responses", async () => {
  await open("&diffLost=1&diffWithdrawLost=1");
  await preview();
  consent();
  click("allow");
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(id("choose")).toBeDisabled();
  expect(absent("values")).toBeNull();
  expect(absent("history")).toBeNull();
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Waiting for the original Worker");
  click("revoke");
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(id("choose")).toBeDisabled();
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Access ended before release");
  expect(requests("startComparison")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
  expect(id("choose")).toBeEnabled();
});

it("marks a consumed decision as non-replayable in both languages", async () => {
  await open("&diffClaimed=1");
  await preview();
  consent();
  click("allow");
  await waitFor(() => expect(id("history")).toHaveTextContent("Claim recorded"));
  expect(absent("revoke")).toBeNull();
  expect(id("choose")).toBeEnabled();
  act(() => setLocale("zh-CN"));
  await waitFor(() => expect(id("history")).toHaveTextContent("回执丢失也不能重领"));
  expect(id("scope")).toHaveTextContent("相同区域");
  expect(id("history")).not.toHaveTextContent("上海");
});

it("rejects fragments interleaved down a column of both sheets, then allows a fresh safe comparison", async () => {
  await open("&diffSplit=1");
  await choice("1", "2", "A1:B2");
  click("preview");
  expect(await shown("notice")).toHaveTextContent("Could not verify both areas");
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(absent("allow")).toBeNull();
  expect(id("choose")).toHaveFocus();
  expect(id("history")).toHaveTextContent("No deliveries recorded");
  await preview();
  expect(id("values")).toHaveTextContent("上海");
  expect(requests("compare")).toHaveLength(2);
  expect(requests("startComparison")).toEqual([]);
});
