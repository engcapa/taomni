import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { validIsolation } from "../../../lib/orchestration/isolationReport";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetAgentCapabilities } from "../FleetAgentCapabilities";

type Request = { requestId: string; command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));
beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState({ ...fleet.getInitialState(), subscriptionId: "current", capabilities: ["run.tools"] }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(cleanup);

it("invalidates catalog rows and busy state when the profile generation changes", async () => {
  let resolveOld!: (value: unknown) => void;
  const oldCatalog = new Promise<unknown>((resolve) => { resolveOld = resolve; });
  let calls = 0;
  let firstId = "";
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request as Request | undefined;
    if (request?.command === "agent.catalog") {
      calls++;
      if (calls === 1) { firstId = request.requestId; return oldCatalog; }
      return { ok: true, requestId: request.requestId, result: { agents: [{ id: "n", name: "New profile adapter", tier: "tier1", transport: "builtin", support: "unverified", executionBoundary: "not_dispatchable" }] } };
    }
    if (request?.command === "platform.probe") return { ok: true, requestId: request.requestId, result: { probe: {
      platform: "linux", evidenceVersion: "probe.test", processTreeControl: "unverified", filesystemSandbox: "unverified", networkIsolation: "unsupported",
    } } };
    return invokeOrchestration(cmd, args);
  });
  fleet.setState({ generation: "catalog-old", connected: true });
  render(<FleetAgentCapabilities selected="Codex" />);
  fireEvent.click(screen.getByTestId("fleet-catalog-check"));
  await waitFor(() => expect(calls).toBe(1));
  act(() => fleet.setState({ generation: "catalog-new" }));
  await waitFor(() => expect(screen.getByTestId("fleet-catalog-check")).toBeEnabled());
  fireEvent.click(screen.getByTestId("fleet-catalog-check"));
  expect(await screen.findByText("New profile adapter")).toBeVisible();
  await act(async () => { resolveOld({ ok: true, requestId: firstId, result: { agents: [{ id: "o", name: "Old profile adapter", tier: "tier3", transport: "pty", support: "unverified" }] } }); });
  expect(screen.queryByText("Old profile adapter")).not.toBeInTheDocument();
  expect(screen.getByText("New profile adapter")).toBeVisible();
});

it("clears catalog on disconnect even if the profile generation does not change", async () => {
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request as Request | undefined;
    if (request?.command === "agent.catalog") return { ok: true, requestId: request.requestId, result: { agents: [
      { id: "c", name: "Old Core adapter", tier: "tier1", transport: "json_rpc", support: "supported" },
    ] } };
    if (request?.command === "platform.probe") return { ok: true, requestId: request.requestId, result: { probe: {
      platform: "linux", evidenceVersion: "probe.test", processTreeControl: "unverified", filesystemSandbox: "unverified", networkIsolation: "unsupported",
    } } };
    return invokeOrchestration(cmd, args);
  });
  fleet.setState({ generation: "same-profile", connected: true });
  render(<FleetAgentCapabilities selected="Codex" />);
  fireEvent.click(screen.getByTestId("fleet-catalog-check"));
  expect(await screen.findByText("Old Core adapter")).toBeVisible();
  expect(screen.getByTestId("fleet-catalog-rows")).toHaveTextContent("Not dispatchable");
  expect(screen.getByTestId("fleet-catalog-rows")).toHaveTextContent("Execution limit not declared");
  expect(screen.getByTestId("fleet-catalog-rows")).not.toHaveTextContent("Requires managed isolation and credentials");
  act(() => fleet.setState({ connected: false }));
  expect(screen.queryByTestId("fleet-catalog")).not.toBeInTheDocument();
  expect(screen.getByTestId("fleet-catalog-check")).toBeDisabled();
  act(() => fleet.setState({ connected: true }));
  expect(screen.queryByTestId("fleet-catalog")).not.toBeInTheDocument();
  expect(screen.getByTestId("fleet-catalog-check")).toBeEnabled();
});

