import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { canPlanLocal, localCapabilities, publicProfile } from "../../../lib/orchestration/localPlan";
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
const path = "/?fleetFixture=public-profile";
const endpoint = "orchestration_browser_session";
const id = (key: string) => screen.getByTestId("fleet-profile-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-profile-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-profile-" + key);
const requests = (type: string) => invoke.mock.calls
  .filter(([name, args]) => name === endpoint && args.request.profile?.request?.command.type === type)
  .map(([, args]) => args.request.profile.request);
const other = (key: string) => screen.getByTestId("fleet-" + key);
const source = "fd0507ec-a7db-45f2-96d7-000000001000";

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
async function preview() {
  click("open");
  await shown("choice");
  input("choice", source);
  click("preview");
  await shown("projection");
  expect(id("dismiss")).toHaveFocus();
  expect(id("allow")).toBeDisabled();
  expect(id("public")).not.toBeChecked();
}

it("only offers a separate main-window read plan and never lets personal browser access imply public disclosure", () => {
  const settings = { publicProfile: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const capabilities = localCapabilities(["run.plan"], "main", settings);
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities };
  const plan: RunPlan = { objective: "Check a public name", projectId: "example", baseRef: "main", leadAgent: "Codex",
    workspaceAction: publicProfile };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", publicProfile]);
  for (const extra of [
    { allowWrite: true }, { leadAgent: "other" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestFileStat: true }, { noteAction: "notes.read" as const },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ]) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  const original = ["run.plan", "session.devBrowser", publicProfile];
  expect(localCapabilities(original, "other", settings)).not.toContain(publicProfile);
  const personal = localCapabilities(original, "main", { ...settings, publicProfile: false });
  expect(canPlanLocal("Codex", personal, publicProfile)).toBe(false);
  expect(planScope(plan, { ...ctx, capabilities: personal })).toBeNull();
});

it("requires separate approval of the plan and forgets the original decision on a Vault transition", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (key: string, value: string) => fireEvent.change(other(key), { target: { value } });
  change("new-run-objective", "Check one published name");
  change("new-run-project", "example");
  change("new-run-scope", "read");
  change("request-job", publicProfile);
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent(publicProfile);
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  const run = fleet.getState().tasks.find((task) => task.planOnly)!.runId;
  for (const scope of [[publicProfile], ["worktree:read"], ["worktree:read", "session.list"],
    ["worktree:read", publicProfile, "notes.read"]]) {
    expect(await fleet.getState().approvePlan(run, "approve", "example", "main", scope)).toBe(false);
  }
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  fireEvent.click(other("plan-approve"));
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")?.[1]
    .request.params.approvedScope).toEqual(["worktree:read", publicProfile]));
  expect(requests("list")).toHaveLength(0);
});

it("hides unavailable entries, pages through decisions and returns focus without implicitly choosing a source", async () => {
  await open();
  expect(requests("list")).toHaveLength(0);
  click("open");
  const field = await shown("choice");
  expect(field).toHaveFocus();
  expect(field).toHaveValue("");
  expect(id("preview")).toBeDisabled();
  const options = within(field).getAllByRole("option");
  expect(options).toHaveLength(11);
  expect(options[2]).toBeDisabled();
  expect(options[2]).toHaveTextContent("Original session missing");
  expect(options[3]).toBeDisabled();
  expect(options[3]).toHaveTextContent("Changed, used or unavailable");
  click("older");
  await shown("newest");
  expect(within(id("choice")).getAllByRole("option")).toHaveLength(3);
  expect(id("choice")).toHaveValue("");
  click("newest");
  await shown("older");
  expect(id("choice")).toHaveFocus();
  click("dismiss");
  await shown("open");
  expect(id("open")).toHaveFocus();
  expect(requests("review")).toHaveLength(0);
});

