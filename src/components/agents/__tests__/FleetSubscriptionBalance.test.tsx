import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  applyBalance, balanceHistory, compareBalance, parseSubscription, reviewBalance, type Review,
} from "../../../lib/orchestration/subscriptionBalance";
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
const get = (id: string) => screen.getByTestId("usage-balance-" + id);
const absent = (id: string) => screen.queryByTestId("usage-balance-" + id);
const click = (id: string) => fireEvent.click(get(id));
const ready = (id: string) => screen.findByTestId("usage-balance-" + id);
const actions = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, a]) => a.request.action.type);
const fill = (value: string) => fireEvent.change(get("input"), { target: { value } });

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

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=subscription-balance");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ capabilities: ["usage-ledger", "billing.subscription"], generation, connected: true, windowLabel: "main",
    subscriptionId: "balance-subscription", page: "usage" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<FleetUsageView tasks={[]} />);
  expect(absent("input")).toBeNull();
  expect(actions()).toEqual([]);
  click("open");
  await ready("period");
}

it("shows issuer balances independently of local coverage, comparison gaps and hidden rows across pages", async () => {
  await open();
  expect(get("history")).toHaveTextContent("Hidden reports that could not be verified · 1");
  expect(get("history")).toHaveTextContent("Remaining at that time EUR 8");
  click("compare");
  expect(await ready("comparison")).toHaveTextContent("2 turns · EUR 3");
  expect(get("comparison")).toHaveTextContent("exceeds");
  expect(get("comparison")).toHaveTextContent("still on hold · 1");
  expect(get("comparison")).toHaveTextContent("report time · 1");
  fireEvent.change(get("period"), { target: { value: "1" } });
  expect(absent("comparison")).toBeNull();
  click("compare");
  expect(await ready("comparison")).toHaveTextContent("coverage is unavailable");
  click("next");
  await waitFor(() => expect(absent("next")).toBeNull());
  expect(get("period").querySelectorAll("option")).toHaveLength(1);
  click("refresh");
  await ready("next");
  expect(get("history")).toHaveTextContent("Remaining at that time EUR 8");
  click("open");
  expect(absent("history")).toBeNull();
  expect(get("open")).toHaveFocus();
  expect(actions()).toEqual(["history", "compare", "compare", "history", "history"]);
});

it("requires a fresh acknowledgment after dismissal and records the selected correction once", async () => {
  await open();
  fill(example());
  click("review");
  await ready("summary");
  expect(get("summary")).toHaveTextContent("Previous report");
  expect(get("summary")).toHaveTextContent("Remaining at that time EUR 7.499999999");
  expect(get("summary")).not.toHaveTextContent("demo-account");
  expect(get("summary")).not.toHaveTextContent("demo-dispatch");
  expect(absent("input")).toBeNull();
  expect(get("apply")).toBeDisabled();
  click("confirm");
  expect(get("apply")).toBeEnabled();
  click("dismiss");
  await ready("input");
  expect(get("input")).toHaveValue("");
  expect(actions()).toEqual(["history", "review", "dismiss"]);
  fill(example());
  click("review");
  await ready("confirm");
  expect(get("confirm")).not.toBeChecked();
  click("confirm");
  click("apply");
  click("apply");
  await ready("input");
  expect(get("status")).toHaveTextContent("Budget holds are unchanged");
  expect(get("input")).toHaveValue("");
  click("refresh");
  await ready("history");
  expect(get("history")).toHaveTextContent("Remaining at that time EUR 7.499999999");
  fill(example());
  click("review");
  expect(await ready("summary")).toHaveTextContent("already recorded");
  expect(actions().filter((action) => action === "apply")).toHaveLength(1);
});

