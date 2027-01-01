import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  inspectRollover, localDecision, matchesRollover, validLocalOffer,
} from "../../../lib/orchestration/periodRollover";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { periodExample } from "../../../stubs/commands/orchestrationBudget";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const el = (id: string) => screen.getByTestId("fleet-" + id);
const ready = (id: string) => screen.findByTestId("fleet-" + id);
const absent = (id: string) => screen.queryByTestId("fleet-" + id);
const click = (id: string) => fireEvent.click(el(id));
const change = (id: string, value: string) => fireEvent.change(el(id), { target: { value } });
const writes = () => invoke.mock.calls.flatMap(([, a]) => a?.request?.command === "budget.set" ? [a.request.params] : []);
const actions = () => invoke.mock.calls.flatMap(([, a]) => a?.request?.action?.type === "periodScan" ? [a.request.action.operation] : []);
const generation = "browser-stub-gen-1";
const runId = "run-billing-1";
const scopeKey = "acct:demo|src:codex|env:local|run:*|reset:1546300800000";
const target = { runId, scopeKey, renewalReview: "2".repeat(64) };
const end = "2098-01-01T12:00";
const terms = { expectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.parse(end), limitNano: "4000000000" };
const begin = { type: "beginAccountSharedCycles", includeSharedCycles: true, allProjects: true, allRotations: true, target: { runId }, scopeKey, renewalReview: target.renewalReview, terms };

function example(mode = "runs-projects-rotations-cycles", held = false, stale = false) {
  window.history.replaceState({}, "", "/?fleetFixture=budget-renewal&signedCycle=sources-mismatch&accountPeriod="
    + mode + "&localPeriod=" + (stale ? "stale" : "1") + (held ? "&pendingTurns=1" : ""));
  resetOrchestrationStub();
}

beforeEach(() => {
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  example();
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  window.history.replaceState({}, "", url);
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
});

async function select(key = scopeKey) {
  render(<AgentsPlatformView />);
  fireEvent.click(await ready("run-tools"));
  await selectAccount(key);
}

async function selectAccount(key: string) {
  change("budget-target", "composite");
  await ready("composite-policy");
  change("composite-policy", key);
  expect(el("composite-selected")).toHaveTextContent(key);
  click("budget-read");
  await ready("period-lookup");
}

function enter() {
  expect(el("shared-cycle-check")).toBeDisabled();
  change("limit", "4");
  expect(el("shared-cycle-check")).toBeDisabled();
  change("budget-reset-date", end);
  expect(el("shared-cycle-check")).toBeEnabled();
}

const votes = ["local-period-account-1", "account-run-1", "account-run-2", "account-project-2", "account-project-1",
  "account-projects-consent", "account-runs-consent", "account-login-1", "account-login-2", "account-logins-consent",
  "account-cycle-1", "account-cycle-2", "account-cycles-consent"];

async function open() {
  await select();
  enter();
  click("shared-cycle-check");
  await ready("account-projects");
}

function grant() {
  for (const id of votes) {
    expect(el(id)).not.toBeChecked();
    expect(el("budget-renew-confirm")).toBeDisabled();
    click(id);
  }
}

