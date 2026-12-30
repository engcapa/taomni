import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const language = getLocale();
const el = (suffix: string) => screen.getByTestId("fleet-" + suffix);
const ready = (suffix: string) => screen.findByTestId("fleet-" + suffix);
const absent = (suffix: string) => expect(screen.queryByTestId("fleet-" + suffix)).toBeNull();
const click = (suffix: string) => fireEvent.click(el(suffix));
const edit = (suffix: string, value: string) => fireEvent.change(el(suffix), { target: { value } });
const calls = () => invoke.mock.calls.flatMap(([, args]) =>
  args?.request?.action?.type === "restrictedRenewal" ? [args.request.action.operation] : []);
const writes = () => calls().filter((op) => op.type === "confirm");
const confirm = () => screen.getByTestId("confirm-dialog-confirm");
const deadline = "2098-01-01T12:00";
beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(language);
  vault.setState(vault.getInitialState(), true);
  vi.useRealTimers();
  vi.restoreAllMocks();
});

async function entry(mode = "restricted", held = false) {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=sources-mismatch&periodWindows=1"
    + "&localPeriod=1&accountPeriod=1&independentPeriods=" + mode + (held ? "&pendingTurns=1" : ""));
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await ready("run-tools"));
  click("budget-read");
  fireEvent.click(await ready("independent-read"));
  await ready("independent-result");
  absent("direct-open-1");
  expect(calls()).toHaveLength(0);
}

// Both historical periods and exact amounts must survive a positive receipt.
function acknowledgement(operation: Record<string, unknown>) {
  const previous = Date.UTC(2020, 0, 1);
  const next = Date.parse(deadline);
  const amount = (settledNano: string) => ({ settledNano, reservedNano: "0", increaseNano: "0", creditNano: "0", unknownNano: "0" });
  const closing = { previousWarned80: true, previousLimitNano: "2000000000", closingSettledNano: "1000000000" };
  const { ticket, scopeKey, terms, review, consents, renewalReview } = operation;
  return { status: "applied", ticket, scopeKey, terms, review, consents: structuredClone(consents),
    operationId: crypto.randomUUID(), renewalReview, budget: {
      scopeKey, renewalReview: "5".repeat(64), resetAtMs: next, limitNano: "3000000001",
      settledNano: "0", reservedNano: "0", unknownNano: "0", warned80: false,
      actorRecoveryRequired: false, previousPeriodUnresolved: false, blocked: false,
      historicalSettledNano: "2500000000", lateSettledCarryNano: "0",
      restrictedFunding: { review, accounts: 1, resetAtMs: next },
      periodAdjustments: { [Date.UTC(2019, 0, 1)]: amount("1500000000"), [previous]: amount("1000000000") },
      closedPeriods: [
        { ...closing, previousResetAtMs: Date.UTC(2019, 0, 1), nextResetAtMs: previous, closingLateCarryNano: "0" },
        { ...closing, previousResetAtMs: previous, nextResetAtMs: next, closingLateCarryNano: "500000000" },
      ],
    } };
}

const mode = "restricted&paidLimit=1&continuation=group&unusedLimit=1";

async function review(amount = "3.000000001") {
  await entry(mode);
  click("unused-check");
  expect(await ready("unused-evidence")).toHaveTextContent("Checked 2 original accounts");
  expect(el("unused-evidence")).toHaveTextContent("Only 1 paid in this period");
  expect(el("unused-evidence")).toHaveTextContent("No reservation or payment has used this limit");
  expect(el("unused-evidence")).toHaveTextContent("1".repeat(16));
  expect(el("unused-evidence")).toHaveTextContent("6".repeat(64));
  absent("limited-original-group");
  absent("limited-subset");
  absent("independent-open");
  expect(el("limited-open")).toHaveTextContent("paying accounts only");
  click("limited-open");
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  absent("limited-selection");
}

async function choose() {
  await review();
  click("limited-review");
  await ready("limited-summary");
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-1").parentElement).toHaveTextContent("Only USD 3.000000001 remains");
  expect(el("limited-member-2").parentElement).toHaveTextContent("personal USD 4.000000001 limit");
  expect(el("limited-member-2").parentElement).toHaveTextContent("None is available to the next run period");
  click("limited-member-1");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-2");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const part of ["6".repeat(64), "1".repeat(16), "e".repeat(16), "4.000000001", "3.000000001", "No reservation or payment"]) {
    expect(dialog).toHaveTextContent(part);
  }
}

it("retires only the local funding permission while preserving the original ceiling and both consents", async () => {
  await choose();
  expect(calls()[0]).toMatchObject({ type: "recheckUnused", previousAccounts: 2, previousFunding: "6".repeat(64) });
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation,
    result: { ...acknowledgement(request.action.operation), previousAccounts: 2, previousFunding: "6".repeat(64), retireUnused: true },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ retireUnused: true, previousAccounts: 2, consents: [
    { type: "continue", remainingNano: "3000000001" },
    { type: "unused", original: { sourceReview: "7".repeat(64), limitNano: "4000000001", accountAlias: "1".repeat(16) } },
  ] });
});

