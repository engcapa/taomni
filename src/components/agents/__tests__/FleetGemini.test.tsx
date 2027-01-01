import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { streamFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const command = "orchestration_model_review";
const request = { generation: "browser-stub-gen-1", dispatchId: "disp-141" };
const el = (id: string) => screen.getByTestId(id);
const click = (id: string) => fireEvent.click(el(id));
const absent = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const refresh = () => click("fleet-model-read");
const calls = () => invoke.mock.calls.filter(([name]) => name === command);
const submit = () => calls().filter(([, args]) => !!args.request.report);
const answer = "Disposable Gemini answer. <b>Plain text</b>";
function fixture() {
  const result = streamFixture({ request }, request.generation, {});
  if (!result || !("operationId" in result) || typeof result.operationId !== "string"
    || !("review" in result) || typeof result.review !== "string") {
    throw new Error("Expected a Gemini dispatch review ticket");
  }
  return result;
}
const confirm = "confirm-dialog-confirm";

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(mode = "gemini-result") {
  window.history.replaceState({}, "", "/?fleetFixture=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await screen.findByTestId("fleet-model-read");
}

async function result() {
  await open();
  refresh();
  await screen.findByTestId("fleet-gemini-answer");
}

it("shows the exact Google destination, one text part and a separate charge ceiling without browser credentials", async () => {
  await open("gemini-review");
  refresh();
  await screen.findByTestId("fleet-model-body");
  expect(el("fleet-model-target")).toHaveTextContent("https://generativelanguage.googleapis.com/v1beta/models/gemini-test-model:generateContent");
  expect(el("fleet-model-target")).toHaveTextContent("USD 0.02");
  expect(JSON.parse(el("fleet-model-body").textContent!)).toEqual({
    contents: [{ role: "user", parts: [{ text: "Disposable Gemini objective" }] }],
    generationConfig: { candidateCount: 1, responseMimeType: "text/plain", maxOutputTokens: 256 },
  });
  absent("fleet-model-key");
  absent("fleet-model-allow");
  absent("fleet-gemini-answer");
  click("fleet-model-cancel");
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("No verified receipt");
  expect(calls()[1][1].request.answer).toEqual({
    review: "a".repeat(64), operationId: "10000000-0000-4000-8000-000000000000", allow: false,
  });
});

it("renders inert bilingual text only after acknowledgement and clears it on a change of owner", async () => {
  await open();
  invoke.mockResolvedValueOnce({ ...request, status: "awaitingGeminiIdle", operationId: fixture().operationId });
  refresh();
  expect(await screen.findByTestId("fleet-model-status")).toHaveTextContent("Waiting for the original session");
  absent("fleet-gemini-answer");
  refresh();
  const view = await screen.findByTestId("fleet-gemini-answer");
  expect(view.textContent).toBe(answer);
  expect(view.querySelector("b")).toBeNull();
  expect(view.tabIndex).toBe(0);
  expect(JSON.stringify(fleet.getState())).not.toContain(answer);
  expect(JSON.stringify(vault.getState())).not.toContain(answer);
  act(() => setLocale("zh-CN"));
  expect(el("fleet-gemini-fail")).toHaveTextContent("报告任务失败");
  expect(el("fleet-gemini-accept")).toHaveTextContent("接受回答");
  act(() => fleet.setState({ windowLabel: "detached" }));
  absent("fleet-gemini-answer");
  absent("fleet-model-read");
});

it.each([true, false])("delivers only the bound decision after a separate confirmation, accepted = %s", async (accepted) => {
  await result();
  const id = accepted ? "fleet-gemini-accept" : "fleet-gemini-fail";
  el(id).focus();
  click(id);
  await screen.findByTestId(confirm);
  expect(el("confirm-dialog-message")).not.toHaveTextContent(answer);
  expect(el("confirm-dialog-message")).toHaveTextContent("T-141");
  await act(async () => { click("confirm-dialog-cancel"); });
  await waitFor(() => expect(el(id)).toHaveFocus());
  expect(submit()).toHaveLength(0);
  expect(el("fleet-gemini-answer")).toHaveTextContent(answer);
  click(id);
  await screen.findByTestId(confirm);
  const target = { taskId: "T-141", operationId: fixture().operationId, review: "f".repeat(64) };
  invoke.mockResolvedValueOnce({ ...request, ...target, status: "reportAccepted", outcome: accepted ? "succeeded" : "failed" });
  click(confirm);
  await waitFor(() => expect(el("fleet-model-status")).toHaveTextContent(accepted ? "Success report" : "Failure report"));
  expect(submit()).toHaveLength(1);
  expect(submit()[0][1]).toEqual({ request: { ...request, report: { ...target, revision: "4", confirmed: true, accepted } } });
  absent("fleet-gemini-answer");
  absent(id);
  expect(JSON.stringify(calls())).not.toContain(answer);
});

it("does not infer a task report from either an API status or a response with the wrong outcome", async () => {
  await result();
  click("fleet-gemini-fail");
  await screen.findByTestId(confirm);
  invoke.mockResolvedValueOnce({ ...request, taskId: "T-141", operationId: fixture().operationId,
    status: "reportAccepted", outcome: "succeeded", review: "f".repeat(64) });
  click(confirm);
  await waitFor(() => expect(el("fleet-model-status")).toHaveTextContent("could not be verified"));
  absent("fleet-gemini-answer");
  invoke.mockResolvedValueOnce({ ...request, operationId: fixture().operationId, status: "confirmed" });
  refresh();
  await waitFor(() => expect(el("fleet-model-status")).toHaveTextContent("no longer available"));
  absent("fleet-gemini-accept");
  expect(submit()).toHaveLength(1);
});

it.each(["vault", "task", "scope", "capability"])("withdraws a pending decision on %s changes", async (reason) => {
  await result();
  click("fleet-gemini-accept");
  await screen.findByTestId(confirm);
  act(() => {
    if (reason === "vault") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
    else if (reason === "capability") fleet.setState({ capabilities: ["model.review"] });
    else fleet.setState({ tasks: fleet.getState().tasks.map((task) => reason === "scope"
      ? { ...task, requestedScope: ["worktree:read"] } : { ...task, revision: "9" }) });
  });
  await waitFor(() => absent(confirm));
  absent("fleet-gemini-answer");
  expect(submit()).toHaveLength(0);
});

it("closes review if a later read no longer confirms the same answer", async () => {
  await result();
  vi.useFakeTimers();
  // Reopen once so the next authority check belongs to this clock.
  await act(async () => { refresh(); });
  expect(el("fleet-gemini-answer")).toHaveTextContent(answer);
  act(() => { click("fleet-gemini-accept"); });
  invoke.mockResolvedValueOnce({ ...fixture(), text: "replacement" });
  await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
  absent(confirm);
  absent("fleet-gemini-answer");
  expect(el("fleet-model-status")).toHaveTextContent("No verified receipt");
  expect(submit()).toHaveLength(0);
});

it("removes expired answers and does not revive an earlier task revision", async () => {
  await open();
  vi.useFakeTimers();
  invoke.mockResolvedValueOnce({ ...fixture(), expiresAtMs: Date.now() + 200 });
  await act(async () => { refresh(); });
  expect(el("fleet-gemini-answer")).toHaveTextContent(answer);
  act(() => { click("fleet-gemini-fail"); });
  await act(async () => { await vi.advanceTimersByTimeAsync(300); });
  absent(confirm);
  absent("fleet-gemini-answer");
  expect(el("fleet-model-status")).toHaveTextContent("answer has expired");
  invoke.mockResolvedValueOnce({ ...fixture(), revision: "2" });
  await act(async () => { refresh(); });
  absent("fleet-gemini-answer");
  expect(submit()).toHaveLength(0);
});

it("offers exactly one explicit broker account and discards its receipt when capability is lost", async () => {
  await open();
  click("fleet-settings-btn");
  const select = await screen.findByTestId("fleet-login-provider");
  fireEvent.change(select, { target: { value: "google-gemini" } });
  expect(el("fleet-gemini-account")).toHaveTextContent("signed Gemini API account");
  click("fleet-login-read");
  const list = await screen.findByTestId("fleet-login-choice");
  expect(list).toHaveTextContent("bbbbbbbbbbbbbbbb");
  expect(list).toHaveTextContent("USD 0.02");
  expect(list.querySelectorAll("option")).toHaveLength(2);
  expect(el("fleet-login-select")).toBeDisabled();
  fireEvent.change(list, { target: { value: "c".repeat(64) } });
  expect(el("fleet-login-select")).toBeEnabled();
  click("fleet-login-select");
  await screen.findByTestId(confirm);
  expect(el("confirm-dialog-message")).toHaveTextContent("google-gemini");
  await act(async () => { click("confirm-dialog-cancel"); });
  expect(invoke.mock.calls.filter(([name]) => name === "orchestration_provider_accounts")).toHaveLength(1);
  click("fleet-login-select");
  await screen.findByTestId(confirm);
  act(() => fleet.setState({ capabilities: ["provider.accounts", "model.review"] }));
  await waitFor(() => absent(confirm));
  expect(invoke.mock.calls.filter(([name]) => name === "orchestration_provider_accounts")).toHaveLength(1);
  absent("fleet-gemini-account");
  absent("fleet-login-choice");
  expect(el("fleet-login-provider")).toHaveValue("claude-code");
});

it("keeps the one-request scope disabled after the original owner or capability changes", async () => {
  await open("gemini-review");
  click("agents-dispatch-open");
  const agent = await screen.findByTestId("fleet-new-run-agent");
  fireEvent.change(el("fleet-new-run-project"), { target: { value: "project" } });
  fireEvent.change(agent, { target: { value: "ACP · Gemini" } });
  fireEvent.change(el("fleet-new-run-objective"), { target: { value: "secret\u202e" } });
  click("fleet-request-model");
  expect(el("fleet-gemini-plan")).toHaveTextContent("Only the task objective");
  expect(el("fleet-new-run-submit")).toBeDisabled();
  expect(el("fleet-new-run-scope")).toBeDisabled();
  expect(el("fleet-request-document-edit")).toBeDisabled();
  fireEvent.change(el("fleet-new-run-objective"), { target: { value: "Compare two public facts" } });
  expect(el("fleet-plan-scope")).toHaveTextContent("model.request");
  expect(el("fleet-new-run-submit")).toBeEnabled();
  click("fleet-new-run-submit");
  const approval = await screen.findByTestId("fleet-approve-model");
  expect(approval).not.toBeChecked();
  expect(el("fleet-plan-approve")).toBeDisabled();
  fireEvent.click(approval);
  expect(el("fleet-plan-approve")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(el("fleet-approve-model")).not.toBeChecked();
  expect(el("fleet-plan-approve")).toBeDisabled();
  click("fleet-approve-model");
  act(() => fleet.setState({ capabilities: ["model.review", "run.plan", "run.tools"] }));
  absent("fleet-approve-model");
  expect(el("fleet-plan-approve")).toBeDisabled();
  expect(el("fleet-plan-cancel")).toBeEnabled();
});

it("confirms only the reviewed Google request and clears the field before the response arrives", async () => {
  await open("gemini-review");
  const ticket = { ...fixture(), previewOnly: false };
  invoke.mockResolvedValueOnce(ticket);
  refresh();
  const input = await screen.findByTestId("fleet-model-key");
  fireEvent.change(input, { target: { value: "disposable-example-credential" } });
  click("fleet-model-allow");
  await screen.findByTestId(confirm);
  expect(el("confirm-dialog-message")).toHaveTextContent("generativelanguage.googleapis.com");
  expect(el("confirm-dialog-message")).not.toHaveTextContent("disposable-example-credential");
  let reply!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { reply = resolve; }));
  await act(async () => { click(confirm); });
  absent("fleet-model-key");
  expect(input).toHaveValue("");
  expect(calls()[1][1]).toEqual({ request: { ...request, answer: { allow: true,
    operationId: ticket.operationId, review: ticket.review, route: { mode: "settings" }, key: "disposable-example-credential" } } });
  await act(async () => reply({ ...request, operationId: ticket.operationId, status: "accepted" }));
  expect(el("fleet-model-status")).toHaveTextContent("Waiting for delivery");
  expect(JSON.stringify(fleet.getState())).not.toContain("disposable-example-credential");
  absent("fleet-gemini-answer");
});

const next = (name: string) => "fleet-gemini-" + name;
const question = "Explain the public example";
const changeQuestion = (value: string) => fireEvent.change(el(next("question")), { target: { value } });
async function followup() {
  await open("gemini-result&geminiDialog=1");
  refresh();
  await screen.findByTestId(next("followup"));
}

async function plan() {
  await followup();
  changeQuestion(question);
  click(next("share"));
  expect(el(next("prepare"))).toBeDisabled();
  click(next("price"));
  el(next("prepare")).focus();
  click(next("prepare"));
  await screen.findByTestId(confirm);
}

it("presents the original pair and a new cost and clears both choices after any edit", async () => {
  await followup();
  expect(el(next("prompt"))).toHaveTextContent("Disposable Gemini objective");
  expect(el(next("followup"))).toHaveTextContent("USD 0.02");
  expect(el(next("share"))).toBeDisabled();
  changeQuestion("token=example");
  expect(el(next("invalid"))).toHaveTextContent("4096");
  expect(el(next("prepare"))).toBeDisabled();
  changeQuestion(question);
  click(next("share"));
  click(next("price"));
  expect(el(next("prepare"))).toBeEnabled();
  changeQuestion(question + " again");
  expect(el(next("share"))).not.toBeChecked();
  expect(el(next("price"))).not.toBeChecked();
  act(() => setLocale("zh-CN"));
  expect(el(next("followup"))).toHaveTextContent("单独设定运行上限");
  click(next("clear"));
  expect(el(next("question"))).toHaveValue("");
  expect(el(next("question"))).toHaveFocus();
  expect(submit()).toHaveLength(0);
});

it("cancels an owner confirmation, then sends only a new public question, identity and consent once", async () => {
  await plan();
  const message = el("confirm-dialog-message");
  for (const part of [question, "T-141", "USD 0.02", "b".repeat(16), "gemini-test-model", "sends nothing"]) {
    expect(message).toHaveTextContent(part);
  }
  expect(message).not.toHaveTextContent(answer);
  await act(async () => { click("confirm-dialog-cancel"); });
  await waitFor(() => expect(el(next("prepare"))).toHaveFocus());
  expect(submit()).toHaveLength(0);
  click(next("prepare"));
  const button = await screen.findByTestId(confirm);
  await act(async () => { fireEvent.click(button); fireEvent.click(button); });
  await waitFor(() => expect(el("fleet-model-status")).toHaveTextContent("could not be verified"));
  expect(submit()).toHaveLength(1);
  expect(submit()[0][1].request.report.next).toEqual({
    review: "9".repeat(64), limitNano: "20000000", question, approveLimit: true, sharePair: true, createPlan: true,
  });
  expect(JSON.stringify(submit())).not.toContain(answer);
  absent(next("answer"));
  absent(next("planned"));
});

it.each(["vault", "role", "task", "permission"])("does not plan from a stale decision after a %s change", async (change) => {
  await plan();
  const confirmButton = el(confirm);
  act(() => {
    if (change === "permission") fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "model.geminiDialog") });
    if (change === "role") fleet.setState({ windowLabel: "other" });
    if (change === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 10 });
    if (change === "task") fleet.setState({ tasks: fleet.getState().tasks.map((row) => ({ ...row, revision: "10" })) });
  });
  await waitFor(() => absent(confirm));
  fireEvent.click(confirmButton);
  expect(submit()).toHaveLength(0);
  absent(next("question"));
});