it("checks fixed-point arithmetic, owner, revision and dates before IPC, respecting IME Escape", async () => {
  await open();
  for (const bad of [
    { extra: true }, { profileGeneration: "other" }, { planId: "private.txt?" }, { revision: 0 }, { currency: "XXY" },
    { observedAtMs: 0 }, { issuedAtMs: 1 }, { cycleEndMs: 100 }, { usedNano: "01" }, { remainingNano: "7500000000" },
    { identity: { ...body.identity, proofId: "" } }, { grantedNano: String(1n << 128n) },
  ]) {
    fill(example(bad));
    expect(get("review")).toBeDisabled();
  }
  fill("incorrect");
  expect(get("input")).toHaveAttribute("aria-invalid", "true");
  fireEvent.keyDown(get("input"), { key: "Escape", keyCode: 229, isComposing: true });
  expect(get("input")).toHaveValue("incorrect");
  fireEvent.keyDown(get("input"), { key: "Escape" });
  expect(get("input")).toHaveValue("");
  expect(actions()).toEqual(["history"]);
  act(() => setLocale("zh-CN"));
  expect(get("open")).toHaveTextContent("收起订阅权益");
  expect(get("history")).toHaveTextContent("当时剩余");
});

it("prevents stale responses and input across label, generation, capability and Vault changes", async () => {
  await open();
  fill(example());
  const result = await invokeOrchestration(endpoint, {
    request: { generation, action: { type: "review", statement: example() } },
  });
  let finish!: (r: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  click("review");
  expect(get("review")).toBeDisabled();
  act(() => vault.setState({ securityEpoch: 4, transitionPending: true }));
  expect(absent("open")).toBeNull();
  act(() => vault.setState({ securityEpoch: 5, transitionPending: false }));
  await act(async () => { finish(result); });
  expect(absent("summary")).toBeNull();
  click("open");
  expect(await ready("input")).toHaveValue("");
  act(() => fleet.setState({ generation: "later" }));
  expect(absent("input")).toBeNull();
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(absent("open")).toBeNull();
  act(() => fleet.setState({ windowLabel: "main", capabilities: ["usage-ledger"] }));
  expect(absent("open")).toBeNull();
});

it("rejects cross-account and stale balance receipts, projections and pagination loops", async () => {
  const input = parseSubscription(generation, example())!;
  const preview = await reviewBalance(input);
  const { balance } = preview.summary;
  const wrong = parseSubscription(generation, example({ identity: { ...body.identity, account: "another" } }))!;
  await expect(reviewBalance(wrong)).rejects.toThrow();
  const page = await balanceHistory(generation);
  for (const patch of [{ unverified: 4 }, { items: [balance, balance] }, { cursor: { before: "20", watermark: "13" } },
    { items: [{ ...balance, accountAlias: "demo-account" }] }, { items: [{ ...balance, extra: true }] }]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...page, ...patch } });
    await expect(balanceHistory(generation)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation, result: page });
  await expect(balanceHistory(generation, page.cursor)).rejects.toThrow();
  for (const patch of [{ aboveReported: false }, { held: 3 }, { newer: -1 }, { coveredNano: "0005" }, { turns: 257 }]) {
    invoke.mockResolvedValueOnce({ generation, result: {
      status: "compared", balance, detail: { ...preview.summary.detail, ...patch },
    } });
    await expect(compareBalance(generation, balance)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation: "other", result: preview });
  await expect(reviewBalance(input)).rejects.toThrow();
});

it("does not acknowledge altered import receipts or retry an unknown result", async () => {
  const input = parseSubscription(generation, example())!;
  const ticket: Review = await reviewBalance(input);
  for (const patch of [{ previous: null }, { replay: true }, { detail: { status: "unverified" } },
    { balance: { ...ticket.summary.balance, revision: "8" } }]) {
    invoke.mockResolvedValueOnce({ generation, result: {
      status: "applied", review: ticket.review, summary: { ...ticket.summary, ...patch },
    } });
    await expect(applyBalance(input, ticket)).rejects.toThrow();
  }
  invoke.mockClear();
  await open();
  fill(example());
  click("review");
  await ready("confirm");
  click("confirm");
  invoke.mockRejectedValueOnce(new Error("unknown"));
  click("apply");
  await ready("input");
  expect(get("status")).toHaveTextContent("could not be confirmed");
  expect(get("input")).toHaveValue("");
  expect(absent("apply")).toBeNull();
  expect(actions()).toEqual(["history", "review", "apply"]);
});
