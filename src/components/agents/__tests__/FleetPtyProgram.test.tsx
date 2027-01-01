import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { isolationFixture, ptyFixture, ptyPreset } from "../../../stubs/commands/orchestrationAccounts";
import { FleetNewRunModal } from "../FleetNewRunModal";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const url = window.location.href;
const locale = getLocale();
const subscriptionId = "sub-browser-10";
const generation = "test";
const { id, version, peerRef } = ptyPreset;
const target = { generation, subscriptionId, id, version, peerRef };
const response = { ...target, status: "matched" };
const status = () => screen.getByTestId("fleet-pty-program-status");
const check = () => screen.getByTestId("fleet-pty-program-check");
const submit = () => screen.getByTestId("fleet-new-run-submit");
const set = (name: string, value: string) => fireEvent.change(screen.getByTestId("fleet-new-run-" + name), { target: { value } });

function enter() {
  const onSubmit = vi.fn(async (_input: unknown) => true);
  render(<FleetNewRunModal onClose={vi.fn()} onSubmit={onSubmit} />);
  set("project", "sample");
  set("objective", "Describe the public example");
  expect(screen.queryByTestId("fleet-pty-program")).toBeNull();
  set("agent", "pty:aider");
  return onSubmit;
}

beforeEach(() => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=pty-review");
  fleet.setState({ ...fleet.getInitialState(), connected: true, windowLabel: "main", generation,
    subscriptionId, capabilities: ["run.plan"], ptyPresets: [ptyPreset] }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation((_, args) => ptyFixture(args, generation));
});

afterEach(() => {
  cleanup();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
  setLocale(locale);
});

it("allows the existing plan and keeps an optional identity check separate from dispatch", async () => {
  const onSubmit = enter();
  expect(submit()).toBeEnabled();
  expect(invoke).not.toHaveBeenCalled();
  check().focus();
  fireEvent.click(check());
  expect(submit()).toBeDisabled();
  await waitFor(() => expect(status()).toHaveTextContent("Both files matched at the last check"));
  expect(status()).toHaveTextContent("still need to be tested");
  expect(invoke.mock.calls).toEqual([["orchestration_pty_review", {
    request: { generation, subscriptionId, verifyProgram: { id, version, peerRef } },
  }]]);
  expect(onSubmit).not.toHaveBeenCalled();
  expect(submit()).toBeEnabled();
  await act(async () => { fireEvent.click(submit()); });
  expect(onSubmit).toHaveBeenCalledWith(expect.objectContaining({
    leadAgent: "pty:aider", ptyPeerRef: peerRef, allowWrite: false,
  }));
  expect(onSubmit.mock.calls[0][0]).not.toHaveProperty("verifyProgram");
});

it.each([
  ["workerMismatch", "terminal program"], ["cliMismatch", "companion CLI"],
])("prevents dispatch on %s and permits an explicit retry", async (problem, expected) => {
  window.history.replaceState({}, "", "/?fleetFixture=pty-review&program=" + problem);
  const onSubmit = enter();
  fireEvent.click(check());
  await waitFor(() => expect(status()).toHaveTextContent(expected));
  expect(status()).toHaveAttribute("role", "alert");
  expect(submit()).toBeDisabled();
  fireEvent.click(submit());
  expect(onSubmit).not.toHaveBeenCalled();
  window.history.replaceState({}, "", "/?fleetFixture=pty-review");
  fireEvent.click(check());
  await waitFor(() => expect(status()).toHaveTextContent("Both files matched"));
  expect(submit()).toBeEnabled();
});

it("rejects extra data, wrong identity, stale ownership, unknown outcomes and raw IPC errors", async () => {
  enter();
  for (const patch of [{ generation: "old" }, { subscriptionId: "previous" }, { id: "amp" }, { version: "old" },
    { peerRef: "b".repeat(64) }, { path: "/private" }, { status: true }, { status: "supported" }, null]) {
    if (!patch) invoke.mockRejectedValueOnce(new Error("/private"));
    else invoke.mockResolvedValueOnce({ ...response, ...patch });
    fireEvent.click(check());
    await waitFor(() => expect(status()).toHaveTextContent("could not be confirmed"));
    expect(document.body).not.toHaveTextContent("/private");
    expect(submit()).toBeDisabled();
  }
  expect(invoke).toHaveBeenCalledTimes(9);
});

