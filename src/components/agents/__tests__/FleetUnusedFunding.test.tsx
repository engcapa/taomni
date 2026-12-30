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

it("selects the third payer separately, retains a final contributor and clears the review on cancel", async () => {
  await entry(mode.replace("unusedLimit=1", "unusedLimit=inactive") + "&mixedExits=1&thirdPayer=1");
  click("inactive-check");
  expect(await ready("unused-evidence")).toHaveTextContent("Only 3 paid in this period");
  click("limited-mixed");
  expect(el("mixed-scope")).toHaveTextContent("Choose only from the 3");
  expect(el("limited-exit-3").parentElement).toHaveTextContent("f".repeat(16));
  click("limited-exit-3");
  click("limited-exit-2");
  expect(el("limited-exit-1")).toBeDisabled();
  click("limited-exit-3");
  expect(el("limited-exit-1")).toBeEnabled();
  click("limited-close");
  await waitFor(() => expect(el("inactive-check")).toHaveFocus());
  absent("limited-exit-3");
  expect(writes()).toHaveLength(0);
});

async function selectMixed(inactive: boolean, amount = "3.000000001", index = 2) {
  await entry((inactive ? mode.replace("unusedLimit=1", "unusedLimit=inactive") : mode) + "&mixedExits=1");
  click(inactive ? "inactive-check" : "unused-check");
  expect(await ready("unused-evidence")).toHaveTextContent("7".repeat(16));
  absent("limited-subset");
  click("limited-mixed");
  expect(el("mixed-scope")).toHaveTextContent("Choose only from the 2");
  absent("limited-exit-3");
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-" + index);
  expect(el("limited-exit-" + (3 - index))).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(el("mixed-scope")).toHaveTextContent("至少保留一户");
  act(() => setLocale("en"));
  click("limited-review");
}

async function chooseMixed(inactive: boolean) {
  await selectMixed(inactive);
  expect(await ready("limited-reduced")).toHaveTextContent("Of 3 original accounts, 1 had no closing payment");
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-2").parentElement).toHaveTextContent("USD 2.000000001");
  const detail = inactive ? "Earlier charges total USD 1.5" : "No reservation or payment has used this limit";
  expect(el("limited-member-3").parentElement).toHaveTextContent(detail);
  click("limited-member-3");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-1");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const part of ["1 will leave and 1 will continue", "6".repeat(64), "1".repeat(16), "e".repeat(16),
    detail, "7".repeat(16), "3.000000001", "USD 2.000000001"]) expect(dialog).toHaveTextContent(part);
}

it.each([true, false])("confirms both kinds of exit without reassigning past payments, prior history %s", async (inactive) => {
  await chooseMixed(inactive);
  const proof = { previousFunding: "6".repeat(64), previousAccounts: 3, exitingAccounts: ["e".repeat(16)] };
  const flags = inactive ? { retireInactive: true } : { retireUnused: true };
  expect(calls()[0]).toMatchObject({ ...proof, type: "recheckMixed", retire: inactive ? "inactive" : "unused" });
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation,
    result: { ...acknowledgement(request.action.operation), ...proof, ...flags, combinedExit: true },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ ...proof, ...flags, combinedExit: true, consents: [
    { type: "continue", remainingNano: "3000000001" },
    { type: "leave", earlierNano: "1000000000", remainingNano: "2000000001" },
    { type: inactive ? "inactive" : "unused", original: { accountAlias: "7".repeat(16) } },
  ] });
  expect(writes()[0]).not.toHaveProperty(inactive ? "retireUnused" : "retireInactive");
});

it("keeps the other payer's earlier charges when the first payer leaves", async () => {
  await selectMixed(true, "2.000000002", 1);
  await ready("limited-error");
  expect(calls()[0]).toMatchObject({ exitingAccounts: ["1".repeat(16)] });
  expect(writes()).toHaveLength(0);
  absent("limited-apply");
  click("limited-close");
  await waitFor(() => expect(el("inactive-check")).toHaveFocus());
});

