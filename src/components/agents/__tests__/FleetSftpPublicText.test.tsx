import { Profiler } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  databaseCapabilities, databaseTask, sftpTextAction, sftpReleaseAction, sftpVerifyAction,
  type DatabaseRecord,
} from "../../../lib/orchestration/databaseSession";
import { readRemoteCatalog, readRemoteHistory, readPublicTextHistory } from "../../../lib/orchestration/remoteSession";
import { authorizeText, readText, startPublicText, type TextReview } from "../../../lib/orchestration/sftpPublicText";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { publicReleaseTarget, publicTextTarget, remoteTarget, sampleText } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = location.href;
const locale = getLocale();
const target = publicTextTarget();
const preview = "098c3775-04bb-4efe-8a4d-48076715c28d";
const ticket = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
const op = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
const binding = { generation: "browser-stub-gen-1", taskId: "T-142", dispatchId: "disp-142" };
const id = (name: string) => screen.getByTestId("fleet-" + name);
const ready = (name: string) => screen.findByTestId("fleet-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-" + name);
const click = (name: string) => fireEvent.click(id(name));
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const commands = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_remote_session" && args.request.command.type === type).map(([, args]) => args.request.command);
const accept = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
const reject = () => fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));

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
  setLocale(locale);
  window.history.replaceState({}, "", url);
  vault.setState(vault.getInitialState(), true);
  vi.unstubAllGlobals();
});

async function open(mode = "sample") {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&publicText=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await ready("task-item-T-142"));
  await ready("db-session");
  if (mode === "review" || mode === "host") await waitFor(() => expect(id("db-list")).toBeEnabled());
  else if (mode !== "checking") await ready("sftp-text-open");
}

// The preview waits for native WebCrypto and, on success, a fresh catalog.
// Let this specific asynchronous decision finish under concurrent builds.
function previewOutcome(name: "body" | "notice") {
  return screen.findByTestId("fleet-sftp-text-" + name, {}, { timeout: 5000 });
}

async function show() {
  click("sftp-text-open");
  expect((await previewOutcome("body")).textContent).toBe(sampleText);
  expect(id("sftp-text-body").childElementCount).toBe(0);
  expect(id("sftp-text-body").tagName).toBe("PRE");
  expect(id("sftp-text-identity")).toHaveTextContent("bulletin_reader@bulletin.invalid:22");
  expect(id("sftp-text-identity")).toHaveTextContent(target.ssh.fileSha256);
  expect(id("sftp-text-identity")).toHaveTextContent(binding.dispatchId);
  expect(id("sftp-text-identity")).toHaveTextContent("Codex");
  expect(id("sftp-text-share")).not.toBeChecked();
  expect(id("sftp-text-send")).toBeDisabled();
}

async function secondDialog() {
  click("sftp-text-share");
  click("sftp-text-send");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent(target.ssh.hostKeySha256);
  expect(message).toHaveTextContent(target.ssh.fileSha256);
  expect(message).toHaveTextContent("49 bytes");
  expect(message).toHaveTextContent(binding.dispatchId);
  expect(message).toHaveTextContent(op);
  expect(message).not.toHaveTextContent("Bulletin for QA");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
}

it("requires a dedicated read-only plan and a matching approval even with older SFTP capabilities", async () => {
  await open("review");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await ready("new-run-modal");
  change("new-run-project", "repo");
  change("new-run-objective", "Check an approved public bulletin");
  click("request-sftp-text");
  expect(id("request-sftp-verify")).toBeDisabled();
  expect(id("request-ssh-revision")).toBeDisabled();
  expect(id("new-run-scope")).toBeDisabled();
  expect(id("plan-scope")).toHaveTextContent(sftpTextAction);
  expect(id("new-run-modal")).toHaveTextContent("64 lines");
  click("new-run-submit");
  const approval = await ready("approve-sftp-text");
  expect(absent("approve-sftp-verify")).toBeNull();
  expect(absent("approve-sftp-release")).toBeNull();
  expect(id("plan-approve")).toBeDisabled();
  fireEvent.click(approval);
  click("plan-approve");
  await waitFor(() => expect(invoke.mock.calls.find(([, args]) => args?.request?.command === "run.approve")
    ?.[1].request.params.approvedScope).toEqual(["worktree:read", sftpTextAction]));
  expect(commands("start")).toHaveLength(0);
  expect(commands("authorizePublicText")).toHaveLength(0);
});

