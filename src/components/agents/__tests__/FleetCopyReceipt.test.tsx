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
const path = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1"
  + "&stageRecovery=1&retainedConflicts=1&conflictRecovery=1";
const enabled = "&copyReconciliation=1&stagePending=1";
const url = location.href;
const locale = getLocale();
const initial = (key: string) => screen.getByTestId("fleet-stage-copy-" + key);
const missing = (key: string) => screen.queryByTestId("fleet-stage-copy-" + key);
const id = (key: string) => screen.getByTestId("fleet-receipt-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-receipt-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const previous = async (key: string) => act(async () => { fireEvent.click(initial(key)); });
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_artifact_retirement")
  .map(([, args]) => args.request.command.operation);
const decisions = () => commands().filter((op) => op.action?.type === "reconcile");
const registrations = () => decisions().filter((op) => op.action.decision.type === "register");

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", url);
});

async function launch(options = enabled) {
  window.history.replaceState({}, "", path + options);
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-staging-open");
}
async function inspect(side = "ordinary") {
  initial("open").focus();
  await previous("open");
  expect(initial("cancel")).toHaveFocus();
  expect(initial("version")).toHaveValue("ordinary");
  if (side !== "ordinary") fireEvent.change(initial("version"), { target: { value: side } });
  const value = side === "ordinary" ? "wt-d-07" : "wt-d-05";
  fireEvent.change(initial("choice"), { target: { value } });
  await previous("inspect");
}
async function start(side = "ordinary") {
  await inspect(side);
  expect(initial("boundary")).toHaveTextContent("before its final receipt");
  expect(id("warning")).toHaveTextContent("missing or incomplete");
  expect(initial("location")).toHaveTextContent("/public.txt");
  expect(missing("text")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(absent("text")).toBeNull();
  expect(absent("review")).toBeNull();
  await click("check");
  expect(id("origin")).toHaveTextContent(side === "ordinary" ? "Dispatch d-07" : "Dispatch d-05");
  expect(id("times")).toHaveTextContent("Original write verified");
  expect(initial("cancel")).toHaveFocus();
  expect(id("read")).not.toBeChecked();
  expect(id("review")).toBeDisabled();
  expect(absent("text")).toBeNull();
}
async function preview(side = "ordinary") {
  await start(side);
  await click("read");
  expect(id("review")).toBeEnabled();
  await click("review");
  expect(id("text")).toHaveAccessibleName("Verified text in the existing private copy");
  expect(id("text").querySelector("a")).toBeNull();
  expect(initial("cancel")).toHaveFocus();
  expect(id("public")).not.toBeChecked();
  expect(id("only")).not.toBeChecked();
  expect(id("register")).toBeDisabled();
}

async function approve() {
  await click("only");
  expect(id("register")).toBeDisabled();
  await click("public");
  expect(id("register")).toBeEnabled();
  await click("only");
  expect(id("register")).toBeDisabled();
  await click("only");
  await click("register");
}

it("offers no receipt operation when the capability is absent or the initial write never started", async () => {
  await launch("&stagePending=1");
  await inspect("ours");
  expect(initial("alert")).toHaveTextContent("absent or incomplete");
  expect(absent("check")).toBeNull();
  expect(decisions()).toEqual([]);
  await previous("cancel");
  cleanup();
  await launch("&copyReconciliation=1");
  await inspect("ours");
  expect(initial("read")).not.toBeChecked();
  expect(absent("check")).toBeNull();
  expect(decisions()).toEqual([]);
});

it("verifies the existing private destination and requires two distinct decisions before recording only a receipt", async () => {
  await launch();
  await preview();
  const where = initial("location").textContent;
  expect(id("origin")).toHaveTextContent("Task T-147");
  expect(id("origin")).toHaveTextContent("Git index v3");
  expect(id("size")).toHaveTextContent("no working file");
  expect(id("match")).toHaveTextContent("outside Taomni backups");
  expect(id("text")).toHaveTextContent("Preserve the separate draft");
  await approve();
  await screen.findByTestId("fleet-receipt-saved");
  expect(id("saved")).toHaveTextContent("No file changed");
  expect(id("saved")).toHaveTextContent("remains quarantined");
  expect(initial("location").textContent).toBe(where);
  expect(initial("cancel")).toHaveFocus();
  expect(absent("text")).toBeNull();
  expect(absent("only")).toBeNull();
  expect(absent("register")).toBeNull();
  expect(missing("save")).toBeNull();
  const [check, read, record] = decisions();
  expect(check.type).toBe("stageRecovery");
  expect(read.action.decision).toMatchObject({ type: "review", acknowledgeExisting: true, confirmed: true });
  expect(record.action.operationId).toBe(check.action.operationId);
  expect(record.action.decision).toEqual({
    type: "register", position: 2, review: expect.any(String), confirmed: true, acknowledgeReceiptOnly: true,
    acknowledgePublic: true, displayDigest: expect.stringMatching(/^[0-9a-f]{64}$/),
  });
  expect(JSON.stringify(commands())).not.toMatch(/public\.txt|Preserve the separate|sourcePath|outputPath/);
  expect(JSON.stringify(fleet.getState())).not.toContain("Preserve the separate draft");
  await previous("cancel");
  expect(initial("open")).toHaveFocus();
  await inspect();
  expect(initial("existing")).toHaveTextContent(check.action.operationId);
  expect(absent("check")).toBeNull();
  await previous("read");
  await previous("review");
  expect(initial("opened")).toHaveTextContent("No new file was created");
  expect(initial("location").textContent).toBe(where);
  expect(initial("text")).toHaveTextContent("Preserve the separate draft");
  expect(commands().some((op) => op.action?.type === "save")).toBe(false);
});

it("keeps the side and operation distinct and preserves the original subscription and modal focus on dismissal", async () => {
  await launch();
  await preview("ours");
  expect(id("text")).toHaveTextContent("current side");
  expect(id("text")).not.toHaveTextContent("incoming side");
  const first = decisions()[0].action.operationId;
  await click("public");
  await previous("cancel");
  expect(initial("open")).toHaveFocus();
  expect(decisions().at(-1)).toMatchObject({ side: "ours", action: { operationId: first, decision: { type: "dismiss" } } });
  await preview("theirs");
  expect(id("text")).toHaveTextContent("incoming side");
  expect(id("text")).not.toHaveTextContent("current side");
  await approve();
  await screen.findByTestId("fleet-receipt-saved");
  expect(registrations()).toHaveLength(1);
  expect(registrations()[0].side).toBe("theirs");
  expect(registrations()[0].action.operationId).not.toBe(first);
  await previous("cancel");
  await start("ours");
  expect(decisions().at(-1).action.operationId).toBe(first);
  expect(missing("save")).toBeNull();
});

it("shows no receipt, registration or source for a reservation without committed proof", async () => {
  await launch(enabled + "&receiptUnproven=1");
  await inspect("base");
  await click("check");
  expect(id("alert")).toHaveTextContent("Matching names or contents cannot prove");
  expect(id("alert")).toHaveTextContent("Do not repeat the write");
  expect(initial("cancel")).toHaveFocus();
  expect(absent("text")).toBeNull();
  expect(absent("register")).toBeNull();
  expect(absent("review")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(decisions()).toHaveLength(1);
});

it("discards a replaced private destination and keeps every approval unavailable", async () => {
  await launch(enabled + "&receiptChanged=1");
  await start("ours");
  await click("read");
  await click("review");
  expect(id("alert")).toHaveTextContent("Cannot verify the original approval");
  expect(absent("text")).toBeNull();
  expect(absent("register")).toBeNull();
  expect(absent("read")).toBeNull();
  expect(registrations()).toHaveLength(0);
  act(() => setLocale("zh-CN"));
  expect(id("alert")).toHaveTextContent("请保全工作树和文件");
  expect(initial("boundary")).toHaveTextContent("工作树继续隔离");
});

it("does not equate a lost final acknowledgement with a second write or a replayable decision", async () => {
  await launch(enabled + "&receiptLost=1");
  await preview("theirs");
  const first = initial("location").textContent;
  await approve();
  expect(await screen.findByTestId("fleet-receipt-alert")).toHaveTextContent("Receipt status unknown");
  expect(absent("register")).toBeNull();
  expect(absent("text")).toBeNull();
  expect(absent("saved")).toBeNull();
  expect(initial("cancel")).toBeEnabled();
  await previous("cancel");
  await inspect("theirs");
  await previous("read");
  await previous("review");
  expect(initial("location").textContent).toBe(first);
  expect(initial("opened")).toHaveTextContent("matches this staged text");
  expect(registrations()).toHaveLength(1);
  expect(missing("save")).toBeNull();
});

it("leaves an uncommitted registration unconfirmed when the source changes after review", async () => {
  await launch(enabled + "&receiptReplaced=1");
  await preview();
  await approve();
  await screen.findByTestId("fleet-receipt-alert");
  expect(absent("saved")).toBeNull();
  await previous("cancel");
  await inspect();
  expect(id("check")).toBeEnabled();
  expect(absent("public")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(registrations()).toHaveLength(1);
});

it("retires a pending receipt and erases both approvals on expiry, subscriber replacement or Vault lock", async () => {
  await launch();
  vi.useFakeTimers();
  await preview();
  await click("only");
  await act(async () => { vi.advanceTimersByTime(60_005); });
  expect(id("alert")).toHaveTextContent("review expired");
  expect(absent("text")).toBeNull();
  expect(decisions().at(-1).action.decision.type).toBe("dismiss");
  await previous("cancel");
  await preview("base");
  const sub = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "new" }));
  expect(missing("modal")).toBeNull();
  expect(decisions().at(-1)).toMatchObject({ subscriptionId: sub, side: "base", action: { decision: { type: "dismiss" } } });
  await preview("ours");
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  expect(missing("modal")).toBeNull();
  expect(absent("text")).toBeNull();
  expect(decisions().at(-1)).toMatchObject({ subscriptionId: "new", side: "ours", action: { decision: { type: "dismiss" } } });
  expect(registrations()).toEqual([]);
});

