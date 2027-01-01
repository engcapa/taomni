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
const begin = { type: "beginAccountProjects", allProjects: true, target: { runId }, scopeKey, renewalReview: target.renewalReview, terms };

function example(mode = "runs-projects", held = false, stale = false) {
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
  expect(el("project-period-check")).toBeDisabled();
  change("limit", "4");
  expect(el("project-period-check")).toBeDisabled();
  change("budget-reset-date", end);
  expect(el("project-period-check")).toBeEnabled();
}

const votes = ["local-period-account-1", "account-run-1", "account-run-2", "account-project-2", "account-project-1",
  "account-projects-consent", "account-runs-consent"];

async function open() {
  await select();
  enter();
  click("project-period-check");
  await ready("account-projects");
}

function grant() {
  for (const id of votes) {
    expect(el(id)).not.toBeChecked();
    expect(el("budget-renew-confirm")).toBeDisabled();
    click(id);
  }
}

it("keeps the same-project decision narrow and makes each additional project, lead and run explicit", async () => {
  await select();
  enter();
  expect(el("local-period-check")).toHaveTextContent("this project and lead");
  expect(el("account-projects-scope")).toHaveTextContent("same original login and issuer");
  click("local-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify all runs");
  expect(actions()[0].type).toBe("beginAccountRuns");
  expect(actions()[0]).not.toHaveProperty("allProjects");
  expect(absent("account-projects")).toBeNull();
  expect(absent("account-runs")).toBeNull();
  el("project-period-check").focus();
  click("project-period-check");
  const projects = await ready("account-projects");
  expect(actions().find((item) => item.type === "beginAccountProjects")).toEqual(begin);
  expect(projects).toHaveTextContent("Contributing projects · 2");
  expect(projects).toHaveTextContent("2222222222222222");
  expect(projects).toHaveTextContent("net EUR 0.249999999");
  expect(projects).toHaveTextContent("credit EUR 0.400000001");
  expect(el("account-runs")).toHaveTextContent("run-billing-1 · Project 2222222222222222 · lead Claude Code");
  expect(el("account-runs")).toHaveTextContent("run-billing-2 · Project 9999999999999999 · lead Codex");
  expect(el("local-period-account-1")).toHaveFocus();
  expect(el("period-lookup")).toBeDisabled();
  grant();
  for (const id of ["account-project-1", "account-projects-consent", "account-run-2", "account-runs-consent"]) {
    click("budget-renew-confirm");
    expect(el("budget-renew")).toBeEnabled();
    click(id);
    expect(el("budget-renew-confirm")).not.toBeChecked();
    expect(el("budget-renew")).toBeDisabled();
    click(id);
  }
  click("budget-renew-confirm");
  click("budget-renew");
  await waitFor(() => expect(absent("budget-renew")).toBeNull());
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    scopeKey, inheritComposite: true, subscriptionBoundary: {
      runId, allRuns: true, allProjects: true, accountScope: true, localPeriod: terms, confirmed: true,
      batch: { turns: 3 }, projectConsents: [
        { projectAlias: "2".repeat(16), confirmed: true }, { projectAlias: "9".repeat(16), confirmed: true },
      ],
      runConsents: [
        { runId, leadAgent: "claude-code", projectAlias: "2".repeat(16), confirmed: true },
        { runId: "run-billing-2", leadAgent: "codex", projectAlias: "9".repeat(16), confirmed: true },
      ],
    },
  });
  expect(JSON.stringify(writes())).not.toMatch(/projectId|reports|netNano|coveredNano|issuedAtMs|receiptId|billing-api/);
  expect(el("budget-history")).toHaveTextContent("$2.5");
});

