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
import { FleetSerialInventory } from "../FleetSerialInventory";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const originalLocale = getLocale();
const originalVault = localStorage.getItem(VAULT_STORAGE_KEY);
const id = (key: string) => screen.getByTestId("fleet-serial-" + key);
const missing = (key: string) => expect(screen.queryByTestId("fleet-serial-" + key)).toBeNull();
const click = (key: string) => fireEvent.click(id(key));
const submit = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const inputs = () => invoke.mock.calls.filter(([, args]) => args?.request?.params?.action === "serial.list")
  .map(([, args]) => args.request.params);
const commands = () => inputs().map((input) => input.command.type);
const locationFor = (suffix = "") => window.history.replaceState({}, "", "/?fleetFixture=serial-list" + suffix);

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
  await screen.findByTestId("fleet-serial-review");
  expect(commands()).toEqual([]);
  expect(screen.queryByTestId("fleet-wsl-review")).toBeNull();
}

async function review() {
  id("review").focus();
  click("review");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const label of ["32 registered names", "30 seconds", "3 seconds", "9 times", "No device", "Worker"]) {
    expect(message).toHaveTextContent(label);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  missing("names");
}

async function panel(disabled = false) {
  const snapshot = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  const { generation, subscriptionId } = snapshot;
  fleet.setState({ generation, subscriptionId, capabilities: ["serial.list"],
    windowLabel: "main", connected: true, loading: false });
  return render(<AppDialogProvider><FleetSerialInventory generation={generation} disabled={disabled} /></AppDialogProvider>);
}

async function allow() {
  await act(async () => { click("review"); });
  await act(async () => { submit(); });
}

async function advance(ms: number) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
}

it("opens only from owner settings and explicitly declines before one focused names-only display", async () => {
  await open();
  expect(id("scope")).toHaveTextContent("does not prove");
  await review();
  expect(commands()).toEqual(["review"]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-serial-status")).toHaveTextContent("cancelled");
  expect(commands()).toEqual(["review", "cancel"]);
  await waitFor(() => expect(id("review")).toHaveFocus());
  await review();
  submit();
  const names = await screen.findByTestId("fleet-serial-names");
  expect(Array.from(names.querySelectorAll("li"), (el) => el.textContent)).toEqual(["ttyACM0", "ttyUSB2", "ttyUSB10"]);
  expect(names.querySelector("a,button,input,iframe")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("ttyUSB");
  expect(commands()).toEqual(["review", "cancel", "review", "list"]);
  expect(inputs().at(-1)?.command).toEqual({ type: "list", review: expect.any(String), confirmed: true, compareWhileVisible: true });
  expect(id("review")).toBeDisabled();
  expect(id("clear")).toHaveFocus();
  click("clear");
  missing("names");
  expect(id("status")).toHaveTextContent("cleared");
  expect(id("review")).toHaveFocus();
  expect(commands().at(-1)).toBe("cancel");
});

it("stops an outstanding read and starts a fresh review without surfacing late names", async () => {
  locationFor("&serialWait=1");
  await open();
  await review();
  submit();
  await waitFor(() => expect(commands()).toEqual(["review", "list"]));
  expect(id("review")).toBeDisabled();
  expect(id("cancel")).toHaveFocus();
  click("cancel");
  expect(id("review")).toHaveFocus();
  missing("names");
  expect(commands()).toEqual(["review", "list", "cancel"]);
  await review();
  submit();
  await screen.findByTestId("fleet-serial-names");
  expect(inputs().at(-1).command.review).not.toEqual(inputs()[1].command.review);
});

it("displays no names on an empty system and distinguishes that from an unavailable source", async () => {
  locationFor("&serialMode=empty");
  await panel();
  await allow();
  expect(id("names")).toHaveTextContent("No ttyACM or ttyUSB names");
  expect(id("names").querySelectorAll("li")).toHaveLength(0);
  click("clear");
  locationFor("&serialMode=unavailable");
  await allow();
  missing("names");
  expect(id("status")).toHaveTextContent("sysfs");
  locationFor("&serialMode=limit");
  await allow();
  missing("names");
  expect(id("status")).toHaveTextContent("safety limit");
});

it("automatically clears on a changed registration after the first bounded comparison", async () => {
  vi.useFakeTimers();
  locationFor("&serialMode=changed");
  await panel();
  await allow();
  expect(id("names")).toHaveTextContent("ttyUSB10");
  await advance(2999);
  expect(commands()).toEqual(["review", "list"]);
  await advance(120);
  missing("names");
  expect(id("status")).toHaveTextContent("Registrations changed");
  expect(commands()).toEqual(["review", "list", "check", "cancel"]);
  await advance(30000);
  expect(commands()).toHaveLength(4);
});

it("compares at most nine times then expires from the initial review without a second list request", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  await advance(29000);
  expect(id("names")).toHaveTextContent("ttyACM0");
  expect(commands()).toEqual(["review", "list", ...Array(9).fill("check")]);
  await advance(1001);
  missing("names");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands().at(-1)).toBe("cancel");
});