it("never displays a returned read after capability loss and preserves the original cancellation target", async () => {
  await launch(enabled + "&receiptDelayed=1");
  await start("base");
  await click("read");
  await click("review");
  expect(id("progress")).toHaveTextContent("Checking the original evidence");
  expect(id("review")).toBeDisabled();
  expect(initial("cancel")).toBeEnabled();
  const earlier = decisions()[0].action.operationId;
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((s) => s !== "worktree.copyReconciliation") }));
  await waitFor(() => expect(decisions().at(-1)).toMatchObject({
    side: "base", action: { operationId: earlier, decision: { type: "dismiss" } },
  }));
  expect(absent("text")).toBeNull();
  expect(absent("check")).toBeNull();
  expect(initial("alert")).toHaveTextContent("absent or incomplete");
  act(() => fleet.setState({ capabilities: [...fleet.getState().capabilities, "worktree.copyReconciliation"] }));
  expect(absent("check")).toBeNull();
  expect(registrations()).toEqual([]);
});

it("withdraws only reconciliation when its grant disappears and returns in the same turn", async () => {
  await launch();
  await preview("base");
  await click("public");
  await click("only");
  const register = id("register");
  expect(register).toBeEnabled();
  const { capabilities } = fleet.getState();
  await act(async () => {
    fleet.setState({ capabilities: capabilities.filter((name) => name !== "worktree.copyReconciliation") });
    fleet.setState({ capabilities });
    register.click();
  });
  expect(registrations()).toEqual([]);
  expect(absent("text")).toBeNull();
  expect(absent("check")).toBeNull();
  expect(initial("alert")).toBeVisible();
  expect(initial("cancel")).toBeEnabled();
  expect(initial("location")).toHaveTextContent("/public.txt");
  expect(decisions().at(-1)).toMatchObject({ side: "base", action: { decision: { type: "dismiss" } } });
});

