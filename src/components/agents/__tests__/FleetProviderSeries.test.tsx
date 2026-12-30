import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { type Catalog, matches, seriesApplied } from "../../../lib/orchestration/providerAccounts";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { accountFixture } from "../../../stubs/commands/orchestrationAccounts";
import { FleetProviderAccounts } from "../FleetProviderAccounts";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const generation = "fixture";
const address = location.href;
const locale = getLocale();
const capabilities = ["provider.accounts", "provider.nextWindow", "provider.windowSeries"];
const provider = "claude-code";
const get = (id: string) => screen.getByTestId("fleet-login-" + id);
const find = (id: string) => screen.findByTestId("fleet-login-" + id);
const absent = (id: string) => screen.queryByTestId("fleet-login-" + id);
const click = (id: string) => fireEvent.click(get(id));
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));

beforeEach(() => {
  setLocale("en");
  invoke.mockReset();
  window.history.replaceState({}, "", "/?fleetFixture=account-rotation&nextWindow=1&windowSeries=full");
  fleet.setState({ ...fleet.getInitialState(), capabilities, connected: true, generation, subscriptionId: "mine" }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
});

afterEach(() => {
  cleanup();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", address);
  setLocale(locale);
  vi.restoreAllMocks();
});

function examples(count = 2) {
  const sample = (value: string) => accountFixture({ request: { generation, provider: value } }, generation) as Catalog;
  const before = sample(provider);
  const after = { ...sample("codex"), provider } as Catalog;
  const series = after.rotation!.series!;
  const windows = before.windowSeries!.slice(0, count);
  series.windows = structuredClone(windows);
  after.rotationReceipt = { kind: "scheduleSeries", review: before.review, approvedAtMs: series.approvedAtMs,
    atMs: windows[0].startsAtMs, slotRef: windows[0].slotRef, windows: structuredClone(windows) };
  const cancelled: Catalog = { ...before, review: "9".repeat(64), rotationReceipt: {
    ...after.rotationReceipt, kind: "cancelSeries", review: after.review,
  } };
  return { before, after, cancelled, windows, series };
}

function show(initial: Catalog) {
  invoke.mockResolvedValueOnce(initial);
  render(<AppDialogProvider><FleetProviderAccounts disabled={false} /></AppDialogProvider>);
  click("read");
}

async function choose() {
  const data = examples();
  show(data.before);
  expect(await find("series-approve")).toBeDisabled();
  click("series-row-1");
  click("series-row-2");
  get("series-approve").focus();
  click("series-approve");
  await screen.findByTestId("confirm-dialog-confirm");
  return data;
}

it("requires a consecutive selection and clears the full suffix when an earlier decision is withdrawn", async () => {
  show(examples().before);
  expect(await find("series-count")).toHaveTextContent("Selected 0 of 7");
  for (let n = 1; n <= 7; n++) {
    if (n < 7) expect(get("series-row-" + (n + 1))).toBeDisabled();
    click("series-row-" + n);
    expect(get("series-count")).toHaveTextContent(`Selected ${n} of 7`);
    expect(get("series-approve")).toHaveProperty("disabled", n < 2);
  }
  click("series-row-2");
  expect(get("series-row-1")).toBeChecked();
  for (let n = 2; n <= 7; n++) expect(get("series-row-" + n)).not.toBeChecked();
  expect(get("series-approve")).toBeDisabled();
  fireEvent.change(get("next-window"), { target: { value: "f".repeat(64) } });
  expect(absent("series")).toBeNull();
  expect(get("next-schedule")).toBeEnabled();
  fireEvent.change(get("next-window"), { target: { value: "" } });
  expect(get("series-count")).toHaveTextContent("Selected 0 of 7");
  act(() => setLocale("zh-CN"));
  expect(get("series")).toHaveTextContent("预约连续生效的登录版本");
  expect(get("series")).toHaveTextContent("按顺序勾选 2 至 7 个版本");
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("binds every chosen revision to one original approval and cancels only the remaining sequence", async () => {
  const { before, after, cancelled, windows, series } = await choose();
  const message = screen.getByTestId("confirm-dialog-message");
  for (const part of [provider, "Revision 3", "Revision 4", "Revision 5", "2100-01-01T00:00:00.000Z",
    "all remaining signatures", "Existing dispatches keep their original login"]) expect(message).toHaveTextContent(part);
  expect(message).not.toHaveTextContent("Revision 6");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-cancel")); });
  expect(get("series-approve")).toHaveFocus();
  expect(invoke).toHaveBeenCalledTimes(1);
  click("series-approve");
  invoke.mockResolvedValueOnce(after);
  await confirm();
  expect(await find("series-scheduled")).toHaveTextContent("2 remaining");
  expect(get("series-health")).toHaveTextContent("fresh check");
  expect(absent("unschedule")).toBeNull();
  expect(invoke.mock.calls[1][1]).toEqual({ request: { generation, provider, rotate: { review: before.review,
    confirmed: true, action: { kind: "scheduleSeries", windows } } } });
  click("series-cancel");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("Cancel all remaining revisions");
  invoke.mockResolvedValueOnce(cancelled);
  await confirm();
  expect(await find("series-count")).toHaveTextContent("Selected 0 of 7");
  expect(invoke.mock.calls[2][1]).toEqual({ request: { generation, provider, rotate: { review: after.review,
    confirmed: true, action: { kind: "cancelSeries", windows, approvedAtMs: series.approvedAtMs } } } });
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("shows a changed last document and preserves the ability to cancel one remaining appointment", async () => {
  const { after, cancelled, series } = examples(1);
  series.verified = false;
  delete after.rotation!.nextWindow;
  delete after.rotationReceipt;
  show(after);
  expect(await find("series-health")).toHaveTextContent("could not be verified");
  expect(get("series-health")).toHaveAttribute("role", "alert");
  expect(absent("unschedule")).toBeNull();
  click("series-cancel");
  invoke.mockResolvedValueOnce(cancelled);
  await confirm();
  expect(await find("result")).toHaveTextContent("rotation cancelled");
});

it.each(["Vault", "capability", "subscription", "hidden", "owner"])("withdraws the pending approval after losing %s", async (kind) => {
  await choose();
  act(() => {
    if (kind === "Vault") vault.setState({ transitionPending: true });
    else if (kind === "capability") fleet.setState({ capabilities: capabilities.slice(0, 2) });
    else if (kind === "subscription") fleet.setState({ subscriptionId: "other" });
    else if (kind === "owner") fleet.setState({ windowLabel: "reader" });
    else {
      const spy = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      try { document.dispatchEvent(new Event("visibilitychange")); } finally { spy.mockRestore(); }
    }
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("rejects missing, reordered, unrelated and private fields before opening an approval", () => {
  const { before, after, windows } = examples(7);
  expect(matches(before, generation, provider)).toBe(true);
  for (const change of [{ slotRef: before.items[0].slotRef }, { slotRef: windows[1].slotRef }, { credentialGeneration: "6" },
    { startsAtMs: windows[4].startsAtMs + 1 }, { expiresAtMs: windows[4].expiresAtMs - 1 }, { path: "name" }]) {
    const invalid = structuredClone(before);
    Object.assign(invalid.windowSeries![4], change);
    expect(matches(invalid, generation, provider)).toBe(false);
  }
  for (const invalid of [undefined, [], [windows[0]], windows.slice(1), [...windows, windows[6]], [...windows].reverse()]) {
    expect(matches({ ...before, windowSeries: invalid }, generation, provider)).toBe(false);
  }
  for (const patch of [{ verified: null }, { approvedAtMs: Date.now() + 10_000 }, { approvedAtMs: 0 },
    { windows: [] }, { path: "bad" }, { windows: windows.slice(1) }]) {
    const invalid = structuredClone(after);
    Object.assign(invalid.rotation!.series!, patch);
    expect(matches(invalid, generation, provider)).toBe(false);
  }
});

it("never retries an incomplete series write and rejects additional approvals, timestamps and receipt fields", async () => {
  const { before, after, windows, series } = await choose();
  expect(seriesApplied(before, after, windows, false)).toBe(true);
  for (const patch of [{ windows: [...windows].reverse() }, { windows: before.windowSeries },
    { approvedAtMs: series.approvedAtMs + 1 }, { token: "private" }, { kind: "scheduleNext" }, { review: after.review }]) {
    const bad = structuredClone(after);
    Object.assign(bad.rotationReceipt!, patch);
    expect(seriesApplied(before, bad, windows, false)).toBe(false);
  }
  after.rotationReceipt!.windows!.pop();
  invoke.mockResolvedValueOnce(after);
  await confirm();
  expect(await find("result")).toHaveTextContent("Change not confirmed");
  expect(absent("series-scheduled")).toBeNull();
  expect(absent("series")).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(2);
});
