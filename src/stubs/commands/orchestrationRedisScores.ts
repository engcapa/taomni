// Renderer-only. No Redis client, credential, network calls or score data.
// Simulate loss of the start reply so browser QA checks against history.
import type { PublicScoresTarget } from "../../lib/orchestration/databaseSession";
import { catalogHistoryExample } from "./orchestrationCatalogHistory";

export const scoreFixture: PublicScoresTarget = {
  id: "build_metrics", targetRef: "5".repeat(64), engine: "redis", environment: "test",
  host: "metrics.invalid", port: 6379, serverMajor: 7, principal: "score_reader", classification: "public",
  redis: {
    projection: "publicScores", databaseIndex: 0, runId: "a".repeat(40), serverVersion: "7.0.15",
    rootSha256: "b".repeat(64), keys: ["public_scores:builds"],
    publicScores: {
      allScoresPublic: true,
      members: [
        { name: "linux_fast", alias: "cedar" },
        { name: "mac_stable", alias: "alder" },
        { name: "win_preview", alias: "elm" },
      ],
    },
  },
};

interface State {
  ticket?: { review: string; owner: string; expiresAtMs: number };
  createdAt?: number;
  unknown?: number;
  delayed?: boolean;
  pending?: { time: number; updated: number; state: "reading" | "ready" | "expired" | "revoked" | "unconfirmed" };
}
interface Command {
  type: string;
  targetRef?: string;
  route?: unknown;
  operationId?: string;
  scoreOwner?: string;
  review?: string;
  confirmed?: boolean;
  acknowledgePublicScores?: {
    scoreOwner?: string;
    allScoresPublic?: boolean;
    aliasesOnly?: boolean;
    confirmed?: boolean;
    targetRef?: string;
    key?: string;
    members?: unknown[];
  };
}

const fixtures = new WeakMap<object, State>();

export function redisScoresFixture(args: Record<string, unknown>, generation: string, lifecycle: object) {
  const query = new URLSearchParams(window.location.search);
  const request = args.request as { generation: string; taskId: string; dispatchId: string; command: Command };
  const { taskId, dispatchId, command } = request;
  const pending = taskId === "T-142" && dispatchId === "disp-142";
  if (request.generation !== generation || (!pending && (taskId !== "T-141" || dispatchId !== "disp-141"))) throw new Error();
  const binding = { generation, taskId, dispatchId };
  const state: State = fixtures.get(lifecycle) ?? {};
  fixtures.set(lifecycle, state);
  const now = Date.now();
  const createdAt = state.createdAt ??= now;
  if (pending) {
    const operationId = "5c594f33-5e21-4af0-a146-c1df33163bf9";
    const first = !state.pending;
    const row = state.pending ??= { time: now - 2000, updated: now, state: query.has("scoreReady") ? "ready" : "reading" };
    const slow = query.has("scoreLateHistory");
    const expiresAtMs = row.time + (slow ? 6000 : 90000);
    const active = row.state === "ready" || row.state === "reading";
    if (active && now >= expiresAtMs) {
      row.state = "expired";
      row.updated = now;
    }
    if (command.type === "history") {
      const snapshot = { ...binding, status: "history", items: [{ operationId, dispatchId, state: row.state,
        startedAtMs: row.time, updatedAtMs: row.updated, expiresAtMs }] };
      if (slow && !first && !state.delayed && row.state === "ready") {
        state.delayed = true;
        return new Promise<typeof snapshot>((resolve) => window.setTimeout(() => resolve(snapshot), 8000));
      }
      return { ...snapshot, items: catalogHistoryExample(state, snapshot.items, query) };
    }
    if (command.type === "cancel" && command.operationId === operationId && active && now < expiresAtMs) {
      row.state = row.state === "ready" ? "revoked" : "unconfirmed";
      row.updated = now;
      return { ...binding, operationId, status: row.state === "revoked" ? "revoked" : "cancelling" };
    }
    throw new Error();
  }
  if (command.type === "history") {
    const items = [
      { state: "permissions", operationId: "320b2221-812a-40ae-b24f-d47d79674470" },
      { state: "failed", operationId: "755d1950-1612-4465-85d7-4739b4db2f88" },
    ].map((item, i) => ({
      ...item, dispatchId, startedAtMs: createdAt - 150000 - i * 120000,
      updatedAtMs: createdAt - 149900 - i * 120000, expiresAtMs: createdAt - 60000 - i * 120000,
    }));
    if (state.unknown) items.unshift({ dispatchId, operationId: "061f6a9a-fc0a-4095-ad1d-d32dc669c1aa",
      state: "unconfirmed", startedAtMs: state.unknown, updatedAtMs: state.unknown, expiresAtMs: state.unknown + 90000 });
    return { ...binding, status: "history", items };
  }
  const target = structuredClone(scoreFixture);
  if (command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  if (command.type === "review" && command.scoreOwner && command.targetRef === target.targetRef) {
    const review = crypto.randomUUID();
    const expiresAtMs = now + 60000;
    state.ticket = { review, owner: command.scoreOwner, expiresAtMs };
    if (query.has("scoreDrift")) target.redis.publicScores.members.reverse();
    return { ...binding, status: "review", review, expiresAtMs, target, route: command.route, scoreOwner: command.scoreOwner };
  }
  const ticket = state.ticket;
  if (ticket?.review && command.review === ticket.review) {
    delete state.ticket;
    if (command.type === "dismiss") return { ...binding, status: "dismissed", review: ticket.review };
    const ack = command.acknowledgePublicScores;
    if (command.type === "start" && command.confirmed && ticket.expiresAtMs > now && ack?.confirmed && ack.aliasesOnly
      && ack.allScoresPublic && ack.scoreOwner === ticket.owner && ack.key === target.redis.keys[0]
      && ack.targetRef === target.targetRef && JSON.stringify(ack.members) === JSON.stringify(target.redis.publicScores.members)) {
      state.unknown = now;
    }
  }
  throw new Error("A real score read requires isolated hosted evidence");
}
