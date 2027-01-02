import { conflictOperations, type ConflictAction, type ConflictEntry, type ConflictScope, type ConflictStorage } from "../../lib/orchestration/retainedConflicts";
import type { ConflictSide, RecoveryAction } from "../../lib/orchestration/stageRecovery";
import { interruptStageRecovery, ofsConflictSample, packedConflictSample, packBackedConflictSample, refConflictSample, receiptFixture, resetStageRecovery, stageFixture } from "./orchestrationStageRecovery";
import type { IndexAction } from "../../lib/orchestration/retainedIndex";
import type { ArchiveTarget } from "../../lib/orchestration/artifactRetirement";
import type { RegistrationAction } from "../../lib/orchestration/registration";
import type { RetainedAction } from "../../lib/orchestration/retainedCheckout";
import type { Operation } from "../../lib/orchestration/worktreeRecovery";

// Browser preview data only. No filesystem, real Git or native evidence.
type Command = Operation | { type: "retained"; action: RetainedAction }
  | { type: "retainedTree"; action: RetainedAction }
  | { type: "conflictRecovery"; action: RecoveryAction; subscriptionId: string; side: ConflictSide }
  | { type: "stageRecovery"; action: RecoveryAction; subscriptionId: string }
  | { type: "retainedIndex"; action: IndexAction }
  | { type: "retainedConflicts"; action: ConflictAction; subscriptionId: string }
  | { type: "retainedPackedConflicts"; action: ConflictAction; subscriptionId: string }
  | { type: "retainedPackedOfsConflicts"; action: ConflictAction; subscriptionId: string }
  | { type: "retainedPackedRefConflicts"; action: ConflictAction; subscriptionId: string }
  | { type: "retainedIndexV3"; action: RetainedAction; subscriptionId: string }
  | { type: "retainedIndexV4"; action: RetainedAction; subscriptionId: string; reviewedEntries?: unknown }
  | { type: "registration"; action: RegistrationAction }
  | { type: "unregistered"; action: RegistrationAction };
type Ticket = { conflictOwner?: string; conflictStorage?: ConflictStorage; extended?: string; version?: 3 | 4; index?: boolean; tree: boolean; unregistered: boolean; generation: string; review: string; worktreeId: string; expiresAtMs: number;
  purpose: "cleanup" | "compare" | "keep" | "verify" | "record" };

let bound: Ticket | undefined;
const preserved = new Map<string, number>();
const extendedHistory = new Map<string, { version: 3 | 4; at: number }>();
let observed: { generation: string; recordedAtMs: number } | undefined;
let saved: { tree: boolean; worktreeId: string; generation: string; recordedAtMs: number } | undefined;

export function resetCheckoutFixture() {
  resetStageRecovery();
  bound = undefined;
  saved = undefined;
  preserved.clear();
  extendedHistory.clear();
  observed = undefined;
}

function issue(generation: string, worktreeId: string, purpose: Ticket["purpose"], expiresAtMs = Date.now() + 60000, unregistered = false, tree = false) {
  const review = crypto.randomUUID();
  bound = { tree, unregistered, generation, worktreeId, purpose, expiresAtMs, review };
  return { review, expiresAtMs };
}

function claim(generation: string, review: string, kind: "cleanup" | "retained" | "retainedTree" | "retainedIndex" | "retainedIndexV3" | "retainedIndexV4" | "retainedConflicts" | "retainedPackedConflicts" | "retainedPackedOfsConflicts" | "retainedPackedRefConflicts" | "registration" | "unregistered") {
  const ticket = bound;
  const scope = ticket?.conflictOwner && ticket.conflictStorage ? conflictOperations[ticket.conflictStorage]
    : ticket?.extended ? (ticket.version === 4 ? "retainedIndexV4" : "retainedIndexV3")
    : ticket?.index ? "retainedIndex" : ticket?.tree ? "retainedTree" : ticket?.unregistered ? "unregistered" : ticket?.purpose === "cleanup" ? "cleanup"
    : ticket?.purpose === "verify" || ticket?.purpose === "record" ? "registration" : "retained";
  if (!ticket || ticket.review !== review || ticket.generation !== generation || scope !== kind) {
    throw new Error();
  }
  bound = undefined;
  return ticket;
}