it("separates LPAC helper evidence from external provider admission and rejects inconsistent results", async () => {
  const probe = { platform: "windows-x86_64", evidenceVersion: "windows.lpac.v1",
    processTreeControl: "unverified", filesystemSandbox: "unverified", networkIsolation: "unverified" };
  const proof = { kind: "windows.lpac.v1", job: true, restrictedToken: true, allowedRead: true,
    deniedRead: true, deniedWrite: true, deniedLoopback: true, cleaned: true, complete: true };
  let report = { probe, helper: proof };
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request as Request | undefined;
    if (request?.command === "agent.catalog") return { ok: true, requestId: request.requestId, result: { agents: [
      { id: "codex", name: "Codex", tier: "tier1", transport: "json_rpc", support: "supported", executionBoundary: "managed_prerequisites" },
    ] } };
    if (request?.command === "platform.probe") return { ok: true, requestId: request.requestId, result: report };
    return invokeOrchestration(cmd, args);
  });
  fleet.setState({ generation: "windows", connected: true });
  render(<FleetAgentCapabilities selected="Codex" />);
  const click = () => fireEvent.click(screen.getByTestId("fleet-catalog-check"));
  click();
  expect(await screen.findByTestId("fleet-container-check")).toHaveTextContent("Windows helper checks passed");
  expect(screen.getByTestId("fleet-container-check")).toHaveTextContent("External providers remain disabled");
  expect(screen.getByTestId("fleet-catalog-rows")).toHaveTextContent("Requires managed isolation and credentials");
  click();
  for (const invalid of [
    { probe, helper: { ...proof, deniedRead: false } },
    { probe, helper: { ...proof, deniedLoopback: false } },
    { probe, helper: { ...proof, cleaned: false } },
    { probe: { ...probe, filesystemSandbox: "supported" }, helper: proof },
  ]) {
    report = invalid;
    click();
    await screen.findByRole("alert");
    expect(screen.queryByTestId("fleet-container-check")).toBeNull();
    click();
  }
  report = { probe, helper: { ...proof, deniedLoopback: false, complete: false } };
  click();
  expect(await screen.findByTestId("fleet-container-check")).toHaveTextContent("Windows helper checks incomplete");
  expect(screen.getByTestId("fleet-container-check")).toHaveTextContent("Host loopback denied");
});

it("shows an incomplete browser fixture and drops it across a Vault transition", async () => {
  const previous = window.location.href;
  const { useVaultStore } = await import("../../../stores/vaultStore");
  const original = useVaultStore.getState();
  try {
    window.history.replaceState({}, "", "/?fleetFixture=lpac-review");
    fleet.setState({ generation: "preview", windowLabel: "main", connected: true });
    render(<FleetAgentCapabilities selected="Claude Code" />);
    const button = screen.getByTestId("fleet-catalog-check");
    fireEvent.click(button);
    expect(await screen.findByTestId("fleet-container-check")).toHaveTextContent("Windows helper checks incomplete");
    act(() => useVaultStore.setState({ transitionPending: true }));
    expect(button).toBeDisabled();
    expect(screen.queryByTestId("fleet-container-check")).toBeNull();
  } finally {
    window.history.replaceState({}, "", previous);
    act(() => useVaultStore.setState(original, true));
  }
});

it("does not mix a signed macOS helper, Windows checks or general provider support", async () => {
  const kind = "macos.app-sandbox.v1" as const;
  const probe = { platform: "macos", evidenceVersion: kind, processTreeControl: "unverified",
    filesystemSandbox: "unverified", networkIsolation: "unverified" } as const;
  const helper = { kind, processGroup: true, sandbox: true, allowedRead: true, deniedRead: true,
    deniedWrite: true, deniedLoopback: true, cleaned: true, complete: true };
  expect(validIsolation({ probe, helper })).toBe(true);
  expect(validIsolation({ probe, helper: { ...helper, sandbox: false } })).toBe(false);
  expect(validIsolation({ probe: { ...probe, platform: "windows-x86_64" }, helper })).toBe(false);
  const mixed = { ...helper, job: true };
  expect(validIsolation({ probe, helper: mixed })).toBe(false);
  const previous = window.location.href;
  try {
    window.history.replaceState({}, "", "/?fleetFixture=sandbox-review");
    fleet.setState({ generation: "preview", windowLabel: "main", connected: true });
    render(<FleetAgentCapabilities selected="Claude Code" />);
    fireEvent.click(screen.getByTestId("fleet-catalog-check"));
    const message = await screen.findByTestId("fleet-container-check");
    expect(message).toHaveTextContent("macOS helper checks incomplete");
    expect(message).toHaveTextContent("External providers remain disabled on macOS");
    expect(message).not.toHaveTextContent("Windows");
  } finally {
    window.history.replaceState({}, "", previous);
  }
});
