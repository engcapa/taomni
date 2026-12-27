import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetAgentCapabilities } from "../FleetAgentCapabilities";

type Request = { command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));
beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(cleanup);

it("invalidates catalog rows and busy state when the profile generation changes", async () => {
  let resolveOld!: (value: unknown) => void;
  const oldCatalog = new Promise<unknown>((resolve) => { resolveOld = resolve; });
  let calls = 0;
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request as Request | undefined;
    if (request?.command === "agent.catalog") {
      calls++;
      if (calls === 1) return oldCatalog;
      return { ok: true, result: { agents: [{ id: "n", name: "New profile adapter", tier: "tier1", transport: "builtin", support: "supported", executionBoundary: "local_inspection" }] } };
    }
    if (request?.command === "platform.probe") return { ok: true, result: { probe: {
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
  await act(async () => { resolveOld({ ok: true, result: { agents: [{ id: "o", name: "Old profile adapter", tier: "tier1", transport: "pty", support: "unverified" }] } }); });
  expect(screen.queryByText("Old profile adapter")).not.toBeInTheDocument();
  expect(screen.getByText("New profile adapter")).toBeVisible();
});

it("clears catalog on disconnect even if the profile generation does not change", async () => {
  invoke.mockImplementation(async (cmd, args) => {
    const request = args?.request as Request | undefined;
    if (request?.command === "agent.catalog") return { ok: true, result: { agents: [
      { id: "c", name: "Old Core adapter", tier: "tier1", transport: "json_rpc", support: "supported" },
    ] } };
    if (request?.command === "platform.probe") return { ok: true, result: { probe: {
      platform: "linux", evidenceVersion: "probe.test", processTreeControl: "unverified", filesystemSandbox: "unverified", networkIsolation: "unsupported",
    } } };
    return invokeOrchestration(cmd, args);
  });
  fleet.setState({ generation: "same-profile", connected: true });
  render(<FleetAgentCapabilities selected="Codex" />);
  fireEvent.click(screen.getByTestId("fleet-catalog-check"));
  expect(await screen.findByText("Old Core adapter")).toBeVisible();
  expect(screen.getByTestId("fleet-catalog")).toHaveTextContent("Requires managed isolation and credentials");
  act(() => fleet.setState({ connected: false }));
  expect(screen.queryByTestId("fleet-catalog")).not.toBeInTheDocument();
  expect(screen.getByTestId("fleet-catalog-check")).toBeDisabled();
  act(() => fleet.setState({ connected: true }));
  expect(screen.queryByTestId("fleet-catalog")).not.toBeInTheDocument();
  expect(screen.getByTestId("fleet-catalog-check")).toBeEnabled();
});
