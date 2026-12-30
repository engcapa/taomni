import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, vi } from "vitest";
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

export { absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes };
