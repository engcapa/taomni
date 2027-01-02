import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetRetention } from "../FleetRetention";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const originalUrl = window.location.href;
const originalLocale = getLocale();
const runId = "run-billing-1";
const id = (suffix: string) => screen.getByTestId("fleet-retention-" + suffix);
const change = (field: string, value: string) => fireEvent.change(id(field), { target: { value } });
const click = async (field: string) => { await act(async () => { id(field).click(); }); };
const requests = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.retention" ? [args.request] : []);
const defaults = { auditDays: 90, usageDays: 92, contentDays: 30 };
const custom = { ...defaults, usageDays: 730 };

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run");
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  await fleet.getState().refresh();
  fleet.setState({ selectedTaskId: "T-141" });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(originalLocale);
  window.history.replaceState({}, "", originalUrl);
});

async function open() {
  render(<FleetRetention runId={runId} generation={fleet.getState().generation} />);
  await click("preview");
  change("mode", "custom");
}

it("R2711 extends only usage retention and requires another review for the unchanged eligible row", async () => {
  await open();
  expect(id("audit-days")).toHaveDisplayValue("90");
  expect(id("usage-days")).toHaveDisplayValue("92");
  expect(id("content-days")).toHaveDisplayValue("30");
  expect(id("confirm")).toBeDisabled();
  change("usage-days", "730");
  expect(id("proposed")).toHaveTextContent("Audit 90 days, usage 730 days, content 30 days");
  expect(id("modal")).toHaveTextContent("entire profile");
  expect(id("apply")).toBeDisabled();
  fireEvent.click(id("confirm"));
  await click("apply");
  expect(id("status")).toHaveTextContent("Retention policy saved");
  const previewIndex = invoke.mock.calls.findIndex(([cmd, args]) =>
    cmd === "orchestration_request" && args.request.command === "run.retention");
  const preview = await invoke.mock.results[previewIndex].value;
  expect(requests().map((request) => request.params)).toEqual([
    { runId, generation: fleet.getState().generation, mode: "preview" },
    { runId, generation: fleet.getState().generation, mode: "policy", previewId: preview.result.previewId, confirm: true, policy: custom },
  ]);
  await click("preview");
  expect(id("impact")).toHaveTextContent("Eligible items: 1");
  expect(id("confirm")).not.toBeChecked();
  expect(id("mode")).toHaveValue("apply");
  change("mode", "custom");
  expect(id("usage-days")).toHaveDisplayValue("730");
  expect(id("confirm")).toBeDisabled();
});

it("R2712 requires canonical whole days within each independent range and clears prior consent", async () => {
  await open();
  change("usage-days", "730");
  for (const [field, values, reset] of [
    ["audit-days", ["89", "90.0", "9e1", " 90", "090", "+90", "90 ", "９０"], "90"],
    ["usage-days", ["", "0", "-92", "91", "3651", "36500"], "730"],
    ["content-days", ["29", "3651", "30abc"], "30"],
  ] as const) {
    for (const value of values) {
      fireEvent.click(id("confirm"));
      expect(id("apply")).toBeEnabled();
      change(field, value);
      expect(id(field)).toHaveAttribute("aria-invalid", "true");
      expect(id("confirm")).not.toBeChecked();
      expect(id("confirm")).toBeDisabled();
      expect(id("apply")).toBeDisabled();
      change(field, reset);
      expect(id("apply")).toBeDisabled();
    }
  }
  expect(requests()).toHaveLength(1);
  for (const field of ["audit-days", "usage-days", "content-days"]) change(field, "3650");
  fireEvent.click(id("confirm"));
  await click("apply");
  expect(requests()[1].params.policy).toEqual({ auditDays: 3650, usageDays: 3650, contentDays: 3650 });
});

it("R2712 bounds out-of-range whole days on blur and flags the adjustment before consent", async () => {
  await open();
  change("usage-days", "120");
  fireEvent.click(id("confirm"));
  change("audit-days", "89");
  expect(id("confirm")).toBeDisabled();
  fireEvent.blur(id("audit-days"));
  expect(id("audit-days")).toHaveDisplayValue("90");
  expect(id("proposed")).toHaveTextContent("adjusted");
  expect(id("confirm")).not.toBeChecked();
  expect(id("apply")).toBeDisabled();
  change("usage-days", "36501");
  fireEvent.blur(id("usage-days"));
  expect(id("usage-days")).toHaveDisplayValue("3650");
  expect(id("apply")).toBeDisabled();
  change("content-days", "5e1");
  fireEvent.blur(id("content-days"));
  expect(id("confirm")).toBeDisabled();
  expect(requests()).toHaveLength(1);
});

