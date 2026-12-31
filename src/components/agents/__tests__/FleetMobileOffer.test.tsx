import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { mobileStub } from "../../../stubs/mobileStub";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalLocale = getLocale();
const originalUrl = location.href;
const phone = "preview-trusted-phone";
const item = (name: string) => screen.getByTestId("fleet-transfer-" + name);
const find = (name: string) => screen.findByTestId("fleet-transfer-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-transfer-" + name)).toBeNull();
const press = (name: string) => fireEvent.click(item(name));
const choose = () => fireEvent.change(item("device"), { target: { value: phone } });
const decisions = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "handover.decide" ? [args.request.params] : []);

function send(cmd: string, args?: Record<string, unknown>) {
  return cmd === "mobile_status" ? mobileStub(cmd, args) : invokeOrchestration(cmd, args);
}

beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(send);
});

afterEach(() => {
  cleanup();
  setLocale(originalLocale);
  history.replaceState(null, "", originalUrl);
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

async function open(scenario = "review") {
  history.replaceState(null, "", "/?fleetFixture=run-tools&phoneOffer=" + scenario);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  await find("device");
}

async function pending(scenario = "review") {
  await open(scenario);
  await waitFor(() => expect(item("device")).toHaveTextContent("QA paired phone"));
  expect(item("device")).not.toHaveTextContent("QA observer");
  expect(item("offer")).toBeDisabled();
  choose();
  expect(item("offer")).toBeEnabled();
  press("offer");
  await find("withdraw");
  await waitFor(() => expect(item("withdraw")).toBeEnabled());
}

it("binds withdrawal to the invitation on screen and clears the device before a new offer", async () => {
  await pending();
  expect(item("receipt")).toHaveTextContent("Waiting for the phone to respond");
  expect(item("device")).toBeDisabled();
  expect(item("offer")).toBeDisabled();
  const run = fleet.getState().runs.find((row) => row.mobileHandover?.direction === "mobile")!;
  const id = run.mobileHandover!.id;
  expect(id).toMatch(/^phone-preview-/);
  const button = item("withdraw");
  button.focus();
  fireEvent.click(button);
  fireEvent.click(button);
  await waitFor(() => expect(item("receipt")).toHaveTextContent("Revoked"));
  expect(decisions()).toEqual([
    { decision: "offer", deviceId: phone, runId: run.id, targetDir: run.projectId },
    { decision: "withdraw", deviceId: phone, runId: run.id, targetDir: run.projectId, id },
  ]);
  expect(item("receipt")).toHaveFocus();
  absent("withdraw");
  expect(item("device")).toHaveValue("");
  expect(item("offer")).toBeDisabled();
  await waitFor(() => expect(item("device")).toBeEnabled());
  choose();
  press("offer");
  await find("withdraw");
  expect(item("receipt")).not.toHaveTextContent(id);
});

it("requires a refresh after an answer won, without changing the original recipient", async () => {
  await pending("answered");
  press("withdraw");
  await screen.findByText(/The invitation could not be confirmed/);
  expect(item("receipt")).not.toHaveTextContent("Revoked");
  await waitFor(() => expect(item("refresh")).toBeEnabled());
  press("refresh");
  await waitFor(() => expect(item("receipt")).toHaveTextContent("Accepted"));
  expect(screen.queryByText(/The invitation could not be confirmed/)).toBeNull();
  absent("withdraw");
  expect(decisions()).toHaveLength(2);
  expect(item("offer")).toBeDisabled();
});

it("reads devices again after a status failure and rejects ambiguous recipient identities", async () => {
  let attempts = 0;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== "mobile_status") return send(cmd, args);
    if (++attempts === 1) throw new Error("disconnected");
    const device = { device_id: phone, label: "Repeated", capabilities: { observe: true, operate: true } };
    return { devices: [device, { ...device, label: "Impostor" }] };
  });
  await open();
  await waitFor(() => expect(item("refresh")).toBeEnabled());
  expect(item("offer")).toBeDisabled();
  press("refresh");
  await waitFor(() => expect(attempts).toBeGreaterThan(1));
  await waitFor(() => expect(item("refresh")).toBeEnabled());
  expect(item("device")).not.toHaveTextContent(/Repeated|Impostor/);
  choose();
  expect(item("offer")).toBeDisabled();
  expect(decisions()).toEqual([]);
});

it("ignores late device status from the previous subscription", async () => {
  let done!: (response: object) => void;
  let deferred = true;
  invoke.mockImplementation((cmd, args) => {
    if (cmd === "mobile_status" && deferred) {
      deferred = false;
      return new Promise((resolve) => { done = resolve; });
    }
    return send(cmd, args);
  });
  await open();
  act(() => fleet.setState({ subscriptionId: "fresh-owner" }));
  await waitFor(() => expect(item("device")).toHaveTextContent("QA paired phone"));
  await act(async () => done({ devices: [{ id: "old", label: "Old", capabilities: { observe: true, operate: true } }] }));
  expect(item("device")).not.toHaveTextContent("Old");
  expect(item("device")).toHaveTextContent("QA paired phone");
  choose();
  expect(item("offer")).toBeEnabled();
  act(() => fleet.setState({ subscriptionId: "new-owner" }));
  expect(item("device")).toHaveValue("");
  expect(item("offer")).toBeDisabled();
});

it.each(["id", "runId", "direction", "state", "reject", "lock"] as const)(
  "never claims a withdrawal after a mismatched or delayed %s result", async (field) => {
    await pending();
    let release!: (result: object) => void;
    invoke.mockImplementation((cmd, args) => {
      if (args?.request?.params?.decision === "withdraw") {
        return new Promise((resolve) => { release = resolve; });
      }
      return send(cmd, args);
    });
    press("withdraw");
    await waitFor(() => expect(item("withdraw")).toBeDisabled());
    const { id, runId } = decisions()[1];
    const result = { id, runId, direction: "mobile", state: "revoked" };
    const step = field === "reject" ? { ok: false, error: { messageKey: "orch.error.handoverStale" } }
      : { ok: true, result: field === "lock" ? result : { ...result, [field]: "different" } };
    if (field === "lock") {
      act(() => vault.setState({ state: "locked", securityEpoch: vault.getState().securityEpoch + 1 }));
    }
    await act(async () => release(step));
    if (field === "lock") {
      absent("receipt");
      absent("withdraw");
    } else {
      await screen.findByText(/The invitation could not be confirmed/);
      expect(item("receipt")).toHaveTextContent("Waiting for the phone to respond");
    }
    expect(screen.queryByText("Phone invitation withdrawn.")).toBeNull();
    expect(decisions()).toHaveLength(2);
  },
);

it("expires a pending offer while the panel stays open and never sends a late decision", async () => {
  await pending();
  act(() => fleet.setState(({ runs }) => ({
    runs: runs.map((run) => run.mobileHandover
      ? { ...run, mobileHandover: { ...run.mobileHandover, expires: Date.now() + 100 } } : run),
  })));
  await waitFor(() => expect(item("receipt")).toHaveTextContent("Expired"));
  absent("withdraw");
  expect(decisions()).toHaveLength(1);
});
