import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { canPlanLocal, localCapabilities, publicCells, publicArchive, publicWordTable, workbookDifferences } from "../../../lib/orchestration/localPlan";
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
const path = "/?fleetFixture=public-archive";
const endpoint = "orchestration_workbook_session";
const id = (key: string) => screen.getByTestId("fleet-archive-" + key);
const click = (key: string) => fireEvent.click(id(key));
const shown = (key: string) => screen.findByTestId("fleet-archive-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-archive-" + key);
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


it("explains that parent markers count toward the limit but only files can be selected", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("The 64-entry limit includes parent folders. Only files get selection numbers.");
  await choice();
  click("preview");
  await shown("recipient");
  expect(id("members")).toHaveTextContent("1. README.md");
  expect(id("members")).toHaveTextContent("3. docs/status.json");
  expect(id("members")).not.toHaveTextContent("catalog.csv");
  expect(requests("reviewArchiveMembers")[0].command.memberNumbers).toEqual([1, 3]);
  expect(requests("startArchiveMembers")).toEqual([]);
});

function toggle(number: number) {
  click("item-" + number);
}

async function choice() {
  click("choose");
  expect(await shown("source")).toHaveTextContent("plan.zip · 369 bytes");
  expect(id("item-1")).toHaveFocus();
  expect(id("item-1")).not.toBeChecked();
  expect(id("preview")).toBeDisabled();
  expect(id("members")).toHaveAccessibleName("ZIP inventory · 3 entries · 47 bytes");
  expect(id("members")).toHaveTextContent("catalog.csv");
  toggle(3);
  toggle(1);
  expect(id("count")).toHaveTextContent("2 of 16 selected");
}

async function preview() {
  await choice();
  click("preview");
  await shown("recipient");
  expect(id("discard")).toHaveFocus();
  expect(id("content")).not.toBeChecked();
  expect(id("recipient-check")).not.toBeChecked();
  expect(id("allow")).toBeDisabled();
}

function authorize() {
  click("content");
  expect(id("allow")).toBeDisabled();
  click("recipient-check");
  expect(id("allow")).toBeEnabled();
  click("content");
  expect(id("allow")).toBeDisabled();
  click("content");
  click("allow");
}

it("issues a main-only explicit ZIP inventory plan, never through a raw capability or the private reader", () => {
  const settings = { maxConcurrentSlots: 2, activeSlots: 1, publicArchive: true };
  const raw = ["run.plan", publicCells, workbookDifferences, publicArchive, publicWordTable, "viewer.ownerWordTable"];
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities: localCapabilities(raw, "main", settings) };
  const plan: RunPlan = { objective: "Review ZIP names", projectId: "example", baseRef: "main",
    leadAgent: "Codex", workspaceAction: publicArchive };
  expect(ctx.capabilities).toEqual(["run.plan", publicArchive]);
  expect(planScope(plan, ctx)).toEqual(["worktree:read", publicArchive]);
  for (const extra of [
    { allowWrite: true }, { leadAgent: "other" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { noteAction: "notes.read" as const }, { workspaceAction: publicCells },
    { workspaceAction: workbookDifferences }, { requestPostgres: true },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ] as const) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  const otherModes = localCapabilities(raw, "main", {
    ...settings, publicArchive: false, publicWordTable: true, publicWorkbook: true, workbookDifferences: true, ownerWordTable: true,
  });
  expect(canPlanLocal("Codex", otherModes, publicArchive)).toBe(false);
  expect(planScope(plan, { ...ctx, capabilities: otherModes })).toBeNull();
  expect(localCapabilities(raw, "other", settings)).toEqual(["run.plan"]);
  expect(planScope(plan, { ...ctx, windowLabel: "other" })).toBeNull();
  expect(canPlanLocal("builtin-llm", ctx.capabilities, publicArchive)).toBe(false);
});

it("requires separate ZIP approval of the read-only plan before any file can be chosen", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  change("new-run-objective", "Review ZIP names");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", publicArchive);
  expect(other("request-workbook")).toBeDisabled();
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(publicArchive);
  expect(other("plan-scope")).not.toHaveTextContent(publicCells);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [["worktree:read", publicWordTable], [publicArchive], ["worktree:read"], ["worktree:read", workbookDifferences],
    ["worktree:read", publicArchive, publicCells]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", publicArchive]));
  expect(requests("choose")).toEqual([]);
  expect(requests("startArchiveMembers")).toEqual([]);
});