it("binds the initial review to the exact public target, route and changed host without authorizing delivery", async () => {
  await open("host");
  click("db-list");
  await ready("db-target");
  change("db-target", target.targetRef);
  expect(id("db-review")).toBeDisabled();
  expect(id("db-selection")).toHaveTextContent("/public.txt");
  expect(id("sftp-text-times")).toHaveTextContent("2024-01-02T00:00:00.000Z");
  click("sftp-text-consent");
  click("db-route-direct");
  expect(id("sftp-text-consent")).not.toBeChecked();
  click("sftp-text-consent");
  change("db-target", "");
  change("db-target", target.targetRef);
  expect(id("sftp-text-consent")).not.toBeChecked();
  for (const grant of [false, true]) {
    click("sftp-text-consent");
    click("db-review");
    await screen.findByTestId("confirm-dialog-message");
    await act(async () => { accept(); });
    const message = await screen.findByTestId("confirm-dialog-message");
    expect(message).toHaveTextContent("49 bytes");
    expect(message).toHaveTextContent("separate approval");
    expect(message).toHaveTextContent(target.ssh.fileSha256);
    await act(async () => { if (grant) accept(); else reject(); });
    if (!grant) {
      expect(commands("dismiss")).toEqual([{ type: "dismiss", review: ticket }]);
      expect(commands("start")).toHaveLength(0);
      await waitFor(() => expect(id("sftp-text-consent")).toHaveFocus());
      expect(id("sftp-text-consent")).not.toBeChecked();
    }
  }
  expect(commands("start")).toEqual([{ type: "start", review: ticket, confirmed: true, acknowledgeHostChange: true,
    acknowledgePublicText: { confirmed: true, targetRef: target.targetRef } }]);
  expect(commands("authorizePublicText")).toHaveLength(0);
  expect(id("db-notice")).toHaveTextContent("Could not confirm");
  expect(absent("sftp-text-review")).toBeNull();
});