it("excludes the whole unused balance from the new total and restores the correct opener", async () => {
  await review("3.000000002");
  click("limited-review");
  await ready("limited-error");
  click("limited-close");
  await waitFor(() => expect(el("unused-check")).toHaveFocus());
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "paid alias", "source", "expired", "wrong decision", "unreviewed", "limit"])(
  "withdraws the review on a %s change in the original unused account", async (reason) => {
    await review("1");
    invoke.mockImplementation(async (cmd, args) => {
      const result = await invokeOrchestration(cmd, args) as { result?: { status: string;
        unusedAccounts?: Record<string, unknown>[]; consents: { original?: Record<string, unknown>; type: string }[] } };
      const r = result.result;
      if (r?.status === "review") {
        if (reason === "missing") delete r.unusedAccounts;
        if (reason === "paid alias") r.unusedAccounts![0].accountAlias = "e".repeat(16);
        if (reason === "source") r.unusedAccounts![0].sourceReview = "f".repeat(64);
        if (reason === "expired") r.unusedAccounts![0].resetAtMs = 1;
        if (reason === "wrong decision") r.consents[1].type = "exclude";
        if (reason === "unreviewed") r.consents.pop();
        if (reason === "limit") r.consents[1].original = { ...r.consents[1].original, limitNano: "3000000001" };
      }
      return result;
    });
    click("limited-review");
    await ready("limited-error");
    absent("limited-apply");
    expect(writes()).toHaveLength(0);
  },
);

it.each(["permission", "vault"])("rejects a stale decision after losing %s", async (reason) => {
  await choose();
  const old = confirm();
  act(() => {
    if (reason === "permission") fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "billing.restrictedUnused") });
    else vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 9 });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(old);
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "retained", "false"])("requires the exit and reduced group on the final %s receipt", async (reason) => {
  await choose();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const r = acknowledgement(request.action.operation);
    if (reason === "retained") r.budget.restrictedFunding.accounts = 2;
    return { generation: request.generation, result: {
      ...r, previousAccounts: 2, previousFunding: "6".repeat(64), ...(reason === "missing" ? {} : { retireUnused: reason !== "false" }),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

async function earlierOnly(amount = "3.000000001") {
  await entry(mode.replace("unusedLimit=1", "unusedLimit=inactive"));
  click("inactive-check");
  expect(await ready("inactive-exclusion")).toHaveTextContent("Earlier payments still count");
  expect(el("unused-evidence")).toHaveTextContent("Earlier charges total USD 1.5 · Billing periods 1 · Turns 2");
  expect(el("unused-evidence")).toHaveTextContent("remaining USD 2.500000001");
  expect(el("unused-evidence")).not.toHaveTextContent("No reservation or payment has used");
  absent("limited-subset");
  click("limited-open");
  edit("limited-amount", amount);
  edit("limited-end", deadline);
}

async function selectEarlier() {
  await earlierOnly();
  click("limited-review");
  await ready("limited-summary");
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-reduced")).toHaveTextContent("keep all earlier charges");
  expect(el("limited-member-2").parentElement).toHaveTextContent("No payment this period");
  click("limited-member-1");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-2");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const part of ["Only 1 paid", "Earlier charges total USD 1.5", "remaining USD 2.500000001",
    "3.000000001", "1".repeat(16), "6".repeat(64)]) expect(dialog).toHaveTextContent(part);
}

it("keeps original historical charges and requests only the remaining payer's capacity", async () => {
  await selectEarlier();
  expect(calls()[0]).toMatchObject({ type: "recheckInactive", previousAccounts: 2, previousFunding: "6".repeat(64) });
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation,
    result: { ...acknowledgement(request.action.operation), previousAccounts: 2, previousFunding: "6".repeat(64), retireInactive: true },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ retireInactive: true, previousAccounts: 2, consents: [
    { type: "continue", remainingNano: "3000000001" },
    { type: "inactive", original: { earlier: { settledNano: "1500000000", remainingNano: "2500000001", periods: 1, turns: 2 } } },
  ] });
  expect(writes()[0]).not.toHaveProperty("retireUnused");
});

it("refuses even a single excess nanodollar and returns to the exact historical action", async () => {
  await earlierOnly("3.000000002");
  act(() => setLocale("zh-CN"));
  expect(el("unused-evidence")).toHaveTextContent("已支付 1.5 美元");
  expect(el("unused-evidence")).toHaveTextContent("剩余 2.500000001 美元");
  click("limited-review");
  await ready("limited-error");
  click("limited-close");
  await waitFor(() => expect(el("inactive-check")).toHaveFocus());
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "amount", "turns", "period", "null", "unknown", "unused"])(
  "refuses a changed historical receipt with %s", async (reason) => {
    await earlierOnly("1");
    invoke.mockImplementation(async (cmd, args) => {
      const result = await invokeOrchestration(cmd, args) as { result?: { status: string;
        inactiveAccounts?: { earlier?: Record<string, unknown> | null }[]; consents: { type: string }[] } };
      const r = result.result;
      if (r?.status === "review" && r.inactiveAccounts) {
        const row = r.inactiveAccounts[0];
        if (reason === "missing") delete row.earlier;
        if (reason === "amount") row.earlier!.remainingNano = "2500000002";
        if (reason === "turns") row.earlier!.turns = 1024;
        if (reason === "period") row.earlier!.periods = 3;
        if (reason === "null") row.earlier = null;
        if (reason === "unknown") row.earlier!.reference = "unexpected";
        if (reason === "unused") r.consents[1].type = "unused";
      }
      return result;
    });
    click("limited-review");
    await ready("limited-error");
    absent("limited-apply");
    expect(writes()).toHaveLength(0);
  },
);

it.each(["permission", "vault"])("withdraws historical approval when losing %s", async (reason) => {
  await selectEarlier();
  const stale = confirm();
  act(() => {
    if (reason === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 9 });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "billing.restrictedInactive") });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(stale);
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("does not accept the old never-used flag on a historical retirement receipt", async () => {
  await selectEarlier();
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation,
    result: { ...acknowledgement(request.action.operation), previousAccounts: 2, previousFunding: "6".repeat(64), retireUnused: true },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});
