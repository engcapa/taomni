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
const begin = { type: "beginAccountProjectRotations", allProjects: true, allRotations: true, target: { runId }, scopeKey, renewalReview: target.renewalReview, terms };

function example(mode = "runs-projects-rotations", held = false, stale = false) {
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

async function select() {
  render(<AgentsPlatformView />);
  fireEvent.click(await ready("run-tools"));
  await readAccount();
}

async function readAccount() {
  change("budget-target", "composite");
  await ready("composite-policy");
  change("composite-policy", scopeKey);
  expect(el("composite-selected")).toHaveTextContent(scopeKey);
  click("budget-read");
  await ready("period-lookup");
}

function enter() {
  expect(el("login-period-check")).toBeDisabled();
  change("limit", "4");
  expect(el("login-period-check")).toBeDisabled();
  change("budget-reset-date", end);
  expect(el("login-period-check")).toBeEnabled();
}

const votes = ["local-period-account-1", "account-run-1", "account-run-2", "account-project-2", "account-project-1",
  "account-projects-consent", "account-runs-consent", "account-login-1", "account-login-2", "account-logins-consent"];

async function open() {
  await select();
  enter();
  click("login-period-check");
  await ready("account-projects");
}

function grant() {
  for (const id of votes) {
    expect(el(id)).not.toBeChecked();
    expect(el("budget-renew-confirm")).toBeDisabled();
    click(id);
  }
}

it("keeps shared login history separate until the owner explicitly reviews the activated successors", async () => {
  await select();
  enter();
  expect(el("account-login-scope")).toHaveTextContent("2 to 8 funded login generations");
  click("project-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify this project history");
  expect(actions()[0]).not.toHaveProperty("allRotations");
  expect(absent("account-logins")).toBeNull();
  el("login-period-check").focus();
  click("login-period-check");
  const group = await ready("account-logins");
  expect(actions().find((v) => v.type === begin.type)).toEqual(begin);
  expect(group).not.toHaveTextContent("Approved in advance");
  expect(group).toHaveTextContent("Funded login generations · 2");
  expect(group).toHaveTextContent("Confirm earlier login · generation 3");
  expect(group).toHaveTextContent("Confirm current login · generation 4");
  expect(group).toHaveTextContent("Scheduled 2019-12-12T00:00:00.000Z · activated 2019-12-15T00:00:01.000Z");
  expect(group).toHaveTextContent("Signed periods 2019-12-01T00:00:00.000Z – 2019-12-15T00:00:00.000Z");
  expect(group).toHaveTextContent("Signed periods 2019-12-15T00:00:00.000Z – 2099-01-01T00:00:00.000Z");
  expect(group).toHaveTextContent("reports 1 · net EUR 1 · credit EUR 0.400000001");
  expect(group).toHaveTextContent("reports 2 · net EUR 0.249999999 · credit EUR 0.1");
  expect(el("account-projects")).toHaveTextContent("Contributing projects · 2");
  expect(el("local-period-offer")).toHaveTextContent("Accounts 1 · Reports 3 · Turns 3");
  expect(el("local-period-account-1")).toHaveFocus();
  expect(el("period-lookup")).toBeDisabled();
  grant();
  for (const id of ["account-login-1", "account-login-2", "account-logins-consent", "account-project-2", "account-run-1"]) {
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
  expect(writes()[0]).toMatchObject({ inheritComposite: true, scopeKey, subscriptionBoundary: {
    allRotations: true, allProjects: true, allRuns: true, runId, accountScope: true,
    rotationConsents: [
      { credentialGeneration: "3", confirmed: true },
      { credentialGeneration: "4", confirmed: true },
    ],
  } });
  expect(JSON.stringify(writes())).not.toMatch(/proofId|slot|netNano|scheduledAtMs|activatedAtMs|instanceAlias|private/);
  expect(el("budget-history")).toHaveTextContent("$2.5");
});

it("shows an approved future start separately from activation and returns it for that generation only", async () => {
  example("runs-projects-rotations&approvedWindow=1");
  await open();
  const group = el("account-logins");
  expect(group).toHaveTextContent("Approved in advance · signed access starts 2019-12-15T00:00:00.000Z");
  expect(group).toHaveTextContent("activated 2019-12-15T00:00:01.000Z");
  expect(el("account-login-1")).not.toHaveAccessibleName(/Approved in advance/);
  expect(el("account-login-2")).toHaveAccessibleName(/Approved in advance/);
  act(() => setLocale("zh-CN"));
  expect(group).toHaveTextContent("提前预约 · 签名授权起始时间 2019-12-15T00:00:00.000Z");
  grant();
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  const consents = writes()[0].subscriptionBoundary.rotationConsents;
  expect(consents[0]).not.toHaveProperty("approvedStartMs");
  expect(consents[1]).toEqual({ credentialGeneration: "4", confirmed: true, approvedStartMs: Date.UTC(2019, 11, 15),
    review: expect.stringMatching(/^[a-f0-9]{64}$/) });
});

it("cancels the scan if the approved start is one millisecond after the previous expiry", async () => {
  example("runs-projects-rotations&approvedWindow=shifted");
  await select();
  enter();
  click("login-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify this login history");
  expect(absent("account-logins")).toBeNull();
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toHaveLength(0);
});

it("withdraws the reviewed logins on a change of terms and preserves unresolved holds", async () => {
  example("runs-projects-rotations", true);
  await open();
  grant();
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-carry");
  click("budget-renew-confirm");
  const ticket = actions()[1].ticket;
  change("limit", "6");
  await ready("local-period-stale");
  expect(actions().at(-1)).toEqual({ type: "cancel", ticket });
  expect(absent("account-logins")).toBeNull();
  expect(el("budget-renew")).toBeDisabled();
  click("login-period-check");
  await ready("account-logins");
  grant();
  expect(el("local-period-carry")).not.toBeChecked();
  click("local-period-carry");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()[0].subscriptionBoundary.carryConfirmed).toBe(true);
  expect(writes()[0].subscriptionBoundary.batch.ticket).not.toBe(ticket);
  expect(writes()[0].limitNano).toBe("6000000000");
});

it("does not reuse votes across scope changes, dismissal, keyboard composition or repeated loading", async () => {
  await open();
  grant();
  const ticket = actions()[1].ticket;
  click("budget-renew-confirm");
  click("project-period-check");
  await ready("local-period-error");
  expect(actions()).toContainEqual({ type: "cancel", ticket });
  expect(absent("account-logins")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  click("login-period-check");
  await ready("account-logins");
  act(() => setLocale("zh-CN"));
  expect(el("account-logins")).toHaveTextContent("确认历史登录 · 第 3 代");
  expect(el("account-logins")).toHaveTextContent("确认当前登录 · 第 4 代");
  grant();
  fireEvent.keyDown(el("account-login-1"), { key: "Escape", isComposing: true });
  expect(el("account-logins")).toBeVisible();
  fireEvent.keyDown(el("account-login-2"), { key: "Escape" });
  expect(absent("account-logins")).toBeNull();
  expect(el("login-period-check")).toHaveFocus();
  expect(writes()).toHaveLength(0);
});

it("keeps the existing project review available without the Linux rotation capability", async () => {
  example("runs-projects");
  await select();
  expect(absent("account-login-scope")).toBeNull();
  expect(absent("login-period-check")).toBeNull();
  change("limit", "4");
  change("budget-reset-date", end);
  click("project-period-check");
  await ready("account-projects");
  expect(absent("account-logins")).toBeNull();
});

async function expectOwnerReset() {
  await waitFor(() => expect(el("budget-target")).toHaveValue("run"));
  await waitFor(() => expect(el("budget-read")).toBeEnabled());
  for (const id of ["composite-selected", "login-period-check", "account-logins", "budget-renew-confirm",
    "tools-result", "tools-error", "budget-history"]) expect(absent(id)).toBeNull();
}

async function reviewAsNextSubscriber() {
  const previous = actions().at(-1).ticket;
  act(() => fleet.setState({ subscriptionId: "later" }));
  await expectOwnerReset();
  expect(actions().at(-1)).toEqual({ type: "cancel", ticket: previous });
  await readAccount();
  enter();
  click("login-period-check");
  await ready("account-logins");
  expect(actions().at(-1).ticket).not.toBe(previous);
  for (const id of votes) expect(el(id)).not.toBeChecked();
  expect(el("budget-renew-confirm")).toBeDisabled();
}

it("clears the exact rotation ticket when the capability, active subscription or Vault owner is lost", async () => {
  await open();
  grant();
  click("budget-renew-confirm");
  const flags = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: flags.filter((value) => value !== "billing.accountProjectRotations") }));
  expect(absent("account-logins")).toBeNull();
  expect(absent("login-period-check")).toBeNull();
  expect(el("project-period-check")).toBeEnabled();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(actions().at(-1).type).toBe("cancel");
  act(() => fleet.setState({ capabilities: flags }));
  click("login-period-check");
  await ready("account-logins");
  await reviewAsNextSubscriber();
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(absent("account-logins")).toBeNull());
  expect(absent("login-period-check")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("pauses larger scans before disclosing any login, project or amount", async () => {
  example("runs-projects-rotations-bulk");
  await select();
  enter();
  el("login-period-check").focus();
  click("login-period-check");
  await ready("local-period-continue");
  expect(el("local-period-progress")).toHaveAttribute("aria-valuemax", "130");
  expect(el("local-period-dismiss")).toHaveFocus();
  expect(absent("account-logins")).toBeNull();
  expect(absent("account-projects")).toBeNull();
  click("local-period-dismiss");
  expect(el("login-period-check")).toHaveFocus();
  const ticket = actions().at(-1).ticket;
  click("login-period-check");
  fireEvent.click(await ready("local-period-continue"));
  expect(await ready("account-logins")).toHaveTextContent("turns 129");
  expect(actions().at(-1).ticket).not.toBe(ticket);
  expect(writes()).toHaveLength(0);
});

it("refuses an overlapping transition and starts a fresh review with no pending approvals", async () => {
  example("runs-projects-rotations", false, true);
  await select();
  enter();
  click("login-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify this login history");
  expect(absent("account-logins")).toBeNull();
  expect(absent("account-projects")).toBeNull();
  expect(el("budget-renew")).toBeDisabled();
  expect(actions().at(-1).type).toBe("cancel");
  click("login-period-check");
  await ready("account-logins");
  for (const id of votes) expect(el(id)).not.toBeChecked();
});

it.each(["count", "subscription", "capability"])("rejects a changed final %s without resending a budget decision", async (fault) => {
  await open();
  if (fault === "subscription") {
    grant();
    click("budget-renew-confirm");
    await reviewAsNextSubscriber();
  }
  grant();
  click("budget-renew-confirm");
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration<{ result: { subscriptionRollover: { logins: number } } }>(cmd, args);
    if (args?.request?.command === "budget.set") {
      if (fault === "count") result.result.subscriptionRollover.logins++;
      else if (fault === "subscription") act(() => fleet.setState({ subscriptionId: "changed" }));
      else act(() => fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "billing.accountProjectRotations") }));
    }
    return result;
  });
  click("budget-renew");
  if (fault === "subscription") await expectOwnerReset();
  else await screen.findByText(/Could not confirm the closing amounts/);
  expect(writes()).toHaveLength(1);
  expect(absent("account-logins")).toBeNull();
});