it("keeps the parent dialog open until the exact stored acknowledgement and cannot double-submit", async () => {
  await launch();
  await preview();
  await click("public");
  await click("only");
  let finish: (() => void) | undefined;
  invoke.mockImplementationOnce(async (cmd, args) => {
    const result = await invokeOrchestration(cmd, args);
    return new Promise((resolve) => { finish = () => resolve(result); });
  });
  await click("register");
  await waitFor(() => expect(finish).toBeDefined());
  expect(id("progress")).toHaveTextContent("Recording only the receipt");
  expect(absent("text")).toBeNull();
  expect(absent("register")).toBeNull();
  expect(initial("cancel")).toBeDisabled();
  fireEvent.keyDown(initial("modal"), { key: "Escape" });
  expect(initial("modal")).toBeVisible();
  await act(async () => { finish!(); });
  expect(id("saved")).toHaveTextContent("No file changed");
  expect(initial("cancel")).toBeEnabled();
  expect(registrations()).toHaveLength(1);
});

it("requires a new inspection after a missing Save reply and recognizes an already committed receipt", async () => {
  await launch("&stageLost=1&copyReconciliation=1");
  await inspect("ours");
  await previous("read");
  await previous("review");
  await previous("public");
  await previous("private");
  await previous("save");
  expect(initial("alert")).toHaveTextContent("Keep existing files untouched");
  expect(absent("check")).toBeNull();
  const location = initial("location").textContent;
  await previous("cancel");
  await inspect("ours");
  expect(initial("existing")).toHaveTextContent("already recorded");
  expect(absent("check")).toBeNull();
  await previous("read");
  await previous("review");
  expect(initial("location").textContent).toBe(location);
  expect(initial("opened")).toHaveTextContent("No new file");
  expect(commands().filter((op) => op.action?.type === "save")).toHaveLength(1);
  expect(decisions()).toEqual([]);
});

