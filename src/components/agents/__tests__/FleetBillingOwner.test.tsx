import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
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
const endpoint = "orchestration_billing_batch";
const identity = { provider: "codex", account: "demo", keyId: "k", issuer: "issuer" };
function envelope(key: string, patch = {}) {
  const first = key === "a";
  const payload = {
    identity, profileGeneration: generation, dispatchId: "dispatch-" + key, receiptId: "row-" + key, revision: 2,
    reservationTurnId: "turn", cycleStartMs: 1796083200000, cycleEndMs: 1798761600000, meteredAtMs: 1796169600000, issuedAtMs: 1796169600000,
    currency: "EUR", grossNano: "3000000000", discountNano: "500000000",
    subscription: { planId: "monthly", coveredNano: first ? "500000000" : "1500000000" },
    totalNano: first ? "2000000000" : "1000000000",
    usdSettlement: {
      quote: { quoteId: "rate-" + key, effectiveAtMs: 1796083200000, usdNumerator: "11", sourceDenominator: "10" },
      grossNano: "3300000000", totalNano: first ? "2200000000" : "1100000000",
    },
    ...patch,
  };
  return JSON.stringify({ payload: JSON.stringify(payload), signatureHex: "e".repeat(128) });
}
const data = [envelope("a"), envelope("b")].join("\n");


const capabilities = ["usage-ledger", "billing.inbox", "billing.delivery", "billing.deliveryPickup"];
const id = (name: string) => screen.getByTestId("usage-" + name);
const missing = (name: string) => screen.queryByTestId("usage-" + name);
const click = (name: string) => fireEvent.click(id(name));
const ready = (name: string) => screen.findByTestId("usage-" + name);
const requests = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request);
const writes = () => invoke.mock.calls.filter(([, args]) => {
  const cmd = args?.request;
  return cmd?.command === "usage.billing_import" || cmd?.type === "apply"
    || cmd?.action?.type === "apply" || cmd?.action?.operation?.type === "apply";
});

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=usage-pricing&inbox=1&issuerPickup=active");
  setLocale("en");
  fleet.setState({ ...fleet.getInitialState(), capabilities, page: "usage", subscriptionId: "first",
    generation, connected: true, windowLabel: "main" }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<FleetUsageView tasks={[]} />);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

function revoke(reason: string) {
  if (reason === "hidden") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockReturnValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (reason === "subscription") {
    fleet.setState({ subscriptionId: "second" });
    fleet.setState({ subscriptionId: "first" });
  } else if (reason === "vault") {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  } else {
    fleet.setState({ capabilities: capabilities.filter((name) => name !== reason) });
    fleet.setState({ capabilities });
  }
}

for (const reason of ["usage-ledger", "subscription", "hidden", "vault"]) {
  it("does not submit a signed statement after same-turn " + reason + " loss", async () => {
    fireEvent.change(id("billing-statement"), { target: { value: envelope("a") } });
    const send = id("billing-import");
    expect(send).toBeEnabled();
    await act(async () => { revoke(reason); send.click(); });
    expect(writes()).toEqual([]);
    expect(id("billing-statement")).toHaveValue("");
    expect(id("billing-import")).toBeDisabled();
  });

  it("dismisses the unspent batch decision after same-turn " + reason + " loss", async () => {
    click("batch-open");
    fireEvent.change(id("batch-input"), { target: { value: data } });
    click("batch-review");
    await ready("batch-consent");
    click("batch-consent");
    const send = id("batch-apply");
    expect(send).toBeEnabled();
    await act(async () => { revoke(reason); send.click(); });
    expect(writes()).toEqual([]);
    expect(requests().map((op) => op.type)).toEqual(["review", "dismiss"]);
    expect(missing("batch-summary")).toBeNull();
  });
}

async function inbox() {
  click("inbox-open");
  fireEvent.change(await ready("inbox-source"), { target: { value: "a".repeat(64) } });
}

it.each(["hidden", "billing.inbox"])("does not import a page after %s loss", async (reason) => {
  await inbox();
  click("inbox-review");
  await ready("inbox-consent");
  click("inbox-consent");
  const submit = id("inbox-apply");
  expect(submit).toBeEnabled();
  await act(async () => { revoke(reason); submit.click(); });
  expect(writes()).toEqual([]);
  expect(missing("batch-summary")).toBeNull();
});

it.each(["hidden", "billing.inbox", "billing.delivery", "billing.deliveryPickup"])(
  "closes the original issuer slot without applying its page on %s loss", async (reason) => {
    await inbox();
    click("inbox-delivery");
    await ready("delivery-auto");
    click("delivery-auto");
    click("delivery-enable");
    click("delivery-start");
    await ready("delivery-pickup");
    click("delivery-check");
    await ready("delivery-digest");
    click("delivery-check");
    await ready("delivery-review");
    click("delivery-review");
    await ready("delivery-consent");
    click("delivery-consent");
    const send = id("delivery-apply");
    expect(send).toBeEnabled();
    await act(async () => { revoke(reason); send.click(); });
    expect(writes()).toEqual([]);
    const stopped = invoke.mock.calls.filter(([, args]) => args?.request?.action?.operation?.type === "stop");
    expect(stopped).toHaveLength(1);
    expect(missing("delivery-apply")).toBeNull();
    expect(missing("batch-summary")).toBeNull();
  },
);

it("does not discard or repeat an in-flight batch after withdrawal", async () => {
  click("batch-open");
  fireEvent.change(id("batch-input"), { target: { value: data } });
  click("batch-review");
  await ready("batch-consent");
  click("batch-consent");
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration(cmd, args);
    await gate;
    return result;
  });
  click("batch-apply");
  await act(async () => { revoke("hidden"); finish(); await gate; });
  expect(requests().map((op) => op.type)).toEqual(["review", "apply"]);
  expect(missing("batch-summary")).toBeNull();
});
