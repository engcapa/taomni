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
const locale = getLocale();
const command = "orchestration_acp_background";
const target = {
  generation: "browser-stub-gen-1", runId: "run-billing-1", taskId: "T-141",
  dispatchId: "disp-141", revision: "4", peerRef: "d".repeat(64),
};
const review = "b".repeat(64);
const el = (id: string) => screen.getByTestId(id);
const click = (id: string) => fireEvent.click(el(id));
const absent = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const refresh = () => click("fleet-output-read");
const calls = () => invoke.mock.calls.filter(([name]) => name === command);
const submit = () => calls().filter(([, args]) => args.request.action.type === "reportText");
const message = "Offline example <b>plain text</b>";
const confirm = "confirm-dialog-confirm";
const body = "fleet-output-text";
const read = "fleet-output-read";
const status = "fleet-output-status";
const accept = "fleet-output-accept";
const fail = "fleet-output-fail";
const reply = (change = {}) => ({ ...target, status: "textReady", messages: [message, "Two public entries matched."],
  expiresAtMs: Date.now() + 290_000, review, ...change });

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(mode = "acp-text") {
  window.history.replaceState({}, "", "/?fleetFixture=" + mode + "&output=1");
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId(read);
  expect(calls()).toHaveLength(0);
  absent(body);
}

it.each(["empty", "locked", "unlock required", "transition"])(
  "excludes private ACP output when the Vault is %s, then requires a new read", async (cause) => {
    const original = vault.getState();
    if (cause === "empty") vault.setState({ state: "empty" });
    if (cause === "locked") vault.setState({ state: "locked" });
    if (cause === "unlock required") vault.setState({ requiresUnlock: true });
    if (cause === "transition") vault.setState({ transitionPending: true });
    window.history.replaceState({}, "", "/?fleetFixture=acp-text&output=1");
    resetOrchestrationStub();
    render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
    fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
    absent(read);
    absent(body);
    expect(calls()).toHaveLength(0);
    act(() => vault.setState({ ...original, securityEpoch: original.securityEpoch + 1 }, true));
    expect(await screen.findByTestId(read)).toBeEnabled();
    absent(body);
    expect(calls()).toHaveLength(0);
    refresh();
    expect(await screen.findByTestId(body)).toHaveTextContent(message);
  },
);

async function view(mode?: string) {
  await open(mode);
  refresh();
  return screen.findByTestId(body);
}

it.each([["acp-text", "d"], ["acp-macos&workspace=1", "8"]])(
  "displays only explicitly requested plain text in %s without copying it into shared state", async (mode, peer) => {
    const panel = await view(mode);
    expect(calls()[0][1]).toEqual({ request: { ...target, peerRef: peer.repeat(64), action: { type: "readText" } } });
    expect(panel.tabIndex).toBe(0);
    expect(panel.querySelector("b")).toBeNull();
    expect(Array.from(panel.querySelectorAll("li"), (li) => li.textContent)).toEqual([message, "Two public entries matched."]);
    expect(JSON.stringify(fleet.getState())).not.toContain(message);
    expect(JSON.stringify(vault.getState())).not.toContain(message);
    act(() => setLocale("zh-CN"));
    expect(el(fail)).toHaveTextContent("报告失败");
    expect(el(accept)).toHaveTextContent("接受回答");
    expect(el(read)).toHaveTextContent("隐藏回答");
    refresh();
    absent(body);
    absent(accept);
    expect(calls()).toHaveLength(1);
  });

