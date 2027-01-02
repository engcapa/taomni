import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { saveStubVault, VAULT_STORAGE_KEY } from "../../../stubs/commands/vault";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetInterfaceSummary } from "../FleetInterfaceSummary";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const originalLocale = getLocale();
const originalVault = localStorage.getItem(VAULT_STORAGE_KEY);
const id = (key: string) => screen.getByTestId("fleet-net-" + key);
const missing = (key: string) => expect(screen.queryByTestId("fleet-net-" + key)).toBeNull();
const click = (key: string) => fireEvent.click(id(key));
const submit = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const inputs = () => invoke.mock.calls.filter(([, args]) => args?.request?.params?.action === "nettools.interface_summary")
  .map(([, args]) => args.request.params);
const commands = () => inputs().map((input) => input.command.type);
const locationFor = (suffix = "") => window.history.replaceState({}, "", "/?fleetFixture=interface-summary" + suffix);

beforeEach(() => {
  locationFor();
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  saveStubVault({ state: "unlocked", entries: [] });
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  if (originalVault === null) localStorage.removeItem(VAULT_STORAGE_KEY);
  else localStorage.setItem(VAULT_STORAGE_KEY, originalVault);
  setLocale(originalLocale);
  window.history.replaceState({}, "", originalUrl);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-net-review");
  expect(commands()).toEqual([]);
  expect(screen.queryByTestId("fleet-wsl-review")).toBeNull();
  expect(screen.queryByTestId("fleet-serial-review")).toBeNull();
}

async function review() {
  id("review").focus();
  click("review");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const label of ["64 interfaces", "30 seconds", "3 seconds", "9 times", "No network traffic", "Worker"]) {
    expect(message).toHaveTextContent(label);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  missing("totals");
}

async function panel(disabled = false) {
  const snapshot = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  const { generation, subscriptionId } = snapshot;
  fleet.setState({ generation, subscriptionId, capabilities: ["nettools.interface_summary"],
    windowLabel: "main", connected: true, loading: false });
  return render(<AppDialogProvider><FleetInterfaceSummary generation={generation} disabled={disabled} /></AppDialogProvider>);
}

async function allow() {
  await act(async () => { click("review"); });
  await act(async () => { submit(); });
}

async function advance(ms: number) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
}

function displayed() {
  const rows = Array.from(id("totals").querySelectorAll("[data-counter]"));
  return rows.map((el) => [el.getAttribute("data-counter"), el.querySelector("dd")?.textContent]);
}

it("requires a fresh main-window decision and projects two totals and seven states without a network verdict", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("exclude loopback");
  expect(id("scope")).toHaveTextContent("cannot establish internet access");
  await review();
  expect(commands()).toEqual(["review"]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-net-status")).toHaveTextContent("cancelled");
  expect(commands()).toEqual(["review", "cancel"]);
  await waitFor(() => expect(id("review")).toHaveFocus());
  await review();
  submit();
  const totals = await screen.findByTestId("fleet-net-totals");
  expect(displayed()).toEqual([
    ["enabled", "4"], ["disabled", "2"], ["up", "2"], ["down", "0"], ["lowerLayerDown", "1"],
    ["dormant", "0"], ["testing", "0"], ["notPresent", "0"], ["unknown", "1"],
  ]);
  expect(id("operational")).toHaveTextContent("Operational state of enabled interfaces");
  expect(totals.querySelector("a,button,input,iframe")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("lowerLayerDown");
  expect(commands()).toEqual(["review", "cancel", "review", "summarize"]);
  expect(inputs().at(-1)?.command).toEqual({ type: "summarize", review: expect.any(String),
    confirmed: true, compareWhileVisible: true });
  expect(id("review")).toBeDisabled();
  expect(id("clear")).toHaveFocus();
  click("clear");
  missing("totals");
  expect(id("status")).toHaveTextContent("cleared");
  expect(id("review")).toHaveFocus();
  expect(commands().at(-1)).toBe("cancel");
});

it("cancels active disclosure then obtains an independent ticket with the original owner", async () => {
  locationFor("&interfacesWait=1");
  await open();
  await review();
  submit();
  await waitFor(() => expect(commands()).toEqual(["review", "summarize"]));
  expect(id("review")).toHaveAttribute("aria-busy", "true");
  expect(id("stop")).toHaveFocus();
  click("stop");
  expect(id("review")).toHaveFocus();
  missing("totals");
  expect(commands()).toEqual(["review", "summarize", "cancel"]);
  await review();
  submit();
  await screen.findByTestId("fleet-net-totals");
  expect(inputs().at(-1).command.review).not.toEqual(inputs()[1].command.review);
});

it("distinguishes only loopback from a nonempty register with zero enabled interfaces", async () => {
  await panel();
  locationFor("&interfacesMode=empty");
  await allow();
  expect(id("totals")).toHaveTextContent("Only loopback");
  expect(displayed()).toEqual([["enabled", "0"], ["disabled", "0"]]);
  missing("operational");
  click("clear");
  locationFor("&interfacesMode=disabled");
  await allow();
  expect(id("totals")).toHaveTextContent("was disabled");
  expect(displayed()).toEqual([["enabled", "0"], ["disabled", "2"]]);
  missing("operational");
});

it("never displays zero or partial counts for unavailable, too many, or unbalanced registrations", async () => {
  await panel();
  for (const [mode, message] of [["unavailable", "sysfs"], ["limit", "safety limit"], ["invalid", "Could not verify"]]) {
    locationFor("&interfacesMode=" + mode);
    await allow();
    missing("totals");
    missing("operational");
    expect(id("status")).toHaveTextContent(message);
    expect(id("review")).toBeEnabled();
  }
});

it("withdraws a changed comparison without refreshing the counters under old consent", async () => {
  vi.useFakeTimers();
  locationFor("&interfacesMode=changed");
  await panel();
  await allow();
  expect(displayed()).toHaveLength(9);
  await advance(2999);
  expect(commands()).toEqual(["review", "summarize"]);
  await advance(120);
  missing("totals");
  expect(id("status")).toHaveTextContent("states changed");
  expect(commands()).toEqual(["review", "summarize", "check", "cancel"]);
  await advance(30000);
  expect(commands()).toHaveLength(4);
});

it("closes at thirty seconds from review after at most nine serialized comparisons", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  await advance(29000);
  expect(displayed()).toHaveLength(9);
  expect(commands()).toEqual(["review", "summarize", ...Array(9).fill("check")]);
  await advance(1001);
  missing("totals");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands().at(-1)).toBe("cancel");
});