it("shows inert text on demand, drops hidden consent and never retries a lost second approval receipt", async () => {
  await open();
  expect(absent("sftp-text-body")).toBeNull();
  expect(id("db-history")).toHaveTextContent("Waiting for you");
  expect(commands("previewPublicText")).toHaveLength(0);
  await show();
  click("sftp-text-share");
  click("sftp-text-hide");
  expect(absent("sftp-text-body")).toBeNull();
  await show();
  await secondDialog();
  await act(async () => { accept(); });
  expect(commands("previewPublicText")).toHaveLength(2);
  expect(commands("authorizePublicText")).toEqual([{
    type: "authorizePublicText", operationId: op, consent: {
      view: expect.stringMatching(/^[a-f0-9-]{36}$/), targetRef: target.targetRef,
      bytes: target.ssh.bytes, sha256: target.ssh.fileSha256, confirmed: true, authorizeRecheck: true,
    },
  }]);
  expect(id("db-notice")).toHaveTextContent("Could not confirm");
  expect(absent("sftp-text-body")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("Bulletin for QA");
  for (const args of invoke.mock.calls) expect(JSON.stringify(args)).not.toContain("Bulletin for QA");
  await act(async () => { click("db-refresh"); });
  expect(commands("authorizePublicText")).toHaveLength(1);
  expect(commands("previewPublicText")).toHaveLength(2);
});

it("treats the second dialog dismissal as withdrawal of that operation and never releases the text", async () => {
  await open();
  await show();
  await secondDialog();
  await act(async () => { reject(); });
  expect(commands("cancel")).toEqual([{ type: "cancel", operationId: op }]);
  expect(commands("authorizePublicText")).toHaveLength(0);
  expect(absent("sftp-text-body")).toBeNull();
  expect(id("db-notice")).toHaveTextContent("Could not confirm");
});

it("forgets the preview and aborts the original dialog on Vault lock or an owner subscription change", async () => {
  await open();
  await show();
  await secondDialog();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(absent("sftp-text-body")).toBeNull();
  act(() => {
    setLocale("zh-CN");
    vault.setState({ transitionPending: false, securityEpoch: 7 });
  });
  await ready("sftp-text-open");
  expect(id("db-session")).toHaveTextContent("SFTP 公开文本");
  await show();
  click("sftp-text-share");
  act(() => fleet.setState({ subscriptionId: "new-owner" }));
  expect(absent("sftp-text-body")).toBeNull();
  expect(commands("authorizePublicText")).toHaveLength(0);
});

it("rejects same-length substituted content before displaying any untrusted text", async () => {
  await open("mismatch");
  click("sftp-text-open");
  expect(await previewOutcome("notice")).toHaveTextContent("Could not verify");
  expect(absent("sftp-text-body")).toBeNull();
  expect(commands("authorizePublicText")).toHaveLength(0);
});

it("drops an asynchronous preview when the original subscription no longer owns the task", async () => {
  await open();
  let unblock!: () => void;
  const delay = new Promise<void>((resolve) => { unblock = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_remote_session" && args.request.command.type === "list") await delay;
    return invokeOrchestration(cmd, args);
  });
  click("sftp-text-open");
  await waitFor(() => expect(commands("list")).toHaveLength(1));
  act(() => fleet.setState({ subscriptionId: "next-owner" }));
  await act(async () => unblock());
  expect(absent("sftp-text-body")).toBeNull();
  expect(commands("authorizePublicText")).toHaveLength(0);
});

it("retains withdrawal during the independent second read without showing the body", async () => {
  await open("checking");
  await ready("db-cancel");
  expect(id("db-history")).toHaveTextContent("Nothing has been delivered");
  expect(absent("sftp-text-open")).toBeNull();
  await act(async () => { click("db-cancel"); });
  expect(commands("cancel")).toEqual([{ type: "cancel", operationId: op }]);
  expect(commands("previewPublicText")).toHaveLength(0);
});

it("keeps old plans, detached windows, mixed scopes and non-owner settings outside the new capability", async () => {
  const base = ["run.plan", "sftp.publicText", "sftp.release", "sftp.verify"];
  const capabilities = databaseCapabilities(base, "main", { sftpText: true });
  expect(capabilities).toEqual(["run.plan", "sftp.publicText"]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan = { objective: "review", projectId: "p", baseRef: "main", leadAgent: "Codex", remoteCheck: sftpTextAction } as const;
  expect(planScope(plan, ctx)).toEqual(["worktree:read", sftpTextAction]);
  for (const remoteCheck of [sftpVerifyAction, sftpReleaseAction] as const) {
    expect(planScope({ ...plan, remoteCheck }, ctx)).toBeNull();
  }
  for (const invalid of [{ requestModel: true }, { requestMysql: true }, { allowWrite: true },
    { workspaceAction: "workspace.test" as const }, { requestFileStat: true }]) {
    expect(planScope({ ...plan, ...invalid }, ctx)).toBeNull();
  }
  for (const caps of [databaseCapabilities(base, "detached", { sftpText: true }),
    databaseCapabilities(base, "main", { sftpRelease: true, sftpVerify: true })]) {
    expect(planScope(plan, { ...ctx, capabilities: caps })).toBeNull();
  }
  await open();
  const source = fleet.getState().tasks.find((task) => task.id === binding.taskId)!;
  expect(databaseTask(source, capabilities)).toBe(true);
  expect(databaseTask({ ...source, requestedScope: [...source.requestedScope!, sftpReleaseAction] }, capabilities)).toBe(false);
});

const catalog = { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
function reviewSample() {
  const now = Date.now();
  const record: DatabaseRecord = { dispatchId: binding.dispatchId, state: "reading", textPhase: "awaitingText",
    operationId: op, startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 70000 };
  const value: TextReview = { ...binding, status: "publicTextReview", agentId: "Codex", target, view: preview,
    route: { mode: "direct" }, operationId: op, expiresAtMs: record.expiresAtMs,
    bytes: target.ssh.bytes, sha256: target.ssh.fileSha256, text: sampleText };
  return { record, value };
}

it("never accepts release or verify catalogue entries, changed root identity or duplicate text principals", async () => {
  const rejectTarget = async (item: unknown) => {
    invoke.mockResolvedValueOnce({ ...catalog, targets: [item] });
    await expect(readRemoteCatalog(binding, sftpTextAction)).rejects.toThrow();
  };
  await rejectTarget(remoteTarget(true));
  await rejectTarget(publicReleaseTarget());
  await rejectTarget({ ...target, classification: "internal" });
  await rejectTarget({ ...target, environment: "production" });
  await rejectTarget({ ...target, principal: "root" });
  for (const change of [{ root: "/other" }, { fileName: "other.txt" }, { bytes: 4097 }, { bytes: 0 },
    { fileSha256: "0".repeat(64) }, { publicText: null }, { publicRelease: null }, { hostKeySha256: "bad" }, { password: "bad" }]) {
    await rejectTarget({ ...target, ssh: { ...target.ssh, ...change } });
  }
  for (const changed of [{ format: "release-v1" }, { rootModifiedSeconds: 0 }, { fileModifiedSeconds: 1e13 }, { field: "raw" }]) {
    await rejectTarget({ ...target, ssh: { ...target.ssh, publicText: { ...target.ssh.publicText, ...changed } } });
  }
  invoke.mockResolvedValueOnce({ ...catalog, targets: [target, { ...target, id: "other", targetRef: "c".repeat(64) }] });
  await expect(readRemoteCatalog(binding, sftpTextAction)).rejects.toThrow();
  for (const action of [sftpReleaseAction, sftpVerifyAction] as const) {
    invoke.mockResolvedValueOnce(catalog);
    await expect(readRemoteCatalog(binding, action)).rejects.toThrow();
  }
});

it("normalizes the review and checking phases only on a text history with one matching live receipt", async () => {
  const { record } = reviewSample();
  const row = { operationId: record.operationId, dispatchId: record.dispatchId, state: "awaitingText",
    updatedAtMs: record.updatedAtMs, startedAtMs: record.startedAtMs, expiresAtMs: record.expiresAtMs };
  const history = { ...binding, status: "history", items: [row] };
  invoke.mockResolvedValueOnce(history);
  await expect(readRemoteHistory(binding)).rejects.toThrow();
  invoke.mockResolvedValueOnce(history);
  await expect(readPublicTextHistory(binding)).resolves.toEqual([record]);
  for (const items of [[record], [row, { ...row, operationId: ticket, state: "checkingText" }], [{ ...row, text: sampleText }]]) {
    invoke.mockResolvedValueOnce({ ...history, items });
    await expect(readPublicTextHistory(binding)).rejects.toThrow();
  }
});

it("checks every original display and identity field, content digest and the current catalogue before showing text", async () => {
  const { record, value } = reviewSample();
  for (const change of [{ operationId: preview }, { taskId: "other" }, { dispatchId: "other" }, { generation: "other" },
    { status: "ready" }, { agentId: "other" }, { expiresAtMs: 1 }, { view: "old" }, { route: { mode: "auto" } },
    { text: sampleText.replace("一", "二") }, { text: "x\u001b[2J" }, { bytes: 0 }, { sha256: "a".repeat(64) },
    { target: publicReleaseTarget() }, { extra: true }]) {
    invoke.mockResolvedValueOnce({ ...value, ...change });
    await expect(readText(binding, record, value.agentId)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(value).mockResolvedValueOnce({ ...catalog, targets: [{ ...target, host: "another.invalid" }] });
  await expect(readText(binding, record, value.agentId)).rejects.toThrow();
  invoke.mockResolvedValueOnce(value).mockResolvedValueOnce(catalog);
  await expect(readText(binding, record, value.agentId)).resolves.toEqual(value);
});

it("binds both receipts and refuses ambiguous success or replay without echoing any original text", async () => {
  const { value } = reviewSample();
  const start = { ...binding, status: "started", operationId: op, review: ticket,
    publicTextTarget: target.targetRef, expiresAtMs: value.expiresAtMs };
  for (const changed of [{ generation: "other" }, { operationId: "bad" }, { review: op }, { publicTextTarget: "a".repeat(64) },
    { expiresAtMs: 1 }, { expiresAtMs: Date.now() + 120000 }, { publicReleaseTarget: target.targetRef }]) {
    invoke.mockResolvedValueOnce({ ...start, ...changed });
    await expect(startPublicText(binding, ticket, target, false, [])).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(start);
  await expect(startPublicText(binding, ticket, target, false, [])).resolves.toMatchObject({ operationId: op, expiresAtMs: value.expiresAtMs, dispatchId: binding.dispatchId });
  await expect(authorizeText({ ...binding, taskId: "other" }, value)).rejects.toThrow();
  expect(commands("authorizePublicText")).toHaveLength(0);
  const approved = { ...binding, status: "checkingText", operationId: op, view: value.view,
    targetRef: target.targetRef, expiresAtMs: value.expiresAtMs };
  for (const changed of [{ generation: "other" }, { dispatchId: "other" }, { status: "ready" }, { view: ticket },
    { targetRef: "a".repeat(64) }, { expiresAtMs: 1 }, { extra: true }]) {
    const before = commands("authorizePublicText").length;
    invoke.mockResolvedValueOnce({ ...approved, ...changed });
    await expect(authorizeText(binding, value)).rejects.toThrow();
    expect(commands("authorizePublicText")).toHaveLength(before + 1);
  }
  invoke.mockResolvedValueOnce(approved);
  await expect(authorizeText(binding, value)).resolves.toBeUndefined();
  for (const cmd of commands("authorizePublicText")) {
    expect(cmd).toEqual({ type: "authorizePublicText", operationId: op,
      consent: { view: preview, targetRef: target.targetRef, confirmed: true, authorizeRecheck: true,
        bytes: target.ssh.bytes, sha256: target.ssh.fileSha256 } });
  }
});

it("accepts the first visible SFTP preview click on mount and after a Vault transition", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&publicText=sample");
  resetOrchestrationStub();
  const used = new Set<HTMLElement>();
  const firstFrame = () => {
    const button = screen.queryByTestId("fleet-sftp-text-open");
    if (!button || used.has(button)) return;
    used.add(button);
    button.click();
  };
  render(<Profiler id="sftp-preview" onRender={firstFrame}>
    <AppDialogProvider><AgentsPlatformView /></AppDialogProvider>
  </Profiler>);
  fireEvent.click(await ready("task-item-T-142"));
  await waitFor(() => expect(used.size).toBe(1));
  expect(commands("previewPublicText")).toHaveLength(1);
  expect((await ready("sftp-text-body")).textContent).toBe(sampleText);
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("sftp-text-body")).toBeNull();
  expect(absent("sftp-text-open")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 7 }));
  await waitFor(() => expect(used.size).toBe(2));
  expect(commands("previewPublicText")).toHaveLength(2);
  expect((await ready("sftp-text-body")).textContent).toBe(sampleText);
  expect(id("sftp-text-share")).not.toBeChecked();
  expect(commands("authorizePublicText")).toHaveLength(0);
});

it("discards prior consent when the original subscription is restored within one render", async () => {
  await open();
  await show();
  await secondDialog();
  const stale = screen.getByTestId("confirm-dialog-confirm");
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => {
    fleet.setState({ subscriptionId: "other" });
    fleet.setState({ subscriptionId });
  });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.click(stale);
  expect(absent("sftp-text-body")).toBeNull();
  expect(commands("authorizePublicText")).toHaveLength(0);
});

it("withdraws the original text without displaying its body when permission to plan a new read is lost", async () => {
  await open();
  await show();
  act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "sftp.publicText") }));
  expect(absent("sftp-text-body")).toBeNull();
  expect(absent("sftp-text-open")).toBeNull();
  await ready("db-cancel");
  await act(async () => { click("db-cancel"); });
  expect(commands("cancel")).toEqual([{ type: "cancel", operationId: op }]);
  expect(commands("authorizePublicText")).toHaveLength(0);
});