function retainedFixture(target: ArchiveTarget, action: RetainedAction, tree: boolean) {
  const purpose = tree ? "retainedTree" : "retained";
  const { generation } = target;
  if (action.type === "dismiss") {
    claim(generation, action.review, purpose);
    return { ...target, status: "dismissed", review: action.review };
  }
  const { worktreeId } = action;
  const dispatchId = worktreeId.slice(3);
  const taskId = "T-" + (140 + Number(worktreeId.slice(-2)));
  const evidence = { ...target, worktreeId, gitLocked: true, quarantined: true,
    ...(tree ? { checkpointAtMs: 1699999990000, gitStatusChecked: false } : {}) };
  const previousAtMs = saved?.generation === generation && saved.worktreeId === worktreeId ? saved.recordedAtMs : null;
  const data = { files: 2, bytes: 1536 };
  const reject = (reason: string) => ({ ...target, status: "protected", worktreeId, reason });
  if (action.type === "inspect") {
    bound = undefined;
    if (packBackedConflictSample(worktreeId)) return reject("conflict");
    if (worktreeId === "wt-d-01") return reject("notQuarantined");
    if (worktreeId === "wt-d-03") return reject("noOrigin");
    if (worktreeId === "wt-d-02" || worktreeId === "wt-d-04") return reject("otherReceipt");
    if (preserved.has(generation + "/" + worktreeId)) return reject("otherReceipt");
    if (new URLSearchParams(location.search).get("registration") === "1") {
      if (worktreeId === "wt-d-09" || worktreeId === "wt-d-11"
        || (worktreeId === "wt-d-08" && observed?.generation === generation)) return reject("otherReceipt");
      if (worktreeId === "wt-d-08" || worktreeId === "wt-d-10") return reject("partial");
    }
    if (worktreeId === "wt-d-11") return reject("missing");
    if (previousAtMs !== null && saved?.tree !== tree) return reject("unverified");
    if (tree && worktreeId === "wt-d-07") return reject("unverified");
    if (!["wt-d-05", "wt-d-06", "wt-d-07"].includes(worktreeId)) return reject("busy");
    return { ...evidence, status: "inspection", taskId, dispatchId, ...issue(generation, worktreeId, "compare", undefined, false, tree),
      previousAtMs, startedAtMs: 1700000000000, limitEntries: 128, limitBytes: 16777216,
      repoRoot: "/disposable/source", checkout: "/disposable/trees/" + target.runId + "/" + dispatchId,
      branch: "taomni/attempt/" + dispatchId, head: "b".repeat(40) };
  }
  const ticket = claim(generation, action.review, purpose);
  if (ticket.worktreeId !== worktreeId || !action.confirmed || action.type !== ticket.purpose
    || ticket.expiresAtMs <= Date.now()) throw new Error();
  if (action.type === "compare") {
    if (worktreeId === "wt-d-07") return reject("unsafeEntry");
    const status = worktreeId === "wt-d-06" ? "different" : previousAtMs === null ? "matched" : "same";
    const review = status === "matched" ? issue(generation, worktreeId, "keep", ticket.expiresAtMs, false, tree).review : null;
    return { ...evidence, ...data, status, previousAtMs, inspection: action.review, review, expiresAtMs: ticket.expiresAtMs,
      ...(tree ? { omittedDirectories: worktreeId === "wt-d-06" ? 2 : 0 } : {}) };
  }
  if (worktreeId !== "wt-d-05" || previousAtMs !== null) throw new Error();
  const recordedAtMs = Date.now();
  saved = { tree, generation, worktreeId, recordedAtMs };
  return { ...evidence, ...data, taskId, dispatchId, status: "kept", review: action.review,
    cleanupPending: true, filesChanged: false, recordedAtMs };
}

// Renderer-only receipts. No Git, working directory, index or stored evidence.
const positions = [
  ["ordinary", "unchanged"], ["ordinary", "unchanged"], ["ordinary", "modeOnly"],
  ["skipped", "contentOnly"], ["skipped", "indexOnly"],
  ["intent", "present"], ["intent", "missing"], ["disk", "diskOnly"],
].map(([role, state], idx) => ({ position: idx + 1, role, state }));

