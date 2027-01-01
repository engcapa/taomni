import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const language = getLocale();
const el = (id: string) => screen.getByTestId("fleet-" + id);
const click = (id: string) => fireEvent.click(el(id));
const change = (id: string, value: string) => fireEvent.change(el(id), { target: { value } });
const writes = () => invoke.mock.calls.flatMap(([, args]) =>
  args?.request?.command === "budget.set" ? [args.request.params] : []);
const ordinary = "2098-03-09T03:15";

beforeEach(() => {
  setLocale("en");
  vi.stubEnv("TZ", "America/New_York");
  expect(new Date(ordinary).toISOString()).toBe("2098-03-09T07:15:00.000Z");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal");
  resetOrchestrationStub();
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(language);
  vault.setState(vault.getInitialState(), true);
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
});

const forms = [
  { where: "run", field: "budget-reset-date", limit: "limit", save: "budget-set", budget: "budget" },
  { where: "schedule", field: "automation-reset-date", limit: "automation-limit", save: "automation-budget-save", budget: "automation" },
] as const;

async function open(form: typeof forms[number], renew = false) {
  render(<AgentsPlatformView />);
  if (form.where === "run") fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  else {
    fireEvent.click(await screen.findByTestId("fleet-automation-open"));
    await screen.findByTestId("fleet-automation-select");
    change("automation-select", "cron-run-billing-1");
  }
  change(form.limit, "4");
  if (renew) {
    click(form.where === "run" ? "budget-read" : "automation-budget-read");
    await screen.findByTestId("fleet-" + form.budget + "-renew");
  }
}

it.each(forms)("R2511 blocks both DST jumps and folds on $where without losing focus", async (form) => {
  await open(form);
  const field = el(form.field);
  field.focus();
  for (const [zone, gap, fold] of [
    ["America/New_York", "2098-03-09T02:30", "2098-11-02T01:30"],
    ["Australia/Lord_Howe", "2098-10-05T02:15", "2098-04-06T01:45"],
  ]) {
    vi.stubEnv("TZ", zone);
    for (const text of [gap, fold]) {
      change(form.field, text);
      expect(field).toHaveValue(text);
      expect(field).toHaveFocus();
      expect(el(form.save)).toBeDisabled();
      expect(field).toHaveAttribute("aria-invalid", "true");
      expect(field).toHaveAccessibleDescription(/does not exist or occurs twice/);
      click(form.save);
    }
  }
  change(form.field, "");
  expect(el(form.save)).toBeEnabled();
  expect(writes()).toHaveLength(0);
});

it.each(forms)("R2512 sends only a unique local time on $where and shows the exact fixed end", async (form) => {
  await open(form, true);
  const consent = form.budget + "-renew-confirm";
  const renew = form.budget + "-renew";
  change(form.field, "2098-11-02T01:01");
  expect(el(consent)).toBeDisabled();
  expect(el(renew)).toBeDisabled();
  change(form.field, ordinary);
  const instant = "2098-03-09T07:15:00.000Z";
  expect(el(form.field)).toHaveAccessibleDescription("Selected end in UTC · " + instant);
  click(consent);
  change(form.field, "2098-03-09T02:15");
  expect(el(consent)).not.toBeChecked();
  expect(el(renew)).toBeDisabled();
  change(form.field, ordinary);
  click(consent);
  click(renew);
  await screen.findByText(/New period saved/);
  expect(el(form.field)).toBeDisabled();
  expect(writes()).toHaveLength(1);
  expect(writes()[0].resetAtMs).toBe(Date.parse(instant));
  expect(el(form.field)).toHaveValue("");
  expect(el(form.field)).toHaveAccessibleDescription("Current period ends in UTC · " + instant);
  await act(async () => { setLocale("zh-CN"); });
  expect(el(form.field)).toHaveAccessibleDescription("本期结束时间（UTC）· " + instant);
});

