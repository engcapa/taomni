import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { canPlanLocal, localCapabilities, publicProfile, publicProfiles } from "../../../lib/orchestration/localPlan";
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
const path = "/?fleetFixture=public-profiles";
const endpoint = "orchestration_browser_session";
const id = (key: string) => screen.getByTestId("fleet-profiles-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-profiles-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-profiles-" + key);
const requests = (type: string) => invoke.mock.calls
  .filter(([name, args]) => name === endpoint && args.request.profile?.request?.command.type === type)
  .map(([, args]) => args.request.profile.request);
const other = (key: string) => screen.getByTestId("fleet-" + key);
const source = (index: number) => "fd0507ec-a7db-45f2-96d7-" + String(2000 - index).padStart(12, "0");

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
  await waitFor(() => expect(id("open")).toBeEnabled());
}

function add(index: number) {
  input("choice", source(index));
  expect(id("add")).toBeEnabled();
  click("add");
  expect(id("add")).toBeDisabled();
}

async function preview() {
  click("open");
  await shown("choice");
  add(0);
  expect(id("preview")).toBeDisabled();
  click("older");
  await shown("newest");
  add(10);
  expect(id("preview")).toBeEnabled();
  click("preview");
  await shown("projection");
  expect(id("dismiss")).toHaveFocus();
  expect(id("allow")).toBeDisabled();
  expect(id("public-1")).not.toBeChecked();
  expect(id("public-2")).not.toBeChecked();
}

function approve() {
  click("public-2");
  expect(id("allow")).toBeDisabled();
  click("public-1");
  expect(id("allow")).toBeEnabled();
  click("allow");
}

it("requires the grouped Linux capability and does not promote single access, the personal editor or an untrusted window", () => {
  const settings = { publicProfiles: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const capabilities = localCapabilities(["run.plan"], "main", settings);
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities };
  const plan: RunPlan = { objective: "Check approved development labels", projectId: "example", baseRef: "main",
    leadAgent: "Codex", workspaceAction: publicProfiles };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", publicProfiles]);
  expect(planScope({ ...plan, workspaceAction: publicProfile }, ctx)).toBeNull();
  expect(localCapabilities(["run.plan", publicProfiles], "other", settings)).not.toContain(publicProfiles);
  const old = localCapabilities(["run.plan", publicProfiles, "session.devBrowser"], "main",
    { ...settings, publicProfile: true, publicProfiles: false });
  expect(canPlanLocal("Codex", old, publicProfiles)).toBe(false);
  expect(planScope(plan, { ...ctx, capabilities: old })).toBeNull();
  expect(planScope({ ...plan, workspaceAction: publicProfile }, { ...ctx, capabilities: old }))
    .toEqual(["worktree:read", publicProfile]);
  for (const patch of [
    { allowWrite: true }, { leadAgent: "unknown" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { noteAction: "notes.search" as const },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ]) expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
});

it("approves only the selected read plan and starts without any chosen name", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  change("new-run-objective", "Check an approved group of public names");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", publicProfiles);
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(publicProfiles);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [[publicProfiles], ["worktree:read"], ["worktree:read", publicProfile],
    ["worktree:read", publicProfile, publicProfiles]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", publicProfiles]));
  expect(requests("list")).toHaveLength(0);
  expect(requests("reviewNames")).toHaveLength(0);
});

it("pages through original approvals without auto-selection and keeps only explicitly added names in order", async () => {
  await open();
  expect(requests("list")).toHaveLength(0);
  click("open");
  const field = await shown("choice");
  expect(field).toHaveFocus();
  expect(field).toHaveValue("");
  const options = within(field).getAllByRole("option");
  expect(options).toHaveLength(11);
  expect(options[2]).toBeDisabled();
  expect(options[2]).toHaveTextContent("Original session missing");
  expect(options[3]).toBeDisabled();
  expect(options[3]).toHaveTextContent("Changed, used or unavailable");
  add(3);
  add(0);
  expect(options[1]).toBeDisabled();
  expect(options[4]).toBeDisabled();
  expect(within(id("selected")).getAllByRole("listitem")[0]).toHaveTextContent("Dev · Preview 3");
  click("older");
  await shown("newest");
  expect(within(id("choice")).getAllByRole("option")).toHaveLength(3);
  add(10);
  click("newest");
  await shown("older");
  expect(id("choice")).toHaveFocus();
  expect(id("count")).toHaveTextContent("3 of 8 selected");
  click("remove-2");
  expect(id("selected")).not.toHaveTextContent("Atlas");
  expect(id("selected")).toHaveTextContent("Beacon");
  click("preview");
  await shown("projection");
  expect(requests("reviewNames")[0].command.profileOperationIds).toEqual([source(3), source(10)]);
  click("dismiss");
  expect(await shown("open")).toHaveFocus();
  expect(requests("dismiss")).toHaveLength(1);
  expect(requests("startNames")).toHaveLength(0);
});

it("caps the selection at eight, restores focus after removal and allows consent changes independently", async () => {
  await open();
  click("open");
  await shown("choice");
  for (const i of [0, 3, 4, 5, 6, 7, 8, 9]) add(i);
  expect(id("choice")).toBeDisabled();
  expect(id("preview")).toHaveFocus();
  click("remove-8");
  expect(id("choice")).toHaveFocus();
  add(9);
  click("preview");
  await shown("projection");
  for (let n = 1; n <= 8; n++) {
    expect(id("allow")).toBeDisabled();
    click("public-" + n);
  }
  expect(id("allow")).toBeEnabled();
  click("public-4");
  expect(id("allow")).toBeDisabled();
  expect(id("public-8")).toBeChecked();
  for (const modifier of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("public-4"), { key: "Escape", ...modifier });
    expect(id("public-8")).toBeChecked();
  }
  fireEvent.keyDown(id("public-4"), { key: "Escape" });
  expect(await shown("open")).toHaveFocus();
  expect(requests("startNames")).toHaveLength(0);
});

