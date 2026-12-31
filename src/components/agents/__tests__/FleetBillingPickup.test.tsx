import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  applyDelivery, deliveryStatus, openDelivery, pickupAvailable, reviewDelivery,
} from "../../../lib/orchestration/billingDelivery";
import { billingSources } from "../../../lib/orchestration/billingInbox";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const generation = "browser-stub-gen-1";
const fixture = "/?fleetFixture=usage-pricing&inbox=1&issuerPickup=active";
const capabilities = ["usage-ledger", "billing.inbox", "billing.delivery", "billing.deliveryPickup"];
const url = window.location.href;
const locale = getLocale();
const id = (name: string) => screen.getByTestId("usage-" + name);
const query = (name: string) => screen.queryByTestId("usage-" + name);
const wait = (name: string) => screen.findByTestId("usage-" + name);
const click = (name: string) => fireEvent.click(id(name));
const operations = () => invoke.mock.calls.filter(([, args]) => args?.request?.action?.type === "receive")
  .map(([, args]) => args.request.action.operation);
const calls = () => operations().map((op) => op.type);

beforeEach(() => {
  window.history.replaceState({}, "", fixture);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ page: "usage", subscriptionId: "first" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ capabilities, connected: true, windowLabel: "main", generation, subscriptionId: "first" });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<FleetUsageView tasks={[]} />);
  click("inbox-open");
  const selector = await wait("inbox-source");
  expect(query("inbox-delivery")).toBeNull();
  fireEvent.change(selector, { target: { value: "a".repeat(64) } });
}

async function setup() {
  await open();
  click("inbox-delivery");
  expect(await wait("delivery-auto")).not.toBeChecked();
}

async function start() {
  await setup();
  click("delivery-auto");
  click("delivery-enable");
  click("delivery-start");
  await wait("delivery-pickup");
}

async function ready() {
  await start();
  click("delivery-check");
  await wait("delivery-digest");
  click("delivery-check");
  await wait("delivery-review");
}

it("separates pickup consent from the permission to receive a page and the final approval", async () => {
  await setup();
  expect(calls()).toEqual(["options"]);
  click("delivery-enable");
  expect(id("delivery-start")).toBeEnabled();
  click("delivery-auto");
  expect(id("delivery-enable")).not.toBeChecked();
  expect(id("delivery-start")).toBeDisabled();
  click("delivery-enable");
  click("delivery-start");
  expect(await wait("delivery-pickup")).toHaveTextContent("request a code");
  expect(query("delivery-challenge")).toBeNull();
  expect(query("delivery-review")).toBeNull();
  click("delivery-check");
  expect(await wait("delivery-digest")).toHaveTextContent("4".repeat(64));
  expect(query("delivery-consent")).toBeNull();
  expect(query("batch-summary")).toBeNull();
  click("delivery-check");
  await wait("delivery-review");
  expect(id("delivery-status")).toHaveTextContent("ledger is unchanged");
  click("delivery-review");
  await wait("delivery-consent");
  expect(id("delivery-head")).toHaveTextContent("c".repeat(64));
  expect(id("delivery-digest")).toHaveTextContent("4".repeat(64));
  expect(id("delivery-apply")).toBeDisabled();
  click("delivery-consent");
  click("delivery-apply");
  expect(await wait("inbox-saved")).toHaveTextContent("Applied page 2");
  expect(calls()).toEqual(["options", "openIssuer", "status", "status", "review", "apply"]);
  expect(operations()[1]).toEqual({ type: "openIssuer", confirmed: true, allowPickup: true });
  expect(JSON.stringify(operations())).not.toMatch(/pageSha256|signatureHex|identity|credential|issuerKey/);
});

it("offers only the manual method when the selected login lacks pickup authority", async () => {
  window.history.replaceState({}, "", fixture.replace("active", "off"));
  await open();
  click("inbox-delivery");
  await waitFor(() => expect(calls()).toEqual(["options"]));
  expect(query("delivery-auto")).toBeNull();
  click("delivery-enable");
  click("delivery-start");
  await wait("delivery-challenge");
  expect(query("delivery-pickup")).toBeNull();
  expect(operations()[1]).toEqual({ type: "open", confirmed: true });
});

