import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { matches, recheckApplied, type Catalog } from "../../../lib/orchestration/providerAccounts";
import { validLimit } from "../../../lib/orchestration/providerLimit";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { accountFixture } from "../../../stubs/commands/orchestrationAccounts";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { FleetProviderLimit } from "../FleetProviderLimit";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const request = { generation: "browser-stub-gen-1", provider: "claude-code" };
const key = "orchestration_provider_accounts";
const decisions = () => invoke.mock.calls.flatMap(([command, args]) =>
  command === key && args.request.recheck ? [args.request.recheck] : []);
const id = (suffix: string) => screen.getByTestId("fleet-limit-" + suffix);
const catalog = () => accountFixture({ request }, request.generation) as Catalog;

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=account-limits");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-settings-btn"));
  fireEvent.click(await screen.findByTestId("fleet-login-read"));
  await screen.findByTestId("fleet-limit-current");
}

async function ask(target: "arm" | "withdraw") {
  id(target).focus();
  fireEvent.click(id(target));
  await screen.findByTestId("confirm-dialog-message");
}

function approved(before: Catalog): Catalog {
  const row = before.items[0];
  return { ...before, review: "d".repeat(64), items: [
    { ...row, limit: { ...row.limit!, expiresAtMs: Date.now() + 200000, phase: "armed", revision: crypto.randomUUID() } },
    ...before.items.slice(1),
  ], recheckReceipt: { allow: true, review: before.review, slotRef: row.slotRef } };
}

it("keeps provider holds separate, requires a person and drops the prompt on a Vault change", async () => {
  await open();
  expect(id("current")).toHaveTextContent("credit or spending limit");
  fireEvent.change(screen.getByTestId("fleet-login-choice"), { target: { value: "b".repeat(64) } });
  expect(id("choice")).toHaveTextContent("Wait until at least");
  await ask("arm");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("No request is sent now");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(id("arm")).toHaveFocus());
  expect(decisions()).toEqual([]);
  await ask("arm");
  act(() => vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 3 }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(screen.queryByTestId("fleet-login")).toBeNull();
  expect(decisions()).toEqual([]);
});

it("submits a single bound decision, verifies the receipt and refuses a stale withdrawal", async () => {
  const before = catalog();
  const next = approved(before);
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd !== key) return invokeOrchestration(cmd, args);
    if (!args.request.recheck) return before;
    return next;
  });
  await open();
  await ask("arm");
  const confirm = screen.getByTestId("confirm-dialog-confirm");
  fireEvent.click(confirm);
  await screen.findByTestId("fleet-limit-withdraw");
  expect(screen.getByTestId("fleet-login-result")).toHaveTextContent("Review the new request separately");
  expect(decisions()).toEqual([{ review: before.review, slotRef: before.items[0].slotRef, allow: true, confirmed: true }]);
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_model_review")).toHaveLength(0);
  await ask("withdraw");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  await waitFor(() => expect(screen.getByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed"));
  expect(screen.queryByTestId("fleet-limit-current")).toBeNull();
  expect(decisions()[1]).toEqual({ review: next.review, slotRef: next.items[0].slotRef, allow: false, confirmed: true });
});

it("never clears a provider hold by timer and needs a matching source, revision and active account", async () => {
  const before = catalog();
  const after = approved(before);
  const row = before.items[0];
  expect(matches(before, request.generation, "claude-code")).toBe(true);
  expect(recheckApplied(before, after, row, true)).toBe(true);
  expect(recheckApplied(before, after, row, false)).toBe(false);
  expect(recheckApplied(before, { ...after, review: before.review }, row, true)).toBe(false);
  expect(recheckApplied(before, { ...after, items: [{ ...after.items[0], accountAlias: "0".repeat(16) }] }, row, true)).toBe(false);
  expect(recheckApplied(before, { ...after, recheckReceipt: undefined }, row, true)).toBe(false);
  for (const patch of [
    { source: "responses" }, { cause: "quota-exhausted" }, { revision: "" }, { retryAtMs: -1 },
    { expiresAtMs: Date.now() + 500000 }, { privateText: "forbidden" }, { phase: "unblocked" },
  ]) expect(validLimit({ ...row.limit!, ...patch } as typeof row.limit, "claude-code", true)).toBe(false);
  vi.useFakeTimers();
  const callback = vi.fn();
  const waiting = before.items[1].limit!;
  render(<FleetProviderLimit limit={waiting} busy={false} onDecision={callback} />);
  expect(id("current")).toHaveTextContent("Wait until");
  await act(async () => { await vi.advanceTimersByTimeAsync(61000); });
  expect(id("current")).toHaveTextContent("Read the account again");
  expect(screen.queryByTestId("fleet-limit-arm")).toBeNull();
  expect(callback).not.toHaveBeenCalled();
  act(() => setLocale("zh-CN"));
  expect(id("current")).toHaveTextContent("供应商报告请求速率受限");
});