function extendedFixture(target: ArchiveTarget, owner: string, action: RetainedAction, version: 3 | 4) {
  const { generation } = target;
  const route = version === 4 ? "retainedIndexV4" : "retainedIndexV3";
  if (!owner) throw new Error();
  if (action.type === "dismiss") {
    if (bound?.extended !== owner) throw new Error();
    claim(generation, action.review, route);
    return { ...target, status: "dismissed", review: action.review };
  }
  const { worktreeId } = action;
  const dispatchId = worktreeId.slice(3);
  const taskId = "T-" + (140 + Number(worktreeId.slice(-2)));
  const reject = (reason: string) => ({ ...target, status: "protected", worktreeId, reason });
  const legacy = worktreeId === "wt-d-06";
  const changed = worktreeId === "wt-d-07" || worktreeId === "wt-d-11";
  const priorKey = JSON.stringify([generation, target.runId, worktreeId]);
  const prior = extendedHistory.get(priorKey);
  if (prior && prior.version !== version) return reject("unverified");
  const observedAtMs = worktreeId === "wt-d-11" ? 1700000006000 : prior?.at ?? null;
  const evidence = {
    ...target, worktreeId, previousAtMs: null, gitLocked: true, quarantined: true,
    checkpointAtMs: 1699999990000, gitStatusChecked: false,
    indexScope: { format: version, recorded: !legacy, hold: legacy ? null : "unresolved", limitBytes: 131072, observedAtMs },
  };
  function begin(purpose: "compare" | "keep", expiresAtMs: number) {
    const review = crypto.randomUUID();
    bound = { generation, review, expiresAtMs, worktreeId, purpose, extended: owner, version, tree: false, unregistered: false };
    return review;
  }
  if (action.type === "inspect") {
    bound = undefined;
    if (packBackedConflictSample(worktreeId)) return reject("conflict");
    if (worktreeId === "wt-d-01") return reject("notQuarantined");
    if (worktreeId === "wt-d-03") return reject("noOrigin");
    if (!["wt-d-05", "wt-d-06", "wt-d-07", "wt-d-08", "wt-d-09", "wt-d-10", "wt-d-11"].includes(worktreeId)) {
      return reject("otherReceipt");
    }
    const expiresAtMs = Date.now() + (worktreeId === "wt-d-10" ? 2000 : 60000);
    return { ...evidence, status: "inspection", taskId, dispatchId, review: begin("compare", expiresAtMs), expiresAtMs,
      startedAtMs: 1700000000000, limitEntries: 128, limitBytes: 16777216,
      repoRoot: "/disposable/source", checkout: "/disposable/trees/" + target.runId + "/" + dispatchId,
      branch: "taomni/attempt/" + dispatchId, head: "b".repeat(40) };
  }
  if (bound?.extended !== owner) throw new Error();
  const ticket = claim(generation, action.review, route);
  if (ticket.worktreeId !== worktreeId || !action.confirmed || action.type !== ticket.purpose || ticket.expiresAtMs <= Date.now()) {
    throw new Error();
  }
  if (worktreeId === "wt-d-08") return reject("unsupported");
  if (worktreeId === "wt-d-09") throw new Error("The original index changed");
  if (action.type === "keep") {
    if (observedAtMs !== null || legacy || changed) throw new Error();
    const recordedAtMs = Date.now();
    extendedHistory.set(priorKey, { version, at: recordedAtMs });
    if (new URLSearchParams(location.search).has("indexLoss")) throw new Error("Check the original observation");
    return { ...target, status: version === 4 ? "indexV4Observed" : "indexV3Observed", format: version, taskId, dispatchId, worktreeId, review: action.review,
      gitLocked: true, quarantined: true, cleanupPending: true, checkpointAtMs: evidence.checkpointAtMs,
      recordedAtMs, files: 6, bytes: 1024 };
  }
  const review = legacy || changed || observedAtMs !== null ? null : begin("keep", ticket.expiresAtMs);
  return { ...evidence, status: version === 4 ? "indexV4Report" : "indexV3Report", inspection: action.review, expiresAtMs: ticket.expiresAtMs, review,
    bytes: 1024, files: 6, omittedDirectories: changed ? 1 : 0, comparedAtMs: Date.now(),
    observation: observedAtMs === null ? "none" : changed ? "changed" : "same",
    staging: { original: legacy ? "unavailable" : changed ? "changed" : "exact",
      ...(version === 4 ? { details: positions.map((row) => ({ ...row })) } : {}),
      knownEntriesMatchPublished: false, diskMatchesPublished: !changed, staged: 5, coverage: {
        ordinary: { unchanged: 2, contentOnly: 0, modeOnly: 1, contentAndMode: 0, indexOnly: 0 },
        skipped: { unchanged: 0, contentOnly: 1, modeOnly: 0, contentAndMode: 0, indexOnly: 1 },
        intentPresent: 1, intentMissing: 1, diskOnly: 1,
      } } };
}

