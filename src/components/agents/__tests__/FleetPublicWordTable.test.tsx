import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { canPlanLocal, localCapabilities, publicCells, publicWordTable, workbookDifferences } from "../../../lib/orchestration/localPlan";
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
const path = "/?fleetFixture=public-word-table";
const endpoint = "orchestration_workbook_session";
const id = (key: string) => screen.getByTestId("fleet-word-public-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-word-public-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-word-public-" + key);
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

async function choice(range = "B1:B2") {
  click("choose");
  expect(await shown("source")).toHaveTextContent("planning-notes.docx · 37997 bytes");
  expect(id("table")).toHaveFocus();
  expect(id("range")).toBeDisabled();
  expect(id("preview")).toBeDisabled();
  input("table", "1");
  input("range", range);
}

async function preview() {
  await choice();
  click("preview");
  await shown("values");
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

it("issues a main-only explicit public DOCX plan, never through a raw capability or the private table reader", () => {
  const settings = { maxConcurrentSlots: 2, activeSlots: 1, publicWordTable: true };
  const raw = ["run.plan", publicCells, workbookDifferences, publicWordTable, "viewer.ownerWordTable"];
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities: localCapabilities(raw, "main", settings) };
  const plan: RunPlan = { objective: "Verify public statuses", projectId: "example", baseRef: "main",
    leadAgent: "Codex", workspaceAction: publicWordTable };
  expect(ctx.capabilities).toEqual(["run.plan", publicWordTable]);
  expect(planScope(plan, ctx)).toEqual(["worktree:read", publicWordTable]);
  for (const extra of [
    { allowWrite: true }, { leadAgent: "other" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { noteAction: "notes.read" as const }, { workspaceAction: publicCells },
    { workspaceAction: workbookDifferences }, { requestPostgres: true },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ] as const) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  const otherModes = localCapabilities(raw, "main", {
    ...settings, publicWordTable: false, publicWorkbook: true, workbookDifferences: true, ownerWordTable: true,
  });
  expect(canPlanLocal("Codex", otherModes, publicWordTable)).toBe(false);
  expect(planScope(plan, { ...ctx, capabilities: otherModes })).toBeNull();
  expect(localCapabilities(raw, "other", settings)).toEqual(["run.plan"]);
  expect(planScope(plan, { ...ctx, windowLabel: "other" })).toBeNull();
  expect(canPlanLocal("builtin-llm", ctx.capabilities, publicWordTable)).toBe(false);
});

it("requires separate approval of the read-only plan before any file can be chosen", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  change("new-run-objective", "Verify public statuses");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", publicWordTable);
  expect(other("request-workbook")).toBeDisabled();
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(publicWordTable);
  expect(other("plan-scope")).not.toHaveTextContent(publicCells);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [[publicWordTable], ["worktree:read"], ["worktree:read", workbookDifferences],
    ["worktree:read", publicWordTable, publicCells]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", publicWordTable]));
  expect(requests("choose")).toEqual([]);
  expect(requests("startPublicTable")).toEqual([]);
});

it("shows only selected cells and sends a bound proof with separate public and recipient decisions", async () => {
  await open();
  await preview();
  expect(id("values")).toHaveAccessibleName("Table 1 · B1:B2");
  expect(id("values")).toHaveTextContent("Status");
  expect(id("values")).toHaveTextContent("Ready");
  expect(id("values")).not.toHaveTextContent("Pilot");
  expect(id("values").querySelectorAll("tbody tr")).toHaveLength(2);
  expect(id("values").querySelector("a,img,button")).toBeNull();
  expect(id("recipient")).toHaveTextContent("Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
  expect(id("deadline")).toHaveTextContent("cannot recall");
  authorize();
  await waitFor(() => expect(id("history")).toHaveTextContent("Waiting for the original Worker"));
  expect(absent("source")).toBeNull();
  expect(absent("values")).toBeNull();
  expect(id("choose")).toBeDisabled();
  expect(id("refresh")).toHaveFocus();
  expect(requests("startPublicTable")).toHaveLength(1);
  const [start] = requests("startPublicTable");
  expect(start.purpose).toBe("publicWordTable");
  expect(start.subscriptionId).toBe(requests("choose")[0].subscriptionId);
  expect(start.context).toBe(requests("choose")[0].context);
  expect(start.command).toEqual({
    type: "startPublicTable", review: requests("reviewPublicTable")[0].command.review, proposal: expect.any(String),
    projectionDigest: expect.stringMatching(/^[0-9a-f]{64}$/), confirmed: true, acknowledgePublicTable: true,
    acknowledgeRecipient: true,
  });
  for (const value of ["planning-notes.docx", "Status", "Ready", "Pilot", "B1:B2"]) {
    expect(JSON.stringify(start)).not.toContain(value);
    expect(id("history")).not.toHaveTextContent(value);
    expect(JSON.stringify(fleet.getState())).not.toContain(JSON.stringify(value));
  }
  expect(requests("start")).toEqual([]);
  expect(invoke.mock.calls.some(([name]) => name === "orchestration_local_workbook")).toBe(false);
  click("revoke");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access ended before release"));
  expect(id("choose")).toHaveFocus();
  expect(id("choose")).toBeEnabled();
  expect(requests("cancel")).toHaveLength(1);
});

it("preserves keyboard focus and IME during validation, disclosure and cancellation", async () => {
  await open();
  await choice("A1:C2");
  fireEvent.keyDown(id("range"), { key: "Enter" });
  expect(id("range")).toHaveAccessibleDescription(/inside this table/);
  expect(id("range")).toHaveFocus();
  expect(requests("reviewPublicTable")).toEqual([]);
  input("table", "");
  expect(id("range")).toHaveValue("");
  input("table", "1");
  input("range", "B2");
  fireEvent.keyDown(id("range"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("range"), { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(id("range"), { key: "Enter", repeat: true });
  expect(requests("reviewPublicTable")).toEqual([]);
  fireEvent.keyDown(id("range"), { key: "Enter" });
  expect(await shown("values")).toHaveTextContent("Ready");
  click("content");
  fireEvent.keyDown(id("recipient-check"), { key: "Escape" });
  expect(id("choose")).toHaveFocus();
  await preview();
  click("discard");
  expect(requests("startPublicTable")).toEqual([]);
});

it("never forwards consent to a different dispatch or subscription", async () => {
  await open();
  await preview();
  click("content");
  click("recipient-check");
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("values")).toBeNull();
  await preview();
  expect(id("recipient")).toHaveTextContent("Codex");
  act(() => fleet.setState({ subscriptionId: "later" }));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(absent("values")).toBeNull();
  await preview();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== publicWordTable) }));
  expect(absent("values")).toBeNull();
  expect(absent("choose")).toBeNull();
  expect(requests("dismiss").map((item) => item.taskId)).toEqual(["T-141", "T-142", "T-142"]);
  expect(requests("startPublicTable")).toEqual([]);
});

