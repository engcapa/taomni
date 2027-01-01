import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetSettingsModal } from "../FleetSettingsModal";

const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

const cli = (name: string) => screen.getByTestId("fleet-cli-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-cli-" + name)).toBeNull();
const inspect = () => fireEvent.click(cli("inspect"));
const issued = () => invoke.mock.calls.filter(([name]) => name === "orchestration_cli");
const view = () => render(<FleetSettingsModal maxConcurrentSlots={3} onSave={vi.fn()} onClose={vi.fn()} />);

beforeEach(() => {
  resetOrchestrationStub();
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ ...fleet.getInitialState(), generation: "g", subscriptionId: "origin", settingsOpen: true, connected: true }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
});

function interrupt(what: string) {
  if (what === "visibility") {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    hidden.mockRestore();
    document.dispatchEvent(new Event("visibilitychange"));
  } else if (what === "vault" || what === "initialization") {
    const before = vault.getState();
    vault.setState(what === "vault" ? { transitionPending: true } : { state: "empty" });
    vault.setState(before, true);
  } else {
    const before = fleet.getState();
    if (what === "window") fleet.setState({ windowLabel: "other" });
    if (what === "subscription") fleet.setState({ subscriptionId: "different" });
    if (what === "settings") fleet.setState({ settingsOpen: false });
    if (what === "connection") fleet.setState({ connected: false });
    fleet.setState(before, true);
  }
}

async function ready() {
  view();
  inspect();
  await screen.findByTestId("fleet-cli-consent");
  fireEvent.click(cli("consent"));
  expect(cli("change")).toBeEnabled();
}

it.each(["visibility", "vault", "initialization", "window", "subscription", "settings", "connection"])(
  "discards shortcut consent and local comparison drafts after a brief change of %s", async (kind) => {
    await ready();
    fireEvent.change(cli("artifact-input"), { target: { value: "c".repeat(64) } });
    fireEvent.change(cli("pair-input"), { target: { value: "private input" } });
    fireEvent.change(cli("receipt-id"), { target: { value: "personal-receipt" } });
    const old = cli("change");
    act(() => {
      interrupt(kind);
      old.click();
    });
    expect(issued()).toHaveLength(1);
    for (const name of ["change", "path", "shim", "copy", "artifact-input", "pair-input"]) absent(name);
    expect(cli("receipt-id")).toHaveValue("");
    inspect();
    expect(await screen.findByTestId("fleet-cli-consent")).not.toBeChecked();
    expect(cli("change")).toBeDisabled();
    expect(cli("artifact-input")).toHaveValue("");
    expect(cli("pair-input")).toHaveValue("");
  },
);

it("keeps ordinary progress updates independent from CLI inspection", async () => {
  await ready();
  act(() => fleet.setState({ watermarkSeq: "4", syncedAt: Date.now() }));
  expect(cli("change")).toBeEnabled();
  fireEvent.click(cli("change"));
  await waitFor(() => expect(cli("change")).toHaveTextContent("Remove shortcut"));
  expect(issued()).toHaveLength(2);
});

it("does not copy a withdrawn path even if visibility has already returned", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  await ready();
  const copy = cli("copy");
  act(() => {
    interrupt("visibility");
    copy.click();
  });
  expect(writeText).not.toHaveBeenCalled();
  absent("path");
  absent("note");
});

it.each(["inspect", "install", "fingerprint"])("settles a pending %s only once without redisplaying its result", async (name) => {
  if (name === "inspect") view();
  else await ready();
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await gate;
    return invokeOrchestration(cmd, args);
  });
  fireEvent.click(cli(name === "fingerprint" ? "artifact-check" : name === "install" ? "change" : "inspect"));
  const count = issued().length;
  act(() => interrupt("vault"));
  const disabled = cli("inspect").matches(":disabled");
  await act(async () => { finish(); await gate; });
  expect(disabled).toBe(true);
  expect(issued()).toHaveLength(count);
  expect(cli("inspect")).toBeEnabled();
  for (const control of ["path", "artifact-digest", "change", "consent", "note"]) absent(control);
  inspect();
  expect(await screen.findByTestId("fleet-cli-change")).toHaveTextContent(name === "install" ? "Remove shortcut" : "Create shortcut");
  expect(cli("consent")).not.toBeChecked();
});