it.each([true, false])("confirms one report without sending any content or calling a second worker, accepted = %s", async (accepted) => {
  await view();
  const id = accepted ? accept : fail;
  el(id).focus();
  click(id);
  await screen.findByTestId(confirm);
  expect(el("confirm-dialog-message")).toHaveTextContent("T-141");
  expect(el("confirm-dialog-message")).not.toHaveTextContent(message);
  await act(async () => { click("confirm-dialog-cancel"); });
  await waitFor(() => expect(el(id)).toHaveFocus());
  expect(submit()).toHaveLength(0);
  expect(el(body)).toHaveTextContent(message);
  click(id);
  await screen.findByTestId(confirm);
  invoke.mockResolvedValueOnce({ ...target, status: "reportAccepted", outcome: accepted ? "succeeded" : "failed", review });
  await act(async () => { click(confirm); });
  expect(await screen.findByTestId(status)).toHaveTextContent(accepted ? "Success report received" : "Failure report received");
  expect(el(status)).toHaveTextContent("Waiting for the worker to exit");
  absent(body);
  absent(read);
  expect(submit()).toHaveLength(1);
  expect(submit()[0][1]).toEqual({ request: { ...target, action: { type: "reportText", accepted, confirmed: true, review } } });
});

it.each(["vault", "lock", "revision", "peer", "run", "scope", "capability", "window", "selected task"])(
  "withdraws a pending decision on a change to %s", async (change) => {
    await view();
    click(accept);
    await screen.findByTestId(confirm);
    act(() => {
      const s = fleet.getState();
      if (change === "vault") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
      else if (change === "lock") vault.setState({ transitionPending: true });
      else if (change === "window") fleet.setState({ windowLabel: "detached" });
      else if (change === "selected task") fleet.setState({ selectedTaskId: "T-142" });
      else if (change === "capability") fleet.setState({ capabilities: ["run.plan"] });
      else if (change === "peer") fleet.setState({ acpV2Peer: { ...s.acpV2Peer!, peerRef: "f".repeat(64) } });
      else if (change === "run") fleet.setState({ runs: s.runs.map((r) => ({ ...r, state: "frozen" })) });
      else fleet.setState({ tasks: s.tasks.map((task) => change === "scope"
        ? { ...task, requestedScope: ["worktree:read", "model.request"] } : { ...task, revision: "9" }) });
    });
    await waitFor(() => absent(confirm));
    absent(body);
    expect(submit()).toHaveLength(0);
  });

it("does not revive an answer on a late read after losing foreground ownership", async () => {
  await open();
  let resolve!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  refresh();
  expect(el(read)).toBeDisabled();
  refresh();
  expect(calls()).toHaveLength(1);
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  hidden.mockReturnValue(false);
  await act(async () => { resolve(reply()); });
  absent(body);
  expect(el(read)).toBeEnabled();
  refresh();
  await screen.findByTestId(body);
  hidden.mockReturnValue(true);
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  absent(body);
});

it.each(["changed", "timeout", "expired"])("drops the open review on a %s answer", async (kind) => {
  await open();
  vi.useFakeTimers();
  const answer = reply({ expiresAtMs: Date.now() + (kind === "expired" ? 150 : 60000) });
  invoke.mockResolvedValueOnce(answer);
  await act(async () => { refresh(); });
  expect(el(body)).toHaveTextContent(message);
  act(() => { click(fail); });
  if (kind === "timeout") invoke.mockReturnValueOnce(new Promise(() => {}));
  else invoke.mockResolvedValueOnce({ ...answer, messages: ["replacement"] });
  await act(async () => { await vi.advanceTimersByTimeAsync(kind === "expired" ? 200 : 5100); });
  absent(confirm);
  absent(body);
  expect(el(status)).toHaveTextContent(kind === "expired" ? "answer expired" : "No verified answer");
  expect(submit()).toHaveLength(0);
});

it("fails closed on a changed response and treats a browser report with no native owner as uncertain", async () => {
  await open();
  invoke.mockResolvedValueOnce(reply({ review: "wrong" }));
  refresh();
  expect(await screen.findByTestId(status)).toHaveTextContent("No verified answer");
  absent(accept);
  refresh();
  await screen.findByTestId(body);
  click(accept);
  await screen.findByTestId(confirm);
  await act(async () => { click(confirm); });
  expect(await screen.findByTestId(status)).toHaveTextContent("could not be verified");
  absent(body);
  absent(read);
  absent(fail);
  expect(submit()).toHaveLength(1);
});