function stagingFixture(target: ArchiveTarget, action: IndexAction) {
  const { generation } = target;
  if (action.type === "dismiss") {
    claim(generation, action.review, "retainedIndex");
    return { ...target, status: "dismissed", review: action.review };
  }
  const { worktreeId } = action;
  const dispatchId = worktreeId.slice(3);
  const taskId = "T-" + (140 + Number(worktreeId.slice(-2)));
  const reject = (reason: string) => ({ ...target, status: "protected", worktreeId, reason });
  const legacy = worktreeId === "wt-d-06";
  const changed = worktreeId === "wt-d-07";
  const evidence = {
    ...target, worktreeId, previousAtMs: null, gitLocked: true, quarantined: true,
    checkpointAtMs: 1699999990000, gitStatusChecked: false,
    indexScope: { recorded: !legacy, hold: legacy ? null : changed ? "unresolved" : "overlap", limitBytes: 131072 },
  };
  if (action.type === "inspect") {
    bound = undefined;
    if (packBackedConflictSample(worktreeId)) return reject("conflict");
    if (worktreeId === "wt-d-01") return reject("notQuarantined");
    if (worktreeId === "wt-d-03") return reject("noOrigin");
    if (worktreeId === "wt-d-11") return reject("missing");
    if (!["wt-d-05", "wt-d-06", "wt-d-07", "wt-d-08", "wt-d-09", "wt-d-10"].includes(worktreeId)) return reject("otherReceipt");
    const review = crypto.randomUUID();
    const expiresAtMs = Date.now() + (worktreeId === "wt-d-10" ? 2000 : 60000);
    bound = { generation, review, expiresAtMs, worktreeId, purpose: "compare", index: true, tree: false, unregistered: false };
    return { ...evidence, status: "inspection", taskId, dispatchId, review, expiresAtMs,
      startedAtMs: 1700000000000, limitEntries: 128, limitBytes: 16777216,
      repoRoot: "/disposable/source", checkout: "/disposable/trees/" + target.runId + "/" + dispatchId,
      branch: "taomni/attempt/" + dispatchId, head: "b".repeat(40) };
  }
  const ticket = claim(generation, action.review, "retainedIndex");
  if (ticket.worktreeId !== worktreeId || !action.confirmed || action.type !== ticket.purpose
    || ticket.expiresAtMs <= Date.now()) throw new Error();
  if (worktreeId === "wt-d-08") return reject("unsupported");
  if (worktreeId === "wt-d-09") throw new Error("The original staging proof changed");
  const counts = legacy || changed
    ? { unchanged: 4, contentOnly: 0, modeOnly: 0, contentAndMode: 0, indexOnly: 0, diskOnly: 0 }
    : { unchanged: 1, contentOnly: 1, modeOnly: 1, contentAndMode: 1, indexOnly: 1, diskOnly: 2 };
  return { ...evidence, status: "indexReport", inspection: action.review, expiresAtMs: ticket.expiresAtMs,
    bytes: 1024, files: legacy || changed ? 4 : 6, review: null, omittedDirectories: changed ? 1 : 0, comparedAtMs: Date.now(),
    staging: { original: legacy ? "unavailable" : changed ? "changed" : "exact", entries: legacy || changed ? 4 : 5,
      stagingMatchesPublished: legacy || changed, diskMatchesPublished: !changed, counts } };
}

function registrationFixture(target: ArchiveTarget, action: RegistrationAction) {
  const { generation } = target;
  if (action.type === "dismiss") {
    claim(generation, action.review, "registration");
    return { ...target, status: "dismissed", review: action.review };
  }
  const { worktreeId } = action;
  const dispatchId = worktreeId.slice(3);
  const taskId = "T-" + (140 + Number(worktreeId.slice(-2)));
  const previousAtMs = worktreeId === "wt-d-09" || worktreeId === "wt-d-11" ? 1700000010000
    : worktreeId === "wt-d-08" && observed?.generation === generation ? observed.recordedAtMs : null;
  const retainedAtMs = worktreeId === "wt-d-08" ? 1700000006000 : null;
  const evidence = { ...target, worktreeId, gitLocked: worktreeId !== "wt-d-09", quarantined: true, retainedAtMs };
  const reject = (reason: string) => ({ ...target, status: "protected", worktreeId, reason, previousAtMs });
  if (action.type === "inspect") {
    bound = undefined;
    if (worktreeId === "wt-d-01") return reject("notQuarantined");
    if (worktreeId === "wt-d-03") return reject("noOrigin");
    if (worktreeId === "wt-d-02" || worktreeId === "wt-d-04") return reject("otherReceipt");
    if (preserved.has(generation + "/" + worktreeId)) return reject("otherReceipt");
    if (worktreeId === "wt-d-11") return reject("missing");
    if (!["wt-d-08", "wt-d-09", "wt-d-10"].includes(worktreeId)) return reject("partial");
    return { ...evidence, taskId, dispatchId, status: "registrationInspection", previousAtMs,
      ...issue(generation, worktreeId, "verify"), startedAtMs: 1700000000000,
      repoRoot: "/disposable/source", checkout: "/disposable/trees/" + target.runId + "/" + dispatchId,
      branch: "taomni/attempt/" + dispatchId, head: "c".repeat(40) };
  }
  const ticket = claim(generation, action.review, "registration");
  if (ticket.worktreeId !== worktreeId || !action.confirmed || action.type !== ticket.purpose
    || ticket.expiresAtMs <= Date.now()) throw new Error();
  const proof = { ...evidence, checkoutMissingHere: true, adminPresent: true };
  if (action.type === "verify") {
    if (worktreeId === "wt-d-10") return reject("conflict");
    const status = previousAtMs === null ? "registrationReady"
      : worktreeId === "wt-d-09" ? "registrationChanged" : "registrationSame";
    const review = previousAtMs === null ? issue(generation, worktreeId, "record", ticket.expiresAtMs).review : null;
    return { ...proof, status, previousAtMs, inspection: action.review, review, expiresAtMs: ticket.expiresAtMs };
  }
  if (worktreeId !== "wt-d-08" || previousAtMs !== null) throw new Error();
  const recordedAtMs = Date.now();
  observed = { generation, recordedAtMs };
  return { ...proof, taskId, dispatchId, status: "registrationRecorded", review: action.review,
    cleanupPending: true, filesChanged: false, recordedAtMs };
}