it("requires the rotation scope on every page and rejects narrow inputs", async () => {
  await expect(inspectRollover(generation, target, terms, undefined, true, false, true)).rejects.toThrow();
  await expect(inspectRollover(generation, target, terms, undefined, false, true, true)).rejects.toThrow();
  await expect(inspectRollover(generation, { ...target, scopeKey: scopeKey.replace("run:*", "run:" + runId) },
    terms, undefined, true, true, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const page = periodExample(begin);
  for (const patch of [{ allProjects: false }, { allRotations: false }, { allRuns: false },
    { accountScope: false }, { allRotations: undefined }, { logins: [] }]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...page, ...patch } });
    await expect(inspectRollover(generation, target, terms, undefined, true, true, true)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation, result: page });
  await expect(inspectRollover(generation, target, terms, undefined, true, true)).rejects.toThrow();
});

it("validates the ordered generation and exact amounts, dates and distinct approval for every signed period", async () => {
  const first = await inspectRollover(generation, target, terms, undefined, true, true, true);
  if (first.status !== "scanning") throw new Error("expected rotation scan");
  const complete = await inspectRollover(generation, target, terms, first.progress, true, true, true);
  if (complete.status !== "ready" || !complete.offer.logins) throw new Error("expected rotation records");
  const { offer, progress } = complete;
  const rows = complete.offer.logins;
  if (rows[0].localIdle || rows[1].localIdle) throw new Error("expected two funded logins");
  const votes = [...offer.accounts, ...offer.projects!, ...offer.runs!, ...rows].map((row) => row.review);
  const make = (approved: string[], selected = true) =>
    localDecision(offer, target, progress, approved, false, true, true, selected);
  expect(make(votes)?.rotationConsents).toHaveLength(2);
  expect(make(votes, false)).toBeUndefined();
  expect(make(votes.slice(0, -1))).toBeUndefined();
  expect(make([...votes.slice(0, -1), votes.at(-2)!])).toBeUndefined();
  expect(validLocalOffer(offer, terms, 3, false, "codex", runId, true)).toBe(false);
  expect(matchesRollover({ ...offer.receipt, logins: 1 }, offer.receipt)).toBe(false);
  expect(matchesRollover({ ...offer.receipt, logins: undefined }, offer.receipt)).toBe(false);
  const valid = (logins: typeof rows) => validLocalOffer({ ...offer, logins }, terms, 3, false, "codex", runId, true, true);
  const boundary = rows[0].expiresAtMs;
  expect(valid([rows[0], { ...rows[1], approvedStartMs: boundary }])).toBe(true);
  const seriesApproval = { approvedAtMs: rows[1].scheduledAtMs!, position: 1, total: 2 };
  const approved = { ...rows[1], approvedStartMs: boundary, seriesApproval };
  expect(valid([rows[0], approved])).toBe(true);
  expect(valid([rows[0], { ...rows[1], seriesApproval }])).toBe(false);
  for (const patch of [{ position: 0 }, { total: 1 }, { total: 8 }, { total: 1.1 }, { position: 2 },
    { approvedAtMs: seriesApproval.approvedAtMs - 1 }, { approvedAtMs: seriesApproval.approvedAtMs + 1 },
    { approvedAtMs: 1, position: 3 }, { ref: "secret" }]) {
    expect(valid([rows[0], { ...approved, seriesApproval: { ...seriesApproval, ...patch } }])).toBe(false);
  }
  expect(valid([{ ...rows[0], approvedStartMs: boundary }, rows[1]])).toBe(false);
  for (const value of [null, undefined, 0, boundary - 1, boundary + 1, String(boundary), rows[1].activatedAtMs]) {
    const invalid = Object.assign({}, rows[1], { approvedStartMs: value });
    expect(valid([rows[0], invalid])).toBe(false);
  }
  expect(valid([...rows].reverse())).toBe(false);
  expect(valid([rows[0]])).toBe(false);
  for (const change of [
    { credentialGeneration: "3" }, { credentialGeneration: "04" }, { credentialGeneration: "9223372036854775808" },
    { scheduledAtMs: null }, { scheduledAtMs: rows[0].expiresAtMs }, { activatedAtMs: rows[0].expiresAtMs - 1 },
    { active: false }, { firstUseMs: 1 }, { lastEvidenceMs: rows[1].firstUseMs - 1 },
    { lastEvidenceMs: Date.now() + 60000 }, { expiresAtMs: terms.resetAtMs - 1 },
    { dispatches: 2 }, { reports: 1 }, { reports: 3 }, { turns: 2 }, { netNano: "1" }, { coveredNano: "0" },
    { review: rows[0].review }, { review: offer.review }, { review: offer.projects![0].review }, { slot: "private" },
  ]) expect(valid([rows[0], { ...rows[1], ...change }])).toBe(false);
  for (const change of [{ scheduledAtMs: 1 }, { activatedAtMs: 2 }, { active: true }, { reports: 2 },
    { reports: 0 }, { firstUseMs: terms.expectedResetAtMs }, { expiresAtMs: rows[0].lastEvidenceMs }]) {
    expect(valid([{ ...rows[0], ...change }, rows[1]])).toBe(false);
  }
});