it("hides public text when the original start deadline changes and rechecks it on explicit refresh", async () => {
  await open("review");
  click("db-list");
  await ready("db-target");
  change("db-target", target.targetRef);
  click("sftp-text-consent");
  click("db-review");
  await screen.findByTestId("confirm-dialog-message");
  let startedAtMs = 0;
  let reads = 0;
  invoke.mockImplementation(async (cmd, args) => {
    const command = args?.request?.command;
    if (cmd !== "orchestration_remote_session") return invokeOrchestration(cmd, args);
    if (command.type === "start") {
      startedAtMs = Date.now();
      return { ...binding, status: "started", operationId: op, review: ticket, publicTextTarget: target.targetRef,
        expiresAtMs: startedAtMs + 45000 };
    }
    if (command.type === "history" && startedAtMs) {
      reads++;
      return { ...binding, status: "history", items: [{ operationId: op, dispatchId: binding.dispatchId,
        state: "awaitingText", startedAtMs, updatedAtMs: startedAtMs, expiresAtMs: startedAtMs + (reads <= 2 ? 44000 : 45000) }] };
    }
    return invokeOrchestration(cmd, args);
  });
  await act(async () => { accept(); });
  expect(id("db-notice")).toHaveTextContent("Could not confirm");
  expect(absent("sftp-text-open")).toBeNull();
  expect(reads).toBe(1);
  await act(async () => { click("db-refresh"); });
  expect(absent("sftp-text-open")).toBeNull();
  expect(reads).toBe(2);
  await act(async () => { click("db-refresh"); });
  expect(id("sftp-text-open")).toBeEnabled();
  expect(commands("start")).toHaveLength(1);
  expect(commands("authorizePublicText")).toHaveLength(0);
  expect(absent("sftp-text-body")).toBeNull();
});

it("clears the public text selection on a reused operation without releasing or reopening it", async () => {
  await open("review");
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&publicText=review&sftpStart=stale");
  click("db-list");
  await ready("db-target");
  change("db-target", target.targetRef);
  click("sftp-text-consent");
  click("db-review");
  await screen.findByTestId("confirm-dialog-message");
  const reads = commands("history").length;
  await act(async () => { accept(); });
  expect(id("db-notice")).toHaveTextContent("Refresh the history");
  expect(id("db-history")).toBeEmptyDOMElement();
  expect(commands("history")).toHaveLength(reads);
  expect(absent("sftp-text-open")).toBeNull();
  await act(async () => { click("db-refresh"); });
  expect(id("db-list")).toBeEnabled();
  expect(commands("start")).toHaveLength(1);
  expect(commands("authorizePublicText")).toHaveLength(0);
});
