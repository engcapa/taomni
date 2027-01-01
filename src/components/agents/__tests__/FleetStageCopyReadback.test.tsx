import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const fixture = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1"
  + "&stageRecovery=1&retainedConflicts=1&conflictRecovery=1&stageLost=1";
const receiptOnly = "&stageInterrupted=1&copyReconciliation=1";
const url = location.href;
const locale = getLocale();
const busy = { timeout: 8000 };
const name = (key: string) => "fleet-stage-copy-" + key;
const id = (key: string) => screen.getByTestId(name(key));
const missing = (key: string) => screen.queryByTestId(name(key));
const receipt = (key: string) => screen.getByTestId("fleet-receipt-" + key);
async function click(key: string) {
  await act(async () => { fireEvent.click(id(key)); });
  if (key === "recheck") await waitFor(() => expect(missing(key)?.getAttribute("aria-busy")).not.toBe("true"), busy);
}
async function tap(key: string) {
  await act(async () => { fireEvent.click(receipt(key)); });
  if (key === "check") await waitFor(() => expect(screen.queryByTestId("fleet-receipt-check")).toBeNull(), busy);
}
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_artifact_retirement")
  .map(([, args]) => args.request.command.operation).filter((op) => op.action);
const saves = () => calls().filter((op) => op.action.type === "save");
const records = () => calls().filter((op) => op.action.decision?.type === "register");

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function lost(side = "ordinary", options = "") {
  window.history.replaceState({}, "", fixture + options);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143", {}, busy));
  await screen.findByTestId(name("open"), {}, busy);
  await click("open");
  const worktreeId = side === "ordinary" ? "wt-d-07" : "wt-d-05";
  if (side !== "ordinary") fireEvent.change(id("version"), { target: { value: side } });
  fireEvent.change(id("choice"), { target: { value: worktreeId } });
  await click("inspect");
  await click("read");
  await click("review");
  const text = id("text").textContent;
  const destination = id("proposal").textContent;
  await click("public");
  await click("private");
  await click("save");
  await waitFor(() => expect(id("alert")).toHaveTextContent("Result unknown"), busy);
  expect(missing("save")).toBeNull();
  expect(missing("text")).toBeNull();
  expect(id("location").textContent).toBe(destination);
  expect(saves()).toHaveLength(1);
  expect(id("recheck")).toBeEnabled();
  return { destination, text, worktreeId, operationId: saves()[0].action.operationId };
}

function replace(patch: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (cmd: string, args: Record<string, unknown>) => ({
    ...await invokeOrchestration<Record<string, unknown>>(cmd, args), ...patch,
  }));
}

it.each(["ordinary", "base", "ours", "theirs"])("checks only the original %s save, then asks again before reading", async (side) => {
  const original = await lost(side);
  expect(calls().map((op) => op.action.type)).toEqual(["inspect", "review", "save"]);
  await click("recheck");
  expect(id("existing")).toHaveTextContent(original.operationId);
  expect(id("cancel")).toHaveFocus();
  expect(id("read")).not.toBeChecked();
  expect(id("review")).toBeDisabled();
  expect(missing("recheck")).toBeNull();
  expect(missing("text")).toBeNull();
  expect(missing("save")).toBeNull();
  await click("read");
  await click("review");
  await screen.findByTestId(name("opened"), {}, busy);
  expect(id("text").textContent).toBe(original.text);
  expect(id("location").textContent).toBe(original.destination);
  expect(missing("save")).toBeNull();
  expect(missing("private")).toBeNull();
  expect(missing("receipt")).toBeNull();
  expect(calls().map((op) => op.action.type)).toEqual(["inspect", "review", "save", "inspect", "review"]);
  for (const op of calls()) {
    expect(op.action.worktreeId).toBe(original.worktreeId);
    expect(op.side).toBe(side === "ordinary" ? undefined : side);
  }
  expect(calls()[3].action).toEqual({ type: "inspect", worktreeId: original.worktreeId });
  expect(calls()[4].action.review).not.toBe(calls()[1].action.review);
  expect(JSON.stringify(calls())).not.toContain("Public paragraph");
  expect(JSON.stringify(calls())).not.toContain("public.txt");
});

