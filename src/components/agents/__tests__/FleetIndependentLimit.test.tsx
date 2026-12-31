import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { localReset } from "../FleetIndependentLimit";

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
  args?.request?.action?.type === "independentLimit" ? [args.request.action.operation] : []);
const writes = () => calls().filter((op) => op.type === "confirm");
const confirm = () => screen.getByTestId("confirm-dialog-confirm");
const deadline = "2098-01-01T12:00";
const owner = {
  accountAlias: "e".repeat(16), issuerAlias: "b".repeat(16), provider: "codex",
  planId: "studio", revision: "2", endMs: Date.UTC(2099, 0, 1),
};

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

async function entry(mode = "personal", held = false) {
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

async function prepare(mode = "personal") {
  await entry(mode);
  click("direct-open-2");
  if (mode === "personal") {
    edit("direct-amount", "2.5");
    edit("direct-date", deadline);
  }
  click("direct-check");
  await ready("direct-terms");
  expect(el("direct-apply")).toBeDisabled();
  expect(el("direct-consent")).toHaveFocus();
  expect(writes()).toHaveLength(0);
}

async function approve(mode = "personal") {
  await prepare(mode);
  click("direct-consent");
  el("direct-apply").focus();
  click("direct-apply");
  await screen.findByTestId("confirm-dialog-confirm");
}

it("keeps a fresh amount and deadline apart from the expired run form and cancels before any scan", async () => {
  await entry();
  click("direct-open-2");
  expect(el("direct-amount")).toHaveFocus();
  expect(el("direct-amount")).toHaveValue("");
  expect(el("direct-date")).toHaveValue("");
  expect(el("direct-account")).toHaveTextContent(owner.accountAlias);
  expect(el("direct-source")).toHaveTextContent("studio");
  expect(el("direct-restriction")).toHaveTextContent("run remains expired");
  expect(el("direct-check")).toBeDisabled();
  edit("direct-amount", "0.0000000001");
  edit("direct-date", deadline);
  expect(el("direct-invalid")).toHaveTextContent("nine decimal places");
  expect(el("direct-check")).toBeDisabled();
  edit("direct-amount", "5");
  edit("direct-date", "2100-01-01T00:00");
  expect(el("direct-check")).toBeDisabled();
  edit("direct-date", deadline);
  expect(el("direct-check")).toBeEnabled();
  fireEvent.keyDown(el("direct-date"), { key: "Escape", isComposing: true });
  expect(el("direct-date")).toBeInTheDocument();
  fireEvent.keyDown(el("direct-date"), { key: "Escape" });
  await waitFor(() => expect(el("independent-read")).toHaveFocus());
  absent("direct-editor");
  expect(calls()).toHaveLength(0);
});

it("binds the second decision to the exact visible account, date and amount and never reuses budget.set", async () => {
  await approve();
  const message = screen.getByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("USD 2.5");
  expect(message).toHaveTextContent(owner.accountAlias);
  expect(message).toHaveTextContent(owner.issuerAlias);
  expect(message).toHaveTextContent("run-billing-1");
  expect(message).toHaveTextContent(new Date(deadline).toISOString());
  expect(message).not.toHaveTextContent("acct:demo");
  const preview = calls();
  expect(preview).toHaveLength(2);
  expect(preview[0].participant).toEqual(owner);
  expect(preview[0].change).toEqual({ type: "set", limitNano: "2500000000", resetAtMs: Date.parse(deadline) });
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  await waitFor(() => expect(el("direct-apply")).toHaveFocus());
  expect(writes()).toHaveLength(0);
  click("direct-apply");
  await screen.findByTestId("confirm-dialog-confirm");
  const btn = confirm();
  await act(async () => { fireEvent.click(btn); fireEvent.click(btn); });
  expect(await ready("direct-error")).toHaveTextContent("could not be verified");
  expect(writes()).toEqual([{ type: "confirm", participant: owner, ticket: preview[1].ticket,
    review: "9".repeat(64), confirmed: true, preserveRun: true, action: "set",
    limitNano: "2500000000", resetAtMs: Date.parse(deadline) }]);
  absent("direct-apply");
  absent("direct-done");
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "budget.set")).toBe(false);
});

