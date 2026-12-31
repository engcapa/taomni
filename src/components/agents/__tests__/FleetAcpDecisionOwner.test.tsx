import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { acpFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const target = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const command = "orchestration_acp_background";
const calls = () => invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args.request);

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ state: "unlocked", securityEpoch: 9 });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

function invalidate(cause: string) {
  const state = fleet.getState();
  switch (cause) {
    case "refresh":
      fleet.setState({ loading: true });
      fleet.setState({ loading: false });
      break;
    case "subscription":
      fleet.setState({ subscriptionId: "other-subscription" });
      break;
    case "capability":
      fleet.setState({ capabilities: [] });
      fleet.setState({ capabilities: state.capabilities });
      break;
    case "vault":
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
      break;
    case "peer":
      fleet.setState({ acpV2Peer: null });
      fleet.setState({ acpV2Peer: state.acpV2Peer });
      break;
    case "task":
      fleet.setState({ selectedTaskId: "T-142" });
      fleet.setState({ selectedTaskId: target.taskId });
      break;
    case "hidden": {
      const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockRestore();
      document.dispatchEvent(new Event("visibilitychange"));
    }
  }
}

describe.each(["background", "interrupt"])("ACP %s owner", (mode) => {
  const foreground = mode === "interrupt";
  const inspect = foreground ? "fleet-acp-interrupt" : "fleet-acp-inspect";
  const notice = foreground ? "fleet-acp-interrupt-notice" : "fleet-acp-notice";

  async function open() {
    window.history.replaceState({}, "", "/?fleetFixture=acp-" + mode);
    render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
    fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
    return screen.findByTestId(inspect);
  }

  async function review() {
    fireEvent.click(await open());
    if (!foreground) {
      fireEvent.change(await screen.findByTestId("fleet-acp-choice"), { target: { value: "2" } });
      fireEvent.click(screen.getByTestId("fleet-acp-cancel"));
    }
    return screen.findByTestId("confirm-dialog-confirm");
  }

  it.each(["refresh", "subscription", "capability", "vault", "peer", "task", "hidden"])(
    "withdraws an open confirmation across a %s change even if rendering skips it", async (cause) => {
      const old = await review();
      await act(async () => { invalidate(cause); });
      expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
      expect(screen.queryByTestId("fleet-acp-choice")).toBeNull();
      await act(async () => { fireEvent.click(old); });
      expect(calls()).toHaveLength(1);
      expect(screen.getByTestId(inspect)).toBeEnabled();
    });

  if (!foreground) it("rejects a click on the previous subscription before React removes the selection", async () => {
    fireEvent.click(await open());
    fireEvent.change(await screen.findByTestId("fleet-acp-choice"), { target: { value: "2" } });
    const cancel = screen.getByTestId("fleet-acp-cancel");
    await act(async () => {
      invalidate("subscription");
      cancel.click();
    });
    expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
    expect(screen.queryByTestId("fleet-acp-choice")).toBeNull();
    expect(calls()).toHaveLength(1);
    fireEvent.click(screen.getByTestId(inspect));
    expect(await screen.findByTestId("fleet-acp-choice")).toHaveValue("");
    expect(calls()).toHaveLength(2);
  });

  it("requires the original subscription and an initialized, unlocked Vault", async () => {
    await open();
    const { subscriptionId } = fleet.getState();
    act(() => fleet.setState({ subscriptionId: null }));
    expect(screen.queryByTestId(inspect)).toBeNull();
    act(() => {
      fleet.setState({ subscriptionId });
      vault.setState({ state: "empty" });
    });
    expect(screen.queryByTestId(inspect)).toBeNull();
    expect(calls()).toHaveLength(0);
  });

  it("cannot release a late preview across a hide and show", async () => {
    const button = await open();
    let resolve!: (reply: unknown) => void;
    invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
    fireEvent.click(button);
    act(() => invalidate("hidden"));
    await act(async () => resolve(foreground
      ? { ...target, status: "running", review: "80000000-0000-4000-8000-000000000001", expiresAtMs: Date.now() + 1000 }
      : acpFixture({ request: target }, target.generation)));
    expect(screen.queryByTestId("fleet-acp-choice")).toBeNull();
    expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
    expect(screen.getByTestId(inspect)).toBeEnabled();
    expect(calls()).toHaveLength(1);
  });

  it("does not replay or acknowledge an already submitted request after withdrawal", async () => {
    const confirm = await review();
    let resolve!: (reply: unknown) => void;
    invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
    await act(async () => { fireEvent.click(confirm); });
    expect(calls()).toHaveLength(2);
    const { ordinal, review: token } = calls()[1].answer;
    act(() => invalidate("hidden"));
    await act(async () => resolve({
      ...target, status: "sent", ordinal, kind: foreground ? "foreground" : "subagent", review: token,
      operationId: "80000000-0000-4000-8000-000000000002",
    }));
    expect(screen.getByTestId(notice)).toHaveTextContent("could not be confirmed");
    expect(screen.queryByTestId("fleet-acp-choice")).toBeNull();
    expect(screen.getByTestId("fleet-task-stop")).toBeEnabled();
    if (foreground) expect(screen.getByTestId(inspect)).toBeDisabled();
    expect(calls()).toHaveLength(2);
  });
});