async function lostRegistration(side = "ordinary", fixture = "&receiptLost=1") {
  await launch(enabled + fixture);
  await preview(side);
  const where = initial("location").textContent;
  const text = id("text").textContent;
  await approve();
  expect(await screen.findByTestId("fleet-receipt-alert")).toHaveTextContent("Receipt status unknown");
  expect(id("recheck")).toBeEnabled();
  expect(absent("text")).toBeNull();
  expect(absent("register")).toBeNull();
  expect(absent("saved")).toBeNull();
  expect(missing("save")).toBeNull();
  expect(commands().at(-1)?.action.decision.type).toBe("register");
  return { where, text };
}

async function newRead() {
  await click("recheck");
  expect(await screen.findByTestId("fleet-receipt-readback-open")).toBeDisabled();
  expect(id("readback-read")).not.toBeChecked();
  expect(absent("readback-text")).toBeNull();
  expect(absent("readback-result")).toBeNull();
  expect(initial("cancel")).toHaveFocus();
  await click("readback-read");
  expect(id("readback-open")).toBeEnabled();
}

it.each(["ordinary", "base", "ours", "theirs"])("registration readback binds the original %s side and needs new read consent", async (side) => {
  const { where, text } = await lostRegistration(side);
  const boundary = commands().length;
  await newRead();
  expect(id("readback-scope")).toHaveTextContent(side === "ordinary" ? "Checkout wt-d-07" : "Checkout wt-d-05");
  expect(initial("location").textContent).toBe(where);
  await click("readback-open");
  expect(await screen.findByTestId("fleet-receipt-readback-result")).toHaveTextContent("Receipt verified");
  expect(id("readback-text").textContent).toBe(text);
  expect(id("readback-text")).toHaveAccessibleName("Verified text in the existing private copy");
  expect(initial("cancel")).toHaveFocus();
  expect(initial("location").textContent).toBe(where);
  expect(absent("register")).toBeNull();
  expect(absent("saved")).toBeNull();
  expect(absent("alert")).toBeNull();
  expect(missing("save")).toBeNull();
  const follow = commands().slice(boundary);
  expect(follow.map((op) => op.action.type)).toEqual(["inspect", "review"]);
  for (const op of follow) {
    expect(op.side ?? "ordinary").toBe(side);
    expect(op.subscriptionId).toBe(registrations()[0].subscriptionId);
    expect(op.action.worktreeId).toBe(registrations()[0].action.worktreeId);
  }
  expect(JSON.stringify(commands())).not.toMatch(/public\.txt|paragraph|sourcePath|outputPath/);
  expect(JSON.stringify(fleet.getState())).not.toContain("paragraph");
  act(() => setLocale("zh-CN"));
  expect(id("readback-result")).toHaveTextContent("已核对原操作的回执");
  fireEvent.keyDown(initial("modal"), { key: "Escape" });
  expect(absent("readback-text")).toBeNull();
  expect(initial("open")).toHaveFocus();
  expect(registrations()).toHaveLength(1);
});