it("expires before confirmation without any inventory request", async () => {
  vi.useFakeTimers();
  await panel();
  await act(async () => { click("review"); });
  expect(screen.getByTestId("confirm-dialog-cancel")).toBeInTheDocument();
  await advance(30001);
  expect(screen.queryByTestId("confirm-dialog-cancel")).toBeNull();
  expect(commands()).toEqual(["review", "cancel"]);
  expect(id("status")).toHaveTextContent("expired");
  missing("names");
});

it("stops displaying immediately if comparison delivery is unknown", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  invoke.mockImplementationOnce(() => new Promise(() => {}));
  await advance(5100);
  missing("names");
  expect(id("status")).toHaveTextContent("Could not verify");
  expect(commands()).toEqual(["review", "list", "check", "cancel"]);
});

it("drops old names and cancels the original subscription on a same-generation replacement", async () => {
  await panel();
  await allow();
  const old = fleet.getState().subscriptionId;
  const next = "sub-" + crypto.randomUUID().replaceAll("-", "");
  act(() => fleet.setState({ subscriptionId: next }));
  missing("names");
  expect(inputs().at(-1).subscriptionId).toBe(old);
  expect(commands().at(-1)).toBe("cancel");
  expect(id("review")).toBeEnabled();
});

it("retires the old review even if capability loss and recovery are in the same render batch", async () => {
  await panel();
  await allow();
  act(() => {
    fleet.setState({ capabilities: [] });
    fleet.setState({ capabilities: ["serial.list"] });
  });
  missing("names");
  expect(commands()).toEqual(["review", "list", "cancel"]);
  act(() => fleet.setState({ connected: false }));
  missing("review");
});

it("withdraws consent on Vault transition and never transfers it across a new epoch", async () => {
  await panel();
  await review();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  missing("review");
  expect(commands()).toEqual(["review", "cancel"]);
  act(() => vault.setState({ transitionPending: false, securityEpoch: vault.getState().securityEpoch + 1 }));
  await allow();
  expect(id("names")).toHaveTextContent("ttyACM0");
  act(() => vault.setState({ requiresUnlock: true }));
  missing("names");
  missing("review");
});

it("clears on window blur, page exit and lost ownership before issuing another check", async () => {
  const root = await panel();
  await allow();
  act(() => { window.dispatchEvent(new Event("blur")); });
  missing("names");
  await allow();
  act(() => { window.dispatchEvent(new Event("pagehide")); });
  missing("names");
  await allow();
  act(() => fleet.setState({ windowLabel: "other" }));
  missing("names");
  missing("review");
  expect(commands().filter((type) => type === "cancel")).toHaveLength(3);
  root.unmount();
  expect(commands()).toHaveLength(9);
});

it("cancels an approved ticket on unmount and does not poll after departure", async () => {
  vi.useFakeTimers();
  const root = await panel();
  await allow();
  root.unmount();
  await advance(60000);
  expect(commands()).toEqual(["review", "list", "cancel"]);
});