it("shows all three messages in order only under the distinct owner capability", async () => {
  await open("gemini-review&geminiDialog=1");
  refresh();
  const content = await screen.findByTestId("fleet-model-body");
  expect(el(next("context"))).toHaveTextContent("Check all three entries");
  expect(JSON.parse(content.textContent!).contents).toEqual([
    { role: "user", parts: [{ text: "Disposable Gemini objective" }] },
    { role: "model", parts: [{ text: answer }] },
    { role: "user", parts: [{ text: question }] },
  ]);
  absent("fleet-model-allow");
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "model.geminiDialog") }));
  absent("fleet-model-body");
  absent(next("context"));
  expect(submit()).toHaveLength(0);
});

it("displays only the two new identifiers after matching both the original decision and the separate plan", async () => {
  let expires = 0;
  const taskId = "task-" + "b".repeat(32);
  const runId = "run-" + "d".repeat(32);
  invoke.mockImplementation(async (name, args) => {
    if (name !== command) return invokeOrchestration(name, args);
    if (!args.request.report) {
      const result = await invokeOrchestration(name, args) as { expiresAtMs: number };
      expires = result.expiresAtMs;
      return result;
    }
    return {
      ...request, taskId: "T-141", review: "f".repeat(64), operationId: fixture().operationId,
      status: "reportAccepted", outcome: "succeeded", next: {
        taskId, runId, review: "9".repeat(64), expiresAtMs: expires, contextReview: "1".repeat(64),
        limitNano: "20000000", question, status: "planned",
      },
    };
  });
  await plan();
  const pull = vi.spyOn(fleet.getState(), "refresh").mockResolvedValue();
  await act(async () => { click(confirm); });
  expect(await screen.findByTestId(next("planned"))).toHaveTextContent(runId);
  expect(el(next("planned"))).toHaveTextContent(taskId);
  expect(el(next("planned"))).not.toHaveTextContent(question);
  expect(el(next("planned"))).not.toHaveTextContent(answer);
  expect(pull).toHaveBeenCalledOnce();
  expect(submit()).toHaveLength(1);
  absent("fleet-model-key");
  absent("fleet-model-allow");
  absent(next("answer"));
});

