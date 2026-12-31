import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const generation = "browser-stub-gen-1";
const endpoint = "orchestration_subscription_balance";
const enabled = ["usage-ledger", "billing.subscription", "billing.comparisonScan", "billing.subscriptionInbox"];
const el = (id: string) => screen.getByTestId("usage-" + id);
const ready = (id: string) => screen.findByTestId("usage-" + id);
const absent = (id: string) => screen.queryByTestId("usage-" + id);
const click = (id: string) => fireEvent.click(el(id));
const actions = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, a]) => a.request.action);
const scans = () => actions().filter((a) => a.type === "comparisonScan").map((a) => a.operation);

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ capabilities: enabled, generation, page: "usage", subscriptionId: "sub-1", connected: true, windowLabel: "main" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

async function open() {
  render(<FleetUsageView tasks={[]} />);
  click("balance-open");
  await ready("balance-history");
}

const body = {
  identity: { account: "demo-account", issuer: "demo", keyId: "demo-key", proofId: "demo-proof",
    provider: "codex", instance: "demo-instance", generation: 3 },
  profileGeneration: generation, dispatchId: "demo-dispatch", reportId: "example-report", planId: "example-plan",
  revision: 2, currency: "EUR", cycleStartMs: 1796083200000, cycleEndMs: 1798761600000,
  observedAtMs: 1797984000000, issuedAtMs: 1797984060000,
  grantedNano: "10000000000", usedNano: "2500000001", remainingNano: "7499999999",
};
const example = (patch: object = {}) => JSON.stringify({
  payload: JSON.stringify({ ...body, ...patch }), signatureHex: "0".repeat(128),
});


function revoke(reason: string) {
  if (reason === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (reason === "subscription") {
    fleet.setState({ subscriptionId: "sub-2" });
    fleet.setState({ subscriptionId: "sub-1" });
  } else if (reason === "vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  } else {
    fleet.setState({ capabilities: enabled.filter((name) => name !== reason) });
    fleet.setState({ capabilities: enabled });
  }
}

async function manual() {
  await open();
  fireEvent.change(el("balance-input"), { target: { value: example() } });
  click("balance-review");
  await ready("balance-confirm");
  click("balance-confirm");
  expect(el("balance-apply")).toBeEnabled();
}

it.each(["hidden", "subscription", "vault", "billing.subscription", "usage-ledger"])(
  "dismisses only the old manual review after same-turn %s loss", async (reason) => {
    await manual();
    const submit = el("balance-apply");
    await act(async () => { revoke(reason); submit.click(); });
    expect(actions().map((row) => row.type)).toEqual(["history", "review", "dismiss"]);
    expect(absent("balance-summary")).toBeNull();
    expect(absent("balance-history")).toBeNull();
    click("balance-open");
    expect(await ready("balance-input")).toHaveValue("");
  },
);

it("dismisses a review returned after withdrawal instead of resurrecting it", async () => {
  await open();
  fireEvent.change(el("balance-input"), { target: { value: example() } });
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    await gate;
    return reply;
  });
  click("balance-review");
  await act(async () => { revoke("hidden"); finish(); await gate; });
  await waitFor(() => expect(actions().map((row) => row.type)).toEqual(["history", "review", "dismiss"]));
  expect(absent("balance-confirm")).toBeNull();
});

it("keeps a typed manual draft when only the inbox grant changes", async () => {
  await open();
  fireEvent.change(el("balance-input"), { target: { value: "draft" } });
  act(() => revoke("billing.subscriptionInbox"));
  expect(el("balance-input")).toHaveValue("draft");
  expect(actions().map((row) => row.type)).toEqual(["history"]);
});

it.each(["hidden", "billing.subscriptionInbox"])("never applies an inbox review after %s loss", async (reason) => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance&reportInbox=1");
  resetOrchestrationStub();
  await open();
  click("balance-inbox");
  fireEvent.change(await ready("report-source"), { target: { value: "2".repeat(64) } });
  click("report-review");
  await ready("report-confirm");
  click("report-confirm");
  const submit = el("report-apply");
  expect(submit).toBeEnabled();
  await act(async () => { revoke(reason); submit.click(); });
  expect(actions().some((row) => row.operation?.type === "apply")).toBe(false);
  expect(actions().at(-1).type).toBe("dismiss");
  expect(absent("report-confirm")).toBeNull();
});

it.each(["hidden", "billing.comparisonScan"])("withdraws an old comparison before continuing on %s loss", async (reason) => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance&reportCompare=bulk");
  resetOrchestrationStub();
  await open();
  click("balance-compare");
  const next = await ready("comparison-continue");
  await act(async () => { revoke(reason); next.click(); });
  expect(scans().map((request) => request.type)).toEqual(["begin", "cancel"]);
  expect(absent("comparison-progress")).toBeNull();
  expect(absent("balance-comparison")).toBeNull();
});

it("does not dismiss or repeat an application when its acknowledgement arrives after owner loss", async () => {
  await manual();
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration(cmd, args);
    await gate;
    return result;
  });
  click("balance-apply");
  await act(async () => { revoke("hidden"); finish(); await gate; });
  expect(actions().map((row) => row.type)).toEqual(["history", "review", "apply"]);
  expect(absent("balance-summary")).toBeNull();
  expect(absent("balance-status")).toBeNull();
});
