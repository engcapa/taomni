import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import { listWsl, validDistributions, wslPreview, type WslReview } from "../../../lib/orchestration/wslInventory";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const id = (key: string) => screen.getByTestId("fleet-wsl-" + key);
const click = (key: string) => fireEvent.click(id(key));
const calls = () => invoke.mock.calls.filter(([, args]) => args?.request?.params?.action === "wsl.list")
  .map(([, args]) => args.request.params.command);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=wsl-list");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  await screen.findByTestId("fleet-wsl-review");
  expect(calls()).toEqual([]);
}

async function review() {
  id("review").focus();
  click("review");
  const text = await screen.findByTestId("confirm-dialog-message");
  expect(text).toHaveTextContent("64 names");
  expect(text).toHaveTextContent("30 seconds");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
}

it("requires an explicit names-only decision, discards refusals and clears private names with focus restored", async () => {
  await open();
  await review();
  expect(calls()).toEqual([{ type: "review" }]);
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-wsl-status")).toHaveTextContent("cancelled");
  expect(calls().at(-1)).toEqual({ type: "cancel", review: expect.any(String) });
  await waitFor(() => expect(id("review")).toHaveFocus());
  await review();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  const names = await screen.findByTestId("fleet-wsl-names");
  expect(names).toHaveTextContent("Debian-QA");
  expect(names).toHaveTextContent("Ubuntu-QA");
  expect(calls().at(-1)).toEqual({ type: "list", review: expect.any(String), confirmed: true });
  expect(JSON.stringify(fleet.getState())).not.toContain("Ubuntu-QA");
  expect(id("clear")).toHaveFocus();
  click("clear");
  expect(screen.queryByTestId("fleet-wsl-names")).toBeNull();
  expect(id("review")).toHaveFocus();
});

it("cancels a held inventory and cannot display late names after retry or Vault lock", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=wsl-list&wslWait=1");
  await open();
  await review();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(calls().at(-1)?.type).toBe("list"));
  expect(id("review")).toBeDisabled();
  click("cancel");
  expect(id("status")).toHaveTextContent("cancelled");
  expect(calls().at(-1)?.type).toBe("cancel");
  await review();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await screen.findByTestId("fleet-wsl-names");
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-wsl-names")).toBeNull();
  expect(screen.queryByTestId("fleet-wsl-review")).toBeNull();
});

it("withdraws the decision on generation change and never trusts an unscoped capability", async () => {
  await open();
  await review();
  act(() => fleet.setState({ generation: "reopened" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls().map((command) => command.type)).toEqual(["review", "cancel"]);
  const settings = { maxConcurrentSlots: 2, activeSlots: 0, wslInventory: true };
  expect(localCapabilities(["wsl.list"], "extra", settings)).not.toContain("wsl.list");
  expect(localCapabilities(["wsl.list"], "main", { ...settings, wslInventory: false })).not.toContain("wsl.list");
  expect(localCapabilities([], "main", settings)).toContain("wsl.list");
});

it("rejects malformed names, stale confirmations, mismatched tickets and extra platform metadata", async () => {
  expect(validDistributions(["Ubuntu-24.04", "内测 2"])).toBe(true);
  expect(validDistributions([])).toBe(true);
  for (const input of [null, [0], ["-run"], ["name/path"], ["unknown\u200bvalue"], ["X", "x"], ["A".repeat(129)],
    ["Ubuntu..test"], ["ghp_abcdefghijklmnop"], Array.from({ length: 65 }, (_, n) => "D" + n)]) {
    expect(validDistributions(input)).toBe(false);
  }
  const plan: WslReview = { action: "wsl.list", generation: "g", review: crypto.randomUUID(),
    limit: 64, expiresAtMs: Date.now() + 28000 };
  await expect(listWsl({ ...plan, expiresAtMs: Date.now() - 1 })).rejects.toThrow();
  expect(calls()).toEqual([]);
  invoke.mockImplementationOnce(async (_, { request }) => ({ ok: true, requestId: request.requestId, result: { ...plan, limit: 63 } }));
  await expect(wslPreview("g")).rejects.toThrow();
  for (const patch of [{ basePath: "private" }, { generation: "old" }, { review: crypto.randomUUID() }, { distributions: ["X", "X"] }]) {
    invoke.mockImplementationOnce(async (_, { request }) => ({ ok: true, requestId: request.requestId,
      result: { action: plan.action, review: plan.review, generation: "g", expiresAtMs: plan.expiresAtMs,
        distributions: ["A"], ...patch } }));
    await expect(listWsl(plan)).rejects.toThrow();
  }
});
