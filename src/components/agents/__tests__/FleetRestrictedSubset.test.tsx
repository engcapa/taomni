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

const first = "1".repeat(16);
const last = "e".repeat(16);
const original = "6".repeat(64);
const joint = "restricted&paidLimit=1&continuation=group";

async function select(amount = "3.000000001") {
  await entry(joint);
  absent("limited-subset");
  click("limited-recheck");
  expect(await ready("limited-original-group")).toHaveTextContent(original);
  click("limited-subset");
  expect(el("limited-amount")).toHaveFocus();
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  expect(el("limited-review")).toBeDisabled();
  expect(el("limited-exit-1")).not.toBeChecked();
  expect(el("limited-exit-2")).not.toBeChecked();
}

async function approve() {
  await select();
  click("limited-exit-2");
  expect(el("limited-exit-1")).toBeDisabled();
  expect(el("limited-review")).toBeEnabled();
  click("limited-review");
  expect(await ready("limited-reduced")).toHaveTextContent("1 will leave and 1 will continue");
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-1").parentElement).toHaveTextContent("Only USD 3.000000001 remains");
  expect(el("limited-member-2").parentElement).toHaveTextContent("Earlier payments total USD 1");
  expect(el("limited-member-2").parentElement).toHaveTextContent("The unused USD 2.000000001 stays with this account");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-1");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-2");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const fact of [first, last, original, "1 will leave", "3.000000001", "USD 2.000000001", "2 turns", "cannot fund the new period"]) {
    expect(dialog).toHaveTextContent(fact);
  }
}

it("requires the entire previous group on review and retains one identified payer with a matching receipt", async () => {
  await approve();
  expect(calls().map((op) => op.type)).toEqual(["recheckSubset", "advance"]);
  expect(calls()[0]).toMatchObject({ previousAccounts: 2, previousFunding: original, exitingAccounts: [last] });
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    return { generation: request.generation, result: { ...result, previousFunding: original, previousAccounts: 2, exitingAccounts: [last] } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ previousFunding: original, previousAccounts: 2, exitingAccounts: [last], consents: [
    { type: "continue", accountAlias: first, remainingNano: "3000000001" },
    { type: "leave", accountAlias: last, earlierPeriods: 1, earlierTurns: 2, remainingNano: "2000000001" },
  ] });
});

it("changes the exit before review, preserves zero earlier usage and releases the review on Escape", async () => {
  await select("2.000000001");
  click("limited-exit-2");
  click("limited-exit-2");
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-1");
  expect(el("limited-exit-2")).toBeDisabled();
  click("limited-review");
  await ready("limited-summary");
  expect(el("limited-member-1").parentElement).toHaveTextContent("Earlier payments total USD 0");
  expect(el("limited-member-2").parentElement).toHaveTextContent("Only USD 2.000000001 remains");
  fireEvent.keyDown(el("limited-member-1"), { key: "Escape", isComposing: true });
  expect(el("limited-member-1")).toHaveFocus();
  fireEvent.keyDown(el("limited-member-1"), { key: "Escape" });
  await waitFor(() => expect(el("limited-recheck")).toHaveFocus());
  expect(calls().map((op) => op.type)).toEqual(["recheckSubset", "advance", "cancel"]);
  expect(writes()).toHaveLength(0);
});

it.each(["capability", "vault", "group"])("revokes a pending final decision after %s loss", async (kind) => {
  await approve();
  const old = confirm();
  act(() => {
    if (kind === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 12 });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((key) =>
      key !== (kind === "capability" ? "billing.restrictedSubset" : "billing.restrictedGroup")) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(old);
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("refuses a total above the retained payer by one nanodollar", async () => {
  await select("2.000000002");
  click("limited-exit-1");
  click("limited-review");
  await ready("limited-error");
  absent("limited-summary");
  expect(writes()).toHaveLength(0);
});

it.each(["first page", "dropped", "wrong", "carry", "prior", "turns", "zero", "total"])(
  "rejects a %s change even before offering consent", async (mode) => {
    await select(mode === "zero" ? "2" : "3.000000001");
    click(mode === "zero" ? "limited-exit-1" : "limited-exit-2");
    invoke.mockImplementation(async (cmd, args) => {
      const response = await invokeOrchestration(cmd, args) as { result?: { status: string;
        exitingAccounts?: string[]; consents: Record<string, unknown>[] } };
      const r = response.result;
      if (r?.status === "scanning" && mode === "first page") r.exitingAccounts = [first];
      if (r?.status === "review") {
        if (mode === "dropped") delete r.exitingAccounts;
        if (mode === "wrong") r.exitingAccounts = [first];
        if (mode === "carry") r.consents[1].type = "carry";
        if (mode === "prior") r.consents[1].earlierNano = "0";
        if (mode === "turns") r.consents[1].earlierTurns = 1;
        if (mode === "zero") r.consents[0].earlierPeriods = 1;
        if (mode === "total") {
          r.consents[0].limitNano = "4000000000";
          r.consents[0].remainingNano = "3000000000";
        }
      }
      return response;
    });
    click("limited-review");
    await ready("limited-error");
    absent("limited-summary");
    expect(writes()).toHaveLength(0);
  },
);

it.each(["missing", "other", "wrong count", "stale"])("rejects a %s exit receipt without resubmitting", async (mode) => {
  await approve();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const receipt = acknowledgement(request.action.operation);
    if (mode === "wrong count") receipt.budget.restrictedFunding.accounts = 2;
    if (mode === "stale") (receipt.consents as Record<string, unknown>[])[1].type = "carry";
    return { generation: request.generation, result: { ...receipt, previousFunding: original, previousAccounts: 2,
      ...(mode === "missing" ? {} : { exitingAccounts: [mode === "other" ? first : last] }) } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it("keeps the original group path when this main window lacks separate exit support", async () => {
  await entry(joint);
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((key) => key !== "billing.restrictedSubset") }));
  click("limited-recheck");
  await ready("limited-original-group");
  absent("limited-subset");
  click("limited-open");
  absent("limited-selection");
  expect(writes()).toHaveLength(0);
});
