import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { Catalog } from "../../../lib/orchestration/providerAccounts";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { accountFixture } from "../../../stubs/commands/orchestrationAccounts";
import { FleetProviderAccounts } from "../FleetProviderAccounts";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const original = { address: location.href, locale: getLocale() };
const generation = "fixture";
const slotRef = "b".repeat(64);
const review = "c".repeat(64);
const confirm = "confirm-dialog-confirm";
const get = (id: string) => screen.getByTestId("fleet-login-" + id);
const click = (id: string) => fireEvent.click(get(id));
const view = (disabled = false) => <AppDialogProvider><FleetProviderAccounts disabled={disabled} /></AppDialogProvider>;

beforeEach(() => {
  setLocale("en");
  invoke.mockReset();
  fleet.setState({ ...fleet.getInitialState(), connected: true, subscriptionId: "owner", generation,
    capabilities: ["provider.accounts"] }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
});

afterEach(() => {
  cleanup();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", original.address);
  setLocale(original.locale);
  vi.restoreAllMocks();
});

function example(action: "select" | "schedule" | "unschedule") {
  const mode = action === "select" ? "account-review" : "account-rotation";
  window.history.replaceState({}, "", "/?fleetFixture=" + mode);
  const sample = (provider: string) => accountFixture({ request: { provider, generation } }, generation) as Catalog;
  const provider = action === "unschedule" ? "codex" : "claude-code";
  const before = sample(provider);
  const after = { ...sample(provider), review: "d".repeat(64) };
  if (action === "select") {
    after.items = after.items.map((v) => ({ ...v, active: v.slotRef === slotRef }));
  } else {
    Object.assign(after, sample(action === "schedule" ? "codex" : "claude-code"), {
      provider, review: "d".repeat(64), rotationReceipt: {
        kind: action === "schedule" ? "schedule" : "cancel", review, slotRef, atMs: 4102444800000,
      },
    });
  }
  return { before, after };
}

async function prepare(action: "select" | "schedule" | "unschedule") {
  const { before, after } = example(action);
  const mounted = render(view());
  if (action === "unschedule") fireEvent.change(get("provider"), { target: { value: "codex" } });
  invoke.mockResolvedValueOnce(before);
  click("read");
  await screen.findByTestId("fleet-login-active");
  if (action !== "unschedule") fireEvent.change(get("choice"), { target: { value: slotRef } });
  get(action).focus();
  click(action);
  const submit = await screen.findByTestId(confirm);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  return { before, after, submit, mounted };
}

function hideAndReturn() {
  const spy = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  try { document.dispatchEvent(new Event("visibilitychange")); } finally { spy.mockRestore(); }
  document.dispatchEvent(new Event("visibilitychange"));
}

it("does not expose account actions without a live owner subscription", () => {
  fleet.setState({ subscriptionId: null });
  render(view());
  expect(screen.queryByTestId("fleet-login")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
});

it.each(["select", "schedule", "unschedule"] as const)("withdraws %s on hide before any write", async (action) => {
  const { submit } = await prepare(action);
  await act(async () => hideAndReturn());
  expect(screen.queryByTestId(confirm)).toBeNull();
  fireEvent.click(submit);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(get(action)).toBeEnabled();
  click(action);
  expect(await screen.findByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it.each(["subscription", "capability", "vault", "disabled"] as const)(
  "withdraws an open account decision even if %s immediately recovers", async (reason) => {
    const { mounted, submit } = await prepare("select");
    await act(async () => {
      if (reason === "subscription") {
        fleet.setState({ subscriptionId: "other" });
        fleet.setState({ subscriptionId: "owner" });
      } else if (reason === "capability") {
        fleet.setState({ capabilities: [] });
        fleet.setState({ capabilities: ["provider.accounts"] });
      } else if (reason === "vault") {
        vault.setState({ transitionPending: true });
        vault.setState({ transitionPending: false });
      } else {
        mounted.rerender(view(true));
      }
    });
    if (reason === "disabled") mounted.rerender(view());
    expect(screen.queryByTestId(confirm)).toBeNull();
    fireEvent.click(submit);
    expect(invoke).toHaveBeenCalledTimes(1);
  },
);

it("does not reuse confirmation if hidden in the same turn as the confirm click", async () => {
  const { submit } = await prepare("select");
  await act(async () => { fireEvent.click(submit); hideAndReturn(); });
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(get("active")).toHaveTextContent("a".repeat(16));
});

it("discards a late catalog and requires an explicit fresh read", async () => {
  const { before } = example("select");
  render(view());
  let finish!: (value: Catalog) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  click("read");
  await act(async () => { hideAndReturn(); finish(before); });
  expect(screen.queryByTestId("fleet-login-active")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(1);
  invoke.mockResolvedValueOnce(before);
  click("read");
  expect(await screen.findByTestId("fleet-login-active")).toHaveTextContent("a".repeat(16));
});

it.each(["select", "schedule", "unschedule"] as const)(
  "leaves the %s outcome unconfirmed after losing visibility during the write", async (action) => {
    const { submit, before, after } = await prepare(action);
    let finish!: (value: Catalog) => void;
    invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    await act(async () => { fireEvent.click(submit); });
    expect(invoke).toHaveBeenCalledTimes(2);
    await act(async () => { hideAndReturn(); finish(after); });
    expect(get("result")).toHaveTextContent("Change not confirmed");
    expect(screen.queryByTestId("fleet-login-active")).toBeNull();
    expect(invoke).toHaveBeenCalledTimes(2);
    invoke.mockResolvedValueOnce(before);
    click("read");
    expect(await screen.findByTestId("fleet-login-active")).toHaveTextContent("Revision 3");
    expect(invoke).toHaveBeenCalledTimes(3);
  },
);

it.each(["select", "schedule", "unschedule"] as const)(
  "rejects a response for %s carrying an unrelated limit receipt", async (action) => {
    const { submit, after } = await prepare(action);
    invoke.mockResolvedValueOnce({ ...after, recheckReceipt: { slotRef, review, allow: true } });
    fireEvent.click(submit);
    expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
    expect(screen.queryByTestId("fleet-login-active")).toBeNull();
    expect(invoke).toHaveBeenCalledTimes(2);
  },
);

it("requires a plain inventory on read and direct activation", async () => {
  const { before, after } = example("select");
  render(view());
  const rotationReceipt = { kind: "cancel", slotRef, review, atMs: 4102444800000 };
  for (const extra of [{ rotationReceipt }, { recheckReceipt: { slotRef, review, allow: true } }]) {
    invoke.mockResolvedValueOnce({ ...before, ...extra });
    click("read");
    expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Could not verify");
    expect(screen.queryByTestId("fleet-login-active")).toBeNull();
  }
  invoke.mockResolvedValueOnce(before);
  click("read");
  fireEvent.change(await screen.findByTestId("fleet-login-choice"), { target: { value: slotRef } });
  click("select");
  invoke.mockResolvedValueOnce({ ...after, rotationReceipt });
  fireEvent.click(await screen.findByTestId(confirm));
  expect(await screen.findByTestId("fleet-login-result")).toHaveTextContent("Change not confirmed");
  expect(screen.queryByTestId("fleet-login-active")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("does not show a future rotation as scheduled once the original deadline has arrived", async () => {
  const { submit, after } = await prepare("schedule");
  let finish!: (value: Catalog) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  await act(async () => { fireEvent.click(submit); });
  expect(invoke).toHaveBeenCalledTimes(2);
  vi.spyOn(Date, "now").mockReturnValue(after.rotation!.atMs);
  await act(async () => finish(after));
  expect(get("result")).toHaveTextContent("Change not confirmed");
  expect(screen.queryByTestId("fleet-login-rotation")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(2);
});