it("reviews each signed allowance once with a separate incremental credit for each login", async () => {
  await select();
  enter();
  expect(el("account-cycle-scope")).toHaveTextContent("32 periods and 64 revisions");
  click("login-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify this login history");
  expect(absent("account-cycles")).toBeNull();
  expect(actions()[0]).not.toHaveProperty("includeSharedCycles");
  el("shared-cycle-check").focus();
  click("shared-cycle-check");
  const group = await ready("account-cycles");
  expect(actions().find((op) => op.type === begin.type)).toEqual(begin);
  expect(el("local-period-account-1")).toHaveFocus();
  expect(group).toHaveTextContent("Periods 2 · with multiple logins 1 · signed revisions 9");
  expect(group).toHaveTextContent("Generation 3 · revisions 1–3 · turns 2 · net EUR 1 · credit for this login EUR 0.400000001");
  expect(group).toHaveTextContent("used this period EUR 0.400000001 · remaining EUR 0.6");
  expect(group).toHaveTextContent("Generation 4 · revisions 4–7 · turns 1 · net EUR 0.249999999 · credit for this login EUR 0.1");
  expect(group).toHaveTextContent("used this period EUR 0.500000001 · remaining EUR 0.5");
  expect(group).toHaveTextContent("Generation 4 · revisions 1–2 · turns 0 · net EUR 0 · credit for this login EUR 0");
  expect(el("account-logins")).toHaveTextContent("Signed periods 2019-12-01T00:00:00.000Z – 2020-01-09T00:00:00.000Z");
  expect(el("account-logins")).toHaveTextContent("Signed periods 2019-12-01T00:00:00.000Z – 2099-01-01T00:00:00.000Z");
  expect(el("account-logins")).not.toHaveTextContent("belongs to one generation");
  grant();
  for (const id of ["account-cycle-1", "account-cycle-2", "account-cycles-consent", "account-login-2", "account-run-1"]) {
    click("budget-renew-confirm");
    expect(el("budget-renew")).toBeEnabled();
    click(id);
    expect(el("budget-renew-confirm")).not.toBeChecked();
    expect(el("budget-renew-confirm")).toBeDisabled();
    click(id);
  }
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ scopeKey, limitNano: terms.limitNano, resetAtMs: terms.resetAtMs, inheritComposite: true,
    subscriptionBoundary: { allRuns: true, allProjects: true, allRotations: true, includeSharedCycles: true,
      cycleConsents: [
        { startMs: Date.UTC(2019, 11, 1), endMs: Date.UTC(2020, 0, 9), confirmed: true },
        { startMs: Date.UTC(2020, 0, 9), endMs: Date.UTC(2099, 0, 1), confirmed: true },
      ],
      rotationConsents: [{ credentialGeneration: "3", confirmed: true }, { credentialGeneration: "4", confirmed: true }],
    } });
  expect(JSON.stringify(writes())).not.toMatch(/remainingNano|usedNano|coveredNano|slot|firstRevision|issuedAtMs|proofId/);
  expect(el("budget-history")).toHaveTextContent("$2.5");
});

it("withdraws every consent together, preserves pending charges and never accepts a revision gap", async () => {
  example("runs-projects-rotations-cycles", true, true);
  await select();
  enter();
  click("shared-cycle-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not match every signed revision");
  expect(absent("account-cycles")).toBeNull();
  expect(absent("account-logins")).toBeNull();
  expect(actions().at(-1).type).toBe("cancel");
  click("shared-cycle-check");
  await ready("account-cycles");
  grant();
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-carry");
  click("budget-renew-confirm");
  const ticket = actions().at(-1).ticket;
  change("limit", "6");
  await ready("local-period-stale");
  expect(actions().at(-1)).toEqual({ type: "cancel", ticket });
  expect(absent("account-cycles")).toBeNull();
  expect(el("budget-renew")).toBeDisabled();
  click("shared-cycle-check");
  await ready("account-cycles");
  grant();
  expect(el("local-period-carry")).not.toBeChecked();
  click("local-period-carry");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0].subscriptionBoundary.carryConfirmed).toBe(true);
  expect(writes()[0].subscriptionBoundary.batch.ticket).not.toBe(ticket);
  expect(writes()[0].limitNano).toBe("6000000000");
});

it("pauses before any partial results, restores the original action and keeps composed Escape in the field", async () => {
  example("runs-projects-rotations-cycles-bulk");
  await select();
  enter();
  el("shared-cycle-check").focus();
  click("shared-cycle-check");
  await ready("local-period-continue");
  expect(el("local-period-progress")).toHaveAttribute("aria-valuemax", "130");
  expect(absent("account-cycles")).toBeNull();
  expect(el("local-period-dismiss")).toHaveFocus();
  click("local-period-dismiss");
  expect(el("shared-cycle-check")).toHaveFocus();
  const old = actions().at(-1).ticket;
  click("shared-cycle-check");
  fireEvent.click(await ready("local-period-continue"));
  expect(await ready("account-cycles")).toHaveTextContent("turns 129");
  expect(actions().at(-1).ticket).not.toBe(old);
  act(() => setLocale("zh-CN"));
  expect(el("account-cycles")).toHaveTextContent("第 4 代 · 修订 4–7");
  expect(el("account-cycles")).toHaveTextContent("每期权益只计一次");
  fireEvent.keyDown(el("account-cycle-1"), { key: "Escape", isComposing: true });
  expect(el("account-cycles")).toBeVisible();
  fireEvent.keyDown(el("account-cycle-1"), { key: "Escape" });
  expect(absent("account-cycles")).toBeNull();
  expect(el("shared-cycle-check")).toHaveFocus();
  expect(writes()).toHaveLength(0);
});