it("requires separate consent for a pending hold and invalidates every decision on term changes", async () => {
  example("runs-projects", true);
  await open();
  grant();
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("local-period-carry");
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  const firstTicket = actions()[1].ticket;
  change("limit", "6");
  await ready("local-period-stale");
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(actions().at(-1)).toEqual({ type: "cancel", ticket: firstTicket });
  expect(absent("account-projects")).toBeNull();
  click("project-period-check");
  await ready("account-projects");
  grant();
  expect(el("local-period-carry")).not.toBeChecked();
  click("local-period-carry");
  click("budget-renew-confirm");
  click("budget-renew");
  await screen.findByText(/Dispatch and resume remain blocked/);
  expect(writes()[0].subscriptionBoundary.carryConfirmed).toBe(true);
  expect(writes()[0].subscriptionBoundary.batch.ticket).not.toBe(firstTicket);
  expect(writes()[0].limitNano).toBe("6000000000");
});

it("withdraws every project consent when switching back to the narrower review or explicitly dismissing", async () => {
  await open();
  grant();
  click("budget-renew-confirm");
  const ticket = actions()[1].ticket;
  click("local-period-check");
  await ready("local-period-error");
  expect(actions()).toContainEqual({ type: "cancel", ticket });
  expect(absent("account-projects")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew-confirm")).toBeDisabled();
  click("project-period-check");
  await ready("account-projects");
  act(() => setLocale("zh-CN"));
  expect(el("account-projects")).toHaveTextContent("使用此预算的项目");
  expect(el("account-runs")).toHaveTextContent("主控 Codex");
  grant();
  fireEvent.keyDown(el("account-project-1"), { key: "Escape", isComposing: true });
  expect(el("account-projects")).toBeVisible();
  fireEvent.keyDown(el("account-project-1"), { key: "Escape" });
  expect(absent("account-projects")).toBeNull();
  expect(el("project-period-check")).toHaveFocus();
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toHaveLength(0);
});

it("requires the dedicated capability, refreshed subscription, unlocked Vault and original active run", async () => {
  await open();
  grant();
  click("budget-renew-confirm");
  const existing = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: existing.filter((value) => value !== "billing.accountProjectsRollover") }));
  expect(absent("account-projects")).toBeNull();
  expect(absent("project-period-check")).toBeNull();
  expect(el("local-period-check")).toBeEnabled();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(actions().at(-1).type).toBe("cancel");
  act(() => fleet.setState({ capabilities: existing }));
  click("project-period-check");
  await ready("account-projects");
  act(() => fleet.setState({ subscriptionId: "new-subscription" }));
  expect(absent("account-projects")).toBeNull();
  expect(actions().at(-1).type).toBe("cancel");
  expect(absent("composite-selected")).toBeNull();
  expect(absent("project-period-check")).toBeNull();
  expect(el("budget-target")).toHaveValue("run");
  await selectAccount(scopeKey);
  enter();
  click("project-period-check");
  await ready("account-projects");
  act(() => fleet.setState({ loading: true }));
  expect(absent("account-projects")).toBeNull();
  expect(absent("project-period-check")).toBeNull();
  act(() => fleet.setState({ loading: false }));
  click("project-period-check");
  await ready("account-projects");
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(absent("account-projects")).toBeNull());
  expect(absent("project-period-check")).toBeNull();
  expect(writes()).toHaveLength(0);
});

it("preserves the original focus and never publishes partial rows during a long or cancelled scan", async () => {
  example("runs-projects-bulk");
  await select();
  enter();
  el("project-period-check").focus();
  click("project-period-check");
  await ready("local-period-continue");
  expect(el("local-period-progress")).toHaveAttribute("aria-valuemax", "130");
  expect(el("local-period-dismiss")).toHaveFocus();
  expect(absent("account-runs")).toBeNull();
  expect(absent("account-projects")).toBeNull();
  click("local-period-dismiss");
  expect(el("project-period-check")).toHaveFocus();
  const ticket = actions().at(-1).ticket;
  click("project-period-check");
  fireEvent.click(await ready("local-period-continue"));
  expect(await ready("account-projects")).toHaveTextContent("turns 129");
  expect(actions().at(-1).ticket).not.toBe(ticket);
  expect(writes()).toHaveLength(0);
});