it("clears permission again when switching back to manual sharing", async () => {
  await setup();
  click("delivery-auto");
  click("delivery-enable");
  click("delivery-auto");
  expect(id("delivery-start")).toBeDisabled();
  click("delivery-stop");
  expect(id("inbox-delivery")).toHaveFocus();
  expect(calls()).toEqual(["options"]);
});

it("withdraws before delivery when the issuer claimed a code but its page is late", async () => {
  window.history.replaceState({}, "", fixture.replace("active", "hold"));
  await start();
  click("delivery-check");
  await wait("delivery-digest");
  click("delivery-check");
  await waitFor(() => expect(id("delivery-check")).toBeEnabled());
  expect(query("delivery-review")).toBeNull();
  fireEvent.keyDown(id("delivery-check"), { key: "Escape" });
  expect(await wait("inbox-notice")).toHaveTextContent("No charges changed");
  expect(calls()).toEqual(["options", "openIssuer", "status", "status", "stop"]);
});

it("cancels the original slot on a capability change with the same subscription ID", async () => {
  await ready();
  click("delivery-review");
  await wait("delivery-consent");
  click("delivery-consent");
  const apply = id("delivery-apply");
  act(() => fleet.setState({ capabilities: capabilities.slice(0, 3) }));
  expect(query("delivery")).toBeNull();
  expect(query("batch-summary")).toBeNull();
  expect(id("inbox-delivery")).toHaveFocus();
  fireEvent.click(apply);
  expect(calls().at(-1)).toBe("stop");
  expect(calls()).not.toContain("apply");
});

it("requires a fresh checkpoint read when the deposit digest changed on the final receipt", async () => {
  window.history.replaceState({}, "", fixture.replace("active", "changed"));
  await ready();
  click("delivery-review");
  await wait("delivery-consent");
  click("delivery-consent");
  click("delivery-apply");
  expect(await wait("inbox-notice")).toHaveTextContent("Refresh account progress");
  expect(query("inbox-saved")).toBeNull();
  expect(query("inbox-source")).toBeNull();
  expect(calls().filter((x) => x === "apply")).toHaveLength(1);
});

it("checks the full handoff state transition before review or confirmation", async () => {
  const target = { generation, source: (await billingSources(generation)).items[0] };
  const opened = await openDelivery(target, true);
  const issued = await deliveryStatus(target, opened);
  const received = await deliveryStatus(target, issued);
  const bad = { status: "issued", pageSha256: "b".repeat(64) } as const;
  for (const pickup of [undefined, { status: "waiting" }, bad, { ...bad, pageSha256: "0".repeat(64) },
    { ...bad, extra: "private" }, { ...bad, pageSha256: "ABC" }]) {
    invoke.mockResolvedValueOnce({ ...received, pickup });
    await expect(deliveryStatus(target, issued)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...opened, pickup: { status: "issued", pageSha256: "7".repeat(64) } });
  await expect(openDelivery(target, true)).rejects.toThrow();
  invoke.mockResolvedValueOnce(opened);
  await expect(openDelivery(target, false)).rejects.toThrow();
  const preview = await reviewDelivery(target, received);
  invoke.mockResolvedValueOnce({ ...preview, pickup: bad });
  await expect(reviewDelivery(target, received)).rejects.toThrow();
  await expect(applyDelivery(target, received, { ...preview, pickup: bad })).rejects.toThrow();
  expect(calls()).not.toContain("apply");
});

it("never infers the permission from another source or malformed options", async () => {
  const target = { generation, source: (await billingSources(generation)).items[0] };
  setLocale("zh-CN");
  for (const patch of [{ pickup: "yes" }, { extra: "private" }, { generation: "other" },
    { before: { ...target.source, sourceRef: "f".repeat(64) } }]) {
    invoke.mockResolvedValueOnce({ generation, before: target.source, status: "options", pickup: true, ...patch });
    await expect(pickupAvailable(target)).rejects.toThrow();
  }
  await start();
  expect(id("delivery-pickup")).toHaveTextContent("等待签发方");
  expect(query("delivery-challenge")).toBeNull();
});