it.each(forms)("R2513 checks a $where renewal again after a silent time zone change", async (form) => {
  await open(form, true);
  change(form.field, ordinary);
  const consent = form.budget + "-renew-confirm";
  const renew = form.budget + "-renew";
  click(consent);
  expect(el(renew)).toBeEnabled();
  vi.stubEnv("TZ", "Asia/Kathmandu");
  await act(async () => { click(renew); });
  expect(writes()).toHaveLength(0);
  expect(el(renew)).toBeDisabled();
  expect(el(consent)).not.toBeChecked();
  expect(el(form.field)).toHaveAccessibleDescription(/local time has changed/);
  vi.stubEnv("TZ", "America/New_York");
  fireEvent.focus(window);
  expect(el(renew)).toBeDisabled();
  change(form.field, "2098-03-09T03:16");
  expect(el(consent)).toBeEnabled();
  expect(el(consent)).not.toBeChecked();
});

it.each(forms)("R2514 stops an expired $where draft at the save click and on blur", async (form) => {
  await open(form);
  const clock = vi.spyOn(Date, "now");
  const before = Date.now();
  change(form.field, ordinary);
  expect(el(form.save)).toBeEnabled();
  clock.mockReturnValue(Date.parse(ordinary));
  await act(async () => { click(form.save); });
  expect(writes()).toHaveLength(0);
  expect(el(form.save)).toBeDisabled();
  clock.mockReturnValue(before);
  fireEvent.focus(window);
  expect(el(form.save)).toBeDisabled();
  change(form.field, "2098-03-09T03:16");
  expect(el(form.save)).toBeEnabled();
  vi.stubEnv("TZ", "UTC");
  fireEvent.blur(el(form.field));
  expect(el(form.save)).toBeDisabled();
  expect(el(form.field)).toHaveAttribute("aria-invalid", "true");
});

it("R2514 keeps valid seconds and a fractional time zone in the initial budget", async () => {
  await open(forms[0]);
  vi.stubEnv("TZ", "Asia/Kathmandu");
  change("budget-reset-date", "2098-03-09T03:15:16.789");
  const instant = "2098-03-08T21:30:16.789Z";
  expect(el("budget-reset-date")).toHaveAccessibleDescription("Selected end in UTC · " + instant);
  invoke.mockImplementationOnce(async (_, { request }) => ({ requestId: request.requestId,
    ok: true, result: { scopeKey: request.params.scopeKey, limitNano: request.params.limitNano } }));
  await act(async () => { click("budget-set"); });
  expect(writes()).toEqual([{ scopeKey: "run:run-billing-1", resetAtMs: Date.parse(instant), limitNano: "4000000000" }]);
  expect(el("budget-reset-date")).toHaveValue("");
  expect(el("budget-reset-date")).not.toHaveAccessibleDescription();
});

it("R2515 replaces a stale automation draft with the read fixed end and allows amount-only changes", async () => {
  await open(forms[1]);
  change("automation-select", "cron-archived-history");
  change("automation-limit", "4");
  change("automation-reset-date", "2020-03-09T03:15");
  expect(el("automation-budget-save")).toBeDisabled();
  click("automation-budget-read");
  await waitFor(() => expect(el("automation-budget-read")).toBeEnabled());
  expect(el("automation-reset-date")).toBeDisabled();
  expect(el("automation-reset-date")).toHaveValue("");
  expect(el("automation-reset-date")).toHaveAccessibleDescription("Current period ends in UTC · 2099-01-01T00:00:00.000Z");
  expect(el("automation-budget-save")).toBeEnabled();
  await act(async () => { click("automation-budget-save"); });
  expect(writes()).toEqual([{ scopeKey: "trigger:cron-archived-history", limitNano: "4000000000" }]);
  expect(el("automation-reset-date")).toHaveValue("");
});

