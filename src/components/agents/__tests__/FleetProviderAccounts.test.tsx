import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { accountFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const request = { generation: "browser-stub-gen-1", provider: "claude-code" };
const key = "orchestration_provider_accounts";
const responses = () => invoke.mock.calls.filter(([command]) => command === key);
const byId = (id: string) => screen.getByTestId("fleet-login-" + id);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=account-review");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-login-read");
}

async function inspect() {
  fireEvent.click(byId("read"));
  await screen.findByTestId("fleet-login-choice");
}

async function select() {
  fireEvent.change(byId("choice"), { target: { value: "b".repeat(64) } });
  byId("select").focus();
  fireEvent.click(byId("select"));
  await screen.findByTestId("confirm-dialog-confirm");
}

function active() {
  const report = accountFixture({ request }, request.generation);
  return { ...report, review: "d".repeat(64), items: report.items.map((v, i) => ({ ...v, active: i === 1 })) };
}

it("confirms the exact signed identity and keeps the original choice on cancel", async () => {
  await open();
  expect(responses()).toEqual([]);
  await inspect();
  expect(byId("active")).toHaveTextContent("a".repeat(16));
  expect(byId("select")).toBeDisabled();
  await select();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("b".repeat(16));
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent(
    "Signed maximum USD 0.25 per request × 3 requests = USD 0.75");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await act(async () => {});
  expect(byId("select")).toHaveFocus();
  expect(responses()).toEqual([[key, { request }]]);
  await select();
  invoke.mockResolvedValueOnce(active());
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Default account changed");
  expect(byId("active")).toHaveTextContent("b".repeat(16));
  expect(responses()[1]).toEqual([key, { request: {
    ...request, activate: { slotRef: "b".repeat(64), review: "c".repeat(64), confirmed: true },
  } }]);
  act(() => setLocale("zh-CN"));
  expect(byId("active")).toHaveTextContent("当前账户");
  fireEvent.change(byId("provider"), { target: { value: "codex" } });
  expect(screen.queryByTestId("fleet-login-active")).toBeNull();
  fireEvent.click(byId("read"));
  expect(await screen.findByTestId("fleet-login-active")).toHaveTextContent("需要重新核对");
  expect(screen.queryByTestId("fleet-login-select")).toBeNull();
});

it("never shows success for an inconsistent activation receipt", async () => {
  await open();
  for (const changed of [
    { provider: "codex" }, { generation: "old" }, { review: "c".repeat(64) },
    { items: active().items.map((v) => ({ ...v, active: true })) },
    { items: active().items.map((v) => ({ ...v, credentialGeneration: "9223372036854775808" })) },
    { items: active().items.map((v) => ({ ...v, ceiling: null })) },
    { items: active().items.map((v) => ({ ...v, ceiling: { requestNanoUsd: "1", requests: 3, totalNanoUsd: "4" } })) },
    { items: active().items.map((v) => ({ ...v, accountAlias: "e".repeat(16) })) },
  ]) {
    await inspect();
    await select();
    invoke.mockResolvedValueOnce({ ...active(), ...changed });
    fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
    expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
    expect(screen.queryByTestId("fleet-login-choice")).toBeNull();
  }
});