it.each(["&receiptReplaced=1", "&receiptLost=1&stageOtherCopy=1"])(
  "registration readback never offers another receipt or Save for %s", async (fixture) => {
    const { where } = await lostRegistration("ours", fixture);
    for (let attempt = 1; attempt <= 2; attempt++) {
      await click("recheck");
      await waitFor(() => expect(id("recheck")).toBeEnabled());
      expect(id("alert")).toHaveTextContent("Could not verify");
      expect(initial("location").textContent).toBe(where);
      for (const key of ["check", "saved", "register", "readback-text", "readback-open", "readback-result"]) {
        expect(absent(key)).toBeNull();
      }
      expect(missing("save")).toBeNull();
      expect(missing("recheck")).toBeNull();
      expect(commands().filter((op) => op.action?.type === "inspect")).toHaveLength(1 + attempt);
    }
    expect(commands().some((op) => op.action?.type === "save" || op.action?.type === "review")).toBe(false);
    expect(decisions()).toHaveLength(3);
    expect(registrations()).toHaveLength(1);
  },
);

it("registration readback drops substituted bytes, resets consent and allows only another fresh comparison", async () => {
  const { text } = await lostRegistration("base");
  await newRead();
  invoke.mockImplementationOnce(async (cmd: string, args: Record<string, unknown>) => ({
    ...await invokeOrchestration<Record<string, unknown>>(cmd, args), text: text!.replace("Public", "Hidden"),
  }));
  await click("readback-open");
  await screen.findByTestId("fleet-receipt-recheck");
  expect(id("alert")).toHaveTextContent("Could not verify");
  expect(absent("readback-text")).toBeNull();
  expect(absent("readback-result")).toBeNull();
  await newRead();
  await click("readback-open");
  expect((await screen.findByTestId("fleet-receipt-readback-text")).textContent).toBe(text);
  expect(registrations()).toHaveLength(1);
  expect(commands().some((op) => op.action?.type === "save")).toBe(false);
});

it.each(["cancel", "grant", "subscription", "vault"])(
  "registration readback discards a late verification after transient %s loss", async (cause) => {
    await lostRegistration("ours");
    await newRead();
    let finish!: () => void;
    const wait = new Promise<void>((resolve) => { finish = resolve; });
    invoke.mockImplementationOnce(async (cmd: string, args: Record<string, unknown>) => {
      const reply = await invokeOrchestration(cmd, args);
      await wait;
      return reply;
    });
    await click("readback-open");
    expect(id("readback-open")).toBeDisabled();
    expect(initial("cancel")).toBeEnabled();
    expect(absent("readback-result")).toBeNull();
    const { subscriptionId, capabilities } = fleet.getState();
    if (cause === "cancel") await previous("cancel");
    if (cause === "grant") act(() => {
      fleet.setState({ capabilities: capabilities.filter((cap) => cap !== "worktree.copyReconciliation") });
      fleet.setState({ capabilities });
    });
    if (cause === "subscription") act(() => {
      fleet.setState({ subscriptionId: "next" });
      fleet.setState({ subscriptionId });
    });
    if (cause === "vault") act(() => {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    });
    await act(async () => { finish(); await wait; });
    expect(absent("readback-result")).toBeNull();
    expect(absent("readback-text")).toBeNull();
    expect(absent("register")).toBeNull();
    expect(absent("recheck")).toBeNull();
    if (cause === "grant") expect(initial("alert")).toBeVisible();
    else expect(missing("modal")).toBeNull();
    expect(commands().at(-1)).toMatchObject({ side: "ours", subscriptionId, action: { type: "dismiss" } });
    expect(registrations()).toHaveLength(1);
  },
);

it("registration readback discards expired consent, dismisses the old token and removes an expired result", async () => {
  await lostRegistration("theirs");
  await newRead();
  const { subscriptionId } = fleet.getState();
  const now = Date.now();
  const time = vi.spyOn(Date, "now").mockReturnValue(now + 60_010);
  try {
    act(() => setLocale("zh-CN"));
    expect(id("alert")).toHaveTextContent("核对已过期");
    expect(commands().at(-1)).toMatchObject({ side: "theirs", subscriptionId, action: { type: "dismiss" } });
    expect(absent("readback-read")).toBeNull();
    await newRead();
    await click("readback-open");
    await screen.findByTestId("fleet-receipt-readback-result");
    time.mockReturnValue(now + 120_020);
    act(() => setLocale("en"));
    expect(absent("readback-text")).toBeNull();
    expect(absent("readback-result")).toBeNull();
    expect(id("recheck")).toBeEnabled();
    expect(registrations()).toHaveLength(1);
    expect(commands().filter((op) => op.action?.type === "dismiss")).toHaveLength(1);
  } finally {
    time.mockRestore();
  }
});