it.each(["subscription", "preset", "lock", "permission", "window", "switch", "disconnect"])(
  "discards a late response after a %s change", async (reason) => {
    let complete!: (value: unknown) => void;
    invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
    enter();
    fireEvent.click(check());
    expect(check()).toHaveAttribute("aria-busy", "true");
    expect(submit()).toBeDisabled();
    fireEvent.click(check());
    expect(invoke).toHaveBeenCalledTimes(1);
    act(() => {
      if (reason === "subscription") fleet.setState({ subscriptionId: "sub-browser-12" });
      if (reason === "preset") fleet.setState({ ptyPresets: [{ ...ptyPreset, version: "1.0-next" }] });
      if (reason === "lock") vault.setState({ requiresUnlock: true });
      if (reason === "permission") fleet.setState({ capabilities: [] });
      if (reason === "window") fleet.setState({ windowLabel: "secondary" });
      if (reason === "disconnect") fleet.setState({ connected: false });
      if (reason === "switch") set("agent", "Claude Code");
    });
    await act(async () => complete(response));
    expect(screen.queryByTestId("fleet-pty-program-status")).toBeNull();
    expect(screen.queryByTestId("fleet-pty-program-check")).toBeNull();
    if (reason !== "switch") expect(submit()).toBeDisabled();
  },
);

it("explains the launch checks before optional verification and keeps permission separate", async () => {
  const submitPlan = enter();
  const notice = screen.getByTestId("fleet-pty-program");
  expect(notice).toHaveTextContent("verified read-only copies");
  expect(notice).toHaveTextContent("private terminal cannot be opened");
  expect(notice).toHaveTextContent("launch stops");
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.click(check());
  await waitFor(() => expect(status()).toHaveTextContent("Both files matched"));
  expect(notice).toHaveTextContent("verified read-only copies");
  expect(status()).toHaveTextContent("still need to be tested");
  expect(submitPlan).not.toHaveBeenCalled();
  set("agent", "Claude Code");
  expect(screen.queryByText(/verified read-only copies/)).toBeNull();
});

it("retains the Chinese launch warning on a failed companion lookup", async () => {
  setLocale("zh-CN");
  invoke.mockResolvedValueOnce({ ...response, status: "cliMismatch" });
  const submitPlan = enter();
  fireEvent.click(check());
  await waitFor(() => expect(status()).toHaveTextContent("无法核验配套 CLI"));
  const notice = screen.getByTestId("fleet-pty-program");
  expect(notice).toHaveTextContent("只读副本");
  expect(notice).toHaveTextContent("无法打开专用终端");
  expect(notice).toHaveTextContent("检查文件后重试");
  expect(submit()).toBeDisabled();
  expect(submitPlan).not.toHaveBeenCalled();
});

it.each(["empty", "window", "permission", "catalog"])("forgets a program selection across same-turn %s recovery", async (reason) => {
  const send = enter();
  fireEvent.click(check());
  await waitFor(() => expect(status()).toHaveTextContent("Both files matched"));
  const button = submit();
  act(() => {
    if (reason === "empty") { vault.setState({ state: "empty" }); vault.setState({ state: "unlocked" }); }
    if (reason === "window") { fleet.setState({ windowLabel: "other" }); fleet.setState({ windowLabel: "main" }); }
    if (reason === "permission") { fleet.setState({ capabilities: [] }); fleet.setState({ capabilities: ["run.plan"] }); }
    if (reason === "catalog") { fleet.setState({ ptyPresets: [] }); fleet.setState({ ptyPresets: [ptyPreset] }); }
    button.click();
  });
  expect(send).not.toHaveBeenCalled();
  expect(screen.queryByTestId("fleet-pty-program-status")).toBeNull();
  expect(submit()).toBeDisabled();
  set("agent", "Claude Code");
  set("agent", "pty:aider");
  expect(submit()).toBeEnabled();
  expect(screen.queryByTestId("fleet-pty-program-status")).toBeNull();
});

it("shows only the independently configured terminal version without probing, sharing or changing the selected lead", async () => {
  fleet.setState({ capabilities: ["run.plan", "run.tools"] });
  invoke.mockImplementation(async (_, { request }) => isolationFixture(request.command, request.requestId));
  const onSubmit = enter();
  fireEvent.click(screen.getByTestId("fleet-catalog-check"));
  const status = await screen.findByTestId("fleet-catalog-status");
  fireEvent.change(status, { target: { value: "program" } });
  const rows = screen.getByTestId("fleet-catalog-rows");
  expect(rows).toHaveTextContent("Aider");
  expect(rows).toHaveTextContent("Protocol unverified");
  expect(rows).toHaveTextContent("Not dispatchable");
  expect(rows).toHaveTextContent("Selected PTY program · 1.0-demo · Approval required");
  expect(rows).not.toHaveTextContent(peerRef);
  expect(rows.querySelector("[aria-current]")).toBeNull();
  expect(screen.getByTestId("fleet-new-run-agent")).toHaveValue("pty:aider");
  expect(invoke.mock.calls.map(([, args]) => args.request.command)).toEqual(["agent.catalog", "platform.probe"]);
  expect(onSubmit).not.toHaveBeenCalled();
  act(() => fleet.setState({ ptyPresets: [] }));
  expect(screen.queryByTestId("fleet-catalog-rows")).toBeNull();
  expect(screen.queryByText(/1\.0-demo/)).toBeNull();
});