it("displays exactly the approved names and sizes and transmits only the bound decision", async () => {
  await open();
  await preview();
  expect(id("members")).toHaveAccessibleName("For this Worker · 2 entries · 37 bytes");
  expect(id("members")).toHaveTextContent("README.md");
  expect(id("members")).toHaveTextContent("docs/status.json");
  expect(id("members")).not.toHaveTextContent("catalog.csv");
  expect(id("members").querySelectorAll("tbody tr")).toHaveLength(2);
  expect(id("members").querySelector("a,img,button")).toBeNull();
  expect(id("recipient")).toHaveTextContent("Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
  expect(id("deadline")).toHaveTextContent("cannot recall");
  authorize();
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(absent("source")).toBeNull();
  expect(absent("members")).toBeNull();
  expect(id("choose")).toBeDisabled();
  expect(id("refresh")).toHaveFocus();
  expect(requests("startArchiveMembers")).toHaveLength(1);
  const [start] = requests("startArchiveMembers");
  const [offer] = requests("reviewArchiveMembers");
  expect(offer.command.memberNumbers).toEqual([1, 3]);
  expect(start.purpose).toBe("publicArchive");
  expect(start.subscriptionId).toBe(requests("choose")[0].subscriptionId);
  expect(start.context).toBe(requests("choose")[0].context);
  expect(start.command).toEqual({
    type: "startArchiveMembers", review: offer.command.review, proposal: expect.any(String),
    projectionDigest: expect.stringMatching(/^[0-9a-f]{64}$/), confirmed: true, acknowledgePublicNames: true,
    acknowledgeRecipient: true,
  });
  for (const value of ["plan.zip", "README.md", "docs/status.json", "catalog.csv", "Member body"]) {
    expect(JSON.stringify(start)).not.toContain(value);
    expect(id("history")).not.toHaveTextContent(value);
    expect(JSON.stringify(fleet.getState())).not.toContain(JSON.stringify(value));
  }
  expect(requests("start")).toEqual([]);
  expect(requests("startPublicTable")).toEqual([]);
  expect(invoke.mock.calls.some(([name]) => name === "orchestration_local_workbook")).toBe(false);
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access ended before release"));
  expect(id("choose")).toHaveFocus();
  expect(id("choose")).toBeEnabled();
  expect(requests("cancel")).toHaveLength(1);
});

it("retains keyboard and IME ownership while adding and removing members", async () => {
  await open();
  await choice();
  expect(id("item-1")).toBeChecked();
  toggle(1);
  expect(id("count")).toHaveTextContent("1 of 16 selected");
  toggle(3);
  expect(id("preview")).toBeDisabled();
  fireEvent.keyDown(id("item-1"), { key: "Escape", isComposing: true });
  fireEvent.keyDown(id("item-1"), { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(id("item-1"), { key: "Escape", repeat: true });
  expect(requests("dismiss")).toEqual([]);
  toggle(2);
  click("preview");
  await shown("recipient");
  expect(id("members")).toHaveTextContent("catalog.csv");
  expect(id("members")).not.toHaveTextContent("README.md");
  click("content");
  fireEvent.keyDown(id("recipient-check"), { key: "Escape" });
  expect(id("choose")).toHaveFocus();
  expect(requests("startArchiveMembers")).toEqual([]);
  await preview();
  click("discard");
  expect(requests("dismiss")).toHaveLength(2);
});

it("keeps last entries reachable without crossing the sixteen-member ceiling", async () => {
  await open("&archiveMany=1");
  click("choose");
  expect(await shown("members")).toHaveTextContent("file08.md");
  expect(id("prev")).toBeDisabled();
  for (let i = 1; i <= 8; i++) toggle(i);
  click("next");
  expect(id("item-1")).toHaveFocus();
  for (let i = 1; i <= 8; i++) toggle(i);
  click("next");
  expect(id("item-1")).toBeDisabled();
  click("prev");
  expect(id("item-8")).toBeChecked();
  toggle(8);
  for (let i = 2; i < 8; i++) click("next");
  expect(id("members")).toHaveTextContent("file64.md");
  expect(id("next")).toBeDisabled();
  toggle(8);
  click("preview");
  await shown("recipient");
  expect(id("members").querySelectorAll("tbody tr")).toHaveLength(16);
  expect(id("members")).toHaveTextContent("file64.md");
  expect(id("members")).not.toHaveTextContent("file16.md");
});

it("blocks a sensitive combination until the user removes an entry", async () => {
  await open("&archiveSplit=1");
  click("choose");
  await shown("item-1");
  toggle(1);
  toggle(2);
  click("preview");
  expect(await shown("invalid")).toHaveTextContent("may reveal sensitive information");
  expect(id("item-1")).toHaveFocus();
  expect(requests("reviewArchiveMembers")).toHaveLength(0);
  toggle(1);
  expect(absent("invalid")).toBeNull();
  click("preview");
  await shown("recipient");
  expect(requests("reviewArchiveMembers")[0].command.memberNumbers).toEqual([2]);
});

it.each(["archiveCancel", "archiveUnsafe"])("clears rejected or cancelled picker output for %s", async (flag) => {
  await open("&" + flag + "=1");
  click("choose");
  expect(await shown("notice")).toHaveTextContent(flag === "archiveCancel" ? "Selection discarded" : "Cannot verify");
  expect(id("choose")).toHaveFocus();
  expect(absent("members")).toBeNull();
  expect(document.body.textContent).not.toContain("../private");
  expect(requests("reviewArchiveMembers")).toHaveLength(0);
});

it("never forwards consent to a different dispatch or subscription", async () => {
  await open();
  await preview();
  click("content");
  click("recipient-check");
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("members")).toBeNull();
  await preview();
  expect(id("recipient")).toHaveTextContent("Codex");
  act(() => fleet.setState({ subscriptionId: "later" }));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("members")).toBeNull();
  await preview();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== publicArchive) }));
  expect(absent("members")).toBeNull();
  expect(absent("choose")).toBeNull();
  expect(requests("dismiss").map((item) => item.taskId)).toEqual(["T-141", "T-142", "T-142"]);
  expect(requests("startArchiveMembers")).toEqual([]);
});