it("does not offer a second question when the signed one-call protocol is used", async () => {
  await result();
  absent(next("question"));
  absent(next("share"));
  absent(next("followup"));
  expect(el(next("accept"))).toBeEnabled();
  expect(el(next("fail"))).toBeEnabled();
});

async function limited(mode: string) {
  await open("gemini-result&googleLimit=" + mode);
  click("fleet-settings-btn");
  fireEvent.change(await screen.findByTestId("fleet-login-provider"), { target: { value: "google-gemini" } });
  click("fleet-login-read");
  return screen.findByTestId(mode === "early" ? "fleet-login-result" : "fleet-limit-current");
}

it.each(["waiting", "reading", "early"])("will not authorize a Google request while %s", async (phase) => {
  const row = await limited(phase);
  expect(row).toHaveTextContent(phase === "reading" ? "Checking the wait time"
    : phase === "early" ? "Could not verify" : "Wait until at least");
  if (phase === "waiting") {
    expect(row).toHaveTextContent("Google reported a quota limit");
    expect(row).toHaveTextContent("does not reset those limits");
    act(() => setLocale("zh-CN"));
    expect(row).toHaveTextContent("同一项目更换密钥不会重置限额");
  }
  absent("fleet-limit-arm");
  absent("fleet-limit-withdraw");
  expect(calls()).toHaveLength(0);
});