it("times out a read without keeping the late reply, and never repeats an uncertain report", async () => {
  await open();
  vi.useFakeTimers();
  let resolve!: (value: unknown) => void;
  const delay = () => invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  delay();
  act(() => { refresh(); });
  await act(async () => { await vi.advanceTimersByTimeAsync(15_100); });
  expect(el(status)).toHaveTextContent("No verified answer");
  await act(async () => { resolve(reply()); });
  absent(body);
  await act(async () => { refresh(); });
  act(() => { click(accept); });
  delay();
  await act(async () => { click(confirm); });
  absent(body);
  expect(submit()).toHaveLength(1);
  await act(async () => { await vi.advanceTimersByTimeAsync(15_100); });
  expect(el(status)).toHaveTextContent("could not be verified");
  await act(async () => { resolve({ ...target, status: "reportAccepted", outcome: "succeeded", review }); });
  expect(el(status)).toHaveTextContent("could not be verified");
  absent(read);
  absent(accept);
  expect(submit()).toHaveLength(1);
});

const followText = "fleet-follow-text";
const followSend = "fleet-follow-review";
const followCheck = "fleet-follow-consent";
const nextPrompt = "Compare the two headings";
const edit = (value: string) => fireEvent.change(el(followText), { target: { value } });
const follows = () => calls().filter(([, args]) => args.request.action.type === "followText");

async function prepareFollow(mode = "acp-text&follow=1") {
  await view(mode);
  edit(nextPrompt);
  click(followCheck);
  el(followSend).focus();
  click(followSend);
  await screen.findByTestId(confirm);
}

it("shows approval only with an eligible conversation and deliberately keeps the old report path", async () => {
  await view();
  absent(followText);
  absent("fleet-follow-turn");
  expect(el(accept)).toBeEnabled();
  expect(el(fail)).toBeEnabled();
});

it.each(["acp-text", "acp-macos"])("rechecks each edit and drops a hidden draft without an IPC write on %s", async (mode) => {
  await view(mode + "&follow=1");
  expect(el("fleet-follow-turn")).toHaveTextContent("turn 1 of up to 8");
  expect(el(followCheck)).toBeDisabled();
  edit("secret=test-data");
  expect(el("fleet-follow-invalid")).toHaveTextContent("2,048 UTF-8 bytes");
  expect(el(followSend)).toBeDisabled();
  edit(nextPrompt);
  click(followCheck);
  expect(el(followSend)).toBeEnabled();
  edit(nextPrompt + " again");
  expect(el(followCheck)).not.toBeChecked();
  expect(el(followSend)).toBeDisabled();
  click("fleet-follow-clear");
  expect(el(followText)).toHaveFocus();
  expect(el(followText)).toHaveValue("");
  edit(nextPrompt);
  click(followCheck);
  act(() => setLocale("zh-CN"));
  expect(el(followSend)).toHaveTextContent("复核追问");
  expect(el("fleet-follow-hint")).toHaveTextContent("两分钟");
  expect(JSON.stringify(fleet.getState())).not.toContain(nextPrompt);
  click(read);
  absent(followText);
  refresh();
  expect(await screen.findByTestId(followText)).toHaveValue("");
  expect(el(followCheck)).not.toBeChecked();
  expect(follows()).toHaveLength(0);
});

it("asks about the new public text separately and submits it once without transmitting an old reply", async () => {
  await prepareFollow();
  const dialogText = el("confirm-dialog-message");
  expect(dialogText).toHaveTextContent("turn 2");
  expect(dialogText).toHaveTextContent("T-141");
  expect(dialogText).toHaveTextContent(nextPrompt);
  expect(dialogText).not.toHaveTextContent(message);
  await act(async () => { click("confirm-dialog-cancel"); });
  await waitFor(() => expect(el(followSend)).toHaveFocus());
  expect(follows()).toHaveLength(0);
  click(followSend);
  await screen.findByTestId(confirm);
  const grant = { ...target, status: "followQueued", review, turn: 2, expiresAtMs: Date.now() + 118_000 };
  invoke.mockResolvedValueOnce(grant);
  const send = el(confirm);
  await act(async () => { fireEvent.click(send); fireEvent.click(send); });
  expect(follows()).toHaveLength(1);
  expect(follows()[0][1]).toEqual({ request: { ...target, action: {
    type: "followText", review, confirmed: true, text: nextPrompt,
  } } });
  expect(el(status)).toHaveTextContent("queued");
  absent(followText);
  absent(read);
  absent(body);
  absent(accept);
  expect(submit()).toHaveLength(0);
  expect(el("fleet-follow-refresh")).toBeEnabled();
  await act(async () => { click("fleet-follow-refresh"); });
  expect(follows()).toHaveLength(1);
});

