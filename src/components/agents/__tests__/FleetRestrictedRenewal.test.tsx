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


async function prepare(mode = "restricted") {
  await entry(mode);
  click("limited-open");
  edit("limited-amount", "3.000000001");
  edit("limited-end", deadline);
  click("limited-review");
  await ready("limited-summary");
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-agree")).toBeDisabled();
  expect(el("limited-apply")).toBeDisabled();
}

async function approve(mode = "restricted") {
  await prepare(mode);
  click("limited-member-1");
  click("limited-member-2");
  click("limited-agree");
  el("limited-apply").focus();
  click("limited-apply");
  await screen.findByTestId("confirm-dialog-confirm");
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

it("keeps initial amount and clock checks separate from any open or manual review", async () => {
  await entry();
  click("limited-open");
  expect(el("limited-amount")).toHaveFocus();
  edit("limited-end", deadline);
  for (const invalid of ["0.0000000001", "1e3", "0", "-10", "1000000000"]) {
    edit("limited-amount", invalid);
    expect(el("limited-review")).toBeDisabled();
  }
  edit("limited-amount", "0.000000001");
  for (const text of ["2019-01-01T00:00", "2100-01-01T00:00", ""]) {
    edit("limited-end", text);
    expect(el("limited-review")).toBeDisabled();
  }
  edit("limited-end", deadline);
  expect(el("limited-review")).toBeEnabled();
  fireEvent.keyDown(el("limited-end"), { key: "Escape", isComposing: true });
  fireEvent.keyDown(el("limited-end"), { key: "Escape", repeat: true });
  expect(el("limited-end")).toBeInTheDocument();
  fireEvent.keyDown(el("limited-end"), { key: "Escape" });
  await waitFor(() => expect(el("independent-read")).toHaveFocus());
  absent("limited-editor");
  fireEvent.keyDown(el("independent-read"), { key: "Escape", repeat: true });
  expect(el("independent-read")).toHaveFocus();
  fireEvent.keyDown(el("independent-read"), { key: "Escape" });
  absent("tools-modal");
  expect(calls()).toHaveLength(0);
});

it("collects exclusion and inclusion separately and discards the total consent after any change", async () => {
  await prepare();
  expect(el("limited-summary")).toHaveTextContent("USD 3.000000001");
  expect(el("limited-member-1").parentElement).toHaveTextContent("Exclude");
  expect(el("limited-member-2").parentElement).toHaveTextContent("USD 4.000000001");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-1");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  expect(el("limited-apply")).toBeEnabled();
  click("limited-member-1");
  expect(el("limited-agree")).not.toBeChecked();
  expect(el("limited-apply")).toBeDisabled();
  click("limited-close");
  await waitFor(() => expect(el("independent-read")).toHaveFocus());
  expect(calls().map((op) => op.type)).toEqual(["begin", "advance", "cancel"]);
});

it("keeps the final review bound to both accounts and treats an unconfirmed write as unknown", async () => {
  await approve();
  const message = screen.getByTestId("confirm-dialog-message");
  for (const expected of ["3.000000001", "4.000000001", "run-billing-1", "Exclude", "Allow", "e".repeat(16), new Date(deadline).toISOString()]) {
    expect(message).toHaveTextContent(expected);
  }
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(el("limited-apply")).toHaveFocus());
  expect(writes()).toHaveLength(0);
  click("limited-apply");
  await screen.findByTestId("confirm-dialog-confirm");
  const btn = confirm();
  await act(async () => { fireEvent.click(btn); fireEvent.click(btn); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ restrictDispatch: true, confirmed: true, scopeKey: "run:run-billing-1",
    terms: { limitNano: "3000000001", resetAtMs: Date.parse(deadline) } });
  expect(writes()[0].consents.map((row: { type: string }) => row.type)).toEqual(["exclude", "include"]);
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "budget.set")).toBe(false);
  absent("limited-active");
  absent("limited-apply");
  absent("independent-read");
  expect(el("budget-read")).toHaveFocus();
});

