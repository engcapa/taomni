import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetSettingsModal } from "../FleetSettingsModal";

const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => undefined) }));

const show = () => render(<FleetSettingsModal maxConcurrentSlots={3} onSave={vi.fn()} onClose={vi.fn()} />);
const inspect = () => fireEvent.click(screen.getByTestId("fleet-cli-inspect"));
const consent = () => fireEvent.click(screen.getByTestId("fleet-cli-consent"));
const change = () => screen.getByTestId("fleet-cli-change");
const reply = { path: "/app/taomni-cli", shim: "/profile/cli-bin/taomni-cli", revision: "d".repeat(64) };

beforeEach(() => {
  resetOrchestrationStub();
  fleet.setState({ ...fleet.getInitialState(), generation: "g", connected: true }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("binds shortcut changes to the reviewed revision and requires fresh consent on removal", async () => {
  show();
  inspect();
  expect(await screen.findByTestId("fleet-cli-change")).toBeDisabled();
  consent();
  fireEvent.click(change());
  await waitFor(() => expect(change()).toHaveTextContent("Remove shortcut"));
  expect(change()).toBeDisabled();
  expect(invoke).toHaveBeenCalledWith("orchestration_cli", { action: "install", revision: "b".repeat(64) });
  consent();
  fireEvent.click(change());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Shortcut removed");
  expect(change()).toBeDisabled();
  expect(invoke).toHaveBeenCalledWith("orchestration_cli", { action: "remove", revision: "a".repeat(64) });
});

it.each(["temporary", "missing", "foreign"])("protects %s targets", async (state) => {
  show();
  invoke.mockResolvedValueOnce({ ...reply, state, path: state === "missing" ? null : reply.path });
  inspect();
  await screen.findByTestId("fleet-cli-state");
  expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
  expect(screen.queryByTestId("fleet-cli-consent")).toBeNull();
});

it("copies only the displayed path and preserves manual selection on clipboard refusal", async () => {
  const writeText = vi.fn().mockRejectedValueOnce(new Error()).mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  show();
  inspect();
  const copy = await screen.findByTestId("fleet-cli-copy");
  fireEvent.click(copy);
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Copy failed");
  expect(writeText).toHaveBeenCalledWith(screen.getByTestId("fleet-cli-path").textContent);
  fireEvent.click(copy);
  await waitFor(() => expect(screen.getByTestId("fleet-cli-note")).toHaveTextContent("CLI path copied"));
});

it("clears stale or failed reviews and does not accept a late result after a profile change", async () => {
  show();
  inspect();
  await screen.findByTestId("fleet-cli-consent");
  consent();
  invoke.mockRejectedValueOnce(new Error("old revision"));
  fireEvent.click(change());
  expect(await screen.findByTestId("fleet-cli-note")).toHaveTextContent("Unable to verify");
  expect(screen.queryByTestId("fleet-cli-change")).toBeNull();
  let finish!: (value: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  inspect();
  expect(screen.getByTestId("fleet-cli-inspect")).toBeDisabled();
  act(() => fleet.setState({ generation: "next" }));
  await act(async () => finish({ ...reply, state: "available" }));
  expect(screen.queryByTestId("fleet-cli-path")).toBeNull();
  act(() => fleet.setState({ windowLabel: "detached" }));
  expect(screen.queryByTestId("fleet-cli-inspect")).toBeNull();
});

it("checks local mutation history without resending or displaying an external success", async () => {
  show();
  // Settings also loads remote policy and mobile status on mount.
  invoke.mockClear();
  const input = screen.getByTestId("fleet-cli-receipt-id");
  const check = screen.getByTestId("fleet-cli-receipt-check");
  const result = screen.getByTestId("fleet-cli-receipt-status");
  const fill = (value: string) => fireEvent.change(input, { target: { value } });
  fill("bad id");
  expect(input).toHaveAttribute("aria-invalid", "true");
  expect(check).toBeDisabled();
  fill("qa-recorded");
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(result).toHaveTextContent("Core recorded"));
  expect(result).toHaveTextContent("separately");
  fill("qa-waiting");
  expect(result).not.toHaveTextContent("Core recorded");
  fireEvent.click(check);
  await waitFor(() => expect(result).toHaveTextContent("unresolved"));
  fill("unknown");
  fireEvent.click(check);
  await waitFor(() => expect(result).toHaveTextContent("No unique"));
  expect(invoke.mock.calls.map(([name]) => name)).toEqual(Array(3).fill("orchestration_cli_receipt"));
});

it("rejects a receipt for another ID, a changed generation or a missing Vault", async () => {
  show();
  // Settings also loads remote policy and mobile status on mount.
  invoke.mockClear();
  const input = screen.getByTestId("fleet-cli-receipt-id");
  const check = screen.getByTestId("fleet-cli-receipt-check");
  const result = screen.getByTestId("fleet-cli-receipt-status");
  fireEvent.change(input, { target: { value: "qa-recorded" } });
  for (const stale of [{ generation: "other", requestId: "qa-recorded" }, { generation: "g", requestId: "other" }]) {
    invoke.mockResolvedValueOnce({ ...stale, state: "recorded" });
    fireEvent.click(check);
    await waitFor(() => expect(result).toHaveTextContent("Could not verify"));
  }
  invoke.mockRejectedValueOnce(new Error("locked"));
  fireEvent.click(check);
  await waitFor(() => expect(result).toHaveTextContent("Could not verify"));
  let complete!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = resolve; }));
  fireEvent.click(check);
  expect(input).toBeDisabled();
  act(() => fleet.setState({ generation: "changed" }));
  await act(async () => complete({ generation: "g", requestId: "qa-recorded", state: "recorded" }));
  expect(screen.getByTestId("fleet-cli-receipt-status")).toHaveTextContent("last 24 hours");
  expect(screen.getByTestId("fleet-cli-receipt-id")).toHaveValue("");
});