it("retires an unapproved offer without collecting any local state on timeout", async () => {
  vi.useFakeTimers();
  await panel();
  await act(async () => { click("review"); });
  expect(screen.getByTestId("confirm-dialog-cancel")).toBeInTheDocument();
  await advance(30001);
  expect(screen.queryByTestId("confirm-dialog-cancel")).toBeNull();
  expect(commands()).toEqual(["review", "cancel"]);
  expect(id("status")).toHaveTextContent("expired");
  missing("totals");
});

it("clears instead of retrying a lost comparison reply", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  invoke.mockImplementationOnce(() => new Promise(() => {}));
  await advance(5100);
  missing("totals");
  expect(id("status")).toHaveTextContent("Could not verify");
  expect(commands()).toEqual(["review", "summarize", "check", "cancel"]);
});

it("cancels against the original subscription across a same-generation replacement", async () => {
  await panel();
  await allow();
  const old = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "sub-" + crypto.randomUUID().replaceAll("-", "") }));
  missing("totals");
  expect(inputs().at(-1).subscriptionId).toBe(old);
  expect(commands().at(-1)).toBe("cancel");
  expect(id("review")).toBeEnabled();
});

it("rejects capability ABA even while the serial capability stays present", async () => {
  await panel();
  await allow();
  act(() => {
    fleet.setState({ capabilities: ["serial.list"] });
    fleet.setState({ capabilities: ["serial.list", "nettools.interface_summary"] });
  });
  missing("totals");
  expect(commands()).toEqual(["review", "summarize", "cancel"]);
  act(() => fleet.setState({ loading: true }));
  missing("review");
});

it("dismisses consent on Vault transition and discards old counts after relock in the same batch", async () => {
  await panel();
  await review();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  missing("review");
  expect(commands()).toEqual(["review", "cancel"]);
  act(() => vault.setState({ transitionPending: false, securityEpoch: vault.getState().securityEpoch + 1 }));
  await allow();
  expect(displayed()).toHaveLength(9);
  act(() => {
    vault.setState({ requiresUnlock: true });
    vault.setState({ requiresUnlock: false });
  });
  missing("totals");
  expect(commands()).toEqual(["review", "cancel", "review", "summarize", "cancel"]);
});

it("clears on window blur, page hiding, loss of main and unmount without another comparison", async () => {
  vi.useFakeTimers();
  const root = await panel();
  await allow();
  act(() => { window.dispatchEvent(new Event("blur")); });
  missing("totals");
  await allow();
  act(() => { window.dispatchEvent(new Event("pagehide")); });
  missing("totals");
  await allow();
  act(() => fleet.setState({ windowLabel: "other" }));
  missing("totals");
  missing("review");
  expect(commands().filter((type) => type === "cancel")).toHaveLength(3);
  act(() => fleet.setState({ windowLabel: "main" }));
  await allow();
  root.unmount();
  await advance(60000);
  expect(commands()).toEqual(Array(4).fill(["review", "summarize", "cancel"]).flat());
});

it("leaves a disabled action inert without an implicit review", async () => {
  await panel(true);
  expect(id("review")).toBeDisabled();
  click("review");
  expect(commands()).toEqual([]);
});

it("explains unknown states separately in Chinese and clears on explicit withdrawal", async () => {
  setLocale("zh-CN");
  await panel();
  expect(id("scope")).toHaveTextContent("排除回环接口");
  click("review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("最多 9 次");
  submit();
  const result = await screen.findByTestId("fleet-net-totals");
  expect(result).toHaveTextContent("未知");
  expect(result).toHaveTextContent("下层接口未运行");
  click("clear");
  expect(id("status")).toHaveTextContent("清除统计");
});

function deferNext() {
  let release!: () => void;
  const wait = new Promise<void>((done) => { release = done; });
  invoke.mockImplementationOnce(async (command, args) => {
    const reply = await invokeOrchestration(command, args);
    await wait;
    return reply;
  });
  return release;
}

it("drops an obsolete pending offer after a generation change and rejects duplicate initiation", async () => {
  await panel();
  const release = deferNext();
  click("review");
  click("review");
  expect(commands()).toEqual(["review"]);
  act(() => fleet.setState({ generation: "other" }));
  await act(async () => { release(); });
  missing("totals");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(commands()).toEqual(["review", "cancel"]);
});

it("ignores a delayed disclosure without disturbing a newer approved snapshot", async () => {
  await panel();
  await review();
  const release = deferNext();
  submit();
  await waitFor(() => expect(commands()).toEqual(["review", "summarize"]));
  click("stop");
  missing("totals");
  locationFor("&interfacesMode=empty");
  await allow();
  expect(id("totals")).toHaveTextContent("Only loopback");
  await act(async () => { release(); });
  expect(displayed()).toEqual([["enabled", "0"], ["disabled", "0"]]);
  expect(commands()).toEqual(["review", "summarize", "cancel", "review", "summarize"]);
});

it("does not expose network summaries to an older serial-only fixture", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=serial-list");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-serial-review");
  missing("scope");
  missing("review");
  expect(commands()).toEqual([]);
});

// Delay a real renderer fixture reply after its original request has been
// accepted, so wall and monotonic time can be observed independently.
function delayNextInventoryReply() {
  let finish!: () => void;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    await new Promise<void>((resolve) => { finish = resolve; });
    return reply;
  });
  return () => finish();
}

it("retires a network review when the observed wall rolls back before approval", async () => {
  vi.useFakeTimers();
  await panel();
  const finish = delayNextInventoryReply();
  await act(async () => { click("review"); });
  await advance(1000);
  await act(async () => { finish(); });
  expect(screen.getByTestId("confirm-dialog-confirm")).toBeInTheDocument();
  const observed = Date.now();
  vi.setSystemTime(observed - 500);
  await act(async () => { submit(); });
  missing("totals");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "cancel"]);
  vi.setSystemTime(observed + 1000);
  await advance(4000);
  expect(commands()).toHaveLength(2);
  const previous = inputs().at(-1)?.command.review;
  await allow();
  expect(id("totals")).toBeVisible();
  expect(inputs().at(-1)?.command.review).not.toEqual(previous);
});

it("retires a network review before issuing a compare after observed wall rollback", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  await advance(3075);
  expect(id("totals")).toBeVisible();
  expect(commands()).toEqual(["review", "summarize", "check"]);
  const observed = Date.now();
  vi.setSystemTime(observed - 4000);
  await advance(3075);
  missing("totals");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "summarize", "check", "cancel"]);
  vi.setSystemTime(observed + 4000);
  await advance(30000);
  expect(commands()).toHaveLength(4);
  missing("totals");
});

it("retires a network review when a delayed successful compare returns after wall rollback", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  const finish = delayNextInventoryReply();
  await advance(3075);
  expect(id("totals")).toBeVisible();
  expect(commands()).toEqual(["review", "summarize", "check"]);
  const observed = Date.now();
  vi.setSystemTime(observed - 1000);
  await act(async () => { finish(); });
  missing("totals");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "summarize", "check", "cancel"]);
  vi.setSystemTime(observed + 1000);
  await advance(30000);
  expect(commands()).toHaveLength(4);
  missing("totals");
});

it("does not renew the network monotonic deadline when the initial wall stalls while the offer is in flight", async () => {
  vi.useFakeTimers();
  await panel();
  const initial = Date.now();
  const finish = delayNextInventoryReply();
  await act(async () => { click("review"); });
  await advance(10000);
  // No additional wall sample was observed; elapsed monotonic time still
  // belongs to the same original review and must not be granted again.
  vi.setSystemTime(initial);
  await act(async () => { finish(); });
  expect(screen.getByTestId("confirm-dialog-confirm")).toBeInTheDocument();
  await advance(20001);
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  missing("totals");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "cancel"]);
});


it("honors an independently shortened network server approval deadline", async () => {
  vi.useFakeTimers();
  await panel();
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration<{ result: { expiresAtMs: number } }>(cmd, args);
    return { ...reply, result: { ...reply.result, expiresAtMs: Date.now() + 12000 } };
  });
  await act(async () => { click("review"); });
  expect(screen.getByTestId("confirm-dialog-confirm")).toBeInTheDocument();
  await advance(11999);
  expect(screen.getByTestId("confirm-dialog-confirm")).toBeInTheDocument();
  await advance(2);
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  missing("totals");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "cancel"]);
});

it("tightens the network expiry timer on a forward wall adjustment observed during a healthy subscription", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  expect(id("totals")).toBeVisible();
  vi.setSystemTime(Date.now() + 28000);
  act(() => fleet.setState({ selectedTaskId: "T-141" }));
  await advance(2001);
  missing("totals");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "summarize", "cancel"]);
});