it("shows the original unused cap before a withdrawal and renders only a matching receipt", async () => {
  await approve("withdraw");
  absent("direct-amount");
  absent("direct-date");
  expect(calls()[0].change).toEqual({ type: "withdraw" });
  expect(el("direct-terms")).toHaveTextContent("Remove the unused local limit");
  const operationId = crypto.randomUUID();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const decision = request.action.operation;
    return { generation: request.generation, result: {
      status: "applied", ticket: decision.ticket, participant: owner, review: decision.review,
      action: "withdraw", limitNano: "2500000000", resetAtMs: Date.UTC(2098, 0, 1),
      scopeKey: "run:run-billing-1", renewalReview: calls()[0].renewalReview,
      validUntilMs: owner.endMs, operationId, target: { runId: "run-billing-1" },
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("direct-done")).toHaveTextContent(operationId);
  expect(el("direct-done")).toHaveTextContent("run is still expired");
  expect(writes()).toHaveLength(1);
  act(() => setLocale("zh-CN"));
  expect(el("direct-done")).toHaveTextContent("未用限额已撤销");
  click("direct-return");
  expect(el("independent-read")).toHaveFocus();
});

it.each(["window", "vault", "subscription", "scope", "hidden"])("withdraws the confirmation on changed %s", async (change) => {
  await approve();
  const old = confirm();
  await act(async () => {
    const state = fleet.getState();
    if (change === "vault") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
    else if (change === "window") fleet.setState({ windowLabel: "mobile" });
    else if (change === "subscription") fleet.setState({ subscriptionId: "new" });
    else if (change === "scope") fleet.setState({ capabilities: state.capabilities.filter((k) => k !== "billing.independentLimit") });
    else {
      vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
    }
  });
  fireEvent.click(old);
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(writes()).toHaveLength(0);
  expect(calls().map((op) => op.type)).toEqual(["begin", "advance", "cancel"]);
});

it("never exposes an account action for unsettled holds", async () => {
  await entry("personal", true);
  absent("direct-open-2");
});

it("shows an unknown outcome on timeout and ignores late success", async () => {
  await approve();
  vi.useFakeTimers();
  let complete!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { complete = done; }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(el("direct-return")).toBeDisabled();
  await act(async () => { await vi.advanceTimersByTimeAsync(60_001); });
  expect(el("direct-error")).toHaveTextContent("could not be verified");
  await act(async () => { complete({ generation: fleet.getState().generation, result: { status: "applied" } }); });
  expect(writes()).toHaveLength(1);
  absent("direct-done");
  absent("direct-apply");
});

it("rejects normalized and malformed local minutes", () => {
  expect(localReset(deadline)).toBe(Date.parse(deadline));
  for (const bad of ["2097-02-29T10:00", "2097-01-01T24:00", "2097-01-01", "bad"]) expect(localReset(bad)).toBeNaN();
});

const earlier = {
  issuedAtMs: Date.UTC(2020, 0, 3), resetAtMs: Date.UTC(2020, 0, 8), limitNano: "2500000000",
  startMs: Date.UTC(2019, 11, 9), endMs: Date.UTC(2020, 0, 9), revision: "7",
};

async function replacePreview() {
  await entry("replace");
  expect(el("direct-open-2")).toHaveTextContent("Review expired");
  click("direct-open-2");
  click("direct-switch");
  expect(el("direct-amount")).toHaveFocus();
  edit("direct-amount", "3.000000001");
  edit("direct-date", deadline);
  click("direct-check");
  expect(await ready("direct-terms")).toHaveTextContent("Previous USD 2.5");
  expect(el("direct-terms")).toHaveTextContent("Verified revision 7");
  expect(el("direct-terms")).toHaveTextContent(new Date(earlier.resetAtMs).toISOString());
  expect(el("direct-terms")).toHaveTextContent("USD 3.000000001");
  expect(el("direct-apply")).toBeDisabled();
  click("direct-consent");
  el("direct-apply").focus();
  click("direct-apply");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("Both changes must succeed together");
  expect(message).toHaveTextContent("Previous USD 2.5");
  expect(message).toHaveTextContent(new Date(deadline).toISOString());
  expect(message).toHaveTextContent("remains expired");
  expect(writes()).toHaveLength(0);
}

it("keeps removal and replacement separate and discards old inputs after switching", async () => {
  await entry("replace");
  click("direct-open-2");
  expect(el("direct-lapsed")).toHaveTextContent("No replacement");
  absent("direct-date");
  expect(el("direct-check")).toHaveFocus();
  click("direct-switch");
  expect(el("direct-check")).toBeDisabled();
  edit("direct-date", deadline);
  edit("direct-amount", "9");
  click("direct-switch");
  absent("direct-date");
  click("direct-switch");
  expect(el("direct-date")).toHaveValue("");
  expect(el("direct-amount")).toHaveValue("");
  expect(el("direct-check")).toBeDisabled();
  click("direct-switch");
  click("direct-check");
  expect(await ready("direct-terms")).toHaveTextContent("Remove the unused local limit");
  expect(el("direct-terms")).toHaveTextContent(new Date(earlier.startMs).toISOString());
  expect(calls()[0].change).toEqual({ type: "withdraw" });
  click("direct-return");
  expect(writes()).toHaveLength(0);
  expect(calls().at(-1).type).toBe("cancel");
});

it("confirms both dated limits together and accepts only a new linked receipt", async () => {
  await replacePreview();
  const operationId = crypto.randomUUID();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const decision = request.action.operation;
    return { generation: request.generation, result: {
      status: "applied", ticket: decision.ticket, participant: owner, review: decision.review,
      action: "replace", limitNano: "3000000001", resetAtMs: Date.parse(deadline), previous: earlier,
      scopeKey: "run:run-billing-1", renewalReview: calls()[0].renewalReview,
      validUntilMs: owner.endMs, operationId, target: { runId: "run-billing-1" },
    } };
  });
  fireEvent.click(confirm());
  expect(await ready("direct-done")).toHaveTextContent("Expired limit replaced");
  expect(el("direct-done")).toHaveTextContent(operationId);
  expect(el("direct-done")).toHaveTextContent("still expired");
  expect(writes()).toEqual([expect.objectContaining({
    action: "replace", confirmed: true, preserveRun: true, previous: earlier, participant: owner,
    limitNano: "3000000001", resetAtMs: Date.parse(deadline),
  })]);
  expect(calls()[0].change).toEqual({ type: "replace", limitNano: "3000000001", resetAtMs: Date.parse(deadline) });
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "budget.set")).toBe(false);
  act(() => setLocale("zh-CN"));
  expect(el("direct-done")).toHaveTextContent("原运行仍已到期");
});

