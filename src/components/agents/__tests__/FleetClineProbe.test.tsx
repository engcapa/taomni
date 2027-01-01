import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetAgentCapabilities } from "../FleetAgentCapabilities";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

const locale = getLocale();
const source = location.href;
const key = (name: string) => "fleet-cline-" + name;
const el = (name: string) => screen.getByTestId(key(name));
const absent = (name: string) => expect(screen.queryByTestId(key(name))).toBeNull();
const click = (name: string) => fireEvent.click(el(name));
const catalog = () => fireEvent.click(screen.getByTestId("fleet-catalog-check"));
const currentUrl = (mode: string) => history.replaceState({}, "", "/?fleetFixture=cline-acp&cline=" + mode);
const calls = () => invoke.mock.calls.filter(([method, args]) =>
  method === "orchestration_request" && args.request.command === "platform.probe" && args.request.params.clineAcp)
  .map(([, args]) => args.request.params);
const actions = () => calls().map((v) => v.clineAcp.action);

beforeEach(() => {
  let next = 0;
  vi.spyOn(crypto, "randomUUID").mockImplementation(() =>
    ("512ab862-0a01-46c7-9abe-" + String(++next).padStart(12, "0")) as ReturnType<Crypto["randomUUID"]>);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  resetOrchestrationStub();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(locale);
  history.replaceState({}, "", source);
});

async function mount(mode = "") {
  currentUrl(mode);
  const sub = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  fleet.setState({
    connected: true, loading: false, windowLabel: "main", subscriptionId: sub.subscriptionId, newRunOpen: true,
    generation: sub.generation, capabilities: sub.capabilities,
  });
  const view = render(<FleetAgentCapabilities selected="Codex" />);
  catalog();
  await screen.findByTestId(key("probe"));
  return view;
}
async function inspect() {
  el("check").focus();
  click("check");
  await screen.findByTestId(key("review"));
  expect(el("cancel")).toHaveFocus();
}
async function notice(text: string) {
  await waitFor(() => expect(el("status")).toHaveTextContent(text));
}
function defer(phase: string) {
  let unlock!: () => void;
  const wait = new Promise<void>((resolve) => { unlock = resolve; });
  invoke.mockImplementation(async (name: string, args: Record<string, unknown> = {}) => {
    const reply = await invokeOrchestration(name, args);
    const req = args.request as { params?: { clineAcp?: { action: string } } } | undefined;
    if (req?.params?.clineAcp?.action === phase) await wait;
    return reply;
  });
  return () => act(async () => { unlock(); await wait; });
}

it("checks the real new-run entry without dispatching, changing lead agent or sharing a project", async () => {
  currentUrl("");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  const lead = await screen.findByTestId("fleet-new-run-agent") as HTMLSelectElement;
  const selected = lead.value;
  const project = screen.getByTestId("fleet-new-run-project");
  fireEvent.change(project, { target: { value: "/private/never-send" } });
  catalog();
  expect(await screen.findByTestId(key("example"))).toHaveTextContent("Browser example");
  expect(el("policy")).toHaveTextContent("No login, network, project, prompt or model access");
  expect(screen.getByTestId("fleet-catalog")).toHaveTextContent("Not dispatchable");
  expect(actions()).toEqual([]);
  await inspect();
  expect(el("review")).toHaveTextContent("@cline/cli-linux-x64 3.0.65");
  expect(el("digest")).toHaveTextContent("5a".repeat(32));
  expect(el("plan")).not.toBeChecked();
  click("open");
  await notice("accepted an empty offline session");
  expect(el("mode")).toHaveTextContent("not requested");
  expect(el("exit")).toHaveTextContent("exited normally");
  expect(el("load")).toHaveTextContent("No session was reloaded");
  expect(el("check")).toHaveFocus();
  const tier = screen.getByTestId("fleet-catalog-tier");
  expect(screen.getByTestId("fleet-catalog-coverage")).toHaveTextContent("1 of 42 known presets listed");
  fireEvent.change(tier, { target: { value: "tier3" } });
  expect(screen.getByTestId("fleet-catalog-count")).toHaveTextContent("Tier 3 · Listed 1 · Plan choices 0");
  expect(screen.getByTestId("fleet-catalog-rows")).toHaveTextContent("Protocol unverified");
  fireEvent.change(tier, { target: { value: "tier1" } });
  expect(screen.queryByTestId("fleet-catalog-rows")).toBeNull();
  expect(el("exit")).toHaveTextContent("exited normally");
  expect(lead.value).toBe(selected);
  expect(project).toHaveValue("/private/never-send");
  expect(actions()).toEqual(["review", "open"]);
  const [inspectCall, openCall] = calls();
  expect(openCall).toEqual({ ...inspectCall, clineAcp: {
    action: "open", approved: true, checkPlan: false, programRef: "ec".repeat(32), reviewId: expect.any(String),
  } });
  expect(JSON.stringify(calls())).not.toContain("private");
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "run.plan")).toBe(false);
});