it("expires all approvals together without authorizing any provider login change", async () => {
  await open();
  vi.useFakeTimers();
  grant();
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  act(() => { vi.advanceTimersByTime(300001); });
  expect(absent("account-logins")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew")).toBeDisabled();
  expect(el("local-period-error")).toHaveTextContent("Could not verify this login history");
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toHaveLength(0);
});

it("completes a paid pair with no outstanding authority after an earlier appointment outside the budget", async () => {
  example("runs-projects-rotations&approvedWindow=complete");
  await open();
  expect(el("account-logins")).toHaveTextContent("Series approved 2019-12-01T00:00:00.000Z · replacement 2 of 2");
  expect(el("account-logins")).not.toHaveTextContent("still scheduled");
  grant();
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()[0].subscriptionBoundary.rotationConsents[1].seriesApproval)
    .toEqual({ approvedAtMs: Date.UTC(2019, 11, 1), position: 2, total: 2 });
});

it("withdraws a ticket that claims a later original approval for the first replacement", async () => {
  example("runs-projects-rotations&approvedWindow=altered");
  await select();
  enter();
  click("login-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify this login history");
  expect(actions().at(-1).type).toBe("cancel");
  expect(absent("account-logins")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it.each([false, true])("requires a separate vote for an idle login with shared periods %s", async (shared) => {
  example("runs-projects-rotations" + (shared ? "-cycles" : "") + "&fleetIdle=1");
  await select();
  enter();
  expect(el("login-include-idle")).not.toBeChecked();
  click("login-include-idle");
  click(shared ? "shared-cycle-check" : "login-period-check");
  const note = await ready("local-idle-2");
  expect(note).toHaveTextContent("External charges are unknown");
  expect(note).toHaveTextContent(`verified against other logins during this interval: ${shared ? 2 : 0}`);
  expect(note.closest("label")).not.toHaveTextContent(/USD|first use|1970|NaN/i);
  expect(actions()[0]).toEqual({ ...begin, type: "beginAccountIdleWindows", includeSharedCycles: shared, includeIdleWindows: true });
  for (const id of votes.filter((value) => value !== "account-login-2")) click(id);
  click("account-login-3");
  if (shared) for (const id of ["account-cycle-1", "account-cycle-2", "account-cycles-consent"]) click(id);
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("account-login-2");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  const decision = writes()[0].subscriptionBoundary;
  expect(decision.includeIdleWindows).toBe(true);
  expect(decision.rotationConsents).toMatchObject([
    { credentialGeneration: "3" }, { credentialGeneration: "4", confirmed: true, localIdle: true, otherClaims: shared ? 2 : 0,
      seriesApproval: { position: 1, total: 2 } }, { credentialGeneration: "5", seriesApproval: { position: 2 } },
  ]);
  expect(decision.rotationConsents[2]).not.toHaveProperty("localIdle");
  expect(decision.rotationConsents[0]).not.toHaveProperty("otherClaims");
  expect(decision.rotationConsents[2]).not.toHaveProperty("otherClaims");
  expect(JSON.stringify(decision)).not.toMatch(/firstUseMs|slot|netNano|witness|proofLocation/);
});

it("cancels an idle renewal when another dispatch cannot be attributed", async () => {
  example("runs-projects-rotations&fleetIdle=1&idleClaims=missing");
  await select();
  enter();
  click("login-include-idle");
  click("login-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify this login history");
  expect(absent("account-logins")).toBeNull();
  expect(el("budget-renew")).toBeDisabled();
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toHaveLength(0);
});

it("releases an idle review when its opt-in or capability is lost and hides it at Vault lock", async () => {
  example("runs-projects-rotations&fleetIdle=1");
  await select();
  enter();
  const flags = fleet.getState().capabilities;
  for (const loss of ["option", "capability", "vault"]) {
    expect(el("login-include-idle")).not.toBeChecked();
    click("login-include-idle");
    click("login-period-check");
    await ready("local-idle-2");
    const ticket = actions().at(-1).ticket;
    grant();
    click("account-login-3");
    click("budget-renew-confirm");
    expect(el("budget-renew")).toBeEnabled();
    if (loss === "option") click("login-include-idle");
    if (loss === "capability") act(() => fleet.setState({ capabilities: flags.filter((id) => id !== "billing.accountIdleWindows") }));
    if (loss === "vault") act(() => vault.setState({ transitionPending: true }));
    expect(absent("account-logins")).toBeNull();
    expect(actions().at(-1)).toMatchObject({ type: "cancel", ticket });
    if (loss !== "option") expect(absent("login-include-idle")).toBeNull();
    if (loss === "capability") act(() => fleet.setState({ capabilities: flags }));
    expect(writes()).toHaveLength(0);
  }
});