it("ties all visible names to the same recipient and clears every selection when task or Vault ownership changes", async () => {
  await open();
  await preview();
  expect(id("recipient")).toHaveTextContent("Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
  expect(id("projection")).toHaveTextContent(source(0));
  expect(id("projection")).toHaveTextContent(source(10));
  expect(id("projection")).toHaveTextContent("Browser · Development only · No credentials");
  expect(id("projection")).not.toHaveTextContent("127.0.0.1");
  click("public-1");
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(absent("projection")).toBeNull());
  await waitFor(() => expect(id("open")).toBeEnabled());
  expect(requests("dismiss")).toHaveLength(1);
  act(() => setLocale("zh-CN"));
  expect(id("group")).toHaveTextContent("提供多个公开开发会话名称");
  await preview();
  expect(id("recipient")).toHaveTextContent("T-142");
  expect(id("projection")).toHaveTextContent("仅限开发");
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  expect(absent("group")).toBeNull();
  expect(requests("startNames")).toHaveLength(0);
});

it("rechecks each source, sends the verified order once and withdraws a still pending group", async () => {
  await open();
  await preview();
  approve();
  await shown("withdraw");
  expect(id("open")).toBeDisabled();
  expect(id("refresh")).toHaveFocus();
  expect(id("history")).toHaveTextContent("Ready for this Worker to collect once");
  expect(id("history")).not.toHaveTextContent("Atlas");
  expect(id("history")).not.toHaveTextContent("Beacon");
  expect(requests("check")).toHaveLength(1);
  expect(requests("startNames")).toHaveLength(1);
  expect(requests("startNames")[0].command).toEqual({
    type: "startNames", confirmed: true, review: expect.stringMatching(/^[a-f0-9-]{36}$/),
    previewDigest: expect.stringMatching(/^[a-f0-9]{64}$/),
    approved: [0, 10].map((index) => ({ profileOperationId: source(index), publicNameOnly: true })),
  });
  expect(JSON.stringify(requests("startNames"))).not.toMatch(/Atlas|Beacon|127\.0\.0\.1|sessionId|vault:/);
  expect(requests("start")).toHaveLength(0);
  click("withdraw");
  await waitFor(() => expect(id("open")).toBeEnabled());
  expect(id("history")).toHaveTextContent("Access withdrawn");
  expect(absent("withdraw")).toBeNull();
  expect(requests("cancel")).toHaveLength(1);
});

it("blocks the entire group when one source changes on recheck", async () => {
  await open("&namesChanged=1");
  await preview();
  approve();
  expect(await shown("notice")).toHaveTextContent("A session or its approval changed");
  expect(id("open")).toHaveFocus();
  expect(requests("check")).toHaveLength(1);
  expect(requests("startNames")).toHaveLength(0);
  expect(absent("projection")).toBeNull();
  expect(absent("withdraw")).toBeNull();
});

it("reads back an uncertain release without automatically requesting a second disclosure", async () => {
  await open("&namesLost=1");
  await preview();
  approve();
  expect(await shown("notice")).toHaveTextContent("result is uncertain");
  expect(id("refresh")).toHaveFocus();
  expect(id("open")).toBeDisabled();
  expect(absent("projection")).toBeNull();
  click("refresh");
  await shown("withdraw");
  expect(requests("startNames")).toHaveLength(1);
  click("withdraw");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
});

it("treats a delayed preview after selecting another task as stale and dismisses only its original ticket", async () => {
  await open();
  click("open");
  await shown("choice");
  add(0);
  add(3);
  let release!: () => void;
  const delayed = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (command: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration(command, args);
    await delayed;
    return result;
  });
  click("preview");
  await shown("progress");
  expect(id("add")).toBeDisabled();
  expect(id("preview")).toBeDisabled();
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(id("open")).toBeEnabled());
  await act(async () => { release(); await delayed; });
  await waitFor(() => expect(requests("dismiss")).toHaveLength(1));
  expect(requests("dismiss")[0].dispatchId).toBe("disp-141");
  expect(absent("projection")).toBeNull();
  expect(requests("startNames")).toHaveLength(0);
});

it("does not invent a source or selection when the authorized page is empty", async () => {
  await open("&namesEmpty=1");
  click("open");
  expect(await shown("empty")).toHaveTextContent("No approved development profiles");
  expect(absent("choice")).toBeNull();
  expect(id("preview")).toBeDisabled();
  expect(id("dismiss")).toHaveFocus();
  click("dismiss");
  expect(await shown("open")).toHaveFocus();
  expect(requests("reviewNames")).toHaveLength(0);
});