it("R2713 explains shorter periods in Chinese and discards the draft on mode change or cancellation", async () => {
  setLocale("zh-CN");
  await open();
  change("mode", "annual");
  fireEvent.click(id("confirm"));
  await click("apply");
  await click("preview");
  change("mode", "custom");
  expect(id("content-days")).toHaveDisplayValue("365");
  change("content-days", "30");
  expect(id("proposed")).toHaveTextContent("缩短");
  expect(id("proposed")).toHaveTextContent("内容归档后保留 30 天");
  fireEvent.click(id("confirm"));
  change("content-days", "180");
  expect(id("confirm")).not.toBeChecked();
  fireEvent.click(id("confirm"));
  change("mode", "default");
  expect(id("confirm")).not.toBeChecked();
  change("mode", "custom");
  expect(id("content-days")).toHaveDisplayValue("365");
  change("content-days", "30");
  fireEvent.click(id("confirm"));
  await click("cancel");
  await click("preview");
  change("mode", "custom");
  expect(id("content-days")).toHaveDisplayValue("365");
  expect(id("confirm")).not.toBeChecked();
  expect(requests().map(({ params }) => params.mode)).toEqual(["preview", "policy", "preview", "preview"]);
});

it.each(["Vault", "generation", "selection", "expiry", "rollback"])("R2714 rejects a previous policy after %s", async (reason) => {
  await open();
  change("usage-days", "730");
  fireEvent.click(id("confirm"));
  const button = id("apply");
  const current = fleet.getState();
  await act(async () => {
    if (reason === "Vault") {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    } else if (reason === "generation") {
      fleet.setState({ generation: "replacement" });
      fleet.setState({ generation: current.generation });
    } else if (reason === "selection") {
      fleet.setState({ selectedTaskId: "T-142" });
      fleet.setState({ selectedTaskId: current.selectedTaskId });
    } else {
      vi.spyOn(Date, "now").mockReturnValue(Date.now() + (reason === "expiry" ? 310000 : -310000));
    }
    button.click();
  });
  expect(screen.queryByTestId("fleet-retention-modal")).toBeNull();
  expect(requests()).toHaveLength(1);
});

it.each(["policy", "run", "request", "removed", "unknown"])("R2715 rejects an inconsistent %s receipt and never retries", async (reason) => {
  await open();
  change("usage-days", "730");
  fireEvent.click(id("confirm"));
  invoke.mockImplementationOnce(async (_cmd, { request }) => ({
    ok: true, requestId: reason === "request" ? "other" : request.requestId,
    result: { runId: reason === "run" ? "other" : runId, mode: "policy", expired: reason === "removed" ? 1 : 0,
      policy: reason === "policy" ? defaults : custom, ...(reason === "unknown" ? { raw: "private-value" } : {}) },
  }));
  await click("apply");
  expect(id("status")).toHaveTextContent("could not be confirmed");
  expect(document.body).not.toHaveTextContent("private-value");
  expect(requests().map(({ params }) => params.mode)).toEqual(["preview", "policy"]);
});

it("R2714 cannot overwrite a policy after a second preview replaced the original ticket", async () => {
  await open();
  change("usage-days", "730");
  fireEvent.click(id("confirm"));
  // A separate client takes the existing single writer slot.
  const result = await invokeOrchestration<{ ok: boolean }>("orchestration_request",
    { request: { ...requests()[0], requestId: "retention-" + crypto.randomUUID() } });
  expect(result.ok).toBe(true);
  await click("apply");
  expect(id("status")).toHaveTextContent("could not be confirmed");
  await click("preview");
  change("mode", "custom");
  expect(id("usage-days")).toHaveDisplayValue("92");
  expect(id("confirm")).toBeDisabled();
  expect(requests().map(({ params }) => params.mode)).toEqual(["preview", "policy", "preview"]);
});

it("R2715 ignores late approval after a Vault change and never submits twice", async () => {
  await open();
  change("usage-days", "730");
  fireEvent.click(id("confirm"));
  let finish!: () => void;
  invoke.mockImplementationOnce((_cmd, { request }) => new Promise((resolve) => {
    finish = () => resolve({
      ok: true, requestId: request.requestId, result: { runId, mode: "policy", expired: 0, policy: custom },
    });
  }));
  const save = id("apply");
  fireEvent.click(save);
  fireEvent.click(save);
  expect(id("usage-days")).toBeDisabled();
  expect(id("cancel")).toBeDisabled();
  await act(async () => {
    vault.setState({ state: "locked" });
    vault.setState({ state: "unlocked" });
    finish();
  });
  expect(screen.queryByTestId("fleet-retention-modal")).toBeNull();
  expect(screen.queryByTestId("fleet-retention-status")).toBeNull();
  expect(requests().map(({ params }) => params.mode)).toEqual(["preview", "policy"]);
});
