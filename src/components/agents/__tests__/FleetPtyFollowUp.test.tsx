import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { readPtyPresets, validFrame, type PtyFrame } from "../../../lib/orchestration/ptyReview";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { ptyFixture, ptyMultiple } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const lang = getLocale();
const request = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const target = { ...request, preset: ptyMultiple };
const note = "Summarize the public example";
const proposal = { review: "c".repeat(64), prompt: note };
const actions = () => invoke.mock.calls.filter(([c]) => c === "orchestration_pty_review");
const control = (id: string) => screen.getByTestId("fleet-pty-" + id);
const query = (id: string) => screen.queryByTestId("fleet-pty-" + id);
const receipt = {
  ...request, version: ptyMultiple.version, peerRef: ptyMultiple.peerRef, maxInputs: 3, ordinal: 2,
  agentId: "pty:aider", review: "e".repeat(64), status: "written", operationId: "10000000-0000-4000-8000-000000000001",
};
const draft = () => fireEvent.change(control("follow"), { target: { value: note } });
const approve = async () => {
  fireEvent.click(control("send"));
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
};

beforeEach(async () => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  window.history.replaceState({}, "", "/?fleetFixture=pty-follow");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-pty-read"));
  await screen.findByTestId("fleet-pty-follow");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(lang);
  window.history.replaceState({}, "", url);
});