it.each(["unrecorded", "other", "position", "format", "preservation", "scope", "side", "earlier"])(
  "keeps the save uncertain and refuses the %s result", async (which) => {
    const original = await lost("theirs", which === "other" ? "&stageOtherCopy=1" : "");
    if (which !== "other") {
      const patches: Record<string, Record<string, unknown>> = {
        unrecorded: { stored: null }, position: { position: 2 }, format: { format: 3 },
        preservation: { preservedAtMs: 1699999990001 }, scope: { worktreeId: "wt-d-09" },
        side: { side: "ours" }, earlier: { expiresAtMs: Date.now() + 10000 },
      };
      replace(patches[which]);
    }
    await click("recheck");
    await waitFor(() => expect(id("alert")).toHaveTextContent("Could not match"), busy);
    expect(id("location").textContent).toBe(original.destination);
    for (const key of ["text", "save", "private", "read", "review", "existing", "opened", "receipt"]) expect(missing(key)).toBeNull();
    expect(screen.queryByTestId("fleet-receipt-check")).toBeNull();
    expect(saves()).toHaveLength(1);
    expect(calls().filter((op) => op.action.type === "review")).toHaveLength(1);
    if (which === "unrecorded") expect(calls().at(-1)?.action.type).toBe("dismiss");
    act(() => setLocale("zh-CN"));
    expect(id("alert")).toHaveTextContent("无法核实");
  },
);