it("requires explicit public consent, preserves IME, and never carries a discarded selection between tasks", async () => {
  await open();
  await preview();
  expect(id("recipient")).toHaveTextContent("Claude Code · Run run-billing-1 · Task T-141 · Dispatch disp-141");
  expect(id("source")).toHaveTextContent(source);
  expect(id("projection")).toHaveTextContent("Dev · Atlas sandbox");
  expect(id("projection")).toHaveTextContent("Browser · Development only · No credentials");
  expect(id("projection")).not.toHaveTextContent("127.0.0.1");
  click("public");
  for (const modifier of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("public"), { key: "Escape", ...modifier });
    expect(id("allow")).toBeEnabled();
  }
  fireEvent.keyDown(id("public"), { key: "Escape" });
  expect(await shown("open")).toHaveFocus();
  expect(requests("dismiss")).toHaveLength(1);
  await preview();
  click("public");
  fireEvent.click(other("task-item-T-142"));
  await waitFor(() => expect(absent("projection")).toBeNull());
  expect(requests("start")).toHaveLength(0);
  await waitFor(() => expect(id("open")).toBeEnabled());
  act(() => setLocale("zh-CN"));
  expect(id("name")).toHaveTextContent("提供一个公开的开发会话名称");
  await preview();
  expect(id("recipient")).toHaveTextContent("T-142");
  expect(id("projection")).toHaveTextContent("仅限开发");
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  expect(absent("name")).toBeNull();
  expect(requests("start")).toHaveLength(0);
});

it("rechecks the source and receipt, sends one exact consent and can withdraw a pending delivery", async () => {
  await open();
  await preview();
  click("public");
  click("allow");
  await shown("withdraw");
  expect(id("open")).toBeDisabled();
  expect(id("history")).toHaveTextContent("Ready for this Worker to collect once");
  expect(id("history")).not.toHaveTextContent("Atlas");
  expect(requests("check")).toHaveLength(1);
  expect(requests("start")).toHaveLength(1);
  expect(requests("start")[0].command).toEqual({
    type: "start", profileOperationId: source, confirmed: true, publicNameOnly: true,
    review: expect.stringMatching(/^[a-f0-9-]{36}$/), previewDigest: expect.stringMatching(/^[a-f0-9]{64}$/),
  });
  expect(JSON.stringify(requests("start"))).not.toMatch(/Atlas|127\.0\.0\.1|sessionId|vault:/);
  click("withdraw");
  await waitFor(() => expect(id("open")).toBeEnabled());
  expect(id("history")).toHaveTextContent("Access withdrawn");
  expect(absent("withdraw")).toBeNull();
  expect(requests("cancel")).toHaveLength(1);
});

it("treats a stale source as a new review and does not send consent", async () => {
  await open("&profileChanged=1");
  await preview();
  click("public");
  click("allow");
  expect(await shown("notice")).toHaveTextContent("original session or approval changed");
  expect(requests("check")).toHaveLength(1);
  expect(requests("start")).toHaveLength(0);
  expect(absent("projection")).toBeNull();
  expect(id("open")).toHaveFocus();
});

it("never replays an uncertain acknowledgement and lets the owner recover and withdraw via readback", async () => {
  await open("&profileLost=1");
  await preview();
  click("public");
  click("allow");
  expect(await shown("notice")).toHaveTextContent("result is uncertain");
  expect(id("refresh")).toHaveFocus();
  expect(id("open")).toBeDisabled();
  expect(absent("projection")).toBeNull();
  click("refresh");
  await shown("withdraw");
  expect(requests("start")).toHaveLength(1);
  click("withdraw");
  await waitFor(() => expect(id("history")).toHaveTextContent("Access withdrawn"));
});

it("shows a specifically empty authorized list without exposing another session or a default request", async () => {
  await open("&profileEmpty=1");
  click("open");
  expect(await shown("empty")).toHaveTextContent("No approved development profiles");
  expect(absent("choice")).toBeNull();
  expect(id("preview")).toBeDisabled();
  expect(id("dismiss")).toHaveFocus();
  click("dismiss");
  expect(await shown("open")).toHaveFocus();
  expect(requests("review")).toHaveLength(0);
});