it("keeps the independent single-login-per-period action available to an earlier core", async () => {
  example("runs-projects-rotations");
  await select();
  expect(absent("shared-cycle-check")).toBeNull();
  expect(absent("account-cycle-scope")).toBeNull();
  change("limit", "4");
  change("budget-reset-date", end);
  click("login-period-check");
  expect(await ready("account-logins")).toHaveTextContent("belongs to one generation");
  expect(absent("account-cycles")).toBeNull();
});

it("drops stale grants on expiry, subscription change, capability removal and Vault transition", async () => {
  await open();
  vi.useFakeTimers();
  grant();
  click("budget-renew-confirm");
  act(() => { vi.advanceTimersByTime(300001); });
  vi.useRealTimers();
  expect(absent("account-cycles")).toBeNull();
  expect(el("budget-renew")).toBeDisabled();
  expect(actions().at(-1).type).toBe("cancel");
  click("shared-cycle-check");
  await ready("account-cycles");
  const flags = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: flags.filter((v) => v !== "billing.accountSharedCycles") }));
  expect(absent("account-cycles")).toBeNull();
  expect(absent("shared-cycle-check")).toBeNull();
  expect(el("login-period-check")).toBeEnabled();
  act(() => fleet.setState({ capabilities: flags }));
  click("shared-cycle-check");
  await ready("account-cycles");
  act(() => fleet.setState({ subscriptionId: "later" }));
  expect(absent("account-cycles")).toBeNull();
  expect(absent("composite-selected")).toBeNull();
  expect(absent("shared-cycle-check")).toBeNull();
  expect(el("budget-target")).toHaveValue("run");
  await selectAccount(scopeKey);
  enter();
  click("shared-cycle-check");
  await ready("account-cycles");
  act(() => vault.setState({ transitionPending: true }));
  expect(absent("shared-cycle-check")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it.each(["count", "capability", "subscription"])("rejects a changed %s on the final shared-cycle receipt without resending", async (fault) => {
  await open();
  grant();
  click("budget-renew-confirm");
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration<{ result: { subscriptionRollover: { revisions: number } } }>(cmd, args);
    if (args?.request?.command === "budget.set") {
      if (fault === "count") result.result.subscriptionRollover.revisions--;
      else if (fault === "subscription") act(() => fleet.setState({ subscriptionId: "later" }));
      else act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "billing.accountSharedCycles") }));
    }
    return result;
  });
  click("budget-renew");
  if (fault === "subscription") {
    // The replacement subscriber must not receive the former owner's receipt or error.
    await waitFor(() => expect(el("budget-target")).toHaveValue("run"));
    await waitFor(() => expect(el("budget-read")).toBeEnabled());
    expect(absent("composite-selected")).toBeNull();
    expect(absent("tools-result")).toBeNull();
    expect(absent("tools-error")).toBeNull();
    expect(absent("budget-history")).toBeNull();
    expect(absent("budget-renew-confirm")).toBeNull();
  } else {
    await screen.findByText(/Could not confirm the closing amounts/);
  }
  expect(writes()).toHaveLength(1);
  expect(absent("account-cycles")).toBeNull();
});

it("requires an explicit shared-cycle scope at the start and on all progress pages", async () => {
  await expect(inspectRollover(generation, target, terms, undefined, true, true, false, true)).rejects.toThrow();
  await expect(inspectRollover(generation, target, terms, undefined, true, false, true, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const page = periodExample(begin);
  for (const error of [{ includeSharedCycles: false }, { allRotations: false }, { allProjects: false }, { cycleReviews: [] }]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...page, ...error } });
    await expect(inspectRollover(generation, target, terms, undefined, true, true, true, true)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation, result: page });
  await expect(inspectRollover(generation, target, terms, undefined, true, true, true)).rejects.toThrow();
});