it("only renders a complete renewed ledger, fixed limit and participant count", async () => {
  await approve();
  invoke.mockImplementationOnce(async (_, { request }) =>
    ({ generation: request.generation, result: acknowledgement(request.action.operation) }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-result")).toHaveTextContent("approved accounts only");
  expect(el("limited-active")).toHaveTextContent("1 approved");
  expect(el("budget-read")).toHaveFocus();
  expect(el("limit")).toBeDisabled();
  expect(el("turn-mode")).toBeDisabled();
  expect(el("turn-limit")).toBeDisabled();
  expect(el("budget-set")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(el("limited-active")).toHaveTextContent("本期受限出资");
  expect(writes()).toHaveLength(1);
});

it.each(["count", "funding", "receipt", "scope", "consents", "history"])("rejects a mismatched %s after confirmation", async (key) => {
  await approve();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const r = acknowledgement(request.action.operation);
    if (key === "count") r.budget.restrictedFunding.accounts = 2;
    if (key === "funding") r.budget.restrictedFunding.review = "c".repeat(64);
    if (key === "receipt") r.operationId = r.ticket as typeof r.operationId;
    if (key === "scope") r.scopeKey = "run:other";
    if (key === "consents") (r.consents as unknown[]).reverse();
    if (key === "history") r.budget.closedPeriods[1].closingSettledNano = "1";
    return { generation: request.generation, result: r };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["window", "subscription", "lock", "capability", "hidden"])("withdraws the active decision on %s", async (reason) => {
  await approve();
  const old = confirm();
  await act(async () => {
    if (reason === "window") fleet.setState({ windowLabel: "other" });
    if (reason === "lock") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
    if (reason === "subscription") fleet.setState({ subscriptionId: "another" });
    if (reason === "capability") fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.restrictedRenewal") });
    if (reason === "hidden") {
      vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
    }
  });
  fireEvent.click(old);
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(writes()).toHaveLength(0);
  expect(calls().at(-1)?.type).toBe("cancel");
});

it("retires the joint decision if renewal permission returns before the next render", async () => {
  await approveGroup();
  const old = confirm();
  const { capabilities } = fleet.getState();
  await act(async () => {
    fleet.setState({ capabilities: capabilities.filter((cap) => cap !== "billing.restrictedGroup") });
    fleet.setState({ capabilities });
    old.click();
  });
  expect(writes()).toHaveLength(0);
  absent("limited-apply");
  absent("independent-result");
  expect(calls().at(-1)?.type).toBe("cancel");
});

it("does not offer a restricted renewal for an unresolved charge", async () => {
  await entry("restricted", true);
  absent("limited-open");
});

it("will not assume every running limit is eligible or increase it automatically", async () => {
  await entry();
  click("limited-open");
  edit("limited-amount", "4.000000002");
  edit("limited-end", deadline);
  click("limited-review");
  expect(await ready("limited-error")).toHaveTextContent("could not be verified");
  expect(writes()).toHaveLength(0);
});

const paid = "restricted&paidLimit=1";

it("renews only with the verified remainder and never offers the account's earlier spend twice", async () => {
  await approve(paid);
  const summary = el("limited-member-2").parentElement;
  const message = screen.getByTestId("confirm-dialog-message");
  for (const expected of ["Original limit USD 4.000000001", "Settled USD 1", "Billed turns checked 1",
    "Only USD 3.000000001 remains available", "e".repeat(16)]) {
    expect(summary).toHaveTextContent(expected);
    expect(message).toHaveTextContent(expected);
  }
  invoke.mockImplementationOnce(async (_, { request }) =>
    ({ generation: request.generation, result: acknowledgement(request.action.operation) }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(writes()).toHaveLength(1);
  expect(writes()[0].consents[1]).toMatchObject({ type: "continue", limitNano: "4000000001",
    settledNano: "1000000000", remainingNano: "3000000001", turns: 1 });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(el("budget-set")).toBeDisabled();
});

it("rejects one nanodollar above the remaining balance before asking for any consent", async () => {
  await entry(paid);
  click("limited-open");
  edit("limited-amount", "3.000000002");
  edit("limited-end", deadline);
  click("limited-review");
  expect(await ready("limited-error")).toHaveTextContent("remaining limits");
  absent("limited-summary");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it.each(["sum", "sameTotal", "turns", "limit", "unknown", "zero"])("refuses a misreported partial-account %s", async (reason) => {
  await entry(paid);
  invoke.mockImplementation(async (cmd, args) => {
    const res = await invokeOrchestration(cmd, args) as { result?: { status?: string; consents: Record<string, unknown>[] } };
    if (res.result?.status === "review") {
      const member = res.result.consents[1];
      switch (reason) {
        case "sum": member.remainingNano = "3000000002"; break;
        case "sameTotal": member.settledNano = "999999999"; member.remainingNano = "3000000002"; break;
        case "turns": member.turns = 2; break;
        case "limit": member.limitNano = "04000000001"; break;
        case "unknown": member.duplicate = true; break;
        case "zero": member.settledNano = "0"; member.remainingNano = member.limitNano; break;
      }
    }
    return res;
  });
  click("limited-open");
  edit("limited-amount", "3");
  edit("limited-end", deadline);
  click("limited-review");
  await ready("limited-error");
  absent("limited-summary");
  expect(writes()).toHaveLength(0);
});

it("will not turn a partial limit into a fresh one after the confirmation receipt is lost", async () => {
  await approve(paid);
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    const consents = result.consents as Array<{ type: string }>;
    consents[1].type = "include";
    return { generation: request.generation, result };
  });
  await act(async () => { fireEvent.click(confirm()); });
  await ready("tools-error");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
  expect(el("budget-read")).toHaveFocus();
});

const continued = paid + "&continuation=1";
const previousReview = "6".repeat(64);

async function nextAccount() {
  await entry(continued);
  expect(el("limited-recheck")).toBeEnabled();
  click("limited-recheck");
  await waitFor(() => expect(el("independent-result")).toHaveTextContent(previousReview));
  expect(el("independent-result")).toHaveTextContent("The same account funded the last restricted period");
  expect(el("independent-result")).not.toHaveTextContent("Exclude");
  absent("direct-open-1");
  absent("independent-open");
  click("limited-open");
  edit("limited-amount", "3.000000001");
  edit("limited-end", deadline);
  click("limited-review");
  await ready("limited-summary");
  expect(el("limited-editor")).toHaveTextContent("Billed turns checked 1");
  expect(el("limited-editor")).toHaveTextContent("Only USD 3.000000001 remains");
  absent("limited-member-2");
}

async function consentNext() {
  await nextAccount();
  expect(el("limited-member-1")).toHaveFocus();
  click("limited-member-1");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent(previousReview);
  expect(dialog).toHaveTextContent("Original limit USD 4.000000001");
  expect(dialog).toHaveTextContent("Settled USD 1");
  expect(writes()).toHaveLength(0);
}

it("binds the previous approval on both reads and on the one new request", async () => {
  await consentNext();
  const checks = invoke.mock.calls.flatMap(([, args]) =>
    args?.request?.action?.operation?.type === "recheck" ? [args.request.action] : []);
  expect(checks.map((a) => a.type)).toEqual(["independentPeriods", "restrictedRenewal"]);
  expect(checks.every((a) => a.operation.previousFunding === previousReview)).toBe(true);
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation, result: { ...acknowledgement(request.action.operation), previousFunding: previousReview },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(writes()).toHaveLength(1);
  expect(writes()[0].previousFunding).toBe(previousReview);
  expect(writes()[0].consents).toHaveLength(1);
  expect(writes()[0].consents[0].type).toBe("continue");
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  absent("limited-recheck");
});

it.each(["lost", "foreign"])("does not reuse a %s predecessor after the new period has been submitted", async (mode) => {
  await consentNext();
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation, result: { ...acknowledgement(request.action.operation),
      ...(mode === "foreign" ? { previousFunding: "7".repeat(64) } : {}) },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  await ready("tools-error");
  expect(writes()).toHaveLength(1);
  absent("limited-active");
  absent("limited-apply");
  expect(el("budget-read")).toHaveFocus();
});

it("never proposes an unspent cap against an active predecessor or substitutes its identity", async () => {
  await entry(continued);
  invoke.mockImplementation(async (cmd, args) => {
    const r = await invokeOrchestration(cmd, args) as { result?: Record<string, unknown> };
    if (r.result?.status === "compared") r.result.previousFunding = "4".repeat(64);
    return r;
  });
  click("limited-recheck");
  await ready("independent-error");
  absent("limited-open");
  expect(writes()).toHaveLength(0);
});

it("releases the continuation editor and the active decision when the capability disappears", async () => {
  await consentNext();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((s) => s !== "billing.restrictedContinuation") }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  absent("limited-recheck");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("does not offer a previous-payor review without the matching original restriction", async () => {
  await entry(paid);
  absent("limited-recheck");
  expect(el("limited-open")).toBeEnabled();
});

const recurring = continued + "&earlierPaid=1";

async function checkCarry(amount = "2.000000001") {
  await entry(recurring);
  click("limited-recheck");
  expect(await ready("limited-earlier")).toHaveTextContent("Earlier charges of USD 1");
  expect(el("limited-earlier")).toHaveTextContent("Billed turns checked 2");
  click("limited-open");
  edit("limited-amount", amount);
  edit("limited-end", deadline);
}

it("deducts older and current charges and submits one decision for all paid periods", async () => {
  await checkCarry();
  click("limited-review");
  await ready("limited-summary");
  const decision = el("limited-member-1").parentElement;
  for (const sentence of ["Previously settled USD 1 (periods 1, turns 2)", "Settled this period USD 1 (turns 1)",
    "Only USD 2.000000001 remains available"]) expect(decision).toHaveTextContent(sentence);
  click("limited-member-1");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("Previously settled USD 1");
  expect(dialog).toHaveTextContent("Settled this period USD 1");
  expect(dialog).toHaveTextContent(previousReview);
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.limitNano = "2000000001";
    return { generation: request.generation, result: { ...result, previousFunding: previousReview } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0].consents[0]).toMatchObject({ type: "carry", earlierPeriods: 1, earlierTurns: 2,
    turns: 1, earlierNano: "1000000000", settledNano: "1000000000", remainingNano: "2000000001" });
});

it("cannot reuse an earlier payment even by one nanodollar", async () => {
  await checkCarry("2.000000002");
  click("limited-review");
  await ready("limited-error");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "old", "periods", "swapped", "downgrade", "turns"])("blocks a %s historical summary before consent", async (mode) => {
  await checkCarry("1");
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration(cmd, args) as {
      result?: { status: string; consents: Record<string, unknown>[]; priorUsage?: Record<string, unknown> };
    };
    if (result.result?.status === "review") {
      const data = result.result;
      const row = data.consents[0];
      if (mode === "missing") delete data.priorUsage;
      if (mode === "old") data.priorUsage!.settledNano = "0";
      if (mode === "periods") row.earlierPeriods = 2;
      if (mode === "turns") row.earlierTurns = 1;
      if (mode === "swapped") Object.assign(row, { settledNano: "1100000000", earlierNano: "900000000" });
      if (mode === "downgrade") {
        for (const key of ["earlierTurns", "earlierPeriods", "earlierNano"]) delete row[key];
        Object.assign(row, { type: "continue", remainingNano: "3000000001" });
      }
    }
    return result;
  });
  click("limited-review");
  await ready("limited-error");
  absent("limited-summary");
  expect(writes()).toHaveLength(0);
});

const joint = paid + "&continuation=group";

async function openGroup(amount = "5.000000002") {
  await entry(joint);
  expect(el("limited-recheck")).toHaveTextContent("all 2 original paying accounts");
  click("limited-recheck");
  expect(await ready("limited-original-group")).toHaveTextContent(previousReview);
  expect(el("independent-result")).toHaveTextContent("no earlier charges");
  expect(el("independent-result")).toHaveTextContent("Earlier charges of USD 1");
  absent("limited-earlier");
  absent("independent-open");
  click("limited-open");
  edit("limited-amount", amount);
  edit("limited-end", deadline);
}

async function approveGroup() {
  await openGroup();
  click("limited-review");
  await ready("limited-summary");
  expect(el("limited-member-1").parentElement).toHaveTextContent("Only USD 3.000000001 remains");
  expect(el("limited-member-2").parentElement).toHaveTextContent("Only USD 2.000000001 remains");
  expect(el("limited-member-2").parentElement).toHaveTextContent("Previously settled USD 1");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  expect(el("limited-apply")).toBeDisabled();
  click("limited-member-1");
  expect(el("limited-agree")).toBeEnabled();
  expect(el("limited-agree")).not.toBeChecked();
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  expect(el("limited-apply")).toBeEnabled();
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const fact of [previousReview, "All 2 original accounts", "5.000000002", "3.000000001", "2.000000001",
    "1".repeat(16), "e".repeat(16), "Previously settled USD 1"]) expect(dialog).toHaveTextContent(fact);
}

it("binds the prior group and each paid remainder on both reads and the one final confirmation", async () => {
  await approveGroup();
  const reads = invoke.mock.calls.flatMap(([, args]) =>
    args?.request?.action?.operation?.type === "recheckGroup" ? [args.request.action] : []);
  expect(reads.map((a) => a.type)).toEqual(["independentPeriods", "restrictedRenewal"]);
  for (const item of reads) expect(item.operation).toMatchObject({ previousAccounts: 2, previousFunding: previousReview });
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.limitNano = "5000000002";
    result.budget.restrictedFunding.accounts = 2;
    return { generation: request.generation, result: { ...result, previousFunding: previousReview, previousAccounts: 2 } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("2 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ previousFunding: previousReview, previousAccounts: 2, consents: [
    { type: "continue", remainingNano: "3000000001" },
    { type: "carry", earlierPeriods: 1, earlierTurns: 2, remainingNano: "2000000001" },
  ] });
});

it("cannot exceed the two remaining limits by one nanodollar", async () => {
  await openGroup("5.000000003");
  click("limited-review");
  await ready("limited-error");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("withdraws every group approval after loss of the separate capability", async () => {
  await approveGroup();
  const old = confirm();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((cap) => cap !== "billing.restrictedGroup") }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(old);
  absent("limited-original-group");
  absent("limited-recheck");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it.each(["history", "missing", "swapped", "single", "alias", "turns"])("rejects a %s mismatch between the two group reads", async (mode) => {
  await openGroup("1");
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration(cmd, args) as { result?: { status: string;
      payerHistory?: { accountAlias: string; earlier: { turns: number } | null }[];
      consents: Record<string, unknown>[] } };
    if (result.result?.status === "review") {
      const data = result.result;
      if (mode === "history") data.payerHistory!.reverse();
      if (mode === "missing") delete data.payerHistory;
      if (mode === "swapped") data.consents.reverse();
      if (mode === "single") data.payerHistory!.pop();
      if (mode === "alias") data.payerHistory![0].accountAlias = "e".repeat(16);
      if (mode === "turns") data.payerHistory![1].earlier!.turns = 1024;
    }
    return result;
  });
  click("limited-review");
  await ready("limited-error");
  absent("limited-summary");
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "wrong", "reduced"])("blocks a %s group receipt even with the right review", async (kind) => {
  await approveGroup();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.limitNano = "5000000002";
    result.budget.restrictedFunding.accounts = kind === "reduced" ? 1 : 2;
    return { generation: request.generation, result: { ...result, previousFunding: previousReview,
      ...(kind === "missing" ? {} : { previousAccounts: kind === "wrong" ? 3 : 2 }) } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["begin", "advance"])("releases a stale %s ticket exactly once across relock and delayed delivery", async (hold) => {
  await entry();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  let received = "";
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    const action = args?.request?.action;
    if (action?.type === "restrictedRenewal" && action.operation.type === hold) {
      received = (reply as { result: { ticket: string } }).result.ticket;
      await gate;
    }
    return reply;
  });
  click("limited-open");
  edit("limited-amount", "3.000000001");
  edit("limited-end", deadline);
  click("limited-review");
  await waitFor(() => expect(received).toBeTruthy());
  act(() => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  });
  await act(async () => release());
  expect(calls().filter((op) => op.type === "cancel")).toEqual([{ type: "cancel", ticket: received }]);
  absent("limited-summary");
  expect(writes()).toHaveLength(0);
});