it("keeps Google's quota decision personal, separate from delivery and one-shot on a lost reply", async () => {
  const row = await limited("review");
  expect(row).toHaveTextContent("Google reported a quota limit");
  el("fleet-limit-arm").focus();
  click("fleet-limit-arm");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const part of ["google-gemini", "b".repeat(16), "No request is sent now", "same project"]) {
    expect(message).toHaveTextContent(part);
  }
  await act(async () => click("confirm-dialog-cancel"));
  await waitFor(() => expect(el("fleet-limit-arm")).toHaveFocus());
  click("fleet-limit-arm");
  const approve = await screen.findByTestId(confirm);
  await act(async () => { fireEvent.click(approve); fireEvent.click(approve); });
  expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
  absent("fleet-limit-current");
  absent("fleet-limit-arm");
  const decisions = invoke.mock.calls.filter(([name, params]) =>
    name === "orchestration_provider_accounts" && params.request.recheck);
  expect(decisions).toHaveLength(1);
  expect(decisions[0][1].request.recheck).toEqual({
    slotRef: "c".repeat(64), review: "a".repeat(64), allow: true, confirmed: true,
  });
  expect(calls()).toHaveLength(0);
});

it.each(["lock", "hidden", "right"])("withdraws quota review on %s before any IPC decision", async (cause) => {
  await limited("review");
  click("fleet-limit-arm");
  const approve = await screen.findByTestId(confirm);
  act(() => {
    if (cause === "lock") vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 });
    else if (cause === "right") fleet.setState({ capabilities: ["provider.accounts"] });
    else {
      vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
    }
  });
  await waitFor(() => absent(confirm));
  fireEvent.click(approve);
  expect(invoke.mock.calls.filter(([name]) => name === "orchestration_provider_accounts")).toHaveLength(1);
});