it.each(["acp-text&follow=1&workspace=1", "acp-macos&follow=1&workspace=1", "acp-macos&follow=last"])(
  "leaves reporting available without permitting more text for %s", async (mode) => {
    await view(mode);
    absent(followText);
    if (mode.endsWith("last")) {
      expect(el("fleet-follow-turn")).toHaveTextContent("turn 8");
      expect(el("fleet-follow-limit")).toHaveTextContent("No more follow-ups");
    } else absent("fleet-follow-turn");
    expect(el(fail)).toBeEnabled();
    expect(el(accept)).toBeEnabled();
  });

it.each(["lost authority", "new task", "vault", "grant changed", "revoked poll"])(
  "disarms a pending question on %s", async (reason) => {
    await prepareFollow();
    const old = el(confirm);
    if (reason === "revoked poll") {
      // A real read poll can withdraw the answer while a modal is open.
      invoke.mockResolvedValueOnce(reply({ conversation: { turn: 1, canFollow: false } }));
      await waitFor(() => absent(followText), { timeout: 5500 });
    } else {
      await act(async () => {
        if (reason === "vault") vault.setState({ transitionPending: true });
        else if (reason === "new task") fleet.setState({ selectedTaskId: "T-142" });
        else if (reason === "lost authority") fleet.setState({ capabilities: ["acp.textOutput"] });
        else fleet.setState({ generation: "changed" });
      });
    }
    expect(screen.queryByTestId(confirm)).toBeNull();
    fireEvent.click(old);
    expect(follows()).toHaveLength(0);
    expect(screen.queryByDisplayValue(nextPrompt)).toBeNull();
  }, 10_000);

it.each(["later", "unconfirmed", "rejected"])("marks delivery unknown for a %s response and cannot retry", async (mode) => {
  await prepareFollow();
  vi.useFakeTimers();
  let resolve!: (r: unknown) => void;
  if (mode !== "rejected") invoke.mockReturnValueOnce(new Promise((done) => { resolve = done; }));
  await act(async () => { click(confirm); });
  if (mode !== "rejected") {
    absent(followText);
    absent(body);
    if (mode === "later") await act(async () => { await vi.advanceTimersByTimeAsync(15_010); });
    await act(async () => { resolve({ ...target, turn: mode === "later" ? 2 : 3,
      review, status: "followQueued", expiresAtMs: Date.now() + 60_000 }); });
  }
  expect(el(status)).toHaveTextContent("uncertain");
  expect(follows()).toHaveLength(1);
  absent(followSend);
  absent(accept);
  absent(read);
});

const reuse = "fleet-follow-reuse";
const originalNotice = "fleet-follow-original";
const attached = "acp-text&original=1&follow=1";
const grouped = "acp-macos&workspace=1&original=1&follow=1";
const contextCalls = () => calls().filter(([, args]) => args.request.action.type === "followContext");
const evidence = { kind: "document", files: 1, release: "c".repeat(64) };

async function reviewOriginal(mode = attached) {
  await view(mode);
  edit(nextPrompt);
  click(reuse);
  click(followCheck);
  el(followSend).focus();
  click(followSend);
  await screen.findByTestId(confirm);
}