function unregisteredFixture(target: ArchiveTarget, action: RegistrationAction) {
  const { generation } = target;
  if (action.type === "dismiss") {
    claim(generation, action.review, "unregistered");
    return { ...target, status: "dismissed", review: action.review };
  }
  const { worktreeId } = action;
  const key = generation + "/" + worktreeId;
  const dispatchId = worktreeId.slice(3);
  const taskId = "T-" + (140 + Number(worktreeId.slice(-2)));
  const previousAtMs = worktreeId === "wt-d-13" || worktreeId === "wt-d-17"
    ? 1700000010000 : preserved.get(key) ?? null;
  const reject = (reason: string) => ({ ...target, status: "protected", worktreeId, reason, previousAtMs });
  const evidence = { ...target, worktreeId, quarantined: true, currentLockKnown: false, lockedAtBaseline: worktreeId !== "wt-d-16",
    directoryPresent: worktreeId !== "wt-d-16", retainedAtMs: 1700000006000, files: 2, bytes: 1536 };
  if (action.type === "inspect") {
    bound = undefined;
    if (worktreeId === "wt-d-03") return reject("noOrigin");
    if (worktreeId === "wt-d-17") return reject("identity");
    if (worktreeId === "wt-d-05" && saved?.generation === generation) return reject("partial");
    if (worktreeId === "wt-d-08" && observed?.generation === generation) return reject("otherReceipt");
    if (!/^wt-d-1[2-6]$/.test(worktreeId)) return reject("noBaseline");
    return { ...evidence, taskId, dispatchId, status: "unregisteredInspection", previousAtMs, startedAtMs: 1700000000000,
      ...issue(generation, worktreeId, "verify", Date.now() + 60000, true), limitEntries: 128, limitBytes: 16777216 };
  }
  const ticket = claim(generation, action.review, "unregistered");
  if (!action.confirmed || ticket.worktreeId !== worktreeId || action.type !== ticket.purpose
    || ticket.expiresAtMs <= Date.now()) throw new Error();
  const proof = { ...evidence, filesChanged: false, checkoutPresent: true, adminMissingHere: true };
  if (action.type === "verify") {
    if (worktreeId === "wt-d-14") return reject("filesChanged");
    if (worktreeId === "wt-d-15") return reject("conflict");
    const status = previousAtMs === null ? "unregisteredReady"
      : worktreeId === "wt-d-13" ? "unregisteredChanged" : "unregisteredSame";
    const review = previousAtMs === null ? issue(generation, worktreeId, "record", ticket.expiresAtMs, true).review : null;
    return { ...proof, inspection: action.review, status, previousAtMs, review, expiresAtMs: ticket.expiresAtMs };
  }
  if (!["wt-d-12", "wt-d-16"].includes(worktreeId) || previousAtMs !== null) throw new Error();
  const recordedAtMs = Date.now();
  preserved.set(key, recordedAtMs);
  return { ...proof, taskId, dispatchId, status: "unregisteredRecorded", review: action.review,
    cleanupPending: true, recordedAtMs };
}