it("discards the authority, restores focus and uses a different operation for the next plan check", async () => {
  await mount();
  await inspect();
  click("plan");
  click("cancel");
  await notice("No session was started");
  expect(el("check")).toHaveFocus();
  absent("open");
  await inspect();
  expect(el("plan")).not.toBeChecked();
  click("plan");
  expect(el("open")).toHaveTextContent("and plan check");
  click("open");
  await notice("accepted an empty offline session");
  expect(el("mode")).toHaveTextContent("confirmed plan mode");
  expect(actions()).toEqual(["review", "cancel", "review", "open"]);
  expect(calls()[0].operationId).not.toBe(calls()[2].operationId);
  expect(calls()[3].clineAcp.checkPlan).toBe(true);
});

it("keeps uncertain authentication and plan acknowledgement separate from native confirmation", async () => {
  await mount("auth");
  await inspect();
  click("open");
  await notice("requested authentication");
  expect(el("load")).toHaveTextContent("not advertised");
  absent("mode");
  currentUrl("ack");
  await inspect();
  click("plan");
  click("open");
  await notice("accepted an empty");
  expect(el("mode")).toHaveTextContent("active mode was not confirmed");
});

it("allows a file inspection with unavailable isolation and forbids an active session", async () => {
  await mount("isolation");
  expect(el("probe")).toHaveTextContent("Isolation could not be verified");
  await inspect();
  expect(el("plan")).toBeDisabled();
  expect(el("open")).toBeDisabled();
  click("open");
  click("cancel");
  await notice("discarded");
  expect(actions()).toEqual(["review", "cancel"]);
});

it("reports configuration and replacement problems without displaying a host path", async () => {
  await mount("unconfigured");
  click("check");
  await notice("TAOMNI_ORCH_CLINE_ACP");
  absent("open");
  currentUrl("mismatch");
  click("check");
  await notice("failed verification");
  absent("open");
  currentUrl("changed");
  await inspect();
  click("open");
  await notice("configuration changed");
  expect(el("exit")).toHaveTextContent("No process was started");
  absent("mode");
});

it("withholds stale receipts and raw exception details without resubmitting", async () => {
  await mount("stale");
  await inspect();
  click("open");
  await notice("No matching receipt");
  absent("mode");
  absent("load");
  expect(actions().filter((action) => action === "open")).toHaveLength(1);
  invoke.mockRejectedValueOnce(new Error("/home/owner/account/private-token"));
  click("check");
  await notice("could not be verified");
  expect(el("probe")).not.toHaveTextContent("private-token");
});

it("blocks another check when the original exit is unconfirmed", async () => {
  await mount("unknown");
  await inspect();
  click("plan");
  click("open");
  await notice("Further checks are blocked");
  expect(el("exit")).toHaveTextContent("No verified exit");
  expect(el("check")).toBeDisabled();
  absent("mode");
  absent("load");
  click("check");
  expect(actions()).toEqual(["review", "open"]);
  catalog();
  catalog();
  await screen.findByTestId(key("check"));
  click("check");
  await notice("Further checks are blocked");
  expect(el("check")).toBeDisabled();
  absent("open");
});

