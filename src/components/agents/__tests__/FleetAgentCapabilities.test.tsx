import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot } from "../../../lib/orchestration/ipc";
import { validIsolation, type Probe } from "../../../lib/orchestration/isolationReport";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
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
    { probe, helper: { ...proof, approved: true } },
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
  const extra = { ...helper, providerReady: true };
  expect(validIsolation({ probe, helper: extra })).toBe(false);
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

describe("the Linux host check and separate offline session", () => {
  const lang = getLocale();
  const url = location.href;
  const prior = vault.getState();
  const get = (id: string) => screen.getByTestId("fleet-" + id);
  const find = (id: string) => screen.findByTestId("fleet-" + id);
  const missing = (id: string) => expect(screen.queryByTestId("fleet-" + id)).toBeNull();
  const click = (id: string) => fireEvent.click(get(id));
  const linux: Probe = { platform: "linux-x86_64", evidenceVersion: "probe.linux-bwrap.v3",
    filesystemSandbox: "supported", networkIsolation: "supported", processTreeControl: "unverified" };
  const step = (req?: Request) => (req?.params?.clineAcp as { action: string } | undefined)?.action;
  const actions = () => invoke.mock.calls.map(([, args]) => step(args?.request as Request)).filter(Boolean);

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vault.setState(prior, true);
    window.history.replaceState({}, "", url);
    setLocale(lang);
  });

  async function show(probe: Probe, options: { conflict?: string; legacy?: boolean } = {}) {
    setLocale("en");
    window.history.replaceState({}, "", "/?fleetFixture=cline-acp&cline=ok");
    vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
    const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
    fleet.setState({ generation: snap.generation, subscriptionId: snap.subscriptionId, capabilities: snap.capabilities,
      connected: true, newRunOpen: true, windowLabel: "main" });
    invoke.mockImplementation(async (cmd, args) => {
      const req = args?.request as Request | undefined;
      const reply = await invokeOrchestration<Record<string, unknown>>(cmd, args);
      if (req?.command === "agent.catalog" && options.legacy) return { ...reply, result: { agents: [
        { id: "cline", name: "Cline", transport: "pty", tier: "tier3", support: "unverified" },
      ] } };
      if (req?.command !== "platform.probe") return reply;
      if (!step(req)) return { ...reply, result: { probe } };
      return step(req) === options.conflict ? { ...reply, error: { code: "denied", messageKey: "private reason" } } : reply;
    });
    render(<FleetAgentCapabilities selected="Codex" />);
    click("catalog-check");
    expect(await find("catalog-rows")).toHaveTextContent("Cline");
  }

  it.each(["probe.v2", "probe.linux-bwrap.v4", "unrelated"])(
    "will not turn a positive %s claim into an active session", async (evidenceVersion) => {
      await show({ ...linux, evidenceVersion });
      expect(screen.getByRole("alert")).toHaveTextContent("Could not verify host isolation");
      missing("cline-check");
      expect(actions()).toEqual([]);
    });

  it("cannot replace a missing Cline execution limit with a valid active host report", async () => {
    await show(linux, { legacy: true });
    expect(get("catalog")).toHaveTextContent(linux.evidenceVersion);
    expect(get("catalog-rows")).toHaveTextContent("Execution limit not declared");
    missing("cline-check");
    expect(actions()).toEqual([]);
  });

  it.each(["filesystemSandbox", "networkIsolation", "both"])("keeps inspection available without %s", async (field) => {
    if (field === "both") {
      await show({ ...linux, evidenceVersion: "probe.v2", filesystemSandbox: "unverified", networkIsolation: "unverified" });
    } else {
      await show({ ...linux, [field]: "unverified" });
    }
    expect(get("cline-check")).toBeEnabled();
    expect(get("cline-check")).toHaveAccessibleDescription(/You can still inspect the file/);
    click("cline-check");
    expect(await find("cline-open")).toBeDisabled();
    expect(get("cline-plan")).toBeDisabled();
    expect(get("cline-open")).toHaveAccessibleDescription(/filesystem and network isolation/);
    act(() => setLocale("zh-CN"));
    expect(get("cline-check")).toHaveAccessibleDescription(/仍可检查程序文件/);
    expect(get("cline-plan")).toHaveAccessibleDescription(/文件系统和网络隔离/);
    click("cline-open");
    click("cline-cancel");
    await waitFor(() => expect(get("cline-check")).toBeEnabled());
    expect(actions()).toEqual(["review", "cancel"]);
  });

  it("drops an outstanding confirmation synchronously across a hide and return", async () => {
    await show(linux);
    click("cline-check");
    const old = await find("cline-open");
    click("cline-plan");
    act(() => {
      const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
      hidden.mockRestore();
      document.dispatchEvent(new Event("visibilitychange"));
      old.click();
    });
    missing("cline-review");
    expect(actions()).toEqual(["review", "cancel"]);
    click("catalog-check");
    fireEvent.click(await find("cline-check"));
    expect(await find("cline-plan")).not.toBeChecked();
    click("cline-open");
    expect(await find("cline-exit")).toHaveTextContent("exited normally");
    expect(actions()).toEqual(["review", "cancel", "review", "open"]);
  });

  it.each(["review", "open"])("rejects a conflicting success and error on %s", async (phase) => {
    await show(linux, { conflict: phase });
    click("cline-check");
    if (phase === "open") fireEvent.click(await find("cline-open"));
    await waitFor(() => expect(get("cline-status")).toHaveTextContent(
      phase === "open" ? "No matching receipt" : "could not be verified",
    ));
    expect(get("cline-probe")).not.toHaveTextContent("private reason");
    for (const name of ["open", "mode", "load", "digest", "exit"]) missing("cline-" + name);
    expect(actions()).toEqual(phase === "open" ? ["review", "open", "cancel"] : ["review", "cancel"]);
  });
});
