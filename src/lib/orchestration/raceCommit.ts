import { invoke } from "@tauri-apps/api/core";
import { checkedCandidate, type RaceCandidate } from "./raceCandidate";
import { eligibleBranch, type RaceComparison } from "./raceComparison";
import { fields, time, uuid } from "./workerOperation";

export type CommitScope = {
  generation: string;
  runId: string;
  target: RaceComparison;
  againstRunBase: string;
};

export type BranchUse = "free" | "inUse" | "unknown";
export type CommitResult = {
  candidate: RaceCandidate;
  branchUse: BranchUse;
  status: "absent" | "saved" | "uncertain" | "recoveryAvailable" | "recoveryClosed";
};

export type CommitBranchResult = {
  candidate: RaceCandidate;
  branchUse: BranchUse;
  status: "branchMatchesSaved" | "branchAtOriginalBase" | "branchElsewhere" | "uncertain";
};

type Review = {
  scope: CommitScope;
  candidate: RaceCandidate;
  branchUse: BranchUse;
  review: string;
  expiresAtMs: number;
};

// Recovery approvals cannot be used as save approvals, even though both
// use an opaque Core token and the same bound candidate.
type RecoveryReview = Omit<Review, "review"> & { recoveryReview: string };

type Action = { type: "checkWinnerCommit" | "checkWinnerBranchResult" }
  | { type: "reviewWinnerCommit" | "reviewWinnerRecovery"; object: string }
  | { type: "saveWinnerCommit" | "confirmWinnerRecovery"; object: string; review: string; confirmed: true };

const invalid = () => new Error("unverified");
const matches = (a: RaceComparison, b: RaceComparison) => a.subscriptionId === b.subscriptionId
  && a.raceId === b.raceId && a.taskId === b.taskId && a.dispatchId === b.dispatchId
  && a.revision === b.revision && a.eventSeq === b.eventSeq;
const validReview = (token: string, expires: number) => uuid(token) && time(expires)
  && expires > Date.now() && expires <= Date.now() + 60_000;

async function request(scope: CommitScope, action: Action, expected?: RaceCandidate) {
  const { generation, runId, target, againstRunBase } = scope;
  if (!eligibleBranch(againstRunBase) || !fields(target, 6)) throw invalid();
  const command = { ...action, target, againstRunBase };
  const reply = await invoke<RaceComparison & {
    generation: string; runId: string; againstRunBase: string; candidate: unknown;
    status: unknown; branchUse: BranchUse; review: string; expiresAtMs: number;
  }>("orchestration_artifact_retirement", { request: { generation, runId, command } });
  const reviewing = action.type === "reviewWinnerCommit" || action.type === "reviewWinnerRecovery";
  if (!fields(reply, reviewing ? 14 : 12) || reply.generation !== generation || reply.runId !== runId
    || reply.againstRunBase !== againstRunBase || !matches(reply, target)
    || (reply.branchUse !== "free" && reply.branchUse !== "inUse" && reply.branchUse !== "unknown")) throw invalid();
  // Even a fresh read without a preview must reproduce the exact Git object.
  const candidate = await checkedCandidate(reply.candidate, target);
  if (expected && (Object.keys(candidate) as (keyof RaceCandidate)[]).some((key) => candidate[key] !== expected[key])) {
    throw invalid();
  }
  return { reply, candidate };
}

export async function reviewWinnerCommit(scope: CommitScope, draft: RaceCandidate): Promise<Review> {
  const { reply, candidate } = await request(scope, { type: "reviewWinnerCommit", object: draft.object }, draft);
  const { status, review, expiresAtMs, branchUse } = reply;
  if (status !== "ready" || !validReview(review, expiresAtMs)) throw invalid();
  return { scope, candidate, branchUse, review, expiresAtMs };
}

function verifyScope(scope: CommitScope, prior: CommitScope, token: string, expiresAtMs: number) {
  if (scope.generation !== prior.generation || scope.runId !== prior.runId || !matches(scope.target, prior.target)
    || scope.againstRunBase !== prior.againstRunBase || !validReview(token, expiresAtMs)) throw invalid();
}

export async function saveWinnerCommit(scope: CommitScope, proof: Review): Promise<CommitResult> {
  verifyScope(scope, proof.scope, proof.review, proof.expiresAtMs);
  const { reply, candidate } = await request(scope, {
    type: "saveWinnerCommit", object: proof.candidate.object, review: proof.review, confirmed: true,
  }, proof.candidate);
  const { status, branchUse } = reply;
  if (status !== "saved" && status !== "uncertain") throw invalid();
  return { status, branchUse, candidate };
}

export async function checkWinnerCommit(scope: CommitScope, prior?: RaceCandidate): Promise<CommitResult> {
  const { reply, candidate } = await request(scope, { type: "checkWinnerCommit" }, prior);
  const { status, branchUse } = reply;
  if (status !== "saved" && status !== "uncertain" && status !== "absent" && status !== "recoveryAvailable") throw invalid();
  return { status, branchUse, candidate };
}

export async function reviewWinnerRecovery(scope: CommitScope, prior: RaceCandidate): Promise<RecoveryReview> {
  const { reply, candidate } = await request(scope, { type: "reviewWinnerRecovery", object: prior.object }, prior);
  const { status, review, expiresAtMs, branchUse } = reply;
  if (status !== "recoveryReady" || !validReview(review, expiresAtMs)) throw invalid();
  return { scope, candidate, branchUse, recoveryReview: review, expiresAtMs };
}

export async function confirmWinnerRecovery(scope: CommitScope, proof: RecoveryReview): Promise<CommitResult> {
  verifyScope(scope, proof.scope, proof.recoveryReview, proof.expiresAtMs);
  const { reply, candidate } = await request(scope, {
    type: "confirmWinnerRecovery", object: proof.candidate.object, review: proof.recoveryReview, confirmed: true,
  }, proof.candidate);
  const { status, branchUse } = reply;
  if (status !== "recoveryClosed" && status !== "uncertain") throw invalid();
  return { status, branchUse, candidate };
}

export async function checkWinnerBranchResult(scope: CommitScope, saved: RaceCandidate): Promise<CommitBranchResult> {
  const { reply, candidate } = await request(scope, { type: "checkWinnerBranchResult" }, saved);
  const { status, branchUse } = reply;
  if (status !== "branchMatchesSaved" && status !== "branchAtOriginalBase"
    && status !== "branchElsewhere" && status !== "uncertain") throw invalid();
  return { status, branchUse, candidate };
}
