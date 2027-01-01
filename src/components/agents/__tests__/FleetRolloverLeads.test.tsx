import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { BillingProvider } from "../../../lib/orchestration/billingProvider";
import { localDecision } from "../../../lib/orchestration/periodRollover";
import { PERIOD_LIMIT } from "../../../lib/orchestration/periodScan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { localExample } from "../../../stubs/commands/orchestrationLocalPeriod";
import { usePeriodRollover } from "../FleetPeriodRollover";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const generation = "browser-stub-gen-1";
const runId = "run-billing-1";
const renewalReview = "2".repeat(64);
const terms = { expectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.UTC(2098, 0, 1), limitNano: "4000000000" };
const el = (id: string) => screen.getByTestId("fleet-" + id);
const votes = ["local-period-account-1", "account-project-1", "account-project-2", "account-projects-consent",
  "account-run-1", "account-run-2", "account-runs-consent"];

beforeEach(() => {
  invoke.mockReset();
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ ...fleet.getInitialState(), generation, connected: true, subscriptionId: "live", windowLabel: "main",
    capabilities: ["billing.boundary", "billing.sharedBoundary", "billing.turnBoundary", "billing.periodScan",
      "billing.periodRollover", "billing.accountRollover", "billing.accountRunsRollover", "billing.accountProjectsRollover"],
  }, true);
});

afterEach(() => {
  cleanup();
  setLocale(locale);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

function example(provider: BillingProvider, first: string, second: string, split = false) {
  const scopeKey = "acct:demo|src:" + provider + "|env:local|run:*|reset:1546300800000";
  const scan = {
    scopeKey, renewalReview, target: { runId }, localPeriod: true, accountScope: true, allRuns: true, allProjects: true,
    ...(split ? { allRotations: true as const, includeSharedCycles: true as const } : {}),
    turns: 3, ticket: crypto.randomUUID(), expiresAtMs: Date.now() + 300_000, limit: PERIOD_LIMIT,
  } as const;
  const offer = localExample(scan, terms);
  offer.accounts[0].provider = provider;
  for (const row of offer.comparison.windows) row.provider = provider;
  Object.assign(offer.runs![0], { leadAgent: first });
  Object.assign(offer.runs![1], { leadAgent: second });
  return { offer, scan, target: { runId, scopeKey, renewalReview } };
}

async function open(provider: BillingProvider, first: string, second: string) {
  const { scan, offer, target } = example(provider, first, second);
  const leadAgent = first === "google-gemini" ? "ACP · Gemini" : first === "deepseek" ? "DeepSeek API"
    : first === "claude-code" ? "Claude Code" : "Codex";
  fleet.setState({
    runs: [{ id: runId, projectId: "first", baseRef: "main", objective: "", leadAgent,
      policyVersion: "1", state: "active", createdAtMs: 1 }],
  });
  const budget = { scopeKey: target.scopeKey, renewalReview, resetAtMs: terms.expectedResetAtMs,
    limitNano: "2000000000", settledNano: "1000000000", reservedNano: "0", unknownNano: "0" };
  invoke.mockImplementation(async (_command, { request }) => {
    const op = request.action.operation;
    if (op.type === "cancel") return { generation, result: { status: "cancelled", ticket: op.ticket } };
    return { generation, result: op.type === "advance"
      ? { ...scan, status: "ready", checked: scan.turns, boundary: offer }
      : { ...scan, status: "scanning", checked: 0 } };
  });
  const submit = vi.fn();
  const epoch = vault.getState().securityEpoch;
  function Review() {
    const { control, decision } = usePeriodRollover({
      target, generation, epoch, budget, limitNano: terms.limitNano, resetAtMs: terms.resetAtMs,
      disabled: false, onStart: () => {}, onChange: () => {},
    });
    return <>{control}<button disabled={!decision} onClick={() => submit(decision)}>Submit</button></>;
  }
  render(<Review />);
  await act(async () => { fireEvent.click(el("project-period-check")); });
  return { scan, offer, submit, confirm: screen.getByRole("button", { name: "Submit" }) };
}

it.each([
  ["google-gemini", "google-gemini", "google-gemini", "Gemini API", "Gemini API", "en"],
  ["deepseek", "deepseek", "deepseek", "DeepSeek API", "DeepSeek API", "zh-CN"],
  ["codex", "claude-code", "codex", "Claude Code", "Codex", "en"],
  ["claude-code", "codex", "claude-code", "Codex", "Claude Code", "zh-CN"],
] as const)("shows each reviewed lead and sends canonical run consents for %s", async (payer, a, b, labelA, labelB, language) => {
  setLocale(language);
  const { offer, submit, confirm } = await open(payer, a, b);
  for (const [index, name] of [labelA, labelB].entries()) {
    const row = offer.runs![index];
    const lead = language === "en" ? "lead" : "主控";
    expect(el("account-run-" + (index + 1))).toHaveAccessibleName(new RegExp(
      row.runId + " · (Project|项目) " + row.projectAlias + " · " + lead + " " + name + " · ",
    ));
  }
  for (const id of votes) {
    expect(confirm).toBeDisabled();
    fireEvent.click(el(id));
  }
  expect(confirm).toBeEnabled();
  fireEvent.click(el("account-run-2"));
  fireEvent.click(confirm);
  expect(submit).not.toHaveBeenCalled();
  fireEvent.click(el("account-run-2"));
  fireEvent.click(confirm);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0][0].runConsents).toEqual(offer.runs!.map(({ runId, review, projectAlias }, index) =>
    ({ runId, review, projectAlias, leadAgent: [a, b][index], confirmed: true })));
});

it.each([
  ["codex", "claude-code", "google-gemini"],
  ["claude-code", "deepseek", "codex"],
  ["google-gemini", "google-gemini", "deepseek"],
  ["google-gemini", "google-gemini", "claude-code"],
  ["deepseek", "codex", "deepseek"],
  ["deepseek", "deepseek", "google-gemini"],
  ["google-gemini", "google-gemini", "ACP · Gemini"],
  ["codex", "claude-code", "acp"],
] as const)("withdraws %s ticket before offering incompatible %s and %s leads", async (payer, a, b) => {
  const { scan, confirm } = await open(payer, a, b);
  expect(el("local-period-error")).toHaveAttribute("role", "alert");
  expect(screen.queryByTestId("fleet-local-period-offer")).toBeNull();
  expect(confirm).toBeDisabled();
  const operations = invoke.mock.calls.map(([, args]) => args.request.action.operation);
  expect(operations).toEqual([
    expect.objectContaining({ type: "beginAccountProjects", allProjects: true, scopeKey: scan.scopeKey }),
    { type: "advance", ticket: scan.ticket, checked: 0 },
    { type: "cancel", ticket: scan.ticket },
  ]);
});

it("rechecks the payer of every run when confirming a shared cycle across login rotations", () => {
  const { offer, scan, target } = example("deepseek", "deepseek", "deepseek", true);
  const votes = [...offer.accounts, ...offer.projects!, ...offer.runs!, ...offer.logins!, ...offer.cycleReviews!]
    .map((row) => row.review);
  const confirm = () => localDecision(offer, target, { ...scan, checked: scan.turns }, votes, false, true, true, true, true);
  expect(confirm()?.cycleConsents).toHaveLength(2);
  offer.runs![1].leadAgent = "codex";
  expect(confirm()).toBeUndefined();
});