it("cannot submit a late decision across Vault transitions or show a stale list", async () => {
  await open();
  await inspect();
  await select();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-login")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 2 }));
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await act(async () => {});
  expect(responses()).toHaveLength(1);
  expect(screen.queryByTestId("fleet-login-active")).toBeNull();
  let finish!: (reply: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  fireEvent.click(byId("read"));
  expect(byId("provider")).toBeDisabled();
  act(() => fleet.setState({ windowLabel: "detached" }));
  await act(async () => finish(active()));
  expect(screen.queryByTestId("fleet-login")).toBeNull();
});

it("rejects a renderer-supplied path, duplicate entries and untrusted provider output", async () => {
  await open();
  const report = active();
  for (const items of [[...report.items, report.items[0]], [{ ...report.items[0], accountAlias: "/private/path" }]]) {
    invoke.mockResolvedValueOnce({ ...report, items });
    fireEvent.click(byId("read"));
    expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Could not verify");
    expect(screen.queryByText(/private\/path/)).toBeNull();
  }
  await inspect();
  await select();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
});

function previewRotation() {
  window.history.replaceState({}, "", "/?fleetFixture=account-rotation");
  const current = accountFixture({ request }, request.generation);
  const plan = accountFixture({ request: { ...request, provider: "codex" } }, request.generation);
  const rotationReceipt = { kind: "schedule", review: current.review, atMs: 4102444800000, slotRef: "b".repeat(64) };
  return {
    current, plan: { ...plan, provider: request.provider, review: "e".repeat(64), rotationReceipt },
  };
}

async function schedule() {
  fireEvent.change(byId("choice"), { target: { value: "b".repeat(64) } });
  byId("schedule").focus();
  fireEvent.click(byId("schedule"));
  await screen.findByTestId("confirm-dialog-confirm");
}

it("pre-approves only one replacement, verifies its receipt and cancels without changing identity", async () => {
  const { current, plan } = previewRotation();
  await open();
  await inspect();
  await schedule();
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("Revision 4");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  expect(byId("schedule")).toHaveFocus();
  expect(responses()).toHaveLength(1);
  await schedule();
  invoke.mockResolvedValueOnce(plan);
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Rotation scheduled");
  expect(byId("active")).toHaveTextContent("Revision 3");
  expect(byId("rotation")).toHaveTextContent("Revision 4");
  expect(screen.queryByTestId("fleet-login-select")).toBeNull();
  expect(responses()[1][1]).toEqual({ request: { ...request,
    rotate: { confirmed: true, review: current.review, action: { kind: "schedule", slotRef: "b".repeat(64) } },
  } });
  fireEvent.click(byId("unschedule"));
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("does not extend");
  invoke.mockResolvedValueOnce({ ...current, review: "f".repeat(64),
    rotationReceipt: { ...plan.rotationReceipt, kind: "cancel", review: plan.review } });
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await screen.findByTestId("fleet-login-choice");
  expect(byId("result")).toHaveTextContent("Scheduled rotation cancelled");
  expect(responses()[2][1]).toEqual({ request: { ...request,
    rotate: { confirmed: true, review: plan.review, action: { kind: "cancel" } },
  } });
  expect(byId("active")).toHaveTextContent("Revision 3");
  expect(screen.queryByTestId("fleet-login-rotation")).toBeNull();
});

it("rejects crossed identities, mutable billing terms, unavailable replacements and expired previews", async () => {
  const { current, plan } = previewRotation();
  await open();
  for (const change of [
    { credentialGeneration: "2" }, { accountAlias: "f".repeat(16) }, { instanceAlias: "f".repeat(16) },
    { modelBroker: true }, { rotateAtMs: 0 }, { rotateAtMs: Number.MAX_SAFE_INTEGER },
  ]) {
    invoke.mockResolvedValueOnce({ ...current,
      items: [current.items[0], { ...current.items[1], ...change }] });
    await act(async () => { fireEvent.click(byId("read")); });
    expect(byId("result")).toHaveTextContent("Could not verify");
    expect(screen.queryByTestId("fleet-login-schedule")).toBeNull();
  }
  for (const change of [{ atMs: 1 }, { available: false }, { credentialGeneration: "5" }, { slotRef: "a".repeat(64) }]) {
    await inspect();
    await schedule();
    invoke.mockResolvedValueOnce({ ...plan, rotation: { ...plan.rotation, ...change } });
    fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
    expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
    expect(screen.queryByTestId("fleet-login-rotation")).toBeNull();
  }
  invoke.mockResolvedValueOnce({ ...current, items: [current.items[0], { ...current.items[1], rotateAtMs: 1 }] });
  await inspect();
  fireEvent.change(byId("choice"), { target: { value: "b".repeat(64) } });
  expect(byId("schedule")).toBeDisabled();
});

it("keeps a missing scheduled replacement cancellable and fences the decision on lock", async () => {
  const { plan } = previewRotation();
  await open();
  invoke.mockResolvedValueOnce({ ...plan, items: [plan.items[0]], unavailable: 1,
    rotation: { ...plan.rotation, available: false } });
  fireEvent.click(byId("read"));
  expect(await screen.findByTestId("fleet-login-rotation")).toHaveTextContent("Revision 4");
  expect(byId("rotation").parentElement).toHaveTextContent("approved replacement is unavailable");
  act(() => setLocale("zh-CN"));
  expect(byId("unschedule")).toHaveTextContent("取消到期轮换");
  fireEvent.click(byId("unschedule"));
  await screen.findByTestId("confirm-dialog-confirm");
  act(() => vault.setState({ transitionPending: true }));
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await act(async () => {});
  expect(responses()).toHaveLength(1);
  expect(screen.queryByTestId("fleet-login")).toBeNull();
});

it("requires an operation receipt for the reviewed action, time and original selection", async () => {
  const { plan } = previewRotation();
  await open();
  for (const change of [{ kind: "cancel" }, { slotRef: "d".repeat(64) }, { atMs: 12 },
    { review: "e".repeat(64) }, undefined]) {
    await inspect();
    await schedule();
    invoke.mockResolvedValueOnce({ ...plan,
      rotationReceipt: change && { ...plan.rotationReceipt, ...change } });
    fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
    expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
    expect(screen.queryByTestId("fleet-login-rotation")).toBeNull();
  }
});