it.each([attached, grouped, "acp-text&workspace=1&original=1&follow=1", "acp-macos&original=1&follow=1"])(
  "checks approval of the original content separately from public text in %s", async (mode) => {
    const snapshot = mode.includes("workspace");
    await view(mode);
    const hint = snapshot ? "snapshot of 3 public files" : "one public document";
    expect(el(originalNotice)).toHaveTextContent(hint);
    expect(el(reuse)).toBeDisabled();
    edit(nextPrompt);
    click(followCheck);
    expect(el(followSend)).toBeDisabled();
    click(reuse);
    expect(el(followSend)).toBeEnabled();
    edit(nextPrompt + " again");
    expect(el(reuse)).not.toBeChecked();
    expect(el(followCheck)).not.toBeChecked();
    click(reuse);
    expect(el(followSend)).toBeDisabled();
    click(followCheck);
    el(followSend).focus();
    click(followSend);
    expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent(hint);
    expect(el("confirm-dialog-message")).toHaveTextContent(nextPrompt + " again");
    expect(el("confirm-dialog-message")).not.toHaveTextContent(message);
    await act(async () => { click("confirm-dialog-cancel"); });
    await waitFor(() => expect(el(followSend)).toHaveFocus());
    expect(contextCalls()).toHaveLength(0);
    click(followSend);
    await screen.findByTestId(confirm);
    await act(async () => { click(confirm); });
    expect(contextCalls().map(([, args]) => args.request.action)).toEqual([{
      type: "followContext", text: nextPrompt + " again", review, confirmed: true, useOriginal: true,
      original: snapshot ? { ...evidence, kind: "snapshot", files: 3 } : evidence,
    }]);
    expect(submit()).toHaveLength(0);
    expect(follows()).toHaveLength(0);
    expect(el(status)).toHaveTextContent("uncertain");
    expect(invoke.mock.calls.every(([name]) => name !== "orchestration_acp_document")).toBe(true);
    expect(JSON.stringify(fleet.getState())).not.toContain(evidence.release);
    absent(originalNotice);
    absent(followText);
  });

it.each(["queued", "missing", "replaced"])("checks the %s receipt for the same original context", async (fault) => {
  await reviewOriginal();
  invoke.mockResolvedValueOnce({ ...target, review, status: "followQueued", turn: 2, expiresAtMs: Date.now() + 60000,
    ...(fault === "missing" ? {} : { original: fault === "queued" ? evidence : { ...evidence, release: "a".repeat(64) } }) });
  await act(async () => { click(confirm); });
  expect(el(status)).toHaveTextContent(fault === "queued" ? "Follow-up queued" : "uncertain");
  absent(originalNotice);
  expect(contextCalls()).toHaveLength(1);
});

it.each(["acp.contextFollowup", "acp.document", "acp.workspaceSnapshot"])("withdraws the original snapshot decision without %s", async (capability) => {
  await reviewOriginal(grouped);
  const previous = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: previous.filter((key) => key !== capability) }));
  absent(confirm);
  absent(followText);
  absent(originalNotice);
  expect(contextCalls()).toHaveLength(0);
});

it("withdraws a disclosure if a poll substitutes a different release with the same answer", async () => {
  await open(attached);
  vi.useFakeTimers();
  const first = reply({ conversation: { turn: 1, canFollow: true, original: evidence } });
  invoke.mockResolvedValueOnce(first);
  await act(async () => { refresh(); });
  edit(nextPrompt);
  click(followCheck);
  click(reuse);
  click(followSend);
  expect(el(confirm)).toBeEnabled();
  invoke.mockResolvedValueOnce({ ...first, conversation: { turn: 1, canFollow: true,
    original: { ...evidence, release: "1".repeat(64) } } });
  await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
  absent(confirm);
  absent(originalNotice);
  absent(followText);
  expect(contextCalls()).toHaveLength(0);
});

it("keeps the final answer and its original disclosure readable without a ninth turn", async () => {
  await view(grouped.replace("follow=1", "follow=last"));
  expect(el(originalNotice)).toHaveTextContent("3 public files");
  expect(el(accept)).toBeEnabled();
  expect(el(fail)).toBeEnabled();
  absent(reuse);
  absent(followText);
  act(() => setLocale("zh-CN"));
  expect(el(originalNotice)).toHaveTextContent("3 份公开文件");
});