it("drops the preview on Vault transition, then requires fresh consent after unlock", async () => {
  await open();
  await preview();
  click("content");
  const epoch = vault.getState().securityEpoch;
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("values")).toBeNull();
  expect(absent("choose")).toBeNull();
  act(() => vault.setState({ transitionPending: false, state: "unlocked", securityEpoch: epoch + 2 }));
  await waitFor(() => expect(id("choose")).toBeEnabled());
  await preview();
  expect(requests("startPublicTable")).toEqual([]);
});

it.each(["wordPicker", "wordDelay"])("discards a late %s and ignores its eventual answer", async (flag) => {
  await open("&" + flag + "=1");
  if (flag === "wordDelay") {
    await choice();
    click("preview");
  } else click("choose");
  expect(await shown("progress")).toHaveTextContent("Checking the original selection");
  const action = id(flag === "wordPicker" ? "choose" : "preview");
  expect(action).toHaveAttribute("aria-busy", "true");
  expect(action).toBeDisabled();
  click("discard");
  await waitFor(() => expect(id("notice")).toHaveTextContent("Selection discarded"));
  expect(id("choose")).toHaveFocus();
  expect(absent("source")).toBeNull();
  expect(absent("values")).toBeNull();
  expect(requests("startPublicTable")).toEqual([]);
});

it("withholds a malformed reply without persisting a partial grid", async () => {
  await open("&wordCorrupt=1");
  await choice();
  click("preview");
  expect(await shown("notice")).toHaveTextContent("Cannot verify this range");
  expect(id("choose")).toHaveFocus();
  expect(absent("source")).toBeNull();
  expect(absent("values")).toBeNull();
});

it("rejects file changes after display and clears the previous two decisions", async () => {
  await open("&wordChanged=1");
  await preview();
  click("content");
  click("recipient-check");
  expect(await screen.findByTestId("fleet-word-public-notice", {}, { timeout: 4500 })).toHaveTextContent("Cannot verify");
  expect(absent("values")).toBeNull();
  expect(absent("allow")).toBeNull();
  expect(requests("startPublicTable")).toEqual([]);
});