it.each(["missing", "false", "other member", "history", "identity"])("rejects a mixed receipt with %s", async (fault) => {
  await chooseMixed(true);
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation,
    result: { ...acknowledgement(request.action.operation), previousAccounts: fault === "identity" ? 2 : 3,
      previousFunding: "6".repeat(64), exitingAccounts: [(fault === "other member" ? "1" : "e").repeat(16)],
      ...(fault === "history" ? { retireUnused: true } : { retireInactive: true }),
      ...(fault === "missing" ? {} : { combinedExit: fault !== "false" }) },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["Mixed", "Inactive", "Subset", "vault"])("withdraws a mixed decision after losing %s", async (reason) => {
  await chooseMixed(true);
  const stale = confirm();
  act(() => {
    if (reason === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 9 });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "billing.restricted" + reason) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(stale);
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

async function expiredLimit(options = "", amount = "3.000000001") {
  await entry(mode.replace("unusedLimit=1", "unusedLimit=lapsed") + options);
  click("lapsed-check");
  expect(await ready("lapsed-exclusion")).toHaveTextContent("Expired balances cannot fund a new turn");
  expect(el("unused-evidence")).toHaveTextContent("Expired limits 1");
  absent("inactive-exclusion");
  absent("limited-subset");
  const mixed = options.includes("mixedExits");
  click(mixed ? "limited-mixed" : "limited-open");
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  if (mixed) click("limited-exit-2");
  expect(el("limited-review")).toBeEnabled();
}

async function approveExpired(options = "") {
  await expiredLimit(options);
  const mixed = options.includes("mixedExits");
  const reason = options.includes("lapsedFree") ? "No reservation or payment used it" : "The unused USD 2.500000001 expired";
  click("limited-review");
  await ready("limited-reduced");
  expect(el("limited-member-1")).toHaveFocus();
  click("limited-member-1");
  if (mixed) click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  const last = "limited-member-" + (mixed ? 3 : 2);
  expect(el(last).parentElement).toHaveTextContent(reason);
  click(last);
  click("limited-agree");
  click("limited-apply");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent(reason);
}

it.each(["", "&lapsedFree=1", "&mixedExits=1"])("retires expired personal terms only under explicit approval %s", async (options) => {
  await approveExpired(options);
  const mixed = options.includes("mixedExits");
  const group = mixed ? 3 : 2;
  const choice = mixed ? { combinedExit: true, exitingAccounts: ["e".repeat(16)] } : {};
  expect(calls()[0]).toMatchObject(mixed ? { type: "recheckMixed", retire: "lapsed" } : { type: "recheckLapsed" });
  invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation,
    result: { ...acknowledgement(request.action.operation), previousAccounts: group, previousFunding: "6".repeat(64),
      ...choice, retireLapsed: true } }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ previousAccounts: group, retireLapsed: true, ...choice });
  expect(writes()[0]).not.toHaveProperty("retireInactive");
  expect(writes()[0].consents.at(-1)).toMatchObject({
    type: "lapsed", original: { lapsed: true, resetAtMs: Date.UTC(2020, 0, 1), limitNano: "4000000001" },
  });
});

it("excludes the entire expired amount even for one excess nanodollar and restores focus", async () => {
  await expiredLimit("", "3.000000002");
  act(() => setLocale("zh-CN"));
  expect(el("unused-evidence")).toHaveTextContent("未用的 2.500000001 美元已到期");
  click("limited-review");
  await ready("limited-error");
  click("limited-close");
  await waitFor(() => expect(el("lapsed-check")).toHaveFocus());
  expect(writes()).toHaveLength(0);
});

it.each(["omitted", "renewed", "inactive"])("denies %s expiry evidence on the final receipt", async (fault) => {
  await approveExpired();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    if (fault === "renewed") (result.consents as { original: { lapsed: boolean } }[])[1].original.lapsed = false;
    return { generation: request.generation, result: { ...result, previousAccounts: 2, previousFunding: "6".repeat(64),
      ...(fault === "omitted" ? {} : fault === "inactive" ? { retireInactive: true } : { retireLapsed: true }) } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["permission", "vault"])("cancels the expired-limit decision after losing %s", async (reason) => {
  await approveExpired();
  const stale = confirm();
  act(() => {
    if (reason === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 9 });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "billing.restrictedLapsed") });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(stale);
  expect(writes()).toHaveLength(0);
});