it("identifies a separately chargeable availability check at the actual model review entry point", async () => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-model-read"));
  expect(await screen.findByTestId("fleet-model-availability")).toHaveTextContent("may charge");
  expect(screen.getByTestId("fleet-model-body")).toHaveTextContent("Disposable QA request");
  expect(screen.queryByTestId("fleet-model-allow")).toBeNull();
  expect(screen.queryByTestId("fleet-model-key")).toBeNull();
});

function outage(mode: string) {
  window.history.replaceState({}, "", "/?fleetFixture=account-limits&outage=" + mode);
}

it("retains a separate service interruption alongside the original quota at review and cancellation", async () => {
  outage("quota");
  await open();
  expect(id("current")).toHaveTextContent("credit or spending limit");
  expect(id("current")).toHaveTextContent("HTTP 529");
  expect(id("current")).toHaveTextContent("outcome and cost of that request are unresolved");
  await ask("arm");
  const dialog = screen.getByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("A new availability check can incur a separate charge");
  expect(dialog).toHaveTextContent("cannot settle the earlier request");
  expect(dialog).toHaveTextContent("HTTP 529");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(id("arm")).toHaveFocus());
  act(() => setLocale("zh-CN"));
  expect(id("current")).toHaveTextContent("服务暂时不可用");
  expect(id("current")).toHaveTextContent("该次请求的结果和费用仍待核实");
  expect(id("current")).toHaveTextContent("系统不会重发该请求");
  await ask("arm");
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("新的可用性核验可能单独计费");
  act(() => vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 4 }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(decisions()).toEqual([]);
});

it("keeps an unclassified outage separate from a spending limit while waiting", async () => {
  outage("waiting");
  await open();
  expect(id("current")).toHaveTextContent("HTTP 529");
  expect(id("current")).toHaveTextContent("Wait until at least");
  expect(id("current")).not.toHaveTextContent("credit or spending limit");
  expect(id("current")).not.toHaveTextContent("reason for the provider limit");
  expect(screen.queryByTestId("fleet-limit-arm")).toBeNull();
  expect(screen.queryByTestId("fleet-limit-withdraw")).toBeNull();
  expect(decisions()).toEqual([]);
});

it("verifies the exact endpoint, status and observation on an availability decision", () => {
  outage("review");
  const prior = catalog();
  const after = approved(prior);
  const row = prior.items[0];
  const limit = row.limit!;
  const seenAtMs = limit.observedAtMs;
  expect(recheckApplied(prior, after, row, true)).toBe(true);
  for (const issue of [
    { status: 502, seenAtMs },
    { status: "503", seenAtMs },
    { status: 529, seenAtMs: seenAtMs + 1 },
    { status: 529, seenAtMs: 0 },
    { status: 503, seenAtMs, body: "secret" },
    { status: 503 }, null, [],
  ]) expect(validLimit({ ...limit, outage: issue } as typeof limit, "claude-code", true)).toBe(false);
  for (const provider of ["codex", "google-gemini"]) {
    const source = provider === "codex" ? "responses" : "generateContent";
    expect(validLimit({ ...limit, source }, provider, true)).toBe(false);
    expect(validLimit({ ...limit, source, outage: { status: 503, seenAtMs } }, provider, true)).toBe(true);
  }
  expect(validLimit(limit, "unverified-provider", true)).toBe(false);
  expect(validLimit({ ...limit, retryAtMs: Date.now() + 50_000 }, "claude-code", true)).toBe(false);
  for (const issue of [undefined, { status: 503, seenAtMs }, { status: 529, seenAtMs: seenAtMs - 1 }] as const) {
    const changed = { ...after.items[0].limit! };
    if (issue) changed.outage = issue;
    else delete changed.outage;
    const receipt = { ...after, items: [{ ...after.items[0], limit: changed }, ...after.items.slice(1)] };
    expect(matches(receipt, request.generation, "claude-code")).toBe(true);
    expect(recheckApplied(prior, receipt, row, true)).toBe(false);
  }
});

it("does not accept a replacement outage while an owner confirmation is pending", async () => {
  outage("review");
  const prior = catalog();
  const changed = approved(prior);
  changed.items[0].limit!.outage = { status: 503, seenAtMs: prior.items[0].limit!.observedAtMs };
  invoke.mockImplementation((name, args) => name === key
    ? Promise.resolve(args.request.recheck ? changed : prior)
    : invokeOrchestration(name, args));
  await open();
  await ask("arm");
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
  expect(screen.queryByTestId("fleet-limit-withdraw")).toBeNull();
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_model_review")).toHaveLength(0);
  expect(screen.queryByTestId("fleet-limit-current")).toBeNull();
  expect(decisions()).toHaveLength(1);
});
