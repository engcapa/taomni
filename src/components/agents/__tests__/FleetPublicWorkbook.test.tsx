import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { canPlanLocal, localCapabilities, publicCells } from "../../../lib/orchestration/localPlan";
import {
  publicArea, publicCheck, publicChoose, publicPreview, publicReceipts, publicStart,
  type Audience, type Chosen, type Proposal,
} from "../../../lib/orchestration/publicWorkbook";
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
const path = "/?fleetFixture=public-workbook";
const endpoint = "orchestration_workbook_session";
const id = (key: string) => screen.getByTestId("fleet-worker-book-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-worker-book-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-worker-book-" + key);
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

async function choice(sheet = "2", range = "A1:B2") {
  click("choose");
  expect(await shown("source")).toHaveTextContent("quarterly.xlsx · 7115 bytes");
  expect(id("sheet")).toHaveFocus();
  expect(id("sheet")).not.toHaveTextContent("Internal");
  expect(id("preview")).toBeDisabled();
  expect(id("range")).toBeDisabled();
  input("sheet", sheet);
  input("range", range);
}

async function preview() {
  await choice();
  click("preview");
  await shown("values");
  expect(id("discard")).toHaveFocus();
  expect(id("allow")).toBeDisabled();
  expect(id("public")).not.toBeChecked();
  expect(id("recipient")).toHaveTextContent("Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
}

it("advertises only an explicit main-window exclusive public capability and never promotes the owner reader", () => {
  const settings = { publicWorkbook: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities: localCapabilities(["run.plan"], "main", settings) };
  const plan: RunPlan = { objective: "Check summary", projectId: "example", baseRef: "main", leadAgent: "Codex", workspaceAction: publicCells };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", publicCells]);
  for (const extra of [
    { allowWrite: true }, { leadAgent: "other" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { noteAction: "notes.read" as const },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ]) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  const personal = localCapabilities([publicCells, "run.plan"], "main", { ...settings, publicWorkbook: false, ownerWorkbook: true });
  expect(personal).toEqual(["run.plan", "viewer.ownerWorkbook"]);
  expect(canPlanLocal("Codex", personal, publicCells)).toBe(false);
  expect(localCapabilities(ctx.capabilities, "other", settings)).toEqual(["run.plan"]);
  expect(planScope(plan, { ...ctx, windowLabel: "other" })).toBeNull();
  expect(publicArea("A1:H8")?.addresses).toHaveLength(64);
  for (const value of ["A1:A9", "A1:I2", "A01", "B3:A1", "Sheet!A1", "A1:A1"]) {
    expect(publicArea(value)).toBeUndefined();
  }
});

it("requires the independent plan checkbox and a new grant review after a Vault change", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  change("new-run-objective", "Check approved public totals");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  fireEvent.click(other("request-workbook"));
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(publicCells);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [[publicCells], ["worktree:read"], ["worktree:read", "viewer.read_xlsx"],
    ["worktree:read", publicCells, "notes.read"]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", publicCells]));
  expect(requests("choose")).toHaveLength(0);
  expect(requests("start")).toHaveLength(0);
});

it("shows every field and the original audience, then withdraws the one unclaimed operation", async () => {
  await open();
  await preview();
  expect(id("values")).toHaveTextContent("Inventory · A1:B2");
  expect(id("values")).toHaveTextContent("上海");
  expect(id("values")).toHaveTextContent("true");
  expect(id("values").querySelectorAll("tbody tr")).toHaveLength(4);
  expect(requests("start")).toEqual([]);
  click("public");
  click("allow");
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for one retrieval"));
  expect(absent("values")).toBeNull();
  expect(id("choose")).toBeDisabled();
  expect(id("history")).not.toHaveTextContent("Inventory");
  const [start] = requests("start");
  expect(start.command).toEqual({ type: "start", projectionDigest: expect.stringMatching(/^[0-9a-f]{64}$/), confirmed: true, acknowledgePublicWorkbook: true,
    proposal: expect.any(String), review: requests("review")[0].command.review });
  expect(start.context).toEqual(requests("choose")[0].context);
  expect(JSON.stringify(start)).not.toContain("quarterly");
  expect(JSON.stringify(start)).not.toContain("上海");
  expect(invoke.mock.calls.some(([n]) => n === "orchestration_local_workbook")).toBe(false);
  expect(JSON.stringify(fleet.getState())).not.toContain("quarterly.xlsx");
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access ended before release"));
  expect(requests("cancel")).toHaveLength(1);
  expect(id("choose")).toHaveFocus();
  expect(id("choose")).toBeEnabled();
});

it("rejects hidden and formula choices, validates input after composition and discards without authorizing", async () => {
  await open();
  await choice("1", "A1:C2");
  click("preview");
  expect(await shown("notice")).toHaveTextContent("No range is available");
  expect(absent("values")).toBeNull();
  expect(id("choose")).toHaveFocus();
  await choice("1", "A1:A9");
  fireEvent.blur(id("range"));
  expect(id("range")).toHaveAccessibleDescription(/within 8 columns/);
  click("preview");
  expect(id("range")).toHaveFocus();
  input("sheet", "2");
  expect(id("range")).toHaveValue("");
  input("range", "A1:B2");
  fireEvent.keyDown(id("range"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("range"), { key: "Escape", keyCode: 229 });
  expect(requests("review")).toHaveLength(1);
  fireEvent.keyDown(id("range"), { key: "Enter" });
  await shown("values");
  click("public");
  click("discard");
  expect(absent("values")).toBeNull();
  expect(id("choose")).toHaveFocus();
  await preview();
  expect(requests("start")).toHaveLength(0);
});

it("does not publish a late reply after cancellation, switching task, or losing the original subscriber", async () => {
  await open("&publicDelayed=1");
  await choice();
  click("preview");
  await waitFor(() => expect(requests("review")).toHaveLength(1));
  expect(id("progress")).toHaveTextContent("Checking the original");
  click("discard");
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("values")).toBeNull();
  window.history.replaceState({}, "", path);
  await preview();
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("values")).toBeNull();
  await choice();
  click("preview");
  expect(await shown("recipient")).toHaveTextContent("Codex");
  act(() => fleet.setState({ subscriptionId: "replaced" }));
  await waitFor(() => expect(absent("values")).toBeNull());
  expect(requests("dismiss").map((args) => args.taskId)).toEqual(["T-141", "T-141", "T-142"]);
  expect(requests("start")).toHaveLength(0);
});

it("discards a preview on lock and refuses to restore it on a new Vault epoch", async () => {
  await open();
  await preview();
  click("public");
  const epoch = vault.getState().securityEpoch;
  act(() => vault.setState({ state: "locked", securityEpoch: epoch + 1 }));
  expect(absent("values")).toBeNull();
  expect(absent("choose")).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: epoch + 2 }));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("allow")).toBeNull();
  expect(requests("start")).toEqual([]);
});

