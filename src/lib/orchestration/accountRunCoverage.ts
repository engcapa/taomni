import { billingProvider, type BillingProvider } from "./billingProvider";
import { billingIdentifier } from "./billingTerms";
import { validNano } from "./nanoUsd";
import type { BillingWindow } from "./periodWindows";
import { fields } from "./workerOperation";

export type ProjectCoverage = {
  projectAlias: string;
  turns: number;
  runs: number;
  netNano: string;
  coveredNano: string;
  review: string;
};

export type FundedRun = {
  projectAlias?: string;
  leadAgent?: BillingProvider;
  runId: string;
  state: "active" | "settled";
  turns: number;
  netNano: string;
  coveredNano: string;
  review: string;
};

function alias(value: unknown): value is string {
  return typeof value === "string" && /^[0-9a-f]{16}$/.test(value);
}

// Separate-source Codex and Claude Code charges may fund either lead.
// Core requires a matching personal API plan for every other dispatch.
function fundedLead(lead: unknown, payer: BillingProvider) {
  if (!billingProvider(lead)) return false;
  return payer === "codex" || payer === "claude-code"
    ? lead === "codex" || lead === "claude-code"
    : lead === payer;
}

function projectTotals(projects: ProjectCoverage[], rows: FundedRun[], used: Set<string>) {
  if (!Array.isArray(projects) || !projects.length || projects.length > rows.length) return false;
  let last = "";
  let members = 0;
  for (const project of projects) {
    if (!fields(project, 6) || !alias(project.projectAlias) || project.projectAlias <= last
      || typeof project.review !== "string" || !/^[0-9a-f]{64}$/.test(project.review) || used.has(project.review)
      || !validNano(project.netNano) || !validNano(project.coveredNano)) return false;
    last = project.projectAlias;
    used.add(project.review);
    const funded = rows.filter((run) => run.projectAlias === project.projectAlias);
    if (!funded.length || funded.length !== project.runs
      || project.turns !== funded.reduce((sum, row) => sum + row.turns, 0)
      || BigInt(project.netNano) !== funded.reduce((sum, row) => sum + BigInt(row.netNano), 0n)
      || BigInt(project.coveredNano) !== funded.reduce((sum, row) => sum + BigInt(row.coveredNano), 0n)) return false;
    members += funded.length;
  }
  return members === rows.length && (projects.length > 1 || new Set(rows.map((run) => run.leadAgent)).size > 1);
}

// The same policy funds all matching local turns. A partial or repeated
// list of runs must never be accepted as a review of that global selector.
export function completeRunCoverage(rows: FundedRun[] | undefined, anchor: string,
  windows: BillingWindow[], turns: number, used: Set<string>, projects?: ProjectCoverage[]): boolean {
  if (!billingIdentifier(anchor) || !Array.isArray(rows) || rows.length < 2 || rows.length > 16) return false;
  const payer = windows[0]?.provider;
  if (projects && (!payer || windows.some((row) => row.provider !== payer))) return false;
  let previous = "";
  let count = 0;
  let found = false;
  let net = 0n;
  let covered = 0n;
  for (const row of rows) {
    if (!fields(row, projects ? 8 : 6)
      || (projects ? !alias(row.projectAlias) || !fundedLead(row.leadAgent, payer)
        : "projectAlias" in row || "leadAgent" in row)
      || !billingIdentifier(row.runId) || row.runId <= previous
      || !(row.state === "active" || row.state === "settled")
      || typeof row.review !== "string" || !/^[0-9a-f]{64}$/.test(row.review) || used.has(row.review)
      || !Number.isSafeInteger(row.turns) || row.turns <= 0 || row.turns > turns
      || !validNano(row.netNano) || !validNano(row.coveredNano)) return false;
    used.add(row.review);
    previous = row.runId;
    found ||= row.runId === anchor && row.state === "active";
    count += row.turns;
    net += BigInt(row.netNano);
    covered += BigInt(row.coveredNano);
  }
  return found && count === turns && (!projects || projectTotals(projects, rows, used))
    && net === windows.reduce((n, item) => n + BigInt(item.netNano), 0n)
    && covered === windows.reduce((n, item) => n + BigInt(item.throughReportNano), 0n);
}