it.each(["missing", "amount", "date", "revision", "issuerPeriod", "issue"])(
  "withholds the old authority after a %s discrepancy on the replacement receipt", async (fault) => {
    await replacePreview();
    const previous = { ...earlier };
    if (fault === "amount") previous.limitNano = "2500000001";
    if (fault === "date") previous.resetAtMs++;
    if (fault === "revision") previous.revision = "9";
    if (fault === "issuerPeriod") previous.endMs--;
    if (fault === "issue") previous.issuedAtMs++;
    invoke.mockImplementationOnce(async (_, { request }) => {
      const answer = request.action.operation;
      return { generation: request.generation, result: {
        status: "applied", ticket: answer.ticket, participant: owner, review: answer.review,
        action: "replace", limitNano: answer.limitNano, resetAtMs: answer.resetAtMs,
        scopeKey: "run:run-billing-1", renewalReview: calls()[0].renewalReview,
        validUntilMs: owner.endMs, operationId: crypto.randomUUID(), target: { runId: "run-billing-1" },
        ...(fault === "missing" ? {} : { previous }),
      } };
    });
    fireEvent.click(confirm());
    expect(await ready("direct-error")).toHaveTextContent("could not be verified");
    absent("direct-done");
    absent("direct-apply");
    expect(writes()).toHaveLength(1);
  },
);

it("rechecks the Vault epoch before transmitting the replacement", async () => {
  await replacePreview();
  const button = confirm();
  act(() => vault.setState({ requiresUnlock: true }));
  fireEvent.click(button);
  expect(writes()).toHaveLength(0);
  absent("direct-done");
  expect(calls().at(-1).type).toBe("cancel");
});

it.each(["begin", "advance"])("releases a stale %s ticket exactly once across relock and delayed delivery", async (hold) => {
  await entry();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  let received = "";
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    const action = args?.request?.action;
    if (action?.type === "independentLimit" && action.operation.type === hold) {
      received = (reply as { result: { ticket: string } }).result.ticket;
      await gate;
    }
    return reply;
  });
  click("direct-open-2");
  edit("direct-amount", "2.5");
  edit("direct-date", deadline);
  click("direct-check");
  await waitFor(() => expect(received).toBeTruthy());
  act(() => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  });
  await act(async () => release());
  expect(calls().filter((op) => op.type === "cancel")).toEqual([{ type: "cancel", ticket: received }]);
  absent("direct-terms");
  expect(writes()).toHaveLength(0);
});