it("rejects double initiation and drops an obsolete pending offer after switching generation", async () => {
  await panel();
  const { promise, resolve } = deferred();
  invoke.mockImplementationOnce(async (command, args) => {
    const reply = await invokeOrchestration(command, args);
    await promise;
    return reply;
  });
  click("review");
  click("review");
  expect(commands()).toEqual(["review"]);
  act(() => fleet.setState({ generation: "other" }));
  await act(async () => { resolve(); });
  missing("names");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(commands()).toEqual(["review", "cancel"]);
});

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

it("leaves disabled controls inert and never asks for a new authorization on mount", async () => {
  await panel(true);
  expect(id("review")).toBeDisabled();
  click("review");
  expect(commands()).toEqual([]);
});

it("localizes the scope, review, clear and empty results in Chinese", async () => {
  setLocale("zh-CN");
  locationFor("&serialMode=empty");
  await panel();
  expect(id("scope")).toHaveTextContent("登记信息");
  click("review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("最多 9 次");
  submit();
  expect(await screen.findByTestId("fleet-serial-names")).toHaveTextContent("未发现已登记");
  click("clear");
  expect(id("status")).toHaveTextContent("清除短名");
});

it("suppresses a successful receipt arriving after stop without disturbing a newer approved view", async () => {
  await panel();
  await review();
  const { promise, resolve } = deferred();
  invoke.mockImplementationOnce(async (command, args) => {
    const reply = await invokeOrchestration(command, args);
    await promise;
    return reply;
  });
  submit();
  await waitFor(() => expect(commands()).toEqual(["review", "list"]));
  click("cancel");
  missing("names");
  locationFor("&serialMode=empty");
  await allow();
  expect(id("names")).toHaveTextContent("No ttyACM or ttyUSB names");
  await act(async () => { resolve(); });
  expect(id("names")).toHaveTextContent("No ttyACM or ttyUSB names");
  expect(id("names")).not.toHaveTextContent("ttyUSB10");
  expect(commands()).toEqual(["review", "list", "cancel", "review", "list"]);
});

it("does not disclose this action to the original Windows-only inventory fixture", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=wsl-list");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-wsl-review");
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

it("retires a serial review when the observed wall rolls back before approval", async () => {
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
  missing("names");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "cancel"]);
  vi.setSystemTime(observed + 1000);
  await advance(4000);
  expect(commands()).toHaveLength(2);
  const previous = inputs().at(-1)?.command.review;
  await allow();
  expect(id("names")).toBeVisible();
  expect(inputs().at(-1)?.command.review).not.toEqual(previous);
});

it("retires a serial review before issuing a compare after observed wall rollback", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  await advance(3075);
  expect(id("names")).toBeVisible();
  expect(commands()).toEqual(["review", "list", "check"]);
  const observed = Date.now();
  vi.setSystemTime(observed - 4000);
  await advance(3075);
  missing("names");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "list", "check", "cancel"]);
  vi.setSystemTime(observed + 4000);
  await advance(30000);
  expect(commands()).toHaveLength(4);
  missing("names");
});

it("retires a serial review when a delayed successful compare returns after wall rollback", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  const finish = delayNextInventoryReply();
  await advance(3075);
  expect(id("names")).toBeVisible();
  expect(commands()).toEqual(["review", "list", "check"]);
  const observed = Date.now();
  vi.setSystemTime(observed - 1000);
  await act(async () => { finish(); });
  missing("names");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "list", "check", "cancel"]);
  vi.setSystemTime(observed + 1000);
  await advance(30000);
  expect(commands()).toHaveLength(4);
  missing("names");
});

it("does not renew the serial monotonic deadline when the initial wall stalls while the offer is in flight", async () => {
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
  missing("names");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "cancel"]);
});


it("honors an independently shortened serial server approval deadline", async () => {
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
  missing("names");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "cancel"]);
});

it("tightens the serial expiry timer on a forward wall adjustment observed during a healthy subscription", async () => {
  vi.useFakeTimers();
  await panel();
  await allow();
  expect(id("names")).toBeVisible();
  vi.setSystemTime(Date.now() + 28000);
  act(() => fleet.setState({ selectedTaskId: "T-141" }));
  await advance(2001);
  missing("names");
  expect(id("status")).toHaveTextContent("expired");
  expect(commands()).toEqual(["review", "list", "cancel"]);
});
