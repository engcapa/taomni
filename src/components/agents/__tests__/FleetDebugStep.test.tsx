import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { disclosures } from "../../../lib/orchestration/debugStep";
import { debugStep, localCapabilities } from "../../../lib/orchestration/localPlan";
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
const path = "/?fleetFixture=debug-step";
const endpoint = "orchestration_workspace_job";
const id = (key: string) => screen.getByTestId("fleet-debug-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-debug-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-debug-" + key);
const calls = (type: string) => invoke.mock.calls
  .filter(([cmd, args]) => cmd === endpoint && args.request.command.sample?.command.type === type);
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
  await shown("refresh");
  expect(calls("status")).toHaveLength(0);
}

async function edit() {
  click("refresh");
  expect(await shown("path")).toHaveFocus();
  expect(id("review")).toBeDisabled();
  input("name", "total");
  input("line", "4");
  input("path", "sum.public.c");
  expect(id("review")).toBeEnabled();
}
async function preview() {
  await edit();
  click("review");
  await shown("offer");
  expect(id("withdraw")).toHaveFocus();
  expect(id("start")).toBeDisabled();
}
function confirm() {
  for (const [i, item] of disclosures.entries()) {
    expect(id(item)).not.toBeChecked();
    expect(id(item)).toBeEnabled();
    if (i + 1 < disclosures.length) expect(id(disclosures[i + 1])).toBeDisabled();
    expect(id("start")).toBeDisabled();
    click(item);
  }
  expect(id("start")).toBeEnabled();
}

it("derives the debug plan solely from the main snapshot and refuses all other optional actions", () => {
  const settings = { debugCStep: true, maxConcurrentSlots: 2, activeSlots: 1 };
  const capabilities = localCapabilities(["run.plan", debugStep], "main", settings);
  expect(capabilities.filter((a) => a === debugStep)).toHaveLength(1);
  const plan: RunPlan = { objective: "Check the increment", projectId: "example", baseRef: "main",
    leadAgent: "Codex", workspaceAction: debugStep };
  const context = { windowLabel: "main", capabilities, ptyPresets: [], acpV2Peer: null };
  expect(planScope(plan, context)).toEqual(["worktree:read", "dap.start"]);
  for (const change of [{ allowWrite: true }, { requestModel: true }, { requestBranches: true }, { requestFileStat: true },
    { leadAgent: "untrusted" }, { continuationOf: { runId: "old", createdAtMs: 1, generation: "g" } },
    { noteAction: "notes.search" as const }]) expect(planScope({ ...plan, ...change }, context)).toBeNull();
  expect(localCapabilities(capabilities, "other", settings)).not.toContain(debugStep);
  expect(localCapabilities(capabilities, "main", { ...settings, debugCStep: false })).not.toContain(debugStep);
});