it("does not let a late response replace a newer inspection or steal focus from an editor", async () => {
  await select();
  enter();
  let finish!: () => void;
  const delay = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementation(async (cmd, args) => {
    if (args?.request?.action?.operation?.type === "advance") {
      const result = await invokeOrchestration(cmd, args);
      await delay;
      return result;
    }
    return invokeOrchestration(cmd, args);
  });
  el("project-period-check").focus();
  click("project-period-check");
  await waitFor(() => expect(actions().at(-1).type).toBe("advance"));
  expect(el("local-period-dismiss")).toHaveFocus();
  el("limit").focus();
  change("limit", "5");
  await ready("local-period-stale");
  await act(async () => finish());
  expect(el("limit")).toHaveFocus();
  expect(absent("account-projects")).toBeNull();
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toHaveLength(0);
});

it.each(["count", "subscription"])("does not confirm a stale final %s or automatically resend the decision", async (fault) => {
  await open();
  grant();
  click("budget-renew-confirm");
  invoke.mockImplementation(async (cmd, args) => {
    const result = await invokeOrchestration<{ result: { subscriptionRollover: { projects: number } } }>(cmd, args);
    if (args?.request?.command === "budget.set") {
      if (fault === "count") result.result.subscriptionRollover.projects++;
      else act(() => fleet.setState({ subscriptionId: "changed" }));
    }
    return result;
  });
  click("budget-renew");
  if (fault === "subscription") {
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
  expect(absent("account-projects")).toBeNull();
});

it("offers no project expansion for an exact run policy", async () => {
  await select(scopeKey.replace("run:*", "run:run-billing-1"));
  expect(el("account-period-scope")).toBeVisible();
  expect(absent("project-period-check")).toBeNull();
  expect(absent("account-projects-scope")).toBeNull();
});

it("requires a separate project response on each page and does not permit forged expansion", async () => {
  for (const scope of [scopeKey.replace("demo", "*"), scopeKey.replace("run:*", "run:run-billing-1"),
    scopeKey.replace("env:local", "env:*"), scopeKey.replace("codex", "*"), scopeKey.replace("1546300800000", "01")]) {
    await expect(inspectRollover(generation, { ...target, scopeKey: scope }, terms, undefined, true, true)).rejects.toThrow();
  }
  await expect(inspectRollover(generation, target, terms, undefined, false, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const start = periodExample(begin);
  for (const patch of [{ allProjects: false }, { allProjects: undefined }, { accountScope: false }, { allRuns: false },
    { projects: [] }, { runs: [] }]) {
    invoke.mockResolvedValueOnce({ generation, result: { ...start, ...patch } });
    await expect(inspectRollover(generation, target, terms, undefined, true, true)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ generation, result: start });
  await expect(inspectRollover(generation, target, terms, undefined, true)).rejects.toThrow();
  const first = await inspectRollover(generation, target, terms, undefined, true, true);
  if (first.status !== "scanning") throw new Error("expected scan");
  const result = await inspectRollover(generation, target, terms, first.progress, true, true);
  if (result.status !== "ready" || !result.offer.runs || !result.offer.projects) throw new Error("expected project rows");
  const { offer, progress } = result;
  const runs = result.offer.runs;
  const projects = result.offer.projects;
  const approved = [offer.accounts[0].review, ...projects.map((row) => row.review), ...runs.map((row) => row.review)];
  const decide = (rows: string[], allRuns = true, allProjects = true) =>
    localDecision(offer, target, progress, rows, false, allRuns, allProjects);
  expect(decide(approved, true, false)).toBeUndefined();
  expect(decide(approved, false)).toBeUndefined();
  expect(decide(approved.slice(1))).toBeUndefined();
  expect(decide([approved[0], approved[1], ...approved.slice(1, 4)])).toBeUndefined();
  expect(decide(approved)?.projectConsents).toHaveLength(2);
  expect(localDecision(offer, target, { ...progress, expiresAtMs: Date.now() }, approved, false, true, true)).toBeUndefined();
  expect(validLocalOffer(offer, terms, 3, false, "codex", runId)).toBe(false);
  expect(validLocalOffer(offer, terms, 3, true, "codex", runId, true)).toBe(false);
  expect(matchesRollover({ ...offer.receipt, projects: 1 }, offer.receipt)).toBe(false);
  const valid = (row: typeof offer) => validLocalOffer(row, terms, 3, false, "codex", runId, true);
  for (const patch of [{ projectAlias: "other" }, { projectAlias: projects[1].projectAlias }, { runs: 0 }, { turns: 3 },
    { review: offer.review }, { review: runs[1].review }, { review: projects[1].review }, { netNano: "0" },
    { coveredNano: "0" }, { hidden: "/private" }]) {
    expect(valid({ ...offer, projects: [{ ...projects[0], ...patch }, projects[1]] })).toBe(false);
  }
  for (const patch of [{ leadAgent: undefined }, { projectAlias: undefined }, { projectAlias: projects[1].projectAlias },
    { leadAgent: "external" as "codex" }, { state: "frozen" as "active" }, { netNano: "0" }, { extra: "secret" }]) {
    expect(valid({ ...offer, runs: [{ ...runs[0], ...patch }, runs[1]] })).toBe(false);
  }
  expect(valid({ ...offer, projects: [...projects].reverse() })).toBe(false);
  expect(valid({ ...offer, projects: [projects[0]] })).toBe(false);
  expect(valid({ ...offer, receipt: { ...offer.receipt, projects: 3 } })).toBe(false);
  const combined = {
    ...offer, receipt: { ...offer.receipt, projects: 1 },
    runs: runs.map((row) => ({ ...row, projectAlias: projects[0].projectAlias })),
    projects: [{ ...projects[0], runs: 2, turns: 3, netNano: "1249999999", coveredNano: "500000001" }],
  };
  expect(valid(combined)).toBe(true);
  expect(valid({ ...combined, runs: combined.runs.map((row) => ({ ...row, leadAgent: "codex" as const })) })).toBe(false);
});

it("rejects a superseded report before offering any project or run approvals", async () => {
  example("runs-projects", false, true);
  await select();
  enter();
  click("project-period-check");
  expect(await ready("local-period-error")).toHaveTextContent("Could not verify this project history");
  expect(absent("account-projects")).toBeNull();
  expect(absent("account-runs")).toBeNull();
  expect(el("budget-renew-confirm")).toBeDisabled();
  expect(actions().at(-1).type).toBe("cancel");
  click("project-period-check");
  await ready("account-projects");
  for (const id of votes) expect(el(id)).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

it("expires an approved review on its first deadline without carrying consent to another project scan", async () => {
  await open();
  vi.useFakeTimers();
  grant();
  click("budget-renew-confirm");
  expect(el("budget-renew")).toBeEnabled();
  act(() => { vi.advanceTimersByTime(300001); });
  expect(absent("account-projects")).toBeNull();
  expect(el("budget-renew-confirm")).not.toBeChecked();
  expect(el("budget-renew")).toBeDisabled();
  expect(el("local-period-error")).toHaveTextContent("Could not verify this project history");
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toHaveLength(0);
});

it("closes the entire cross-project review when the contributing anchor is frozen", async () => {
  await open();
  grant();
  click("budget-renew-confirm");
  const rows = fleet.getState().runs;
  act(() => fleet.setState({ runs: rows.map((r) => r.id === runId ? { ...r, state: "frozen" as const } : r) }));
  expect(absent("account-projects")).toBeNull();
  expect(absent("project-period-check")).toBeNull();
  expect(actions().at(-1).type).toBe("cancel");
  expect(writes()).toHaveLength(0);
});