export function checkoutFixture(request: ArchiveTarget & { command: { operation: Command } }, generation: string) {
  if (request.generation !== generation || request.runId !== "run-billing-1"
    || new URLSearchParams(location.search).get("cleanup") !== "1") throw new Error();
  const target = { generation, runId: request.runId };
  const operation = request.command.operation;
  const retained = new URLSearchParams(location.search).get("retained") === "1";
  const registration = new URLSearchParams(location.search).get("registration") === "1";
  const unregistered = retained && new URLSearchParams(location.search).get("unregistered") === "1";
  const staging = retained && new URLSearchParams(location.search).get("retainedIndex") === "1"
    && new URLSearchParams(location.search).get("retainedTree") === "1";
  if (operation.type === "conflictRecovery") {
    if (!staging || !operation.side) throw new Error();
    if (operation.action.type === "inspect") bound = undefined;
    const owner = { ...target, subscriptionId: operation.subscriptionId };
    if (operation.action.type === "reconcile") {
      if (operation.action.decision.type === "inspect") bound = undefined;
      return receiptFixture(owner, operation.action, operation.side).then((reply) => ({ ...reply, side: operation.side }));
    }
    return { ...stageFixture(owner, operation.action, operation.side), side: operation.side };
  }
  if (operation.type === "stageRecovery") {
    if (!staging) throw new Error();
    if (operation.action.type === "inspect") bound = undefined;
    if (operation.action.type === "reconcile") {
      if (operation.action.decision.type === "inspect") bound = undefined;
      return receiptFixture({ ...target, subscriptionId: operation.subscriptionId }, operation.action);
    }
    return stageFixture({ ...target, subscriptionId: operation.subscriptionId }, operation.action);
  }
  if (operation.type === "inspect" || ("action" in operation && operation.action.type === "inspect")) {
    interruptStageRecovery();
  }
  const conflicts = staging && new URLSearchParams(location.search).get("retainedConflicts") === "1";
  const packedConflicts = staging && new URLSearchParams(location.search).get("retainedPackedConflicts") === "1";
  const ofsConflicts = staging && new URLSearchParams(location.search).get("retainedPackedOfsConflicts") === "1";
  const refConflicts = staging && new URLSearchParams(location.search).get("retainedPackedRefConflicts") === "1";
  if (operation.type === "retainedConflicts" || operation.type === "retainedPackedConflicts"
    || operation.type === "retainedPackedOfsConflicts" || operation.type === "retainedPackedRefConflicts") {
    const storage = operation.type === "retainedPackedRefConflicts" ? "packedRef"
      : operation.type === "retainedPackedOfsConflicts" ? "packedOfs" : operation.type === "retainedPackedConflicts" ? "packed" : "loose";
    if (!(storage === "packedRef" ? refConflicts : storage === "packedOfs" ? ofsConflicts : storage === "packed" ? packedConflicts : conflicts)
      || !operation.subscriptionId || (storage === "packedRef" && Object.keys(operation).length !== 3)) throw new Error();
    return conflictFixture({ ...target, subscriptionId: operation.subscriptionId }, operation.action, storage);
  }
  if (operation.type === "retainedIndexV3" || operation.type === "retainedIndexV4") {
    if (!staging || new URLSearchParams(location.search).get(operation.type) !== "1") throw new Error();
    if (operation.type === "retainedIndexV4" && (operation.action.type === "keep"
      ? JSON.stringify(operation.reviewedEntries) !== JSON.stringify(positions)
      : operation.reviewedEntries !== undefined)) throw new Error();
    const format = operation.type === "retainedIndexV4" ? 4 : 3;
    return { ...extendedFixture(target, operation.subscriptionId, operation.action, format), subscriptionId: operation.subscriptionId };
  }
  if (operation.type === "retainedIndex") {
    if (!staging) throw new Error();
    return stagingFixture(target, operation.action);
  }
  if (operation.type === "unregistered") {
    if (!unregistered) throw new Error();
    return unregisteredFixture(target, operation.action);
  }
  if (operation.type === "registration") {
    if (!registration) throw new Error();
    return registrationFixture(target, operation.action);
  }
  if (operation.type === "retained" || operation.type === "retainedTree") {
    const tree = operation.type === "retainedTree";
    if (!retained || (tree && new URLSearchParams(location.search).get("retainedTree") !== "1")) throw new Error();
    return retainedFixture(target, operation.action, tree);
  }
  const row = (i: number) => ({
    worktreeId: "wt-d-" + String(i).padStart(2, "0"), taskId: "T-" + (140 + i),
    quarantined: i === 2 || ((retained || registration) && i >= 3),
    state: i === 3 || ((conflicts || packedConflicts || ofsConflicts || refConflicts) && [6, 9, 10, 11].includes(i)) || (staging && [5, 7, 8].includes(i)) || (unregistered && i >= 12) || (retained && saved?.generation === generation && i === 5)
      || (registration && (i === 8 || i === 9 || i === 11))
      ? "protected" : i === 4 ? "observed" : "check",
  });
  if (operation.type === "list") {
    const flags = new URLSearchParams(location.search);
    if (staging && flags.get("stageRecovery") === "1" && flags.get("stageInventoryFailed") === "1") throw new Error();
    if (operation.after !== null && operation.after !== row(10).worktreeId) throw new Error();
    const archivedAtMs = flags.get("archiveFuture") === "1" ? Date.now() + 300_000 : 1700000005000;
    return { ...target, status: "list", archivedAtMs, more: !operation.after,
      items: operation.after ? Array.from({ length: unregistered ? 8 : 1 }, (_, i) => row(i + 11)) : Array.from({ length: 10 }, (_, i) => row(i + 1)) };
  }
  if (operation.type === "dismiss") {
    claim(generation, operation.review, "cleanup");
    return { ...target, status: "dismissed", review: operation.review };
  }
  if (operation.type === "inspect") bound = undefined;
  const worktreeId = operation.worktreeId;
  if (![row(1).worktreeId, row(2).worktreeId].includes(worktreeId)) return { ...target, status: "protected", worktreeId };
  const known = worktreeId === row(2).worktreeId;
  const { taskId, quarantined } = row(known ? 2 : 1);
  const dispatchId = worktreeId.slice(3);
  const decision = known ? "closeReceipt" : "recordAbsence";
  const selected = { ...target, taskId, quarantined, worktreeId, decision, dispatchId };
  if (operation.type === "inspect") {
    const late = known && new URLSearchParams(location.search).get("checkoutLateProof") === "1";
    const expires = Date.now() + (late ? 59000 : 60000);
    return { ...selected, status: "review", ...issue(generation, worktreeId, "cleanup", expires),
      startedAtMs: 1700000000000, verifiedAtMs: late ? expires - 59999 : known ? 1700000003000 : null,
      repoRoot: "/disposable/source", checkout: "/disposable/trees/" + request.runId + "/" + dispatchId,
      branch: "taomni/attempt/" + dispatchId, head: "a".repeat(40) };
  }
  const ticket = claim(generation, operation.review, "cleanup");
  if (!operation.confirmed || ticket.worktreeId !== worktreeId || ticket.expiresAtMs <= Date.now()
    || decision !== operation.decision) throw new Error();
  return { ...selected, review: operation.review, filesChanged: false, status: known ? "receiptClosed" : "absenceRecorded" };
}