it("retains a separate plan approval and never starts a debug operation while planning", async () => {
  await open();
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  for (const [key, value] of [["new-run-objective", "Inspect the approved integer"], ["new-run-project", "example"],
    ["new-run-scope", "read"], ["request-job", debugStep]]) fireEvent.change(other(key), { target: { value } });
  expect(other("new-run-scope")).toBeDisabled();
  expect(other("plan-scope")).toHaveTextContent("dap.start");
  expect(other("new-run-modal")).toHaveTextContent("isolated C17 build");
  fireEvent.click(other("new-run-submit"));
  await screen.findByTestId("fleet-approve-job");
  expect(other("plan-approve")).toBeDisabled();
  fireEvent.click(other("approve-job"));
  expect(other("plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(other("plan-approve")).toBeDisabled();
  expect(calls("start")).toHaveLength(0);
});

it("requires a public file, one line, one variable, and separate approvals before releasing any observation", async () => {
  await open();
  await edit();
  for (const [key, value, restore] of [["path", "../sample.public.c", "sum.public.c"], ["line", "4.0", "4"],
    ["name", "total + 1", "total"]]) {
    input(key, value);
    expect(id("invalid")).toBeVisible();
    expect(id("review")).toBeDisabled();
    input(key, restore);
  }
  click("review");
  const offer = await shown("offer");
  for (const detail of ["Claude Code", "run-billing-1", "disp-141", "sum.public.c", "c".repeat(64), "line 4", "total"]) {
    expect(offer).toHaveTextContent(detail);
  }
  confirm();
  click("breakAndStep");
  expect(id("releaseValues")).not.toBeChecked();
  expect(id("start")).toBeDisabled();
  for (const item of disclosures.slice(2)) click(item);
  click("start");
  const output = await shown("values");
  expect(output).toHaveTextContent("total · Line 4 held 21 · Line 5 holds 42");
  expect(id("stop")).toHaveFocus();
  expect(id("history")).not.toHaveTextContent("total");
  expect(calls("start")).toHaveLength(1);
  act(() => setLocale("zh-CN"));
  expect(id("values")).toHaveTextContent("单步后第 5 行的值为 42");
  expect(id("stop")).toHaveTextContent("撤回结果");
  click("stop");
  await waitFor(() => expect(absent("values")).toBeNull());
  expect(await shown("path")).toHaveFocus();
  expect(calls("stop")).toHaveLength(1);
  expect(calls("start")).toHaveLength(1);
});

it("drops the whole decision on Escape outside IME and on loss of the Vault owner", async () => {
  await open();
  await preview();
  confirm();
  for (const flag of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    fireEvent.keyDown(id("releaseValues"), { key: "Escape", ...flag });
    expect(id("start")).toBeEnabled();
  }
  fireEvent.keyDown(id("releaseValues"), { key: "Escape" });
  expect(await shown("path")).toHaveFocus();
  expect(calls("withdraw")).toHaveLength(1);
  click("review");
  await shown("offer");
  confirm();
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("offer")).toBeNull();
  expect(calls("start")).toHaveLength(0);
  expect(calls("withdraw")).toHaveLength(2);
});

it("reconciles a lost start using status only and never resubmits the effect", async () => {
  await open("&lostStep");
  await preview();
  confirm();
  click("start");
  expect(await shown("message")).toHaveTextContent("No confirmed reply");
  expect(id("refresh")).toHaveFocus();
  expect(absent("start")).toBeNull();
  click("refresh");
  expect(await shown("values")).toHaveTextContent("Line 5 holds 42");
  expect(calls("start")).toHaveLength(1);
  expect(calls("status")).toHaveLength(2);
});

it("rejects a substituted line before consent and allows a new review of the original file", async () => {
  await open("&invalidStep");
  await edit();
  click("review");
  expect(await shown("message")).toHaveTextContent("Review unavailable");
  expect(absent("offer")).toBeNull();
  window.history.replaceState({}, "", path);
  click("refresh");
  expect(await shown("path")).toHaveFocus();
  expect(id("path")).toHaveValue("sum.public.c");
  expect(id("line")).toHaveValue("4");
  expect(id("name")).toHaveValue("total");
  input("line", "");
  expect(id("review")).toBeDisabled();
  input("line", "4");
  click("review");
  expect(await shown("offer")).toHaveTextContent("advance to line 5");
  expect(id("withdraw")).toHaveFocus();
  expect(id("publicSource")).not.toBeChecked();
  expect(id("start")).toBeDisabled();
  expect(calls("inspect")).toHaveLength(2);
  expect(calls("start")).toHaveLength(0);
});

it("stops immediately during a delayed poll and discards the obsolete response", async () => {
  await open("&holdStep");
  await preview();
  confirm();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await act(async () => { click("start"); });
  expect(id("history")).toHaveTextContent("Preparing the isolated step");
  let release!: () => void;
  const delayed = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (...args: Parameters<typeof invokeOrchestration>) => {
    const result = await invokeOrchestration(...args);
    await delayed;
    return result;
  });
  await act(() => vi.advanceTimersByTimeAsync(1201));
  expect(calls("status")).toHaveLength(3);
  await act(async () => { click("stop"); });
  expect(calls("stop")).toHaveLength(1);
  expect(id("history")).toHaveTextContent("Cancelled");
  await act(async () => { release(); await delayed; });
  expect(id("history")).toHaveTextContent("Cancelled");
  expect(absent("values")).toBeNull();
  expect(absent("stop")).toBeNull();
});

it("forgets a pending review when the original subscription or debug capability is lost", async () => {
  await open();
  await preview();
  const previous = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(absent("offer")).toBeNull();
  act(() => fleet.setState({ subscriptionId: previous }));
  await preview();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== debugStep) }));
  expect(absent("offer")).toBeNull();
  expect(calls("start")).toHaveLength(0);
});