it("requires manual readback after both lost decisions without replaying either", async () => {
  await open("&wordLost=1&wordRevokeLost=1");
  await preview();
  authorize();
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
  expect(requests("startPublicTable")).toHaveLength(1);
  expect(requests("cancel")).toHaveLength(1);
});

it("distinguishes irreversible collection from ready status", async () => {
  await open("&wordConsumed=1");
  await preview();
  authorize();
  await waitFor(() => expect(id("history")).toHaveTextContent("Claim recorded"));
  expect(absent("revoke")).toBeNull();
  expect(id("choose")).toBeEnabled();
  expect(requests("startPublicTable")).toHaveLength(1);
});

it("withdraws a preview even when React batches the removal and restoration of its capability", async () => {
  await open();
  await preview();
  click("content");
  const capabilities = fleet.getState().capabilities;
  act(() => {
    fleet.setState({ capabilities: capabilities.filter((c) => c !== publicWordTable) });
    fleet.setState({ capabilities });
  });
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  await waitFor(() => expect(id("choose")).toBeEnabled());
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("startPublicTable")).toEqual([]);
});

it("erases credentials of an expired review and never approves it", async () => {
  await open("&wordShort=1");
  await preview();
  click("recipient-check");
  expect(await screen.findByTestId("fleet-word-public-notice", {}, { timeout: 6500 })).toHaveTextContent("The review ended");
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(requests("startPublicTable")).toEqual([]);
}, 9000);

it("keeps the same recipient and raw text when the owner switches languages", async () => {
  await open();
  await preview();
  act(() => setLocale("zh-CN"));
  expect(id("scope")).toHaveTextContent("模型提供方");
  expect(id("values")).toHaveAccessibleName("表格 1 · B1:B2");
  expect(id("values")).toHaveTextContent("Ready");
  expect(id("recipient")).toHaveTextContent("Claude Code");
  expect(id("allow")).toBeDisabled();
  click("discard");
  expect(id("choose")).toHaveTextContent("选择要分享的 DOCX");
  expect(requests("startPublicTable")).toEqual([]);
});

it("treats a poll waking after the review deadline as expired and erases the original table", async () => {
  await open("&wordShort=1");
  const timers = vi.spyOn(window, "setTimeout");
  try {
    await preview();
    click("recipient-check");
    const before = requests("check").length;
    const pending = timers.mock.calls.filter(([, delay]) => delay === 1800).at(-1)?.[0];
    if (typeof pending !== "function") throw new Error("Missing review check");
    const now = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 5000);
    try {
      await act(async () => { await pending(); });
    } finally {
      now.mockRestore();
    }
    expect(requests("check")).toHaveLength(before);
  } finally {
    timers.mockRestore();
  }
  expect(id("notice")).toHaveTextContent("The review ended");
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("startPublicTable")).toEqual([]);
});

it("expires a checked table before delivery if the window resumes after its deadline", async () => {
  await open("&wordShort=1");
  await preview();
  click("content");
  click("recipient-check");
  expect(id("allow")).toBeEnabled();
  const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 5000);
  try {
    await act(async () => { click("allow"); });
  } finally {
    clock.mockRestore();
  }
  expect(id("notice")).toHaveTextContent("The review ended");
  expect(absent("values")).toBeNull();
  expect(absent("source")).toBeNull();
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("startPublicTable")).toEqual([]);
});

it("keeps a delivery waiting for the original check from becoming an uncertain write after expiry", async () => {
  await open("&wordShort=1");
  const timers = vi.spyOn(window, "setTimeout");
  try {
    await preview();
    click("content");
    click("recipient-check");
    const inspect = timers.mock.calls.filter(([, delay]) => delay === 1800).at(-1)?.[0];
    if (typeof inspect !== "function") throw new Error("Missing review check");
    let deny!: () => void;
    const hold = new Promise<never>((_, reject) => {
      deny = () => reject(new Error("Review no longer valid"));
    });
    invoke.mockImplementationOnce(() => hold);
    const pending = inspect();
    expect(invoke.mock.calls.at(-1)?.[1].request.command.type).toBe("check");
    click("allow");
    expect(requests("startPublicTable")).toHaveLength(0);
    const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 5000);
    try {
      await act(async () => { deny(); await pending; });
    } finally {
      clock.mockRestore();
    }
    expect(id("notice")).toHaveTextContent("The review ended");
    expect(requests("startPublicTable")).toHaveLength(0);
    expect(requests("dismiss")).toHaveLength(1);
    expect(absent("values")).toBeNull();
    expect(absent("source")).toBeNull();
    expect(id("choose")).toHaveFocus();
  } finally {
    timers.mockRestore();
  }
});