function conflictFixture(target: ArchiveTarget & { subscriptionId: string }, action: ConflictAction, storage: ConflictStorage) {
  const { generation, subscriptionId } = target;
  const kind = conflictOperations[storage];
  if (!["inspect", "compare", "dismiss"].includes(action.type)) throw new Error();
  if (storage === "packedRef") {
    const actual = Object.keys(action).sort().join(",");
    const expected = action.type === "inspect" ? "type,worktreeId" : action.type === "dismiss" ? "review,type" : "confirmed,review,type,worktreeId";
    // The REF fixture models the native exact positive-only wire; invalid
    // extra fields or a nonpositive decision cannot spend the healthy offer.
    if (actual !== expected || (action.type !== "dismiss" && !/^wt-d-[0-9]{2}$/.test(action.worktreeId))
      || (action.type === "compare" && action.confirmed !== true)) throw new Error();
  }
  if (action.type !== "inspect" && (bound?.conflictOwner !== subscriptionId || bound?.conflictStorage !== storage)) throw new Error();
  if (action.type === "dismiss") {
    claim(generation, action.review, kind);
    return { ...target, status: "dismissed", review: action.review };
  }
  const { worktreeId } = action;
  const dispatchId = worktreeId.slice(3);
  const n = Number(dispatchId.slice(-2));
  const taskId = "T-" + (140 + n);
  const protect = (reason: string) => ({ ...target, status: "protected", worktreeId, reason });
  const format = n === 11 ? 2 : n === 9 ? 3 : 4;
  const entries: ConflictEntry[] = [
    { position: 1, role: "unmerged", base: "contentOnly", ours: "unchanged", theirs: "contentAndMode" },
    { position: 2, role: "unmerged", base: "absent", ours: "modeOnly", theirs: "unchanged" },
    { position: 3, role: "unmerged", base: "indexOnly", ours: "absent", theirs: "indexOnly" },
    { position: 4, role: "unmerged", base: "unchanged", ours: "contentOnly", theirs: "absent" },
    { position: 5, role: "ordinary", state: "indexOnly" },
    { position: 6, role: format === 2 ? "ordinary" : "skipped", state: "contentOnly" },
    { position: 7, role: format === 2 ? "ordinary" : "intent", state: format === 2 ? "unchanged" : "present" },
    { position: 8, role: "disk", state: "diskOnly" },
  ];
  const recoverable = storage === "loose" && [5, 9, 11].includes(n) && new URLSearchParams(location.search).get("conflictRecovery") === "1";
  if (recoverable) {
    entries[0] = { position: 1, role: "unmerged", base: "contentOnly", ours: "contentOnly", theirs: "contentOnly" };
    entries[1] = { position: 2, role: "unmerged", base: "absent", ours: "contentOnly", theirs: "contentOnly" };
  }
  const mark = new URLSearchParams(location.search).get("replayMarker");
  const collective = mark === "multiMerge" || mark === "multiMergeAuto";
  const mode = collective || mark === "cherryPick" || mark === "cherryPickAuto" || mark === "revert" || mark === "revertAuto"
    ? mark : n === 11 ? "index" : n === 9 ? "merge" : "autoMerge";
  const indexScope: ConflictScope = { recorded: true, limitBytes: 131072, hold: "unresolved", conflicts: {
    format, records: 12, groups: 4, blobs: 7, mode, ...(collective ? { heads: 3 } : {}),
    ...(storage === "loose" ? {} : { storage }),
  } };
  const shared = { ...target, worktreeId, gitLocked: !recoverable, quarantined: true, checkpointAtMs: 1699999990000,
    gitStatusChecked: false, previousAtMs: null, indexScope };
  if (action.type === "inspect") {
    bound = undefined;
    if (n === 1) return protect("notQuarantined");
    if (n === 3) return protect("noOrigin");
    if (n === 6 && storage !== "packedRef") return protect("unverified");
    const expected = storage === "packedRef" ? refConflictSample(worktreeId) : storage === "packedOfs" ? ofsConflictSample(worktreeId)
      : storage === "packed" ? packedConflictSample(worktreeId) : !packBackedConflictSample(worktreeId);
    if (!expected) return protect("unverified");
    if (![5, 6, 7, 8, 9, 10, 11].includes(n)) return protect("otherReceipt");
    const review = crypto.randomUUID();
    const expiresAtMs = Date.now() + (n === 10 ? 2200 : 60000);
    bound = { generation, review, expiresAtMs, worktreeId, conflictOwner: subscriptionId, conflictStorage: storage,
      purpose: "compare", tree: false, unregistered: false };
    return { ...shared, status: "inspection", review, taskId, dispatchId, expiresAtMs, startedAtMs: 1700000000000,
      limitEntries: 128, limitBytes: 16777216,
      ...(storage === "packedRef" ? {} : { repoRoot: "/disposable/source",
        checkout: "/disposable/trees/" + target.runId + "/" + dispatchId, branch: "taomni/attempt/" + dispatchId, head: "b".repeat(40) }) };
  }
  // REF rejects a different valid requested worktree before taking the
  // one matching original slot, just as native REF consume does.
  if (storage === "packedRef" && (bound?.worktreeId !== worktreeId || bound?.purpose !== "compare")) throw new Error();
  const original = claim(generation, action.review, kind);
  if (original.worktreeId !== worktreeId || original.purpose !== "compare" || !action.confirmed || original.expiresAtMs <= Date.now()) {
    throw new Error();
  }
  if (n === 7) return protect("identity");
  if (n === 8) return protect("unsupported");
  const flags = new URLSearchParams(location.search);
  if (collective && flags.has("mergeChanged")) indexScope.conflicts.heads = 2;
  if (flags.has("replayChanged")) indexScope.conflicts.mode = mode === "revert" ? "cherryPick" : "revert";
  if (storage === "packed" && flags.has("packedStorageChanged")) delete indexScope.conflicts.storage;
  if (storage === "packedOfs" && flags.has("ofsStorageChanged")) indexScope.conflicts.storage = "packed";
  if (storage === "packedRef" && flags.has("refStorageChanged")) indexScope.conflicts.storage = "packedOfs";
  if (flags.has("conflictsLost")) throw new Error();
  if (flags.has("conflictsUnsafe")) Object.assign(entries[0], { path: "withheld.txt" });
  return { ...shared, status: "conflictsReport", files: 6, bytes: 1024, comparedAtMs: Date.now(), omittedDirectories: 0,
    expiresAtMs: original.expiresAtMs, review: null, inspection: action.review, entries };
}