async function chooseSigned(form: typeof forms[number]) {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=1");
  resetOrchestrationStub();
  await open(form, true);
  change(form.field, ordinary);
  click("period-lookup");
  expect(await screen.findByTestId("fleet-period-offer")).toHaveTextContent("2099-01-01T00:00:00.987Z");
  click("period-select");
  expect(el(form.field)).toBeDisabled();
  expect(el(form.field)).toHaveValue("");
  click(form.budget + "-renew-confirm");
  expect(el(form.budget + "-renew")).toBeEnabled();
}

it.each(forms)("R2515 keeps a signed $where end independent of the hidden local draft", async (form) => {
  await chooseSigned(form);
  vi.stubEnv("TZ", "Asia/Kathmandu");
  fireEvent.focus(window);
  expect(el(form.budget + "-renew-confirm")).toBeChecked();
  expect(el(form.budget + "-renew")).toBeEnabled();
  await act(async () => { click(form.budget + "-renew"); });
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    scopeKey: form.where === "run" ? "run:run-billing-1" : "trigger:cron-run-billing-1",
    resetAtMs: Date.UTC(2099, 0, 1) + 987,
    subscriptionBoundary: { runId: "run-billing-1", review: "f".repeat(64), confirmed: true },
  });
  expect(el(form.field)).toHaveAccessibleDescription("Current period ends in UTC · 2099-01-01T00:00:00.987Z");
});

it.each(forms)("R2515 rechecks manual time after cancelling the signed $where choice", async (form) => {
  await chooseSigned(form);
  // No focus or timer event before showing the older manual end again.
  vi.stubEnv("TZ", "Asia/Kathmandu");
  click("period-select");
  expect(el(form.field)).toBeEnabled();
  expect(el(form.field)).toHaveValue(ordinary);
  expect(el(form.field)).toHaveAttribute("aria-invalid", "true");
  const consent = el(form.budget + "-renew-confirm");
  expect(consent).not.toBeChecked();
  expect(consent).toBeDisabled();
  vi.stubEnv("TZ", "America/New_York");
  fireEvent.focus(window);
  expect(consent).toBeDisabled();
  change(form.field, "2098-03-09T03:16");
  expect(consent).toBeEnabled();
  expect(consent).not.toBeChecked();
  expect(el(form.budget + "-renew")).toBeDisabled();
  expect(writes()).toHaveLength(0);
});

it("R2515 preserves both pending sources, original batch and holds after the local zone changes", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=sources&pendingTurns=1");
  resetOrchestrationStub();
  await open(forms[0], true);
  change("budget-reset-date", ordinary);
  click("period-source-lookup");
  await screen.findByTestId("fleet-period-sources");
  const ticket = invoke.mock.calls.flatMap(([, args]) => {
    const action = args?.request?.action;
    return action?.type === "periodScan" && action.operation.type === "advance" ? [action.operation.ticket] : [];
  });
  expect(ticket).toHaveLength(1);
  click("period-source-row-1");
  vi.stubEnv("TZ", "Asia/Kathmandu");
  fireEvent.focus(window);
  expect(el("period-source-row-1")).toBeChecked();
  expect(el("period-source-row-2")).not.toBeChecked();
  expect(el("budget-reset-date")).toBeDisabled();
  expect(el("budget-renew-confirm")).toBeDisabled();
  expect(writes()).toHaveLength(0);
  click("period-source-row-2");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    scopeKey: "run:run-billing-1", limitNano: "4000000000", resetAtMs: Date.UTC(2099, 0, 1) + 987,
    carryReview: "b".repeat(64), subscriptionBoundary: {
      runId: "run-billing-1", confirmed: true, batch: { ticket: ticket[0], turns: 3 },
      sourceConsents: [
        { provider: "claude-code", issuerAlias: "a".repeat(16), currency: "USD", confirmed: true, turns: 1 },
        { provider: "codex", issuerAlias: "b".repeat(16), currency: "EUR", confirmed: true, turns: 2 },
      ],
    },
  });
});