it("checks each increment and generation in order even when the latest amount and final period are unchanged", async () => {
  const first = await inspectRollover(generation, target, terms, undefined, true, true, true, true);
  if (first.status !== "scanning") throw new Error("expected a shared period scan");
  const end = await inspectRollover(generation, target, terms, first.progress, true, true, true, true);
  if (end.status !== "ready" || !end.offer.cycleReviews) throw new Error("expected cumulative revisions");
  const { offer, progress } = end;
  const periods = end.offer.cycleReviews;
  const reviews = [...offer.accounts, ...offer.projects!, ...offer.runs!, ...offer.logins!, ...periods].map((row) => row.review);
  const decide = (list: string[], shared = true) => localDecision(offer, target, progress, list, false, true, true, true, shared);
  expect(decide(reviews)?.cycleConsents).toHaveLength(2);
  expect(decide(reviews, false)).toBeUndefined();
  expect(decide(reviews.slice(0, -1))).toBeUndefined();
  expect(decide([...reviews.slice(0, -1), reviews[2]])).toBeUndefined();
  expect(validLocalOffer(offer, terms, 3, false, "codex", runId, true, true)).toBe(false);
  const check = (cycleReviews: typeof periods) => validLocalOffer({ ...offer, cycleReviews }, terms, 3, false, "codex", runId, true, true, true);
  expect(check([...periods].reverse())).toBe(false);
  expect(check([periods[0]])).toBe(false);
  const [bill, empty] = periods;
  expect(check([bill, { ...empty, review: offer.logins![0].review }])).toBe(false);
  expect(check([bill, { ...empty, portions: [{ ...empty.portions[0], netNano: "1" }] }])).toBe(false);
  expect(check([{ ...bill, portions: [...bill.portions].reverse() }, empty])).toBe(false);
  for (const patch of [
    { firstRevision: "5" }, { firstRevision: "3" }, { firstRevision: "04" }, { revision: "6" },
    { credentialGeneration: "3" }, { credentialGeneration: "5" }, { credentialGeneration: "04" }, { turns: 2 },
    { coveredNano: "0" }, { netNano: "1" }, { usedNano: "500000000" }, { remainingNano: "0" },
    { observedAtMs: bill.startMs }, { issuedAtMs: Date.now() + 100 }, { proofId: "other" },
  ]) expect(check([{ ...bill, portions: [bill.portions[0], { ...bill.portions[1], ...patch }] }, empty])).toBe(false);
  const [old, live] = bill.portions;
  expect(check([{ ...bill, portions: [
    { ...old, netNano: "999999999", coveredNano: "400000002", usedNano: "400000002", remainingNano: "599999999" },
    { ...live, netNano: "250000000", coveredNano: "99999999" },
  ] }, empty])).toBe(false);
  for (const patch of [{ sharedCycles: 0 }, { sharedCycles: undefined }, { revisions: 8 }, { revisions: 65 }, { reports: 3 }]) {
    expect(matchesRollover({ ...offer.receipt, ...patch }, offer.receipt)).toBe(false);
  }
});

it("keeps a pending appointment outside the shared allowance and binds its position to the active login", async () => {
  example("runs-projects-rotations-cycles&approvedWindow=series");
  await open();
  expect(el("account-logins")).toHaveTextContent("Series approved 2019-12-12T00:00:00.000Z · replacement 1 of 2");
  expect(el("account-login-1")).not.toHaveAccessibleName(/still scheduled/);
  expect(el("account-login-2")).toHaveAccessibleName(/1 still scheduled/);
  expect(el("account-logins")).toHaveTextContent("This budget must end by 2099-02-01T00:00:00.000Z");
  act(() => setLocale("zh-CN"));
  expect(el("account-logins")).toHaveTextContent("另有 1 次预约");
  grant();
  click("budget-renew-confirm");
  click("account-login-2");
  expect(el("budget-renew")).toBeDisabled();
  click("account-login-2");
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  const choice = writes()[0].subscriptionBoundary;
  expect(choice.rotationConsents).toHaveLength(2);
  expect(choice.rotationConsents[0]).not.toHaveProperty("seriesApproval");
  expect(choice.rotationConsents[1]).toMatchObject({
    credentialGeneration: "4", approvedStartMs: Date.UTC(2019, 11, 15),
    seriesApproval: { approvedAtMs: Date.UTC(2019, 11, 12), position: 1, total: 2 },
  });
  expect(JSON.stringify(choice)).not.toMatch(/slotRef|nextWindow|proofId|scheduleSeries/);
});