it("waits for the original cancellation result and never reuses a prior approval", async () => {
  await mount("cancel");
  await inspect();
  click("open");
  expect(el("check")).toBeDisabled();
  expect(el("open")).toBeDisabled();
  expect(el("open")).toHaveAttribute("aria-busy", "true");
  expect(el("plan")).toBeDisabled();
  click("cancel");
  await notice("check was cancelled");
  expect(el("exit")).toHaveTextContent("exited normally");
  expect(actions()).toEqual(["review", "open", "cancel"]);
  absent("mode");
  expect(el("check")).toBeEnabled();
});

it("discards a completed mode result that races an owner cancellation", async () => {
  await mount();
  await inspect();
  const release = defer("open");
  click("plan");
  click("open");
  click("cancel");
  await notice("Waiting for the original");
  await release();
  await notice("before cancellation was confirmed");
  absent("mode");
  absent("load");
  expect(el("exit")).toHaveTextContent("exited normally");
});

it("cancels when the catalog closes and ignores a review that arrives after a subscription change", async () => {
  await mount();
  await inspect();
  catalog();
  absent("probe");
  expect(actions()).toEqual(["review", "cancel"]);
  catalog();
  await screen.findByTestId(key("check"));
  const release = defer("review");
  click("check");
  act(() => fleet.setState({ subscriptionId: "new" }));
  await release();
  absent("review");
  absent("probe");
  expect(actions()).not.toContain("open");
});

it("revokes on any loss of main ownership, access, connection or an active new-run panel", async () => {
  await mount();
  const original = fleet.getState();
  for (const patch of [
    { windowLabel: "other" }, { capabilities: ["run.tools"] }, { connected: false }, { newRunOpen: false },
  ]) {
    if (!screen.queryByTestId(key("probe"))) {
      catalog();
      await screen.findByTestId(key("probe"));
    }
    await inspect();
    act(() => fleet.setState(patch));
    absent("review");
    expect(actions().at(-1)).toBe("cancel");
    act(() => fleet.setState(original, true));
  }
});

it("discards stale execution on a Vault relock, including immediate unlock", async () => {
  await mount();
  await inspect();
  const release = defer("open");
  click("open");
  act(() => {
    vault.setState({ state: "locked", requiresUnlock: true });
    vault.setState({ state: "unlocked", requiresUnlock: false, securityEpoch: vault.getState().securityEpoch + 1 });
  });
  await release();
  absent("mode");
  absent("review");
  expect(actions()).toEqual(["review", "open", "cancel"]);
});

it("expires the review and refuses a held key or an IME confirmation", async () => {
  await mount();
  vi.useFakeTimers();
  await act(async () => { click("check"); });
  const approve = el("open");
  expect(fireEvent.keyDown(approve, { key: "Enter", repeat: true })).toBe(false);
  expect(fireEvent.keyDown(approve, { key: "Enter", isComposing: true, keyCode: 229 })).toBe(false);
  expect(actions()).toEqual(["review"]);
  await act(async () => { await vi.advanceTimersByTimeAsync(90001); });
  absent("open");
  expect(el("status")).toHaveTextContent("no longer active");
  expect(actions()).toEqual(["review", "cancel"]);
});

it("never carries approval through a lead selection change", async () => {
  const view = await mount();
  await inspect();
  view.rerender(<FleetAgentCapabilities selected="Claude Code" />);
  absent("review");
  expect(el("check")).toBeEnabled();
  expect(actions()).toEqual(["review", "cancel"]);
});

it("shows the localized session limits and authentication result", async () => {
  setLocale("zh-CN");
  await mount("auth");
  expect(el("probe")).toHaveTextContent("离线 ACP v1 检查");
  await inspect();
  click("open");
  await notice("未尝试登录");
  expect(el("exit")).toHaveTextContent("正常退出");
});
