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