it("previews only an exact public line, ignores IME and requires a distinct confirmation with its budget", async () => {
  expect(control("count")).toHaveTextContent("1 of 3 lines written");
  expect(control("count")).toHaveTextContent("250000 nano-USD");
  expect(control("preview")).toBeDisabled();
  expect(query("send")).toBeNull();
  const input = control("follow");
  draft();
  fireEvent.compositionStart(input);
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.keyDown(input, { key: "Escape" });
  expect(control("preview")).toBeDisabled();
  expect(input).toHaveValue(note);
  fireEvent.compositionEnd(input);
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  expect(actions()).toHaveLength(1);
  fireEvent.keyDown(input, { key: "Escape" });
  expect(input).toHaveValue("");
  for (const bad of ["!private", "/quit", "Bearer example", "中".repeat(342)]) {
    fireEvent.change(input, { target: { value: bad } });
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(control("preview")).toBeDisabled();
    fireEvent.keyDown(input, { key: "Enter" });
  }
  draft();
  fireEvent.paste(input, { clipboardData: { getData: () => "first\nsecond" } });
  expect(input).toHaveValue("");
  expect(control("preview")).toBeDisabled();
  expect(actions()).toHaveLength(1);
  draft();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(await screen.findByTestId("fleet-pty-prompt")).toHaveTextContent(note);
  expect(actions()[1][1]).toEqual({ request: { ...request, propose: proposal } });
  expect(query("follow")).toBeNull();
  control("send").focus();
  fireEvent.click(control("send"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("Line 2 of 3");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("250000 nano-USD");
  const cancel = screen.getByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  await act(async () => { fireEvent.keyDown(cancel, { key: "Escape" }); });
  expect(control("send")).toHaveFocus();
  expect(actions()).toHaveLength(2);
  invoke.mockResolvedValueOnce(receipt);
  await approve();
  expect(actions()[2][1]).toEqual({ request: { ...request, answer: {
    action: "send", confirmed: true, review: receipt.review,
  } } });
  expect(control("status")).toHaveTextContent("written once");
  expect(JSON.stringify(fleet.getState())).not.toContain(note);
  await act(async () => { fireEvent.click(control("read")); });
  expect(control("status")).toHaveTextContent("could not be verified");
  expect(query("follow")).toBeNull();
});

it("requires the same recognized hint on both frames even when all terminal counts match", () => {
  const original = ptyFixture({ request }, request.generation) as PtyFrame;
  const preview = ptyFixture({ request: { ...request, propose: proposal } }, request.generation) as PtyFrame;
  const shellHint = { phase: "outputStart", ordinal: 2 } as const;
  const proposed = { previous: { ...original, shellHint }, prompt: note };
  expect(validFrame(proposed.previous, target)).toBe(true);
  expect(validFrame({ ...preview, shellHint: { ...shellHint } }, target, proposed)).toBe(true);
  expect(validFrame(preview, target, proposed)).toBe(false);
  expect(validFrame({ ...preview, shellHint }, target, { previous: original, prompt: note })).toBe(false);
  expect(validFrame({ ...preview, shellHint: { ...shellHint, ordinal: 1 } }, target, proposed)).toBe(false);
  expect(validFrame({ ...preview, shellHint: { ...shellHint, phase: "commandEnd" } }, target, proposed)).toBe(false);
});

it("binds the proposal to the original screen, count, funding, preset and prompt", () => {
  const previous = ptyFixture({ request }, request.generation) as PtyFrame;
  const next = ptyFixture({ request: { ...request, propose: proposal } }, request.generation) as PtyFrame;
  const proposed = { previous, prompt: note };
  expect(validFrame(previous, target)).toBe(true);
  expect(validFrame(next, target)).toBe(false);
  expect(validFrame(next, target, proposed)).toBe(true);
  for (const changed of [
    { prompt: "Different" }, { peerRef: "0".repeat(64) }, { review: previous.review },
    { hints: 4 }, { truncated: true }, { bytes: 456 }, { text: "new" }, { turnNano: "25" },
    { writtenCount: 0 }, { writtenCount: 2 }, { maxInputs: 8 }, { canPropose: true },
  ]) expect(validFrame({ ...next, ...changed }, target, proposed)).toBe(false);
  for (const count of [1, 0, 9, 2.5, "3", null]) {
    expect(readPtyPresets([{ ...ptyMultiple, maxInputs: count }])).toEqual([]);
  }
  expect(readPtyPresets([ptyMultiple])).toEqual([ptyMultiple]);
  expect(validFrame({ ...previous, writtenCount: 3 }, target)).toBe(false);
});

it("does not accept a prior write as a receipt for the second line", async () => {
  draft();
  fireEvent.click(control("preview"));
  await screen.findByTestId("fleet-pty-send");
  invoke.mockResolvedValueOnce({ ...receipt, ordinal: 1 });
  await approve();
  expect(control("status")).toHaveTextContent("Input delivery is uncertain");
  expect(query("send")).toBeNull();
  expect(query("prompt")).toBeNull();
  expect(actions()).toHaveLength(3);
});

it("withdraws a private confirmation on lock and discards the draft after navigation", async () => {
  act(() => setLocale("zh-CN"));
  expect(control("count")).toHaveTextContent("已写入 1 行，最多 3 行");
  draft();
  fireEvent.click(control("preview"));
  fireEvent.click(await screen.findByTestId("fleet-pty-send"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent(note);
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(query("review")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 3 }));
  expect(query("prompt")).toBeNull();
  fireEvent.click(control("read"));
  await screen.findByTestId("fleet-pty-follow");
  draft();
  fireEvent.click(screen.getByTestId("fleet-task-item-T-145"));
  expect(query("follow")).toBeNull();
  expect(actions().some(([, args]) => args.request.answer)).toBe(false);
});

it("states the total line limit before plan creation and locks the permission to a single reviewed preset", async () => {
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const change = (field: string, value: string) => fireEvent.change(screen.getByTestId("fleet-new-run-" + field), { target: { value } });
  change("project", "example");
  change("objective", "Summarize");
  change("agent", "pty:aider");
  expect(control("plan")).toHaveTextContent("Up to 3 lines");
  fireEvent.click(screen.getByTestId("fleet-new-run-submit"));
  const check = await screen.findByTestId("fleet-approve-pty");
  expect(check.parentElement).toHaveTextContent("Up to 3 lines");
  fireEvent.click(check);
  expect(screen.getByTestId("fleet-plan-approve")).toBeEnabled();
  act(() => fleet.setState({ ptyPresets: [{ ...ptyMultiple, maxInputs: 2, peerRef: "9".repeat(64) }] }));
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
});