it("shows an uncertain approval only through refreshed status and never retries it automatically", async () => {
  await open("&publicLost=1");
  await preview();
  click("public");
  click("allow");
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(id("choose")).toBeDisabled();
  expect(absent("values")).toBeNull();
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Waiting for one retrieval");
  expect(requests("start")).toHaveLength(1);
  expect(id("revoke")).toBeEnabled();
});

it("distinguishes a consumed receipt from an approval and prevents retroactive withdrawal", async () => {
  await open("&publicClaimed=1");
  await preview();
  click("public");
  click("allow");
  await waitFor(() => expect(id("history")).toHaveTextContent("Claimed once"));
  expect(absent("revoke")).toBeNull();
  expect(id("choose")).toBeEnabled();
  expect(id("history")).not.toHaveTextContent("上海");
});

function sample() {
  const base = { generation: "g", taskId: "t", dispatchId: "d", context: crypto.randomUUID() };
  const b: Audience = { ...base, subscriptionId: "sub", agentId: "Codex", runId: "r" };
  const file: Chosen = { context: b.context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 100000,
    file: { name: "public.xlsx", digest: "e".repeat(64), bytes: 7115, sheets: [{ index: 1, name: "Sales" }] } };
  const offer: Proposal = { ...file, expiresAtMs: Date.now() + 45000, sheet: file.file.sheets[0], proposal: crypto.randomUUID(),
    range: "A1", cells: [{ address: "A1", kind: "number", value: "12" }], agentId: b.agentId, runId: b.runId };
  return { base, b, file, offer };
}

it("does not bind private replies, substituted sheets, recipients, addresses, fields or hidden source details", async () => {
  const { base, b, file, offer } = sample();
  invoke.mockResolvedValueOnce({ ...file, status: "chosen" });
  await expect(publicChoose(b)).rejects.toThrow();
  for (const patch of [
    { taskId: "x" }, { dispatchId: "y" }, { context: crypto.randomUUID() }, { agentId: "other" }, { runId: "z" },
    { proposal: offer.review }, { sheet: { index: 1, name: "Other" } }, { range: "A1:A2" },
    { file: { ...offer.file, digest: "b".repeat(64) } }, { file: { ...offer.file, path: "/tmp/file" } },
    { cells: [{ address: "A1", kind: "formula", value: "2" }] },
    { cells: [{ address: "A1", kind: "text", value: "path/file" }] },
    { cells: [{ address: "A1", kind: "text", value: "api-key" }] },
    { cells: [{ address: "A1", kind: "number", value: "12", formula: "A1" }] },
    { expiresAtMs: Date.now() + 66000 },
  ]) {
    invoke.mockResolvedValueOnce({ ...base, ...offer, status: "review", ...patch });
    await expect(publicPreview(b, file, 1, "A1")).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, ...offer, status: "review" });
  expect((await publicPreview(b, file, 1, "A1")).cells[0].value).toBe("12");
});

it("requires current proposal consent and history free of spreadsheet contents", async () => {
  const { b, file, offer, base } = sample();
  await expect(publicStart(b, file, offer, false, () => true)).rejects.toThrow();
  await expect(publicStart(b, file, offer, true, () => false)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce({ ...base, review: file.review, proposal: offer.proposal, status: "current", expiresAtMs: file.expiresAtMs });
  await expect(publicCheck(b, file, offer)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...base, status: "started", review: file.review, proposal: crypto.randomUUID(),
    expiresAtMs: Date.now() + 90000, operationId: crypto.randomUUID() });
  await expect(publicStart(b, file, offer, true, () => true)).rejects.toThrow();
  const { context: _private, ...bound } = base;
  invoke.mockResolvedValueOnce({ ...bound, status: "history", items: [{
    operationId: crypto.randomUUID(), dispatchId: "d", state: "ready", startedAtMs: 1, expiresAtMs: 22, updatedAtMs: 2, cells: [],
  }] });
  await expect(publicReceipts(b)).rejects.toThrow();
});

it("withholds a label split down one column, clears the proposal and allows a fresh selection", async () => {
  await open("&publicSplit=1");
  await choice("1", "A1:B3");
  click("preview");
  expect(await shown("notice")).toHaveTextContent("No range is available");
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(absent("allow")).toBeNull();
  expect(id("choose")).toHaveFocus();
  expect(id("history")).toHaveTextContent("No deliveries recorded");
  await preview();
  expect(id("values")).toHaveTextContent("上海");
  expect(requests("review")).toHaveLength(2);
  expect(requests("start")).toEqual([]);
});