it.each(["text", "placement", "stored"])("does not display a substituted %s after read consent", async (which) => {
  const original = await lost("base");
  await click("recheck");
  await click("read");
  replace(which === "text" ? { text: original.text!.replace("Public", "Hidden") }
    : which === "placement" ? { onlyStaged: true } : { storedAtMs: Date.now() - 90000 });
  await click("review");
  await waitFor(() => expect(id("alert")).toHaveTextContent("Could not match"), busy);
  expect(id("location").textContent).toBe(original.destination);
  expect(missing("opened")).toBeNull();
  expect(missing("text")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(saves()).toHaveLength(1);
});

it("keeps a pending original reservation behind separate read and receipt decisions", async () => {
  const original = await lost("theirs", receiptOnly);
  await click("recheck");
  expect(receipt("warning")).toHaveTextContent("missing or incomplete");
  expect(missing("save")).toBeNull();
  expect(missing("recheck")).toBeNull();
  await tap("check");
  expect(receipt("origin")).toHaveTextContent("Dispatch d-05");
  expect(receipt("read")).not.toBeChecked();
  await tap("read");
  await tap("review");
  await screen.findByTestId("fleet-receipt-text", {}, busy);
  expect(receipt("text").textContent).toBe(original.text);
  expect(receipt("register")).toBeDisabled();
  await tap("public");
  expect(receipt("register")).toBeDisabled();
  await tap("only");
  await tap("register");
  await screen.findByTestId("fleet-receipt-saved", {}, busy);
  expect(records()).toHaveLength(1);
  expect(records()[0]).toMatchObject({ side: "theirs", action: { operationId: original.operationId } });
  expect(saves()).toHaveLength(1);
});

it.each(["changed", "missing", "revoked"])("rejects a %s reconciliation grant or operation", async (which) => {
  const original = await lost("ordinary", which === "missing" ? "&stageInterrupted=1" : receiptOnly);
  if (which === "changed") replace({ operationId: crypto.randomUUID() });
  if (which === "revoked") {
    const capabilities = fleet.getState().capabilities;
    act(() => {
      fleet.setState({ capabilities: capabilities.filter((cap) => cap !== "worktree.copyReconciliation") });
      fleet.setState({ capabilities });
    });
  }
  await click("recheck");
  expect(id("location").textContent).toBe(original.destination);
  expect(id("alert")).toHaveTextContent("unknown");
  expect(screen.queryByTestId("fleet-receipt-check")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(saves()).toHaveLength(1);
  expect(records()).toHaveLength(0);
});

it.each(["cancel", "vault", "capability"])("abandons a delayed check on %s without sending another write", async (cause) => {
  await lost("ours");
  let release!: () => void;
  const wait = new Promise<void>((done) => { release = done; });
  invoke.mockImplementationOnce(async (cmd: string, args: Record<string, unknown>) => {
    const response = await invokeOrchestration(cmd, args);
    await wait;
    return response;
  });
  fireEvent.click(id("recheck"));
  expect(id("recheck")).toBeDisabled();
  expect(id("cancel")).toBeEnabled();
  if (cause === "cancel") await click("cancel");
  if (cause === "vault") act(() => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  });
  if (cause === "capability") {
    const capabilities = fleet.getState().capabilities;
    act(() => {
      fleet.setState({ capabilities: capabilities.filter((cap) => cap !== "worktree.conflictRecovery") });
      fleet.setState({ capabilities });
    });
  }
  await act(async () => { release(); await wait; });
  expect(missing("modal")).toBeNull();
  expect(missing("text")).toBeNull();
  expect(missing("existing")).toBeNull();
  await waitFor(() => expect(calls().filter((op) => op.action.type === "dismiss")).toHaveLength(1), busy);
  expect(saves()).toHaveLength(1);
});

it.each(["position", "time", "text", "inspection", "approval"])("rejects a different %s in a pending write's receipt decision", async (field) => {
  const original = await lost("theirs", receiptOnly);
  await click("recheck");
  if (field === "position") replace({ position: 2 });
  if (field === "time") replace({ authorizedAtMs: Date.now() - 90000 });
  if (field === "inspection") replace({ review: calls()[1].action.review });
  await tap("check");
  if (field === "text" || field === "approval") {
    await tap("read");
    replace(field === "text" ? { text: original.text!.replace("Public", "Hidden") } : { review: saves()[0].action.review });
    await tap("review");
  }
  await screen.findByTestId("fleet-receipt-alert", {}, busy);
  expect(screen.queryByTestId("fleet-receipt-text")).toBeNull();
  expect(screen.queryByTestId("fleet-receipt-register")).toBeNull();
  expect(id("location").textContent).toBe(original.destination);
  expect(saves()).toHaveLength(1);
  expect(records()).toHaveLength(0);
});

it("returns from read-only verification without exposing a fresh write or changing the selected side", async () => {
  const original = await lost("ours");
  await click("recheck");
  await click("read");
  await click("back");
  expect(id("location").textContent).toBe(original.destination);
  expect(id("selected")).toHaveTextContent("Current side");
  expect(missing("version")).toBeNull();
  expect(missing("choice")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(id("recheck")).toBeEnabled();
  await click("recheck");
  expect(id("read")).not.toBeChecked();
  expect(id("existing")).toHaveTextContent(original.operationId);
  expect(saves()).toHaveLength(1);
  expect(calls().filter((op) => op.action.type === "dismiss")).toHaveLength(1);
});

it.each(["inspection", "approval"])("does not replay an earlier %s ticket under the correct operation number", async (ticket) => {
  const original = await lost();
  replace({ review: calls()[ticket === "inspection" ? 1 : 2].action.review });
  await click("recheck");
  expect(id("alert")).toHaveTextContent("Could not match");
  expect(id("location").textContent).toBe(original.destination);
  expect(missing("read")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(calls().map((op) => op.action.type)).toEqual(["inspect", "review", "save", "inspect"]);
});

it("clears expired read consent and allows a fresh inspection of the same operation", async () => {
  const original = await lost("base");
  await click("recheck");
  await click("read");
  const later = Date.now() + 61000;
  const now = vi.spyOn(Date, "now").mockReturnValue(later);
  try {
    await click("review");
    expect(id("alert")).toHaveTextContent("review expired");
    expect(id("location").textContent).toBe(original.destination);
    expect(missing("text")).toBeNull();
    expect(missing("save")).toBeNull();
    await click("recheck");
    expect(id("read")).not.toBeChecked();
    expect(id("existing")).toHaveTextContent(original.operationId);
    expect(saves()).toHaveLength(1);
  } finally {
    now.mockRestore();
  }
});

it("chains missing Save and receipt replies without reusing either old decision or authorizing another write", async () => {
  const original = await lost("theirs", receiptOnly + "&receiptLost=1");
  await click("recheck");
  await tap("check");
  await tap("read");
  await tap("review");
  await screen.findByTestId("fleet-receipt-text", {}, busy);
  await tap("public");
  await tap("only");
  await tap("register");
  await screen.findByTestId("fleet-receipt-recheck", {}, busy);
  const old = [
    calls()[1].action.review, saves()[0].action.review,
    calls().find((op) => op.action.decision?.type === "review").action.decision.review,
    records()[0].action.decision.review,
  ];
  expect(new Set(old).size).toBe(4);
  for (const ticket of old) {
    replace({ review: ticket });
    await tap("recheck");
    await waitFor(() => expect(receipt("recheck")).toBeEnabled(), busy);
    expect(receipt("alert")).toHaveTextContent("Could not verify");
    expect(screen.queryByTestId("fleet-receipt-readback-open")).toBeNull();
    expect(screen.queryByTestId("fleet-receipt-register")).toBeNull();
    expect(missing("save")).toBeNull();
    expect(missing("recheck")).toBeNull();
  }
  await tap("recheck");
  await screen.findByTestId("fleet-receipt-readback-read", {}, busy);
  expect(receipt("readback-read")).not.toBeChecked();
  await tap("readback-read");
  await tap("readback-open");
  await screen.findByTestId("fleet-receipt-readback-result", {}, busy);
  expect(receipt("readback-text").textContent).toBe(original.text);
  expect(id("location").textContent).toBe(original.destination);
  expect(saves()).toHaveLength(1);
  expect(records()).toHaveLength(1);
  expect(calls().every((op) => op.side === "theirs")).toBe(true);
});

async function heldReceipt(options = "") {
  const original = await lost("theirs", receiptOnly + options);
  await click("recheck");
  await tap("check");
  await tap("read");
  await tap("review");
  await screen.findByTestId("fleet-receipt-text", {}, busy);
  await tap("public");
  await tap("only");
  return original;
}

it.each(["before", "during", "failed"])("R2469 releases the approval with no unknown outcome on a %s digest interruption", async (phase) => {
  const original = await heldReceipt();
  const now = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(now);
  if (phase === "before") {
    clock.mockReturnValue(now - 120000);
    // Core also checks the lifetime of a non-busy receipt on dismissal.
    invoke.mockRejectedValueOnce(new Error("private detail"));
  }
  if (phase === "during") {
    const digest = crypto.subtle.digest.bind(crypto.subtle);
    vi.spyOn(crypto.subtle, "digest").mockImplementationOnce(async (algorithm, data) => {
      const result = await digest(algorithm, data);
      clock.mockReturnValue(now - 120000);
      return result;
    });
  }
  if (phase === "failed") vi.spyOn(crypto.subtle, "digest").mockRejectedValueOnce(new Error("private detail"));
  await tap("register");
  await screen.findByTestId("fleet-receipt-alert", {}, busy);
  expect(receipt("alert")).toHaveTextContent(phase === "failed" ? "Cannot verify" : "review expired");
  expect(receipt("alert")).not.toHaveTextContent(/unknown|private detail/i);
  if (phase === "before") {
    expect(receipt("alert")).toHaveTextContent("Verify the device time");
    act(() => setLocale("zh-CN"));
    expect(receipt("alert")).toHaveTextContent("请先核实系统时间");
    expect(receipt("alert")).not.toHaveTextContent(/未知|private detail/);
    expect(id("location")).toHaveTextContent(original.operationId);
    act(() => setLocale("en"));
  }
  expect(id("location").textContent).toBe(original.destination);
  expect(id("cancel")).toHaveFocus();
  expect(calls().at(-1)).toMatchObject({ side: "theirs", action: {
    operationId: original.operationId, decision: { type: "dismiss" },
  } });
  for (const control of ["text", "register", "recheck"]) expect(screen.queryByTestId("fleet-receipt-" + control)).toBeNull();
  expect(saves()).toHaveLength(1);
  expect(records()).toHaveLength(0);
});

it("R2469 withdraws a reopened receipt on clock rollback and keeps only a separate fresh read", async () => {
  const original = await heldReceipt("&receiptLost=1");
  await tap("register");
  await screen.findByTestId("fleet-receipt-recheck", {}, busy);
  await tap("recheck");
  await screen.findByTestId("fleet-receipt-readback-read", {}, busy);
  await tap("readback-read");
  await tap("readback-open");
  await screen.findByTestId("fleet-receipt-readback-result", {}, busy);
  const now = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(now - 120000);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  expect(receipt("alert")).toHaveTextContent("check expired");
  expect(receipt("alert")).toHaveTextContent("clock moved back");
  expect(screen.queryByTestId("fleet-receipt-readback-text")).toBeNull();
  expect(screen.queryByTestId("fleet-receipt-readback-result")).toBeNull();
  expect(id("location").textContent).toBe(original.destination);
  clock.mockReturnValue(now + 1);
  await tap("recheck");
  await screen.findByTestId("fleet-receipt-readback-read", {}, busy);
  expect(receipt("readback-read")).not.toBeChecked();
  expect(receipt("readback-open")).toBeDisabled();
  expect(saves()).toHaveLength(1);
  expect(records()).toHaveLength(1);
});
