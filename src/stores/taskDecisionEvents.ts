// Core publishes the committed event before returning the command receipt.
// A matching event can start the one mandatory refresh. It cannot complete a
// decision or provide the receipt, and it never advances the cursor by itself.
import type { OrchestrationResponse } from "../lib/orchestration/ipc";
import type { RaceChoice } from "../lib/orchestration/raceSelection";
import { singleResult } from "../lib/orchestration/singleResult";
import { fields, time } from "../lib/orchestration/workerOperation";

export type TaskDecision = { taskId: string; runId: string } & (
  { kind: "race"; choice: RaceChoice; members: number }
  | { kind: "gate"; gateId: string | null }
);

export interface DecisionEvent {
  seq: string;
  evidence: string | number;
}

type Source = {
  generation: string;
  watermarkSeq: string;
  selectedTaskId: string | null;
  subscriptionId: string | null;
  windowLabel: string;
  connected: boolean;
  loading: boolean;
  error: string | null;
};
type Batch = OrchestrationResponse<{ events?: unknown[] }>;
type Observer = {
  target: TaskDecision;
  current: () => boolean;
  read: (event: DecisionEvent) => Promise<void>;
};

export function sequence(value: unknown): value is string {
  return typeof value === "string" && /^(0|[1-9][0-9]{0,18})$/.test(value)
    && BigInt(value) <= 9223372036854775807n;
}

function evidence(target: TaskDecision, row: Record<string, unknown>) {
  const data = row.projection as Record<string, unknown>;
  if (target.kind === "race") {
    const { raceId, winnerTaskId, expectedDispatchId } = target.choice;
    if (row.eventType !== "race.winner_selected" || row.revision !== "2" || row.entityId !== raceId
      || !fields(data, 4) || data.raceId !== raceId || data.winnerTaskId !== winnerTaskId
      || data.winnerDispatchId !== expectedDispatchId) return;
    const count = data.preservedLosingWorktreeCount;
    return typeof count === "number" && Number.isSafeInteger(count) && count >= 0 && count < target.members ? count : undefined;
  }
  const opening = target.gateId === null;
  if (!fields(data, opening ? 3 : 4) || data.targetId !== target.taskId || data.gateId !== row.entityId
    || typeof data.gateId !== "string" || !/^gate-main-[0-9a-f]{32}$/.test(data.gateId)) return;
  if (opening) {
    if (row.eventType === "gate.opened" && row.revision === "1" && data.state === "open") return data.gateId;
  } else if (row.eventType === "gate.resolved" && row.revision === "2" && data.gateId === target.gateId
    && data.state === "approved" && data.decision === "allow") return data.gateId;
}

function decisionEvent(target: TaskDecision, state: Source, reply: Batch, id: string): DecisionEvent | undefined {
  if (!state.connected || state.loading || state.error || state.windowLabel !== "main" || !state.subscriptionId
    || !state.generation || state.selectedTaskId !== target.taskId || !sequence(state.watermarkSeq)
    || !singleResult(reply, id) || !sequence(reply.seq) || BigInt(reply.seq) !== BigInt(state.watermarkSeq) + 1n
    || !fields(reply.result, 1) || !Array.isArray(reply.result?.events) || reply.result.events.length !== 1) return;
  const row = reply.result.events[0] as Record<string, unknown>;
  if (!fields(row, 8) || row.seq !== reply.seq || row.generation !== state.generation || row.runId !== target.runId
    || typeof row.createdAtMs !== "number" || !time(row.createdAtMs)) return;
  const value = evidence(target, row);
  if (value !== undefined) return { seq: reply.seq, evidence: value };
}

// Bind events.since to the in-flight decision before issuing that read. A
// previous read or a subsequent decision cannot reuse a captured observer.
const pending = new Set<Observer>();
export function expectTaskDecision(observer: Observer) {
  pending.add(observer);
  return () => pending.delete(observer);
}

export function captureTaskDecision() {
  const entry = pending.size === 1 ? pending.values().next().value : undefined;
  if (!entry) return;
  return (before: Source, current: Source, reply: Batch, id: string) => {
    if (before !== current || pending.size !== 1 || !pending.has(entry) || !entry.current()) return;
    const event = decisionEvent(entry.target, current, reply, id);
    if (!event) return;
    pending.delete(entry);
    return entry.read(event);
  };
}