it("requires a new history request after a transient subscription change", async () => {
  view();
  fireEvent.change(cli("receipt-id"), { target: { value: "qa-recorded" } });
  let complete!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { complete = resolve; }));
  fireEvent.click(cli("receipt-check"));
  act(() => interrupt("subscription"));
  await act(async () => complete({ generation: "g", requestId: "qa-recorded", state: "recorded" }));
  expect(cli("receipt-id")).toHaveValue("");
  expect(cli("receipt-status")).toHaveTextContent("last 24 hours");
  expect(cli("receipt-check")).toBeDisabled();
  expect(invoke.mock.calls.filter(([name]) => name === "orchestration_cli_receipt")).toHaveLength(1);
});

it("rejects unexpected history fields instead of treating them as a local mutation receipt", async () => {
  view();
  fireEvent.change(cli("receipt-id"), { target: { value: "qa-recorded" } });
  invoke.mockResolvedValueOnce({ generation: "g", requestId: "qa-recorded", state: "recorded", path: "/private" });
  fireEvent.click(cli("receipt-check"));
  await waitFor(() => expect(cli("receipt-status")).toHaveTextContent("Could not verify"));
});

it.each(["path", "shim", "revision"])("withholds install success after substituting the %s", async (kind) => {
  await ready();
  const result = await invokeOrchestration<Record<string, unknown>>("orchestration_cli", { action: "inspect", revision: null });
  const replacement = kind === "revision" ? {} : { [kind]: "/unexpected/taomni-cli", revision: "a".repeat(64) };
  invoke.mockResolvedValueOnce({ ...result, ...replacement, state: "installed" });
  fireEvent.click(cli("change"));
  await waitFor(() => expect(cli("inspect")).toBeEnabled());
  absent("path");
  absent("change");
  expect(cli("note")).toHaveTextContent("Unable to verify");
});

it.each(["\r", "\n", "\u202e", "\u2028"])("rejects ambiguous CLI path text %j", async (marker) => {
  view();
  const result = await invokeOrchestration<Record<string, unknown>>("orchestration_cli", { action: "inspect", revision: null });
  for (const field of ["path", "shim"]) {
    invoke.mockResolvedValueOnce({ ...result, [field]: "/preview/" + marker + "taomni-cli" });
    inspect();
    await waitFor(() => expect(cli("inspect")).toBeEnabled());
    absent("copy");
    absent("change");
    expect(cli("note")).toHaveTextContent("Unable to verify");
  }
});

it("keeps inspection unavailable while locked and permits a fresh review after unlock", async () => {
  await ready();
  act(() => vault.setState({ state: "locked", requiresUnlock: true }));
  for (const control of ["inspect", "receipt-id", "path", "consent"]) absent(control);
  // Unlocking also refreshes module availability. Keep this fixture in
  // the same profile while delaying its replacement subscription.
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") {
      await gate;
      const snapshot = await invokeOrchestration<Record<string, unknown>>(cmd, args);
      return { ...snapshot, generation: "g", subscriptionId: "resumed", windowLabel: "main" };
    }
    return invokeOrchestration(cmd, args);
  });
  act(() => vault.setState({ state: "unlocked", requiresUnlock: false, securityEpoch: 12 }));
  expect(vault.getState()).toMatchObject({ state: "unlocked", transitionPending: false, requiresUnlock: false });
  expect(fleet.getState()).toMatchObject({ loading: true, subscriptionId: "origin" });
  absent("inspect");
  await act(async () => { resume(); await gate; });
  await waitFor(() => expect(fleet.getState()).toMatchObject({
    generation: "g", connected: true, loading: false, settingsOpen: true, newRunOpen: false,
    subscriptionId: "resumed", windowLabel: "main",
  }));
  expect(cli("inspect")).toBeEnabled();
  absent("path");
  expect(issued()).toHaveLength(1);
  inspect();
  expect(await screen.findByTestId("fleet-cli-consent")).not.toBeChecked();
  expect(issued()).toHaveLength(2);
});