it("drops the preview on Vault transition, then requires fresh consent after unlock", async () => {
  await open();
  await preview();
  click("content");
  const epoch = vault.getState().securityEpoch;
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("members")).toBeNull();
  expect(absent("choose")).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "unlocked", securityEpoch: epoch + 2 }));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  await preview();
  expect(requests("startArchiveMembers")).toEqual([]);
});

it.each(["archivePicker", "archiveDelay"])("discards a late %s and ignores its eventual answer", async (flag) => {
  await open("&" + flag + "=1");
  if (flag === "archiveDelay") {
    await choice();
    click("preview");
  } else click("choose");
  expect(await shown("progress")).toHaveTextContent("Checking the original selection");
  const action = id(flag === "archivePicker" ? "choose" : "preview");
  expect(action).toHaveAttribute("aria-busy", "true");
  expect(action).toBeDisabled();
  click("discard");
  await waitFor(() => expect(id("notice")).toHaveTextContent("Selection discarded"));
  expect(id("choose")).toHaveFocus();
  expect(absent("source")).toBeNull();
  expect(absent("members")).toBeNull();
  expect(requests("startArchiveMembers")).toEqual([]);
});

it("withholds a malformed reply without persisting a partial inventory", async () => {
  await open("&archiveCorrupt=1");
  await choice();
  click("preview");
  expect(await shown("notice")).toHaveTextContent("Cannot verify this ZIP");
  expect(id("notice")).toHaveTextContent("without extra fields or comments");
  act(() => setLocale("zh-CN"));
  expect(id("notice")).toHaveTextContent("无额外字段和注释");
  expect(id("choose")).toHaveFocus();
  expect(absent("source")).toBeNull();
  expect(absent("members")).toBeNull();
});

it("rejects file changes after display and clears the previous two decisions", async () => {
  await open("&archiveChanged=1");
  await preview();
  click("content");
  click("recipient-check");
  expect(await screen.findByTestId("fleet-archive-notice", {}, { timeout: 4500 })).toHaveTextContent("Cannot verify");
  expect(absent("members")).toBeNull();
  expect(absent("allow")).toBeNull();
  expect(requests("startArchiveMembers")).toEqual([]);
});

it("requires manual readback after both lost decisions without replaying either", async () => {
  await open("&archiveLost=1&archiveRevokeLost=1");
  await preview();
  authorize();
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(id("choose")).toBeDisabled();
  expect(absent("members")).toBeNull();
  expect(absent("history")).toBeNull();
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Waiting for the original Worker");
  click("revoke");
  expect(await shown("notice")).toHaveTextContent("The result is uncertain");
  expect(id("choose")).toBeDisabled();
  click("refresh");
  expect(await shown("history")).toHaveTextContent("Access ended before release");
  expect(requests("startArchiveMembers")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it("distinguishes irreversible collection from ready status", async () => {
  await open("&archiveConsumed=1");
  await preview();
  authorize();
  await waitFor(() => expect(id("history")).toHaveTextContent("Claim recorded"));
  expect(absent("revoke")).toBeNull();
  expect(id("choose")).toBeEnabled();
  expect(requests("startArchiveMembers")).toHaveLength(1);
});

it("withdraws a preview even when React batches the removal and restoration of its capability", async () => {
  await open();
  await preview();
  click("content");
  const capabilities = fleet.getState().capabilities;
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((c) => c !== publicArchive) });
    fleet.setState({ capabilities });
  });
  expect(absent("members")).toBeNull();
  expect(absent("source")).toBeNull();
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("startArchiveMembers")).toEqual([]);
});

it("erases expired review and never approves it", async () => {
  await open("&archiveShort=1");
  await preview();
  click("recipient-check");
  expect(await screen.findByTestId("fleet-archive-notice", {}, { timeout: 6500 })).toHaveTextContent("The review ended");
  expect(absent("members")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(requests("startArchiveMembers")).toEqual([]);
}, 9000);

it("keeps the same recipient and approved names when the owner switches languages", async () => {
  await open();
  await preview();
  act(() => setLocale("zh-CN"));
  expect(id("scope")).toHaveTextContent("模型提供方");
  expect(id("scope")).toHaveTextContent("连同父目录记录最多 64 项，只有文件参与编号");
  expect(id("members")).toHaveAccessibleName("本次提供给 Worker 的清单 · 2 项 · 37 字节");
  expect(id("members")).toHaveTextContent("README.md");
  expect(id("recipient")).toHaveTextContent("Claude Code");
  expect(id("allow")).toBeDisabled();
  click("discard");
  expect(id("choose")).toHaveTextContent("选择 ZIP 文件");
  expect(requests("startArchiveMembers")).toEqual([]);
});