function interrupt(capability: string, beforeRestore?: () => void) {
  const capabilities = fleet.getState().capabilities;
  expect(capabilities).toContain(capability);
  fleet.setState({ capabilities: capabilities.filter((value) => value !== capability) });
  beforeRestore?.();
  fleet.setState({ capabilities });
}

it.each(["billing.accountSharedCycles", "billing.accountProjectRotations", "billing.accountProjectsRollover",
  "billing.periodScan", "billing.accountRollover"])("withdraws an approved allowance across a transient %s loss", async (name) => {
  await open();
  grant();
  click("budget-renew-confirm");
  const submit = el("budget-renew");
  expect(submit).toBeEnabled();
  const ticket = actions().at(-1).ticket;
  act(() => {
    interrupt(name);
    submit.click();
  });
  expect(writes()).toHaveLength(0);
  expect(actions().filter((op) => op.type === "cancel")).toEqual([{ type: "cancel", ticket }]);
  expect(absent("account-cycles")).toBeNull();
  expect(el("budget-renew")).toBeDisabled();
  click("shared-cycle-check");
  await ready("account-cycles");
  expect(actions().at(-1).ticket).not.toBe(ticket);
  for (const id of votes) expect(el(id)).not.toBeChecked();
});

it("drops a paused rollover after shared cycle authority is interrupted", async () => {
  example("runs-projects-rotations-cycles-bulk");
  await select();
  enter();
  click("shared-cycle-check");
  const resume = await ready("local-period-continue");
  act(() => {
    interrupt("billing.accountSharedCycles");
    resume.click();
  });
  expect(actions().map((op) => op.type)).toEqual(["beginAccountSharedCycles", "cancel"]);
  expect(absent("account-cycles")).toBeNull();
  expect(absent("local-period-continue")).toBeNull();
});

it("cancels an interrupted first-page ticket without scanning the next page", async () => {
  await select();
  enter();
  invoke.mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration(cmd, args);
    if (args?.request?.action?.operation?.type === "beginAccountSharedCycles") {
      act(() => interrupt("billing.accountProjectRotations"));
    }
    return value;
  });
  await act(async () => { click("shared-cycle-check"); });
  expect(actions().map((op) => op.type)).toEqual(["beginAccountSharedCycles", "cancel"]);
  expect(absent("account-cycles")).toBeNull();
  expect(el("shared-cycle-check")).toBeEnabled();
});

it("withholds an interrupted allowance receipt after the form is cleared without repeating the write", async () => {
  await open();
  grant();
  click("budget-renew-confirm");
  invoke.mockImplementation(async (cmd, args) => {
    const value = await invokeOrchestration(cmd, args);
    if (args?.request?.command === "budget.set") act(() => interrupt("billing.accountSharedCycles"));
    return value;
  });
  click("budget-renew");
  await waitFor(() => expect(el("budget-read")).toBeEnabled());
  expect(writes()).toHaveLength(1);
  expect(actions().filter((op) => op.type === "cancel")).toHaveLength(0);
  expect(absent("tools-result")).toBeNull();
  expect(el("tools-error")).toHaveTextContent("Could not confirm the closing amounts");
});

it("preserves an approved allowance across unrelated capability updates", async () => {
  await open();
  grant();
  click("budget-renew-confirm");
  const capabilities = fleet.getState().capabilities;
  act(() => {
    fleet.setState({ capabilities: [...capabilities, "other.scope"] });
    fleet.setState({ capabilities });
  });
  expect(el("budget-renew")).toBeEnabled();
  click("budget-renew");
  await waitFor(() => expect(el("budget-read")).toBeEnabled());
  expect(writes()).toHaveLength(1);
  expect(el("tools-result")).toBeVisible();
});
