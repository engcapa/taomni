import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale, t } from "../../../lib/i18n";
import {
  applyDelivery, deliveryStatus, openDelivery, reviewDelivery, stopDelivery,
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
const fixture = "/?fleetFixture=usage-pricing&inbox=1";
const capabilities = ["usage-ledger", "billing.inbox", "billing.delivery"];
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

async function start() {
  await open();
  click("inbox-delivery");
  expect(id("delivery-stop")).toHaveFocus();
  expect(id("delivery-start")).toBeDisabled();
  expect(calls()).toEqual([]);
  click("delivery-enable");
  id("delivery-start").focus();
  click("delivery-start");
  await wait("delivery-challenge");
}

async function review() {
  await start();
  click("delivery-check");
  await wait("delivery-review");
  click("delivery-review");
  await wait("delivery-consent");
}

it("requires fresh permission and a separate decision for the exact signed page", async () => {
  await start();
  expect(id("delivery-account")).toHaveTextContent("codex · 1234567890abcdef · Expected page 2");
  expect(id("delivery-stop")).toHaveFocus();
  const challenge = id("delivery-challenge").textContent;
  expect(query("inbox-review")).toBeNull();
  expect(query("delivery-apply")).toBeNull();
  click("delivery-check");
  await wait("delivery-review");
  expect(id("delivery-status")).toHaveTextContent("ledger is unchanged");
  expect(query("delivery-challenge")).toBeNull();
  expect(query("batch-summary")).toBeNull();
  click("delivery-review");
  await wait("delivery-consent");
  expect(id("delivery-head")).toHaveTextContent("c".repeat(64));
  expect(id("batch-summary")).toHaveTextContent("On hold · 1");
  expect(id("delivery-apply")).toBeDisabled();
  click("delivery-consent");
  click("delivery-consent");
  expect(id("delivery-apply")).toBeDisabled();
  click("delivery-consent");
  click("delivery-apply");
  expect(await wait("inbox-saved")).toHaveTextContent("Applied page 2");
  expect(id("inbox-delivery")).toHaveFocus();
  expect(id("inbox-head")).toHaveTextContent("0000000000000003.jsonl");
  expect(calls()).toEqual(["open", "status", "review", "apply"]);
  expect(operations().at(-1)).toEqual({ type: "apply", confirmed: true, challenge, review: expect.any(String) });
  expect(JSON.stringify(operations())).not.toMatch(/signature|payload|invoice|receiptId|file|path|secret/i);
});

it("discards the current page on cancellation and clears every consent before reopening", async () => {
  await review();
  click("delivery-consent");
  click("delivery-stop");
  expect(await wait("inbox-notice")).toHaveTextContent("No charges changed");
  expect(id("inbox-delivery")).toHaveFocus();
  expect(id("inbox-head")).toHaveTextContent("Last applied page · 1");
  expect(query("batch-summary")).toBeNull();
  click("inbox-delivery");
  expect(id("delivery-enable")).not.toBeChecked();
  click("delivery-stop");
  expect(calls()).toEqual(["open", "status", "review", "stop"]);
});

it("keeps the private file action available without the new capability", async () => {
  fleet.setState({ capabilities: capabilities.slice(0, 2) });
  await open();
  expect(query("inbox-delivery")).toBeNull();
  expect(id("inbox-review")).toBeEnabled();
  act(() => fleet.setState({ capabilities }));
  click("inbox-delivery");
  act(() => fleet.setState({ capabilities: capabilities.slice(0, 2) }));
  expect(query("delivery")).toBeNull();
  expect(calls()).toEqual([]);
});

it("stops a late successful opening once without replacing the current inbox", async () => {
  await open();
  click("inbox-delivery");
  click("delivery-enable");
  let complete!: () => void;
  invoke.mockImplementationOnce(async (name, args) => {
    const result = await invokeOrchestration(name, args);
    await new Promise<void>((resolve) => { complete = resolve; });
    return result;
  });
  await act(async () => { click("delivery-start"); });
  expect(id("delivery-stop")).toBeEnabled();
  click("delivery-stop");
  expect(id("inbox-delivery")).toHaveFocus();
  await act(async () => { complete(); });
  expect(calls()).toEqual(["open", "stop"]);
  expect(query("delivery-challenge")).toBeNull();
});

it("removes all amounts and rejects a detached click when the Vault relocks", async () => {
  await review();
  click("delivery-consent");
  const button = id("delivery-apply");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("delivery")).toBeNull();
  expect(query("batch-summary")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 5 }));
  fireEvent.click(button);
  expect(calls()).toEqual(["open", "status", "review", "stop"]);
});

it("does not resurrect a pending review after the active subscription changes", async () => {
  await start();
  click("delivery-check");
  await wait("delivery-review");
  let complete!: () => void;
  invoke.mockImplementationOnce(async (name, args) => {
    const result = await invokeOrchestration(name, args);
    await new Promise<void>((resolve) => { complete = resolve; });
    return result;
  });
  await act(async () => { click("delivery-review"); });
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await act(async () => { complete(); });
  expect(await wait("inbox-source")).toHaveValue("");
  expect(calls()).toEqual(["open", "status", "review", "stop"]);
  expect(query("batch-summary")).toBeNull();
  expect(query("delivery-apply")).toBeNull();
});

