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
