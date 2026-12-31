import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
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

const original = window.location.href;
const locale = getLocale();
const view = "/?fleetFixture=acp-recovery&backgroundResume=1&backgroundTreeResume=1&backgroundTreeHistoryResume=1&retiredChildren=1";
const control = (name: string) => screen.getByTestId("fleet-acp-" + name);
const query = (name: string) => screen.queryByTestId("fleet-acp-" + name);
const calls = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_acp_background");

beforeEach(async () => {
  window.history.replaceState({}, "", view);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked" });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-142"));
  await screen.findByTestId("fleet-acp-inspect");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", original);
});

async function inspect() {
  fireEvent.click(control("inspect"));
  await screen.findByTestId("fleet-acp-choice");
}

async function choose() {
  fireEvent.change(control("choice"), { target: { value: "2" } });
  control("cancel").focus();
  fireEvent.click(control("cancel"));
  return screen.findByTestId("confirm-dialog-message");
}

it("shows prior child outcomes separately and only offers the two remaining directly owned controls", async () => {
  expect(control("background-tree")).toHaveTextContent("All child sessions had ended");
  expect(control("background-tree")).toHaveTextContent("Only 2 direct items remained");
  expect(control("tree-history")).toHaveTextContent("Terminals 3 · Tool calls 2 · Child sessions 3");
  expect(control("tree-history")).toHaveTextContent("Direct items 2");
  expect(query("background-history")).toBeNull();
  expect(calls()).toHaveLength(0);
  await inspect();
  expect(control("tree-excluded")).toHaveTextContent("8 completed items are excluded");
  expect(control("tree-review")).not.toHaveTextContent("Child session #");
  expect(within(control("choice")).getAllByRole("option")).toHaveLength(3);
  expect(control("choice")).toHaveTextContent("Terminal #1");
  expect(control("choice")).toHaveTextContent("Tool call #2");
  expect(control("cancel")).toBeDisabled();
  expect(await choose()).toHaveTextContent("Tool call #2");
  const cancel = screen.getByTestId("confirm-dialog-cancel");
  expect(cancel).toHaveFocus();
  await act(async () => { fireEvent.keyDown(cancel, { key: "Escape" }); });
  expect(control("cancel")).toHaveFocus();
  expect(calls()).toHaveLength(1);
  act(() => setLocale("zh-CN"));
  expect(control("background-tree")).toHaveTextContent("仅剩 2 项直属工作");
  expect(control("tree-excluded")).toHaveTextContent("已排除 8 项已结束工作");
});

it.each(["badTree", "badArchive"])("withholds controls on %s and allows a fresh inspection", async (cause) => {
  window.history.replaceState({}, "", view + "&" + cause + "=1");
  await act(async () => { fireEvent.click(control("inspect")); });
  expect(control("notice")).toHaveTextContent("could not be verified");
  expect(query("choice")).toBeNull();
  expect(query("tree-review")).toBeNull();
  window.history.replaceState({}, "", view);
  await inspect();
  expect(control("cancel")).toBeDisabled();
  expect(calls()).toHaveLength(2);
});

it.each(["pair", "scope", "vault", "owner"])("discards an open decision after %s changes", async (cause) => {
  await inspect();
  await choose();
  const old = screen.getByTestId("confirm-dialog-confirm");
  act(() => {
    const peer = fleet.getState().acpV2Peer!;
    if (cause === "pair") fleet.setState({ acpV2Peer: { ...peer, backgroundTreeHistoryResume: undefined } });
    if (cause === "scope") fleet.setState({ acpV2Peer: { ...peer, backgroundHistoryResume: true } });
    if (cause === "owner") fleet.setState({ windowLabel: "other" });
    if (cause === "vault") vault.setState({ transitionPending: true });
  });
  expect(query("inspect")).toBeNull();
  expect(query("tree-review")).toBeNull();
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  await act(async () => { fireEvent.click(old); });
  expect(calls()).toHaveLength(1);
});