it("updates status without advancing the ledger and closes an expired review", async () => {
  await open();
  vi.useFakeTimers();
  click("inbox-delivery");
  click("delivery-enable");
  await act(async () => { click("delivery-start"); });
  await act(async () => vi.advanceTimersByTimeAsync(5000));
  expect(id("delivery-review")).toBeEnabled();
  await act(async () => { click("delivery-review"); });
  click("delivery-consent");
  await act(async () => vi.advanceTimersByTimeAsync(120001));
  expect(id("inbox-notice")).toHaveTextContent("Time expired");
  expect(query("delivery-apply")).toBeNull();
  expect(calls()).toEqual(["open", "status", "review", "stop"]);
});

it("asks for a progress check when a receipt preserves the totals but reorders the items", async () => {
  window.history.replaceState({}, "", fixture + "&changedDelivery=1");
  await review();
  click("delivery-consent");
  click("delivery-apply");
  expect(await wait("inbox-notice")).toHaveTextContent("Refresh account progress");
  expect(query("inbox-source")).toBeNull();
  expect(query("inbox-saved")).toBeNull();
  expect(calls().filter((s) => s === "apply")).toHaveLength(1);
  click("inbox-refresh");
  const selector = await wait("inbox-source");
  fireEvent.change(selector, { target: { value: "a".repeat(64) } });
  expect(id("inbox-head")).toHaveTextContent("Last applied page · 2");
});

it("binds status, review and submission to the original challenge, source, expiry and terms", async () => {
  const target = { generation, source: (await billingSources(generation)).items[0] };
  const opened = await openDelivery(target);
  const other = "33333333-0000-4000-8000-000000000000";
  for (const patch of [
    { challenge: other }, { expiresAtMs: opened.expiresAtMs + 1 }, { generation: "old" },
    { before: { ...target.source, accountAlias: "0".repeat(16) } }, { status: "applied" }, { secret: "value" },
  ]) {
    invoke.mockResolvedValueOnce({ ...opened, ...patch });
    await expect(deliveryStatus(target, opened)).rejects.toThrow();
  }
  const ready = await deliveryStatus(target, opened);
  await expect(reviewDelivery(target, opened)).rejects.toThrow();
  const view = await reviewDelivery(target, ready);
  for (const patch of [{ challenge: other }, { expiresAtMs: view.expiresAtMs + 300000 },
    { review: opened.challenge }, { before: view.next }, { path: "file" }]) {
    invoke.mockResolvedValueOnce({ ...view, ...patch });
    await expect(reviewDelivery(target, ready)).rejects.toThrow();
  }
  const { expiresAtMs, ...rest } = view;
  expect(expiresAtMs).toBeGreaterThan(Date.now());
  for (const patch of [{ challenge: other }, { generation: "changed" }, { status: "received" }, { charge: 0 },
    { next: { ...view.next, headSha256: "f".repeat(64) } }, { summary: { ...view.summary, planId: "other" } }]) {
    invoke.mockResolvedValueOnce({ ...rest, status: "applied", ...patch });
    await expect(applyDelivery(target, ready, view)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ status: "stopped", generation, challenge: other });
  await expect(stopDelivery(target, ready)).rejects.toThrow();
});

it("reports delayed delivery in Chinese without exposing approval when no page arrived", async () => {
  window.history.replaceState({}, "", fixture + "&waitDelivery=1");
  setLocale("zh-CN");
  await start();
  click("delivery-check");
  await waitFor(() => expect(id("delivery-check")).toBeEnabled());
  expect(id("delivery-status")).toHaveTextContent("正在等待签名账单");
  expect(query("delivery-consent")).toBeNull();
  click("delivery-stop");
  expect(await wait("inbox-notice")).toHaveTextContent("已停止接收");
});


it("preserves IME and repeated Escape, then stops once and returns focus to the inbox", async () => {
  await review();
  click("delivery-consent");
  const checkbox = id("delivery-consent");
  checkbox.focus();
  fireEvent.keyDown(checkbox, { key: "Escape", isComposing: true });
  fireEvent.keyDown(checkbox, { key: "Escape", keyCode: 229 });
  fireEvent.keyDown(checkbox, { key: "Escape", repeat: true });
  expect(checkbox).toBeChecked();
  expect(id("delivery-apply")).toBeEnabled();
  await act(async () => { fireEvent.keyDown(checkbox, { key: "Escape" }); });
  expect(query("delivery")).toBeNull();
  expect(id("inbox-delivery")).toHaveFocus();
  expect(calls()).toEqual(["open", "status", "review", "stop"]);
});

it("keeps the Git title and issuer delivery labels separate in both languages", () => {
  expect(t("orchestration.deliveryTitle")).toContain("Commit or pull request");
  expect(t("orchestration.issuerDeliveryTitle")).toBe("Receive a page from the issuer");
  setLocale("zh-CN");
  expect(t("orchestration.deliveryTitle")).toContain("提交或 PR 标题");
  expect(t("orchestration.issuerDeliveryTitle")).toBe("接收签发方投递的账单");
});
